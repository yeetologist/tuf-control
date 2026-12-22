{ pkgs, python }:
let
  gui = import ./test-powerd-gui.nix { inherit pkgs; };
  peer = pkgs.writeText "boost-quick.py" ''
    import json, pathlib, socket, sys
    load=pathlib.Path('/run/fixture/peer/load')
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(12)
        sock.connect('/run/tuf-control/control.sock')
        sock.sendall(json.dumps(dict(version=1,request=dict(op='benchmark_gpu',mode='boost_quick'))).encode()+bytes(1))
        def sample():
            tag=sock.recv(1)
            if tag==b'{':return json.loads(tag+sock.makefile('rb').read())
            assert tag==b'T',tag
            size=int.from_bytes(sock.recv(2,socket.MSG_WAITALL),'little')
            data=json.loads(sock.recv(size,socket.MSG_WAITALL))['sample']
            assert data['gpu']['enforced_limit_mw']==90567,data
            return data['at_ms']
        first=sample()
        assert isinstance(first,int),first
        if sys.argv[1]=='drop':sys.exit(0)
        load.touch()
        try:
            stamp=first
            while stamp-first<5000:
                stamp=sample()
                assert isinstance(stamp,int),stamp
            sock.sendall(b'F')
            end=sample()
            assert 'result' in end,end
            data=end['result']
            assert data['mode']=='boost_quick' and data['applied'] and data['peak_draw_mw']==85000,data
            trial=data['trial']
            assert trial['render']['client_completed'] and trial['restoration_verified'] and trial['after']['enforced_limit_mw']==55000,trial
        finally:
            load.unlink()
  '';
  daemon = pkgs.writeText "powerd.py" ''
    import asyncio, signal
    from pathlib import Path
    from dbus_next.aio import MessageBus
    from dbus_next import BusType
    async def main():
        if Path('/run/fixture/fail').exists():
            Path('/run/fixture/refused').touch()
            raise SystemExit(1)
        bus = await MessageBus(bus_type=BusType.SYSTEM).connect()
        done = asyncio.Event()
        asyncio.get_running_loop().add_signal_handler(signal.SIGTERM,done.set)
        marker = Path('/run/fixture/active')
        with open('/run/fixture/starts','a') as log:
            print('start',file=log)
        marker.touch()
        await bus.request_name('nvidia.powerd.server')
        await done.wait()
        marker.unlink()
    asyncio.run(main())
  '';
in {
  driver = pkgs.writeShellScriptBin "nvidia-powerd" ''exec ${python}/bin/python ${daemon}'';
  sensors = ''
    cd /run/fixture/sys
    hw=devices/platform/asus-nb-wmi/hwmon/hwmon5
    cpu=devices/system/cpu
    mkdir -p class/hwmon/{hwmon2,hwmon4} class/power_supply/ACAD firmware/acpi $hw $cpu/{amd_pstate,cpufreq}
    echo 0 >devices/platform/asus-nb-wmi/gpu_mux_mode
    echo 1 >class/power_supply/ACAD/online
    echo balanced >firmware/acpi/platform_profile
    echo quiet balanced performance >firmware/acpi/platform_profile_choices
    ln -s ../../$hw class/hwmon/hwmon5
    echo asus_custom_fan_curve >$hw/name
    echo k10temp >class/hwmon/hwmon2/name
    echo Tctl >class/hwmon/hwmon2/temp1_label
    echo 53000 >class/hwmon/hwmon2/temp1_input
    sensors=class/hwmon/hwmon4
    echo asus >$sensors/name
    echo cpu_fan >$sensors/fan1_label
    echo gpu_fan >$sensors/fan2_label
    for n in 1 2; do
      echo 2800 >$sensors/fan''${n}_input
      echo 2 >$hw/pwm''${n}_enable
      for i in {1..8}; do
        echo 0 >$hw/pwm''${n}_auto_point''${i}_temp
        echo 0 >$hw/pwm''${n}_auto_point''${i}_pwm
      done
    done
    echo active >$cpu/amd_pstate/status
    echo 0-15 >$cpu/online
    echo 1 >$cpu/cpufreq/boost
    for i in {0..15}; do
      p=$cpu/cpufreq/policy$i
      mkdir -p $p
      echo "$i" >$p/affected_cpus
      echo amd-pstate-epp >$p/scaling_driver
      echo powersave >$p/scaling_governor
      echo 'power balance_power balance_performance performance' >$p/energy_performance_available_preferences
      echo balance_performance >$p/energy_performance_preference
      echo 1 >$p/boost
      echo 400000 >$p/scaling_min_freq
      echo 5200000 >$p/scaling_max_freq
    done
  '';
  telemetry = ''
    extern int access(const char *, int);
    int nvmlDeviceGetClockInfo(void *d,unsigned type,unsigned *v){ *v=1950;return 0; }
    int nvmlDeviceGetTemperature(void *d,unsigned type,unsigned *v){ *v=50;return 0; }
    int nvmlDeviceGetCurrentClocksThrottleReasons(void *d,unsigned long long *v){
      if (!access("/run/fixture/active",0)) {
        if (!access("/run/fixture/no-events",0)) return 3;
        if (!access("/run/fixture/unknown-events",0)) { *v=1ULL<<40; return 0; }
        if (!access("/run/fixture/throttle",0)) { *v=8; return 0; }
      }
      *v=1;
      return 0;
    }
    int nvmlDeviceGetUtilizationRates(void *d, unsigned *v){ v[0]=loaded()?99:25;v[1]=8;return 0; }
    int nvmlDeviceGetEnforcedPowerLimit(void *d,unsigned *v){
      *v=access("/run/fixture/active",0) || !access("/run/fixture/no-raise",0) ? 55000 : 90567;
      return 0;
    }
  '';
  script = ''
    def trial(args):
        return run('powerd '+args)
    journal='/var/lib/tuf-control-central/powerd.json'
    ac='/run/fixture/sys/class/power_supply/ACAD/online'
    temp='/run/fixture/sys/class/hwmon/hwmon2/temp1_input'
    def restored():
        machine.wait_until_succeeds('grep -q restored '+journal, timeout=25)
        j=trial('status')['journal']
        assert j['restoration_verified'] and j['after']['enforced_limit_mw']==55000,j
        machine.succeed('test ! -e /run/fixture/active && flock -n /run/tuf-control.lock true')
        return j
    machine.fail('systemctl start nvidia-powerd')
    machine.fail(op('powerd session --apply'))
    machine.succeed('systemctl start supergfxd')
    machine.fail(op('powerd trial --apply'))
    machine.succeed('echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status')
    machine.fail(op('powerd trial --apply'))
    machine.succeed('echo mux >/run/fixture/state')
    machine.fail(op('powerd workload balanced --apply'))
    machine.succeed('echo 0 >'+ac)
    machine.fail(op('powerd trial --apply'))
    machine.succeed('echo 1 >'+ac)
    def queue_writer():
        machine.succeed('systemd-run --collect --unit=writer-gate --service-type=oneshot --no-block /run/current-system/sw/bin/sleep infinity')
        machine.succeed('systemd-run --unit=tuf-clean-shutdown --property=After=writer-gate.service --remain-after-exit --service-type=oneshot --no-block /run/current-system/sw/bin/true')
        machine.wait_until_succeeds('systemctl list-jobs --no-legend | grep "tuf-clean-shutdown.service .*start .*waiting"',timeout=5)
        machine.succeed('test "$(systemctl show -P ActiveState tuf-clean-shutdown)" = inactive')
    def release_writer():
        machine.succeed('systemctl list-jobs --no-legend | grep "tuf-clean-shutdown.service .*start .*waiting"')
        machine.succeed('systemctl stop tuf-clean-shutdown writer-gate')
    marker='/var/lib/tuf-bench/active.json'
    machine.succeed('mkdir -m 700 /var/lib/tuf-bench; echo interrupted >'+marker)
    assert 'benchmark' in trial('status')['start_blocker']
    for args in ['powerd trial','powerd trial --apply']:
        assert 'benchmark' in machine.fail(op(args)+' 2>&1')
    assert accepted()==0
    machine.succeed('test ! -e '+journal+' && test ! -e /run/fixture/starts && grep -qx interrupted '+marker+' && rm '+marker)
    machine.succeed('systemctl start fixture-asusd-owner')
    for args in ['powerd trial','powerd trial --apply']:
        assert 'xyz.ljones.Asusd' in machine.fail(op(args)+' 2>&1')
    assert accepted()==0
    machine.succeed('test ! -e '+journal+' && test ! -e /run/fixture/starts')
    machine.succeed('systemctl is-active fixture-asusd-owner && systemctl stop fixture-asusd-owner')
    preview=trial('trial')['preview']
    mux='/run/fixture/sys/devices/platform/asus-nb-wmi/gpu_mux_mode'
    machine.succeed('echo 1 >'+mux)
    for args in ['powerd trial','powerd trial --apply']:
        assert 'ASUS MUX does not report dedicated graphics' in machine.fail(op(args)+' 2>&1')
    machine.succeed('echo 0 >'+mux)
    disabled='/run/fixture/sys/devices/platform/asus-nb-wmi/dgpu_disable'
    machine.succeed('echo 1 >'+disabled)
    assert 'ASUS reports the dGPU disabled' in machine.fail(op('powerd trial')+' 2>&1')
    machine.succeed('echo 0 >'+disabled)
    queue_writer()
    for args in ['powerd trial','powerd trial --apply']:
        assert 'power service job pending' in machine.fail(op(args)+' 2>&1')
    request=json.dumps(dict(version=1,request=dict(op='powerd_start',expected=preview)))
    reply=machine.succeed(f"echo '{request}' | su -s /bin/sh operator -c '${pkgs.socat}/bin/socat - UNIX-CONNECT:/run/tuf-control/control.sock'")
    assert json.loads(reply)==dict(error='power service job pending'),reply
    assert accepted()==0
    machine.succeed('test ! -e '+journal+' && test ! -e /run/fixture/starts')
    release_writer()
    machine.succeed('systemctl start tuf-powerd@other.service')
    for preview in run()['previews']:
        assert ('NVIDIA power service not confirmed idle' in preview['blockers'])==(preview['target']!='AsusMuxDgpu'),preview
    machine.fail(op('powerd trial --apply'))
    machine.succeed('systemctl is-active tuf-powerd@other.service && systemctl stop tuf-powerd@other.service')
    assert not trial('trial')['applied'] and accepted()==0
    machine.fail('flock /run/tuf-control.lock '+op('powerd trial --apply'))
    machine.succeed('mkdir -p /run/systemd/system/tuf-powerd@.service.d; echo -e "[Service]\\nRestart=always" >/run/systemd/system/tuf-powerd@.service.d/test.conf; systemctl daemon-reload')
    machine.fail(op('powerd trial --apply'))
    machine.succeed('rm /run/systemd/system/tuf-powerd@.service.d/test.conf; systemctl daemon-reload')
    assert accepted()==0
    machine.succeed('test ! -e '+journal)
    launches=int(machine.succeed('wc -l </run/fixture/starts'))
    machine.succeed('mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix')
    machine.succeed('su -s /bin/sh operator -c "timeout 40 ${gui}"',timeout=45)
    assert restored()['reason']=='explicit revert'
    assert int(machine.succeed('wc -l </run/fixture/starts'))==launches+1
    store=json.loads(machine.succeed('tufctl policy status --json'))['store']
    store['workloads']['balanced']['base']['dynamic_boost_trial']=True
    machine.succeed(f"echo '{json.dumps(store)}' >/run/policy; tufctl policy save /run/policy")
    assert trial('status')['workloads']==['balanced']
    supply='/run/fixture/sys/class/power_supply'
    machine.succeed(f'mkdir {supply}/BAT9; echo Battery >{supply}/BAT9/type; echo 1 >{supply}/BAT9/present; echo 80 >{supply}/BAT9/charge_control_end_threshold; echo Mains >{supply}/ACAD/type; tuf-controld power-event')
    machine.wait_until_succeeds("tufctl explain --json | grep -q 'session_blocker.*null'",timeout=15)
    def conflict(decision,reason):
        reply=json.loads(machine.succeed("su -s /bin/sh operator -c 'tufctl explain --json'"))
        assert reply['decision']['reason']==decision and reply['session_blocker']==reason,reply
        assert reason in reply['lines'] and reply['coverage'] is None and 'manual_activation' not in reply,reply
        refusal=machine.fail("su -s /bin/sh operator -c 'tufctl workload activate balanced 1 --apply' 2>&1")
        assert reason in refusal,refusal
    started=trial('workload balanced --apply')
    conflict('exclusive','Dynamic Boost trial active or unresolved')
    assert started['stage']=='running' and started['workload']==['balanced',1] and started['observed']['enforced_limit_mw']==90567,started
    machine.fail('flock -n /run/tuf-control.lock true')
    machine.fail(op('powerd trial --apply'))
    machine.fail(op('powerd revert wrong'))
    machine.fail(op('probe'))
    assert trial('revert '+started['id'])['restoration_verified']
    restored()
    assert json.loads(machine.succeed('tufctl explain --json'))['session_blocker'] is None
    trial('trial --apply')
    machine.succeed('echo interrupted >'+marker+'; tuf-controld power-event')
    assert 'benchmark' in restored()['reason']
    machine.succeed('grep -qx interrupted '+marker+' && rm '+marker)
    trial('trial --apply')
    machine.succeed('systemctl start fixture-asusd-owner; tuf-controld power-event')
    assert 'xyz.ljones.Asusd' in restored()['reason']
    machine.succeed('systemctl is-active fixture-asusd-owner && systemctl stop fixture-asusd-owner')
    trial('trial --apply')
    queue_writer()
    machine.succeed('tuf-controld power-event')
    assert restored()['reason']=='power service job pending'
    release_writer()
    trial('trial --apply')
    machine.succeed('echo 1 >'+mux+'; tuf-controld power-event')
    assert restored()['reason']=='ASUS MUX does not report dedicated graphics'
    machine.succeed('test $(cat '+mux+') = 1 && echo 0 >'+mux)
    trial('trial --apply')
    machine.succeed('systemctl kill --kill-whom=main --signal=STOP tuf-controld.service')
    machine.succeed('systemd-run --unit=tuf-clean-shutdown --remain-after-exit --service-type=oneshot /run/current-system/sw/bin/true')
    machine.succeed('systemctl is-active tuf-clean-shutdown && test "$(systemctl show -P SubState tuf-clean-shutdown)" = exited')
    machine.succeed('systemctl kill --kill-whom=main --signal=CONT tuf-controld.service && tuf-controld power-event')
    active_conflict=restored()
    assert active_conflict['reason']=='competing power service',active_conflict
    machine.succeed('systemctl is-active tuf-clean-shutdown && systemctl stop tuf-clean-shutdown')
    for file,value,reset in [(ac,0,1),(temp,86000,53000)]:
        trial('trial --apply')
        machine.succeed(f'echo {value} >{file}; tuf-controld power-event')
        assert 'thermal headroom' in restored()['reason']
        machine.succeed(f'echo {reset} >{file}')
    machine.succeed('touch /run/fixture/throttle')
    machine.fail(op('powerd trial --apply'))
    assert 'hardware throttling' in restored()['reason']
    machine.succeed('rm /run/fixture/throttle; touch /run/fixture/no-raise')
    machine.fail(op('powerd trial --apply'))
    assert not restored()['raised_ceiling_observed']
    machine.succeed('rm /run/fixture/no-raise')
    trial('trial --apply')
    assert restored()['reason']=='trial expired'
    trial('trial --apply')
    starts=machine.succeed('wc -l </run/fixture/starts')
    machine.succeed('systemctl restart tuf-controld')
    assert restored()['reason']=='controller restarted'
    assert starts==machine.succeed('wc -l </run/fixture/starts')
    trial('trial --apply')
    starts=machine.succeed('wc -l </run/fixture/starts')
    machine.succeed('systemctl kill --kill-whom=main --signal=KILL tuf-controld.service')
    assert restored()['reason']=='controller restarted'
    assert starts==machine.succeed('wc -l </run/fixture/starts')
    machine.succeed('touch /run/fixture/fail')
    machine.fail(op('powerd trial --apply'))
    machine.succeed('test -f /run/fixture/refused && test ! -e /run/fixture/active')
    failed=trial('status')['journal']
    assert failed['stage']=='unverified' and not failed['restoration_verified'],failed
    conflict('recovery','Dynamic Boost restoration unverified')
    machine.fail(op('powerd trial --apply'))
    machine.succeed('test ! -e /run/fixture/unexpected')
  '';
  enter = ''
    stock = 'nvidia-powerd.service'
    original = '/run/booted-system'
    candidate = original + '/specialisation/tuf-managed'
    guard = '/run/systemd/system/nvidia-powerd.service.d/90-tuf-handoff.conf'
    def change(path):
        machine.succeed(path + '/bin/switch-to-configuration test >&2')
        machine.succeed(f'test "$(realpath /run/current-system)" = "$(realpath {path})"')
        machine.wait_for_unit('tuf-controld.service')
        machine.wait_until_succeeds(op('status'),timeout=15)
    def starts():
        return int(machine.succeed('wc -l </run/fixture/starts'))
    def untouched():
        machine.succeed('test ! -e /run/fixture/active && test ! -e /run/fixture/unexpected')
        machine.succeed('test "$(systemctl show -P MainPID nvidia-powerd)" = 0')
        assert gfx==machine.succeed('systemctl show -P InvocationID supergfxd')
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit(stock)
    gfx=machine.succeed('systemctl show -P InvocationID supergfxd')
    machine.succeed('systemctl stop '+stock)
    machine.succeed('systemctl is-enabled '+stock)
    machine.succeed('echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status; echo mux >/run/fixture/state')
    assert not run('powerd status')['enabled'] and starts()==1
    untouched()
    change(candidate)
    machine.succeed('test "$(systemctl show -P LoadState nvidia-powerd)" = masked')
    untouched()
    change(original)
    machine.wait_for_unit(stock)
    assert starts()==2
    machine.succeed('systemctl stop '+stock)
    untouched()
    machine.succeed(f'mkdir $(dirname {guard}) && printf "[Unit]\\nConditionPathExists=!/run/current-system\\n" >{guard} && systemctl daemon-reload')
    machine.succeed('systemctl start '+stock)
    untouched()
    assert starts()==2
    change(candidate)
    machine.succeed('test "$(systemctl show -P LoadState nvidia-powerd)" = masked')
    machine.fail('systemctl start '+stock)
    untouched()
  '';
  leave = ''
    assert run('powerd status')['enabled'] and starts()==2 and accepted()==0
    assert run('probe')['nvml']['enforced_limit_mw']==55000
    first=run('powerd trial')
    assert not first['applied'] and accepted()==1
    assert run('powerd status')['manual_only'] and first['preview']['sequence']==1
    blocked='outside the supervised manual sequence'
    assert blocked in machine.fail(op('powerd workload balanced --apply')+' 2>&1')
    assert accepted()==1 and starts()==2
    trial=run('powerd trial --apply')
    assert trial['stage']=='running' and starts()==3,trial
    assert trial['observed']['enforced_limit_mw']==90567
    machine.wait_until_succeeds('grep -q restored /var/lib/tuf-control-central/powerd.json',timeout=23)
    journal=run('powerd status')['journal']
    assert journal['restoration_verified'] and journal['reason']=='trial expired',journal
    samples=accepted()
    def refused():
        assert run('powerd status')['start_blocker']==blocked
        assert blocked in machine.fail(op('powerd trial --apply')+' 2>&1')
        expected=dict(first['preview'],sequence=2)
        request=json.dumps(dict(version=1,request=dict(op='powerd_start',expected=expected)))
        reply=machine.succeed(f"echo '{request}' | su -s /bin/sh operator -c '${pkgs.socat}/bin/socat - UNIX-CONNECT:/run/tuf-control/control.sock'")
        assert json.loads(reply)==dict(error=blocked),reply
    refused()
    machine.succeed('systemctl restart tuf-controld.service')
    machine.wait_until_succeeds(op('status'),timeout=15)
    refused()
    assert accepted()==samples and starts()==3 and run('powerd status')['journal']==journal
    assert run('probe')['nvml']['enforced_limit_mw']==55000
    untouched()
    machine.succeed('sha256sum /var/lib/tuf-control-central/powerd.json >/run/checkpoint')
    change(original)
    untouched()
    machine.succeed(f'test -e {guard} && test "$(systemctl show -P ConditionResult nvidia-powerd)" = no')
    machine.succeed(f'rm {guard} && rmdir $(dirname {guard}) && systemctl daemon-reload')
    machine.succeed('systemctl is-enabled '+stock)
    machine.succeed('test "$(systemctl show -P ActiveState nvidia-powerd)" = inactive && test -z "$(systemctl show -P DropInPaths nvidia-powerd)"')
    machine.succeed('test ! -e /run/tuf-nvml.sock && sha256sum -c /run/checkpoint')
    assert not run('powerd status')['enabled'] and starts()==3
    untouched()
  '';
  replacement = ''
    machine.succeed('systemctl start supergfxd; echo active >/run/fixture/sys/bus/pci/devices/0000:01:00.0/power/runtime_status; echo mux >/run/fixture/state')
    journal='/var/lib/tuf-control-central/powerd.json'
    def combined():
        return json.loads(machine.succeed('tufctl status --json'))
    def blocked():
        for cmd in ['cpu probe','bench sensors']:
            refusal=machine.fail('tufctl '+cmd+' 2>&1')
            assert 'active or unresolved Dynamic Boost trial' in refusal,(cmd,refusal)
    caps=combined()
    assert caps['cpu']['backend_enabled'] and caps['native_gpu_benchmark'] and caps['powerd']['enabled']
    machine.succeed('tufctl bench sensors')
    started=run('powerd trial --apply')
    blocked()
    machine.succeed('systemctl kill --kill-whom=main --signal=STOP tuf-controld.service')
    machine.wait_until_succeeds('test ! -e /run/fixture/active',timeout=22)
    machine.succeed('systemctl kill --kill-whom=main --signal=CONT tuf-controld.service')
    machine.wait_until_succeeds('grep -q restored '+journal,timeout=8)
    assert run('powerd status')['journal']['restoration_verified']
    machine.succeed('tufctl bench sensors')
    with subtest('Boosted native stream restores on disconnect and completion'):
        preview=json.loads(machine.succeed("su -s /bin/sh operator -c 'tufctl bench gpu boost-quick --json'"))
        assert not preview['started'] and preview['mode']=='boost_quick' and preview['duration_seconds']==5
        for case in ['drop','load']:
            machine.succeed(f"su -s /bin/sh operator -c '${python}/bin/python ${peer} {case}'")
            machine.wait_until_succeeds('grep -q restored '+journal,timeout=10)
            result=run('powerd status')['journal']
            assert result['restoration_verified'] and result['render']['client_completed']==(case=='load'),result
            machine.succeed('test ! -e /run/fixture/active && flock -n /run/tuf-control.lock true')
    with subtest('Watchdog-backed session survives trial expiry and stops on lost supervision'):
        assert run('powerd status')['session_enabled']
        assert run('powerd session')['seconds']==3600
        session=run('powerd session --apply')
        assert session['session'] and session['remaining_seconds']>3500,session
        unit='tuf-powerd-session@'+session['id']+'.service'
        machine.succeed('sleep 18; systemctl is-active '+unit)
        blocked()
        machine.fail(op('powerd session --apply'))
        assert run('powerd revert '+session['id'])['restoration_verified']
        session=run('powerd session --apply')
        machine.succeed('systemctl kill --kill-whom=main --signal=STOP tuf-controld.service')
        machine.wait_until_succeeds('test ! -e /run/fixture/active',timeout=14)
        machine.succeed('systemctl kill --kill-whom=main --signal=CONT tuf-controld.service')
        machine.wait_until_succeeds('grep -q restored '+journal,timeout=10)
        assert run('powerd status')['journal']['restoration_verified']
        session=run('powerd session --apply')
        machine.succeed('echo 0 >/run/fixture/sys/class/power_supply/ACAD/online; tuf-controld power-event')
        machine.wait_until_succeeds('grep -q restored '+journal,timeout=10)
        assert run('powerd status')['journal']['restoration_verified']
        machine.succeed('echo 1 >/run/fixture/sys/class/power_supply/ACAD/online; tuf-controld power-event')
        machine.wait_until_succeeds(op('powerd session'),timeout=12)
        assert run('powerd status')['journal']['id']==session['id']
        machine.succeed('test ! -e /run/fixture/active')
    started=run('powerd trial --apply')
    unit='tuf-powerd@'+started['id']+'.service'
    machine.succeed('systemctl restart '+unit)
    machine.wait_until_succeeds('grep -q unverified '+journal,timeout=8)
    machine.succeed('systemctl is-active '+unit)
    machine.fail(op('powerd trial --apply'))
    machine.fail(op('powerd revert '+started['id']))
    machine.succeed('systemctl stop '+unit)
    blocked()
    machine.succeed('test ! -e /run/fixture/unexpected')
  '';
}
