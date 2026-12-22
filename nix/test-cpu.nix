{ pkgs, package }:
let
  gpu = import ./test-gpu-baseline.nix { inherit pkgs; };
  interrupt = pkgs.writeText "interrupt-baseline.py" ''
    import json, os, signal, socket, subprocess, sys
    if len(sys.argv) == 1:
        pid = int(subprocess.check_output(['systemctl','show','-p','MainPID','--value','tuf-controld.service']))
        assert pid > 1
        command = ["su", "-s", "/bin/sh", "operator", "-c", sys.executable + ' ' + __file__ + ' peer']
        with subprocess.Popen(command, stdout=subprocess.PIPE) as client:
            assert client.stdout.readline().strip() == b'permit'
            os.kill(pid, signal.SIGKILL)
            assert client.wait(timeout=5) == 0
    else:
        assert os.getuid() != 0
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect('/run/tuf-control/control.sock')
            peer.sendall(json.dumps(dict(version=1,request=dict(op='benchmark_baseline'))).encode()+bytes(1))
            permit = peer.recv(9, socket.MSG_WAITALL)
            assert len(permit)==9 and permit[0]==1,permit
            print('permit',flush=True)
            assert peer.recv(1) == bytes()
  '';
  ryzen = pkgs.writeShellScript "fixture-ryzenadj" ''
    set -eu
    cd /sys/kernel/ryzen_smu_drv
    echo 'detected compatible ryzen_smu kernel module' >&2
    echo "$*" >> commands
    case "$*" in
      --info)
        read -r stapm slow fast temp < limits
        if test -s drift-next; then
          read -r replacement <drift-next
          echo "$replacement" > limits
          : > drift-next
        fi
        printf '| STAPM LIMIT | %s.000 | stapm-limit |\n' "$stapm"
        printf '| PPT LIMIT FAST | %s.000 | fast-limit |\n' "$fast"
        printf '| PPT LIMIT SLOW | %s.000 | slow-limit |\n' "$slow"
        printf '| THM LIMIT CORE | %s.000 | tctl-temp |\n' "$temp"
        ;;
      --set-coall=0) echo 'Successfully set coall to 0' ;;
      --stapm-limit=*)
        test "$#" = 4
        echo "$(( ''${1#*=} / 1000 )) $(( ''${2#*=} / 1000 )) $(( ''${3#*=} / 1000 )) ''${4#*=}" > limits
        if test -s interrupt-before-ack; then
          : >interrupt-before-ack
          echo waiting >unacknowledged
          /run/current-system/sw/bin/sleep 10
        fi
        for arg in "$@"; do
          key=''${arg%%=*}
          key=''${key#--}
          echo "Successfully set ''${key//-/_} to ''${arg#*=}"
        done
        ;;
      *) exit 1 ;;
    esac
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-cpu";
  nodes.machine = { lib, ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    services.tuf-control = { enable = true; inherit package; mode = "managed"; nativeCooling = true; managedCpu = true; users = [ "operator" ]; };
    powerManagement.cpuFreqGovernor = lib.mkForce null;
    boot.extraModulePackages = lib.mkForce [];
    boot.kernelModules = lib.mkForce [];
    virtualisation.memorySize = 1024;
    systemd.services.fixture = {
      serviceConfig.Type = "oneshot";
      serviceConfig.RemainAfterExit = true;
      script = ''
        mkdir -m 700 /var/lib/tuf-bench
        echo interrupted >/var/lib/tuf-bench/active.json
        mkdir -p /run/cpu/sys
        echo idle >/run/cpu/gpu-state
        chown operator /run/cpu/gpu-state
        echo 'model name: AMD Ryzen 9 8945H' >/run/cpu/cpuinfo
        cd /run/cpu/sys
        hw=devices/platform/asus-nb-wmi/hwmon/hwmon5
        cpu=devices/system/cpu
        mkdir -p class/dmi/id class/hwmon class/power_supply/ACAD firmware/acpi $hw $cpu/{amd_pstate,cpufreq} kernel/ryzen_smu_drv
        echo FA507UI >class/dmi/id/product_name
        echo FA507UI >class/dmi/id/board_name
        for key in gpu_mux_mode dgpu_disable; do
          mirror=class/firmware-attributes/asus-armoury/attributes/$key
          mkdir -p $mirror
          echo 0 >$mirror/current_value
          echo 0 >devices/platform/asus-nb-wmi/$key
        done
        display() {
          device=bus/pci/devices/$1
          panel=$device/drm/$5/$5-eDP-1
          mkdir -p $device/power $panel
          echo active >$device/power/runtime_status
          echo 0x030000 >$device/class
          echo $2 >$device/vendor
          echo $3 >$device/device
          ln -s $4 $device/driver
          echo $6 >$panel/status
          echo $7 >$panel/enabled
        }
        display 0000:01:00.0 0x10de 0x2860 nvidia card0 connected enabled
        display 0000:66:00.0 0x1002 0x1900 amdgpu card1 disconnected disabled
        echo 1 >class/power_supply/ACAD/online
        echo Mains >class/power_supply/ACAD/type
        mkdir -p class/power_supply/BAT9
        echo Battery >class/power_supply/BAT9/type
        echo "Not charging" >class/power_supply/BAT9/status
        echo 1 >class/power_supply/BAT9/present
        echo 80 >class/power_supply/BAT9/charge_control_end_threshold
        echo balanced >firmware/acpi/platform_profile
        echo quiet balanced performance >firmware/acpi/platform_profile_choices
        ln -s ../../$hw class/hwmon/hwmon5
        echo asus_custom_fan_curve >$hw/name
        sensors=devices/platform/asus-nb-wmi/hwmon/hwmon4
        mkdir -p $sensors
        ln -s ../../$sensors class/hwmon/hwmon4
        echo asus >$sensors/name
        echo cpu_fan >$sensors/fan1_label
        echo gpu_fan >$sensors/fan2_label
        echo 2700 >$sensors/fan1_input
        echo 2800 >$sensors/fan2_input
        meter=class/powercap/intel-rapl:0
        mkdir -p $meter class/hwmon/hwmon2
        echo package-0 >$meter/name
        echo 65532610987 >$meter/max_energy_range_uj
        echo 123456789 >$meter/energy_uj
        chmod 400 $meter/energy_uj
        echo k10temp >class/hwmon/hwmon2/name
        echo Tctl >class/hwmon/hwmon2/temp1_label
        echo 48250 >class/hwmon/hwmon2/temp1_input
        for n in 1 2; do
          echo 2 >$hw/pwm''${n}_enable
          for i in {1..8}; do
            echo 0 >$hw/pwm''${n}_auto_point''${i}_temp
            echo 0 >$hw/pwm''${n}_auto_point''${i}_pwm
          done
        done
        echo active >$cpu/amd_pstate/status
        echo 0-15 >$cpu/online
        echo 0 >$cpu/cpufreq/boost
        for i in {0..15}; do
          p=$cpu/cpufreq/policy$i
          mkdir -p $p
          echo "$i" >$p/affected_cpus
          echo 400000 >$p/scaling_min_freq
          echo 5000000 >$p/scaling_max_freq
          echo amd-pstate-epp >$p/scaling_driver
          echo powersave >$p/scaling_governor
          echo 'power balance_power balance_performance performance' >$p/energy_performance_available_preferences
          echo balance_performance >$p/energy_performance_preference
          echo 0 >$p/boost
        done
        echo power >$cpu/cpufreq/policy0/energy_performance_preference
        cd kernel/ryzen_smu_drv
        echo 0.1.7 >drv_version
        touch smn pm_table pm_table_size
        echo '65 70 80 93' >limits
      '';
    };
    systemd.services.gpu-sensor = gpu.service;
    systemd.services.tuf-controld = {
      after = [ "fixture.service" "gpu-sensor.service" ];
      requires = [ "fixture.service" "gpu-sensor.service" ];
      environment.TUF_NVML = "1";
      environment.TUF_POWERD_TRIAL = "1";
      environment.TUF_RYZENADJ = lib.mkForce "${ryzen}";
      serviceConfig = {
        BindReadOnlyPaths = [ "/run/cpu/cpuinfo:/proc/cpuinfo" ];
        BindPaths = [ "/run/cpu/sys:/sys" ];
        ReadWritePaths = [ "/run/cpu/sys" ];
      };
    };
  };
  testScript = ''
    import json
    machine.start()
    machine.wait_for_unit("tuf-controld.service")
    def op(cmd):
        return "su -s /bin/sh operator -c 'tufctl " + cmd + " --json'"
    def cpu(cmd):
        return json.loads(machine.succeed(op("cpu " + cmd)))
    machine.wait_until_succeeds(op("cpu status"), timeout=20)
    smu = "/run/cpu/sys/kernel/ryzen_smu_drv"
    freq = "/run/cpu/sys/devices/system/cpu/cpufreq"
    journal = "/var/lib/tuf-control-central/cpu.json"
    def decision():
        return json.loads(machine.succeed(op("explain")))["decision"]["reason"]
    bench = '/var/lib/tuf-bench/active.json'
    machine.succeed('flock -n /run/tuf-control.lock true')
    blocked = json.loads(machine.succeed(op('policy plan balanced')))
    assert not blocked['executable'], 'CPU plan accepted interrupted benchmark'
    assert decision() == 'recovery'
    assert 'benchmark' in cpu('status')['error']
    assert 'benchmark' in machine.fail(op('bench sensors')+' 2>&1')
    assert 'benchmark' in machine.fail(op('bench window')+' 2>&1')
    baseline = 'bench baseline --confirm-stress'
    assert 'benchmark' in machine.fail(op(baseline)+' 2>&1')
    machine.fail(op('cpu workload balanced --apply'))
    machine.fail(op('cooling factory quiet --apply'))
    machine.fail("su -s /bin/sh operator -c 'tufctl run --preview-workload compile -- touch /tmp/ran'")
    machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal} && test ! -e /tmp/ran && grep -qx interrupted '+bench)
    machine.succeed('rm '+bench+'; tuf-controld power-event')
    machine.wait_until_succeeds(op('cpu workload balanced'),timeout=15)
    assert decision() == "disabled"
    assert len(cpu("status")["frequency"]["policies"]) == 16
  '' + gpu.script + ''
    def sensors():
        return json.loads(machine.succeed(op('bench sensors')))
    sample = sensors()
    assert sample['source']=='ac' and sample['platform']=='balanced' and not sample['boost'],sample
    assert sample['tctl_mc']==48250 and sample['fan_rpm']==[2700,2800],sample
    assert sample['package_meter_available'] and '123456789' not in json.dumps(sample)
    assert not sample['started'] and not sample['run_available'] and not sample['applied']
    window = json.loads(machine.succeed(op('bench window')))
    assert window['graphics']['routing']=='AsusMuxDgpu',window
    assert window['scaling_bounds_khz']==[[400000,5000000]]*16,window
    machine.succeed(f'echo 0 >{freq}/policy15/scaling_max_freq')
    assert 'scaling bounds' in machine.fail(op('bench window')+' 2>&1')
    machine.succeed(f'echo 5000000 >{freq}/policy15/scaling_max_freq')
    assert window['kind']=='cpu_benchmark_window' and window['samples']==5 and 1000<=window['elapsed_ms']<=2000,window
    assert window['min_mc']==window['peak_mc']==48250 and window['min_rpm']==[2700,2800],window
    assert window['battery_status']=='Not charging' and window['platform']=='balanced' and not window['boost'],window
    assert window['package_meter_available'] and '123456789' not in json.dumps(window)
    assert not any(window[k] for k in ['applied','started','run_available'])
    with subtest('Invalidate a starting window on a synthetic resume with unchanged AC'):
        machine.succeed('(set +e; ' + op('bench window') + ' >/tmp/wake-out 2>/tmp/wake-err; echo $? >/tmp/wake-code) </dev/null >/dev/null 2>&1 &')
        machine.succeed('timeout 3 sh -c "until tufctl explain --json | grep -q exclusive; do sleep 0.03; done"; tuf-controld resume-event')
        machine.wait_until_succeeds('test -s /tmp/wake-code',timeout=5)
        machine.succeed('test $(cat /tmp/wake-code) != 0 && grep -q "system wake" /tmp/wake-err && test ! -s /tmp/wake-out')
        machine.wait_until_succeeds(op('bench sensors'),timeout=5)
        assert decision()=='disabled'
    machine.fail(op('bench baseline'))
    machine.fail(op(baseline+' --apply'))
    machine.fail('tufctl '+baseline)
    machine.fail('flock -n /run/tuf-control.lock '+op(baseline))
    history_path = '/var/lib/tuf-control-central/cpu-baselines-v1.json'
    def history():
        return json.loads(machine.succeed(op('bench history')))
    assert history()['entries']==[]
    machine.fail(op('bench history --clear'))
    machine.succeed(f'test ! -e {history_path}')
    machine.succeed('${pkgs.python3}/bin/python ${interrupt}', timeout=12)
    machine.wait_until_succeeds(op('bench history'),timeout=15)
    pending = history()['entries']
    assert len(pending)==1 and pending[0]['supervision']==dict(state='unfinished'),pending
    machine.succeed(f'test $(stat -c %a {history_path}) = 600 && flock -n /run/tuf-control.lock true')
    machine.fail(f"su -s /bin/sh operator -c 'cat {history_path}'")
    assert decision()=='disabled'
    with subtest('No automatic retry during the controller start-limit interval'):
        machine.succeed('sleep 61',timeout=75)
        assert history()['entries']==pending
        machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal} && flock -n /run/tuf-control.lock true')
    run = json.loads(machine.succeed(op(baseline)))
    assert run['graphics']==window['graphics'] and 'amd' not in run['graphics']['devices'][1],run
    assert run['scaling_bounds_khz']==window['scaling_bounds_khz'],run
    assert run['kind']=='cpu_benchmark_baseline' and run['outcome']=='correct',run
    assert run['fixture']=='pbkdf2-sha256-10k-ring-v1' and run['threads']==1 and run['batches']==32,run
    assert 0<run['elapsed_ms']<=10000 and 0<run['work_us']<=(run['elapsed_ms']+1)*1000,run
    assert run['window']['samples']==5 and run['start_mc']==run['peak_mc']==48250,run
    assert run['environment_rechecked'] and not run['applied'] and run['package_mj'] is None,run
    assert run['window']['package_meter_available'] and run['meter'] is None,run
    assert run['source']=='ac' and run['platform']=='balanced' and not run['frequency']['boost'],run
    assert len(run['frequency']['policies'])==16 and '123456789' not in json.dumps(run),run
    report = history()
    assert not report['client_correctness_verified'] and report['entries'][1:]==pending,report
    latest = report['entries'][0]
    assert latest['sequence']==run['sequence']==2 and latest['routing']=='AsusMuxDgpu',latest
    assert latest['supervision']['state']=='rechecked' and latest['supervision']['elapsed_ms']==run['elapsed_ms'],latest
    assert not any(key in json.dumps(report) for key in ['outcome','work_us','123456789','boot_id']),report
    mux = '/run/cpu/sys/devices/platform/asus-nb-wmi/gpu_mux_mode'
    machine.succeed(f'echo 1 >{mux}')
    conflict = json.loads(machine.succeed(op('bench window')))
    assert conflict['graphics']['routing'] is None and not conflict['started'],conflict
    machine.succeed(f'echo 0 >{mux}')
    machine.succeed('echo 92000 >/run/cpu/sys/class/hwmon/hwmon2/temp1_input')
    cutoff = machine.fail(op(baseline)+' 2>&1')
    assert 'cutoff' in cutoff,cutoff
    machine.succeed('echo 48250 >/run/cpu/sys/class/hwmon/hwmon2/temp1_input')
    machine.fail(op('bench window --apply'))
    machine.fail('flock -n /run/tuf-control.lock '+op('bench window'))
    machine.fail(op('bench sensors --apply'))
    machine.fail('flock -n /run/tuf-control.lock '+op('bench sensors'))
    machine.succeed('cd /run/cpu/sys/class; echo core >powercap/intel-rapl:0/name; echo Tdie >hwmon/hwmon2/temp1_label')
    machine.fail(op('bench window'))
    missing = sensors()
    assert missing['tctl_mc'] is None and not missing['package_meter_available'],missing
    machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal} && flock -n /run/tuf-control.lock true')
    def select(workload):
        return json.loads(machine.succeed(op('automation preview pin '+workload)))
    ready = select('balanced')
    assert not ready['coverage']['activation_available'] and ready['coverage']['blockers']==[] and not ready['applied'],ready
    gaming = select('gaming')
    assert gaming['coverage']['blockers']==['cpu: backend unavailable'],gaming
    assert 'Blocked: cpu: backend unavailable' in gaming['lines']
    assert json.loads(machine.succeed(op('status')))['automation']['coverage']==gaming['coverage']
    machine.succeed(op('automation preview release'))
    assert decision()=='disabled'
    store = json.loads(machine.succeed(op('policy status')))['store']
    store['workloads']['desk'] = dict(name='Desk', required=['platform','cooling'], base=dict(
        platform=dict(mode='set', value='quiet'), cooling=dict(mode='factory'),
        cpu=dict(mode='unmanaged'), gpu=dict(mode='unmanaged'), display_hz=dict(mode='unmanaged')))
    machine.succeed(f"echo '{json.dumps(store)}' >/run/policy")
    revision = json.loads(machine.succeed(op('policy save /run/policy')))['revision']
    activate = f'workload activate desk {revision}'
    apply = activate+' --apply'
    machine.fail(op(apply))
    for selection,reason in [('pin desk','Pinned'),('select desk 5','Timed'),('select balanced','CPU')]:
        blocked=json.loads(machine.succeed(op('automation preview '+selection)))
        message=blocked['coverage']['activation_blocker']
        assert reason in message and 'Manual activation blocked: '+message in blocked['lines'],blocked
        assert not blocked['coverage']['activation_available'] and 'manual_activation' not in blocked,blocked
        refusal=machine.fail(op(apply)+' 2>&1')
        assert ('not selected' if reason=='CPU' else message) in refusal,refusal
    selection = json.loads(machine.succeed(op('automation preview select desk')))
    assert selection['coverage']['activation_available'] and not selection['applied'],selection
    proposal = json.loads(machine.succeed(op(activate)))
    assert proposal['preview']==selection['manual_activation'] and not proposal['applied'],proposal
    assert proposal['preview']['target']==dict(profile='quiet',curves=None),proposal
    assert 'revision changed' in machine.fail(op(f'workload activate desk {revision+1} --apply')+' 2>&1')
    machine.fail(op(f'workload activate balanced {revision} --apply'))
    machine.fail('flock -n /run/tuf-control.lock '+op(apply))
    profile = '/run/cpu/sys/firmware/acpi/platform_profile'
    cooling_record = '/var/lib/tuf-control-central/cooling.json'
    machine.succeed(f'test ! -e {cooling_record} && grep -qx balanced {profile}')
    before = json.loads(machine.succeed(op('cooling status')))['observed']
    receipt = json.loads(machine.succeed(op(apply)))
    assert receipt['workload_applied'] and receipt['cooling_verified'] and receipt['changed'],receipt
    assert receipt['revision']==revision and receipt['workload']=='desk' and not receipt['automatic_restore'],receipt
    assert not json.loads(machine.succeed(op(apply)))['changed']
    machine.succeed(op('automation preview release'))
    machine.fail(op(apply))
    machine.succeed(f'grep -qx quiet {profile} && test -s {cooling_record} && test ! -e {smu}/commands && test ! -e {journal}')
    undo='workload restore '+receipt['restore_id']
    offer=json.loads(machine.succeed(op(undo)))
    assert not offer['applied'] and offer['preview']['restore']==before and offer['preview']['current']['profile']=='quiet',offer
    machine.fail(op('workload restore stale --apply'))
    machine.fail('flock -n /run/tuf-control.lock '+op(undo+' --apply'))
    machine.succeed(f'grep -qx quiet {profile}')
    restored=json.loads(machine.succeed(op(undo+' --apply')))
    assert restored['changed'] and restored['workload_restored'] and restored['observed']==before,restored
    assert not restored['workload_applied'] and not restored['physical_response_verified'],restored
    machine.fail(op(undo+' --apply'))
    assert json.loads(machine.succeed(op('cooling status')))['observed']==before
    machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal}')
    machine.succeed(op('cooling factory balanced --apply'))
    machine.succeed(f'grep -qx balanced {profile}')
    preview = cpu("workload balanced")
    assert not preview["applied"] and preview["preview"]["settings"]["slow_ppt_w"] == 20
    machine.succeed('systemd-run --collect --unit=writer-gate --service-type=oneshot --no-block /run/current-system/sw/bin/sleep infinity')
    machine.succeed('systemd-run --unit=tuf-clean-shutdown --property=After=writer-gate.service --remain-after-exit --service-type=oneshot --no-block /run/current-system/sw/bin/true')
    waiting = 'systemctl list-jobs --no-legend | grep "tuf-clean-shutdown.service .*start .*waiting"'
    machine.wait_until_succeeds(waiting,timeout=5)
    assert 'power service job pending' in machine.fail(op('bench window')+' 2>&1')
    assert 'power service job pending' in machine.fail(op('cpu workload balanced --apply')+' 2>&1')
    machine.succeed(waiting)
    machine.succeed('systemctl stop tuf-clean-shutdown writer-gate')
    machine.fail(op("cpu workload gaming --apply"))
    machine.succeed(f"test ! -e {smu}/commands && test ! -e {journal}")
    plan = json.loads(machine.succeed(op("policy plan balanced")))
    assert plan["executable"], plan
    machine.succeed("echo 0 > /run/cpu/sys/class/hwmon/hwmon4/fan1_input")
    machine.fail(op("cpu workload balanced --apply"))
    machine.succeed(f"test ! -e {smu}/commands && test ! -e {journal}")
    machine.succeed("echo 2700 > /run/cpu/sys/class/hwmon/hwmon4/fan1_input; tuf-controld power-event")
    machine.wait_until_succeeds(op("cpu workload balanced"), timeout=10)
    machine.succeed('echo Tctl >/run/cpu/sys/class/hwmon/hwmon2/temp1_label')
    candidate = f'bench candidate balanced {revision} --probe'
    machine.fail(op(f'bench candidate balanced {revision}'))
    machine.fail(op(candidate+' --apply'))
    machine.fail(op(f'bench candidate balanced {revision+1} --probe'))
    machine.fail(op(f'bench candidate gaming {revision} --probe'))
    machine.fail('flock -n /run/tuf-control.lock '+op(candidate))
    machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal}')
    check = json.loads(machine.succeed(op(candidate)))
    assert check['kind']=='cpu_benchmark_candidate' and check['revision']==revision,check
    assert check['window']['samples']==5 and check['graphics']['routing']=='AsusMuxDgpu',check
    assert check['observed']['limits']==dict(stapm_w=65,slow_ppt_w=70,fast_ppt_w=80,tctl_c=93),check
    assert check['requested']['limits']==dict(stapm_w=20,slow_ppt_w=20,fast_ppt_w=25,tctl_c=80),check
    assert check['observed']['frequency']==run['frequency'],check
    assert check['changed_cpu_settings']==['sustained_power_w','slow_ppt_w','fast_ppt_w','temperature_limit_c','epp'],check
    assert check['changed_epp_policies']==list(range(16)),check
    assert all(p['epp']=='balance_power' for p in check['requested']['frequency']['policies'])
    assert check['co_readback'] is None and not any(check[k] for k in ['applied','run_available','started','restoration_verified'])
    assert machine.succeed(f'cat {smu}/commands').splitlines()==['--info']*2
    machine.succeed(f"echo '64 70 80 93' >{smu}/drift-next")
    assert 'limits or policy changed' in machine.fail(op(candidate)+' 2>&1')
    assert machine.succeed(f'cat {smu}/commands').splitlines()==['--info']*4
    machine.succeed(f"test ! -e {journal} && grep -qx '64 70 80 93' {smu}/limits && echo '65 70 80 93' >{smu}/limits")
    assert history()==report
    assert cpu("probe")["observed_limits"]["fast_ppt_w"] == 80
    result = cpu("workload balanced --apply")
    assert result["stage"] == "applied" and result["co_readback"] is None, result
    machine.succeed(f"grep -qx '20 20 25 80' {smu}/limits && grep -qx balance_power {freq}/policy0/energy_performance_preference")
    machine.fail(op("cooling factory quiet --apply"))
    assert 'active command, CPU or charging session' in machine.fail(op(candidate)+' 2>&1')
    assert 'active command, CPU or charging session' in machine.fail(op('bench window')+' 2>&1')
    assert 'active command, CPU or charging session' in machine.fail(op(baseline)+' 2>&1')
    assert decision() == "exclusive", decision()
    def boost_status():
        return json.loads(machine.succeed(op('gpu powerd status')))
    assert boost_status()['enabled'] and 'CPU session' in boost_status()['start_blocker']
    machine.fail(op('gpu powerd trial --apply'))
    machine.succeed('test ! -e /var/lib/tuf-control-central/powerd.json')
    assert 'Manual CPU session active' in machine.fail(op(apply)+' 2>&1')
    roles = json.loads(machine.succeed(op('capabilities')))["control_map"]
    assert roles["cpu_limits"]["state"]=="session" and roles["cooling"]["state"]=="blocked"
    assert roles["curve_optimizer"]["verification"]=="acknowledgement only"
    machine.fail("su -s /bin/sh operator -c 'tufctl run --preview-workload compile -- touch /tmp/ran'")
    machine.succeed("test ! -e /tmp/ran")
    machine.succeed("systemctl restart tuf-controld")
    machine.wait_until_succeeds(op("cpu status"), timeout=20)
    assert decision() == "exclusive"
    assert history()==report
    assert cpu("restore")["preview"]["limits"]["stapm_w"] == 65
    assert cpu("restore --apply")["stage"] == "restored"
    assert "start_blocker" not in boost_status()
    assert decision() == "disabled"
    machine.succeed(f"grep -qx '65 70 80 93' {smu}/limits && grep -qx power {freq}/policy0/energy_performance_preference && grep -qx balance_performance {freq}/policy15/energy_performance_preference")
    machine.fail(op("cpu restore --apply"))
    cpu("workload balanced --apply")
    before = cpu("restore")["preview"]
    assert cpu("reduce --keep-snapshot")["snapshot"] == before
    reduced = cpu("reduce --keep-snapshot --apply")
    assert reduced["recovery_incomplete"] and reduced["co_locked"] and reduced["snapshot_retained"], reduced
    assert decision() == "recovery"
    assert 'CPU session requires recovery' in machine.fail(op(apply)+' 2>&1')
    assert not reduced["limits_restored"] and reduced["stage"] == "reduced_with_snapshot", reduced
    machine.succeed(f"grep -qx '20 20 25 80' {smu}/limits && grep -qx balance_power {freq}/policy0/energy_performance_preference")
    machine.fail(op("cpu workload balanced --apply"))
    machine.fail(op("cpu reduce --keep-snapshot --apply"))
    machine.fail(op("cooling factory quiet --apply"))
    machine.succeed("systemctl restart tuf-controld")
    machine.wait_until_succeeds(op("cpu status"), timeout=20)
    assert cpu("restore")["preview"] == before
    assert cpu("restore --apply")["verified"] == before
    assert cpu("status")["journal"]["co_locked"]
    with subtest('Refuse to overwrite limits changed during restore preparation'):
        cpu("workload balanced --apply")
        count = machine.succeed(f"grep -c '^--stapm-limit=' {smu}/commands")
        machine.succeed(f"echo '19 20 25 80' >{smu}/drift-next")
        assert 'CPU limits changed before write' in machine.fail(op('cpu restore --apply')+' 2>&1')
        assert machine.succeed(f"grep -c '^--stapm-limit=' {smu}/commands")==count
        machine.succeed(f"grep -qx '19 20 25 80' {smu}/limits && grep -qx 0 {freq}/boost && grep -qx balance_power {freq}/policy0/energy_performance_preference")
        failed = cpu('status')['journal']
        assert failed['stage']=='incomplete' and failed['co_locked'],failed
        machine.fail(op('cpu restore --apply'))
        assert cpu('reduce --apply')['recovery_incomplete']
    cpu("workload balanced --apply")
    cpu("reduce --keep-snapshot --apply")
    machine.succeed(f"echo '19 20 25 80' >{smu}/limits")
    assert cpu("probe")["drift_detected"]
    machine.succeed(f"echo '20 20 25 80' >{smu}/limits")
    machine.succeed("sleep 61; systemctl restart tuf-controld", timeout=75)
    machine.wait_until_succeeds(op("cpu status") + " | grep drifted", timeout=10)
    machine.fail(op("cpu restore --apply"))
    machine.fail(op("cpu reduce --keep-snapshot --apply"))
    assert cpu("reduce --apply")["co_locked"]
    machine.fail(op("cpu restore --apply"))
    cpu("workload balanced --apply")
    machine.succeed(f"echo '20 20 26 80' >{smu}/limits")
    machine.fail(op("cpu restore --apply"))
    assert cpu("status")["journal"]["stage"] == "drifted"
    machine.succeed(f"grep -qx '20 20 26 80' {smu}/limits")
    assert cpu("reduce --apply")["recovery_incomplete"]
    cpu("workload balanced --apply")
    with subtest('Controller loss after a synthetic restore write before acknowledgement'):
        saved = cpu('restore')['preview']
        assert saved['limits']['fast_ppt_w']==26,saved
        machine.succeed(f'echo 1 >{smu}/interrupt-before-ack')
        previous_pid = machine.succeed('systemctl show -p MainPID --value tuf-controld').strip()
        machine.succeed('(set +e; '+op('cpu restore --apply')+' >/tmp/restore-out 2>/tmp/restore-err; echo $? >/tmp/restore-code) </dev/null >/dev/null 2>&1 &')
        machine.succeed(f'timeout 3 sh -c "until test -s {smu}/unacknowledged; do sleep 0.02; done" && systemctl kill --kill-whom=main --signal=KILL tuf-controld')
        machine.wait_until_succeeds('test -s /tmp/restore-code',timeout=6)
        machine.succeed('test $(cat /tmp/restore-code) != 0 && test ! -s /tmp/restore-out')
        machine.wait_until_succeeds(op('cpu status'),timeout=15)
        assert machine.succeed('systemctl show -p MainPID --value tuf-controld').strip()!=previous_pid
        interrupted = cpu('status')
        record = interrupted['journal']
        assert record['stage']=='limits' and record['target']==saved and record['workload'] is None,record
        assert interrupted['co_locked'] and interrupted['can_reduce'] and 'restore' not in interrupted,interrupted
        assert decision()=='recovery'
        machine.succeed(f"grep -qx '20 20 26 80' {smu}/limits && flock -n /run/tuf-control.lock true")
        trace = machine.succeed(f'cat {smu}/commands')
        assert trace.splitlines()[-1].startswith('--stapm-limit=20000 '),trace
        for blocked_cmd in [candidate,baseline,'cpu restore --apply','cpu workload balanced --apply','cooling factory quiet --apply','cpu reduce --keep-snapshot --apply']:
            machine.fail(op(blocked_cmd))
        assert machine.succeed(f'cat {smu}/commands')==trace
        assert cpu('status')['journal']==record and history()==report
        assert cpu('reduce --apply')['recovery_incomplete']
        machine.succeed(f"grep -qx '20 20 26 80' {smu}/limits && grep -qx 0 {freq}/boost")
    cpu("workload balanced --apply")
    machine.succeed("echo 0 >/run/cpu/sys/class/power_supply/ACAD/online; tuf-controld power-event")
    machine.wait_until_succeeds(op("cpu status") + " | grep drifted", timeout=10)
    machine.fail(op("cpu restore --apply"))
    reduced = cpu("reduce --apply")
    assert reduced["co_locked"] and reduced["recovery_incomplete"] and not reduced["limits_restored"], reduced
    machine.succeed(f"grep -qx '20 20 25 80' {smu}/limits && grep -qx 0 {freq}/boost")
  '';
}
