{ pkgs, python, profiles }:
let
  checkAccess = pkgs.writeText "check-private-access.py" ''
    import socket
    try:
        socket.socket(socket.AF_UNIX).connect('/run/tuf-lact/lactd.sock')
    except PermissionError:
        pass
    else:
        raise RuntimeError('operator reached private LACT socket')
  '';
in {
  package = pkgs.runCommand "lact-audit-fixture" { version = "0.10.1"; } ''
    mkdir -p $out/lib/systemd/system
    cat >$out/lib/systemd/system/lactd.service <<'EOF'
    [Unit]
    Description=LACT audit fixture
    [Service]
    ExecStart=${python}/bin/python ${profiles}
    EOF
  '';
  pci = ''
    static int queried;
    if (!access("/run/fixture/wrong-domain",0)) p->domain=1;
    if (!access("/run/fixture/wrong-bus",0)) p->bus=3;
    if (!access("/run/fixture/wrong-slot",0)) p->device=1;
    if (!access("/run/fixture/wrong-subsystem",0)) p->sub=0xabcd1044;
    if (!access("/run/fixture/changed-subsystem",0) && queried++) p->sub=0xabce1043;
  '';
  driver = ''
    int nvmlDeviceGetSupportedPerformanceStates(void *d, unsigned *v, unsigned bytes) {
      if (bytes < 12) return 2;
      v[0]=4; v[1]=0; v[2]=32; return 0;
    }
    typedef struct { unsigned version, clock, state; int current, min, max; } Offset;
    int nvmlDeviceGetClockOffsets(void *d,Offset *o) {
      static int iteration;
      if (o->state == 4 || (o->clock != 0 && o->clock != 2)) return 3;
      o->current = o->clock ? 0 : 777;
      if (!access("/run/fixture/drift",0)) o->current+=iteration++;
      o->min = -10; o->max=65;
      if (!o->clock && !access("/run/fixture/partial-readback",0)) o->min=66;
      return 0;
    }
    int nvmlDeviceGetPowerMizerMode_v1(void *d,unsigned *v) { v[0]=0; return 0; }
    int nvmlDeviceGetTemperatureThreshold(void *d,unsigned type,unsigned *v) {
      if (type!=5) return 2;
      *v=85; return 0;
    }
    int nvmlDeviceGetNumFans(void *d,unsigned *n) { *n=2; return 0; }
    int nvmlDeviceGetFanControlPolicy_v2(void *d,unsigned i,unsigned *v) {
      *v=i && !access("/run/fixture/partial-readback",0) ? 2 : 0;
      return 0;
    }
  '';
  script = ''
    private='/run/tuf-lact/lactd.sock'
    machine.succeed('systemctl start supergfxd lactd')
    machine.wait_until_succeeds('test -S '+private,timeout=10)
    machine.succeed('test ! -e /run/lactd.sock && test $(stat -c %a /run/tuf-lact) = 700')
    machine.succeed('test -e /run/fixture/tcp-denied')
    machine.succeed('su -s /bin/sh operator -c "${python}/bin/python ${checkAccess}"')
    assert machine.succeed('systemctl show -P DropInPaths lactd').strip().endswith('/lactd.service.d/overrides.conf')
    machine.fail(op('audit --apply'))
    machine.fail(op('audit'))
    assert not run()['can_audit'] and accepted()==0
    gpu='/run/fixture/sys/bus/pci/devices/0000:02:00.0'
    machine.succeed('echo 0x1043 >'+gpu+'/subsystem_vendor; echo 0xabcd >'+gpu+'/subsystem_device; echo active >'+gpu+'/power/runtime_status')
    status=run()
    assert status['private_lact'] and status['can_audit'] and status['can_read_curve'],status
    def blocked_switches(status,reason):
        assert status['supergfxd']['reported']=='Hybrid'
        for preview in status['previews']:
            assert (reason in preview['blockers'])==(preview['target']!='Hybrid'),preview
        assert status['writable'] is False
    blocked_switches(status,'LACT may reset clocks and reapply settings on GPU rediscovery')
    asus_block='ASUS services may apply deferred GPU settings at shutdown'
    machine.succeed('systemctl start asus-shutdown')
    blocked_switches(run(),asus_block)
    machine.succeed('systemctl is-active asus-shutdown && systemctl stop asus-shutdown')
    assert asus_block not in run()['previews'][2]['blockers']
    machine.succeed('systemctl start --no-block writer-gate nvidia-powerd')
    machine.wait_until_succeeds('systemctl list-jobs --no-legend | grep "nvidia-powerd.service .*start .*waiting"',timeout=5)
    queued=run()
    assert queued['services']['nvidia-powerd.service']=='inactive',queued
    assert queued['graphics_service_job_pending'] is True and status['graphics_service_job_pending'] is False
    terminal = "su -s /bin/sh operator -c '${pkgs.util-linux}/bin/script -qec \"tufctl gpu status\" /dev/null'"
    output=machine.succeed(terminal)
    blocked_switches(queued,'Graphics service job pending')
    assert 'Blocked: Graphics service job pending' in output,output
    assert 'LACT V/F unavailable · Graphics service job pending' in output,output
    assert 'Recovery audit unavailable · Graphics service job pending' in output,output
    assert not queued['can_read_curve'] and not queued['can_audit'], 'inspection advertised during queued start'
    for operation in ['curve','audit']:
        assert 'graphics service job pending' in machine.fail(op(operation)+' 2>&1')
    assert accepted()==0
    machine.succeed('test ! -e /run/fixture/inspected && test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
    machine.succeed('systemctl stop nvidia-powerd writer-gate')
    machine.succeed('echo positional-profiles >/run/fixture/lact-case')
    invalid=run()
    assert not invalid['can_audit'] and not invalid['can_read_curve']
    for operation in ['curve','audit']:
        machine.fail(op(operation))
    machine.succeed('test ! -e /run/fixture/inspected')
    for fault in ['positional-reply','mixed-reply']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        for operation in ['curve','audit']:
            error=machine.fail(op(operation)+' 2>&1')
            assert 'invalid or incomplete LACT reply' in error and 'private-' not in error
    machine.succeed('test -e /run/fixture/inspected && test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
    machine.succeed('rm /run/fixture/lact-case')
    assert run()['can_audit'] and accepted()==0
    assert 'audit' not in run('curve')['vf_curve'] and accepted()==0
    extra='/run/systemd/system/lactd.service.d/extra.conf'
    machine.succeed('mkdir -p $(dirname '+extra+'); echo "[Service]" >'+extra+'; systemctl daemon-reload')
    assert not run()['can_audit']
    machine.fail(op('audit'))
    machine.succeed('rm '+extra+'; systemctl daemon-reload')
    assert run()['can_audit'] and accepted()==0
    for operation in ['curve','audit']:
        machine.succeed('rm -f /run/fixture/clocks; echo hotplug-change >/run/fixture/lact-case')
        result,output=machine.execute(op(operation)+' 2>&1')
        assert result!=0 and 'graphics mode changed during inspection' in output,(operation,result)
        machine.succeed('test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
        assert accepted()==0 and run()['supergfxd']['hotplug_type']=='Asus'
        machine.succeed('rm /run/fixture/hotplug /run/fixture/lact-case')
        assert run()['can_audit']
    for operation in ['curve','audit']:
        machine.succeed('rm -f /run/fixture/clocks; echo mux-change >/run/fixture/lact-case')
        assert 'graphics mode changed during inspection' in machine.fail(op(operation)+' 2>&1')
        assert accepted()==0 and not run()['can_read_curve']
        machine.succeed('test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
        machine.succeed('echo 1 >/run/fixture/sys/devices/platform/asus-nb-wmi/gpu_mux_mode; rm /run/fixture/lact-case')
        assert run()['can_audit']
    machine.succeed('echo switch >/run/fixture/lact-case')
    assert 'graphics mode changed during inspection' in machine.fail(op('audit')+' 2>&1')
    machine.succeed('echo hybrid >/run/fixture/state; rm /run/fixture/lact-case; flock -n /run/tuf-control.lock true')
    assert accepted()==0, 'NVML reached after graphics mode changed'
    observed=run()['last_transition']
    assert observed==dict(target='Integrated',action='Logout',progress='cleared_without_target'),observed
    machine.succeed('echo lost-backend >/run/fixture/lact-case')
    assert 'graphics mode changed during inspection' in machine.fail(op('curve')+' 2>&1')
    machine.succeed('echo hybrid >/run/fixture/state; rm /run/fixture/lact-case')
    interrupted=run()['last_transition']
    assert interrupted==dict(target='Integrated',action='Logout',progress='observation_interrupted'),interrupted
    assert accepted()==0
    for operation in ['curve','audit']:
        machine.succeed('rm -f /run/fixture/clocks; echo queue-before-probe >/run/fixture/lact-case')
        assert 'graphics service state changed during inspection' in machine.fail(op(operation)+' 2>&1')
        queued=run()
        assert queued['graphics_service_job_pending'] and queued['services']['nvidia-powerd.service']=='inactive',queued
        assert accepted()==0, 'NVML reached after a writer was queued'
        machine.succeed('test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
        machine.succeed('rm /run/fixture/lact-case && systemctl stop nvidia-powerd writer-gate')
        assert run()['can_audit']
    for operation in ['curve','audit']:
        machine.succeed('rm -f /run/fixture/clocks; echo sleep-during-mode-check >/run/fixture/lact-case')
        machine.fail(op(operation))
        machine.succeed('grep -qx suspended '+gpu+'/power/runtime_status')
        machine.succeed('test ! -e /run/fixture/clocks && flock -n /run/tuf-control.lock true')
        assert accepted()==0
        machine.succeed('echo active >'+gpu+'/power/runtime_status; rm /run/fixture/lact-case')
        assert run()['can_audit']
    for fault in ['bad-state','null-offset','partial-p0']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        assert 'invalid LACT P-state offsets' in machine.fail(op('audit')+' 2>&1')
        assert accepted()==0
    for fault in ['duplicate-setting','duplicate-clock','duplicate-hook']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        error=machine.fail(op('audit')+' 2>&1')
        assert 'invalid or incomplete LACT reply' in error and 'private-' not in error,error
        assert accepted()==0
    for fault in ['profile','priority','rule','hook','sleep','permissions']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        machine.fail(op('audit'))
        machine.succeed('chmod 700 /run/tuf-lact; echo active >'+gpu+'/power/runtime_status; rm /run/fixture/lact-case')
        assert accepted()==0
    machine.succeed('echo replace >/run/fixture/lact-case')
    machine.fail(op('audit'))
    machine.succeed('mv -f '+private+'.saved '+private+'; rm /run/fixture/lact-case')
    assert accepted()==0
    machine.succeed('ln -s '+private+' /run/lactd.sock')
    assert not run()['can_audit']
    machine.fail(op('audit'))
    machine.succeed('rm /run/lactd.sock')
    machine.fail('flock /run/tuf-control.lock '+op('audit'))
    assert accepted()==0
    audit=run('audit')
    assert accepted()==1 and audit['owner']=='unmanaged' and not audit['writable']
    assert 'private-' not in json.dumps(audit) and '777' not in json.dumps(audit)
    report=audit['vf_curve']['audit']
    assert report['private_transport'] and not any(report[k] for k in ('writable','exclusive_owner_verified','rollback_verified')),report
    assert report['graphics_offsets']['0']['ranges']=='agrees' and report['graphics_offsets']['0']['lact_report']=='agrees',report
    assert report['memory_offsets']['0']['configured']=='differs' and report['memory_offsets']['0']['readback']=='zero_ambiguous',report
    assert report['memory_offsets']['4']['readback']=='unavailable',report
    assert report['graphics_offsets']['0']['outside_range']==dict(nvml=True,lact=True,config_vs_nvml=None,config_vs_lact=None),report
    assert report['memory_offsets']['0']['outside_range']==dict(nvml=False,lact=None,config_vs_nvml=True,config_vs_lact=None),report
    assert all(x is None for x in report['memory_offsets']['4']['outside_range'].values()),report
    assert report['fan_policy']=='policy_only' and report['power_mizer']=='differs' and report['power_limit']=='observed_without_setting',report
    assert report['thermal_target']=='observed_without_setting',report
    assert 'lact_target' not in json.dumps(audit)
    for fault in ['wrong-subsystem','changed-subsystem']:
        machine.succeed('touch /run/fixture/'+fault)
        machine.fail(op('audit'))
        machine.succeed('rm /run/fixture/'+fault)
    machine.succeed('touch /run/fixture/drift')
    machine.fail(op('audit'))
    machine.succeed('rm /run/fixture/drift; echo config >/run/fixture/lact-case')
    machine.fail(op('audit'))
    machine.succeed('echo clock-drift >/run/fixture/lact-case')
    machine.fail(op('audit'))
    machine.succeed('rm /run/fixture/lact-case; flock -n /run/tuf-control.lock true; test ! -e /run/fixture/unexpected')
    assert accepted()==6
    machine.succeed('systemctl start nvidia-powerd; echo restart-writer >/run/fixture/lact-case')
    owner=machine.succeed('systemctl show -P InvocationID nvidia-powerd').strip()
    assert owner and run()['services']['nvidia-powerd.service']=='active'
    error=machine.fail(op('audit')+' 2>&1')
    assert 'graphics service state changed during inspection' in error,error
    assert owner!=machine.succeed('systemctl show -P InvocationID nvidia-powerd').strip()
    machine.succeed('rm /run/fixture/lact-case; systemctl is-active nvidia-powerd; flock -n /run/tuf-control.lock true')
    fresh=run('curve')
    assert fresh['services']['nvidia-powerd.service']=='active' and owner not in json.dumps(fresh)
    blocked_switches(fresh,'NVIDIA power service not confirmed idle')
    assert 'nvidia_powerd' in fresh['vf_curve']['evidence']['exposures']
    invocation=machine.succeed('systemctl show -P InvocationID nvidia-powerd').strip()
    for operation in ['curve','audit']:
        pid=machine.succeed('systemctl show -P MainPID nvidia-powerd').strip()
        machine.succeed('echo reload-writer >/run/fixture/lact-case')
        code,output=machine.execute(op(operation)+' 2>&1')
        machine.succeed('rm /run/fixture/lact-case; systemctl is-active nvidia-powerd; flock -n /run/tuf-control.lock true')
        assert invocation==machine.succeed('systemctl show -P InvocationID nvidia-powerd').strip()
        assert pid!=machine.succeed('systemctl show -P MainPID nvidia-powerd').strip()
        assert code!=0 and 'graphics service state changed during inspection' in output,operation
    assert accepted()==8
    machine.succeed('systemctl start asus-shutdown')
    assert machine.succeed('systemctl show -P MainPID asus-shutdown').strip()=='0'
    assert machine.succeed('systemctl show -P SubState asus-shutdown').strip()=='exited'
    fresh=run('curve')
    assert fresh['services']['asus-shutdown.service']=='active' and invocation not in json.dumps(fresh)
    assert 'asus_services' in fresh['vf_curve']['evidence']['exposures']
    machine.succeed('systemctl stop asus-shutdown')
    for fault,expected in [('invalid-scalars','invalid_setting'),('matching-scalars','agrees')]:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        data=run('audit')
        assert 'private-' not in json.dumps(data) and 'Adaptive' not in json.dumps(data)
        report=data['vf_curve']['audit']
        assert all(report[key]==expected for key in ['power_limit','power_mizer','thermal_target']),report
        assert not any(report[k] for k in ('writable','exclusive_owner_verified','rollback_verified')),report
    machine.succeed('rm /run/fixture/lact-case')
    terminal = "su -s /bin/sh operator -c '${pkgs.util-linux}/bin/script -qec \"tufctl gpu audit\" /dev/null'"
    output=machine.succeed(terminal)
    for warning in ['Graphics P0 · Reported offset outside NVML range','Graphics P0 · Reported offset outside LACT range','Graphics P1 · Reported offset outside LACT range','Memory P0 · Configured offset outside NVML range']:
        assert warning in output,output
    assert output.count('outside ')==4 and '777' not in output and '888' not in output,output
    assert 'zero ambiguous' in output and 'Writes blocked' in output,output
    machine.succeed('touch /run/fixture/partial-readback')
    partial=run('audit')['vf_curve']['audit']
    graphics=partial['graphics_offsets']['0']
    assert all(graphics[k]=='unavailable' for k in ('readback','ranges','lact_report')),graphics
    assert graphics['configured']=='not_configured' and partial['fan_policy']=='unavailable',partial
    assert graphics['outside_range']==dict(nvml=None,lact=True,config_vs_nvml=None,config_vs_lact=None),graphics
    assert partial['memory_offsets']['0']['readback']=='zero_ambiguous',partial
    assert not any(partial[k] for k in ('writable','exclusive_owner_verified','rollback_verified')),partial

    machine.succeed('rm /run/fixture/partial-readback; systemctl stop nvidia-powerd')
    for operation in ['curve','audit']:
        before=run()
        assert before['services']['nvidia-powerd.service']=='inactive' and before['can_audit'],before
        machine.succeed('echo queue-writer >/run/fixture/lact-case')
        error=machine.fail(op(operation)+' 2>&1')
        assert 'graphics service state changed during inspection' in error,error
        after=run()
        assert after['services']==before['services'] and after['graphics_service_job_pending'] is True,after
        machine.succeed('flock -n /run/tuf-control.lock true && rm /run/fixture/lact-case && systemctl stop nvidia-powerd writer-gate')
    assert run()['can_audit']
    assert accepted()==13
    machine.succeed('test -e /run/fixture/repeated-clocks && rm /run/fixture/repeated-clocks && echo switch-after-probe >/run/fixture/lact-case')
    assert 'graphics mode changed during inspection' in machine.fail(op('audit')+' 2>&1')
    assert accepted()==14
    machine.succeed('test ! -e /run/fixture/repeated-clocks && flock -n /run/tuf-control.lock true')
    machine.succeed('echo hybrid >/run/fixture/state; rm /run/fixture/lact-case')
    resumed=run()
    assert resumed['can_audit'] and resumed['last_transition']==observed,resumed
    for fault in ['wrong-domain','wrong-bus','wrong-slot']:
        machine.succeed('touch /run/fixture/'+fault)
        for operation in ['audit','probe']:
            code,output=machine.execute(op(operation)+' 2>&1')
            assert code!=0 and 'NVML identity mismatch' in output,(operation,fault)
        machine.succeed('rm /run/fixture/'+fault)
    machine.succeed('touch /run/fixture/changed-subsystem')
    assert 'GPU changed during NVML read' in machine.fail(op('probe')+' 2>&1')
    machine.succeed('rm /run/fixture/changed-subsystem; flock -n /run/tuf-control.lock true')
    assert 'GPU_IDLE' in run('probe')['nvml']['throttle_reasons']
    clean_audit=run('audit')['vf_curve']['audit']
    assert not clean_audit['writable'] and clean_audit['write_readiness']['eligible'] is False and clean_audit['write_readiness']['unresolved_session'] is False,clean_audit
    machine.succeed('umask 077; echo "{corrupt" >/var/lib/tuf-control-central/vf-tuning-session.json')
    blocked_audit=run('audit')['vf_curve']['audit']
    assert blocked_audit['write_readiness']['unresolved_session'] is True and 'unresolved V/F tuning session requires review' in blocked_audit['write_readiness']['blockers'],blocked_audit
    machine.succeed('rm /var/lib/tuf-control-central/vf-tuning-session.json')
    machine.succeed('systemctl stop lactd')
    assert not run()['can_audit']
    machine.fail(op('audit'))
    machine.fail('systemctl is-active lactd')
    assert accepted()==24
  '';
}
