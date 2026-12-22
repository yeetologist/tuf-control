{ pkgs, package, trial ? false, replacement ? false, handoff ? false, guiHandoff ? false, partialBoot ? false, render ? false, private ? false }:
let
  python = pkgs.python3.withPackages (p: [ p.dbus-next ]);
  workload = import ./test-render.nix { inherit pkgs; };
  legacyHandoff = handoff && (render || guiHandoff);
  nvBus = if replacement then "01" else "02";
  trialGui = trial && !render && (!handoff || guiHandoff) && !replacement;
  transition = import ./test-render-handoff.nix { inherit pkgs workload render partialBoot; };
  powerd = import ./test-powerd.nix { inherit pkgs python; };
  audit = import ./test-lact.nix { inherit pkgs python profiles; };
  editor = import ./test-curve.nix { inherit pkgs; };
  profiles = pkgs.writeText "lact-fixture.py" ''
    import json, os, socket
    from pathlib import Path
    os.umask(0o117)
    server = socket.socket(socket.AF_UNIX)
    endpoint=os.environ.get('LACT_DAEMON_SOCKET_PATH','/run/lactd.sock')
    if endpoint!='/run/lactd.sock':
        try:
            socket.socket(socket.AF_INET)
        except OSError:
            Path('/run/fixture/tcp-denied').touch()
    server.bind(endpoint)
    server.listen()
    while True:
        conn, _ = server.accept()
        with conn, conn.makefile('r') as stream:
            sampled = False
            checks_after_clock = 0
            for line in stream:
                request = json.loads(line)
                case = Path('/run/fixture/lact-case')
                fault = case.read_text().strip() if case.exists() else 'normal'
                target = {'id':'10DE:2860-1043:ABCD-0000:02:00.0'}
                if request == {'command':'list_profiles','args':{'include_state':False}}:
                    if sampled and fault=='switch-after-probe':
                        checks_after_clock += 1
                        if checks_after_clock == 2: Path('/run/fixture/state').write_text('busy')
                    selected = 'Desk' if sampled and fault == 'profile' else None
                    info = dict(profiles={'Desk':{'filter':'private-rule'}}, profile_hooks={'Desk':{'activated':'private-command'}}, current_profile=selected, auto_switch=False, watcher_state=None)
                    if fault=='priority':
                        info['auto_switch']=True
                        names=['Desk','Alternate'] if not sampled else ['Alternate','Desk']
                        info['profiles']={name:dict(type='process',filter=dict(name='private-rule')) for name in names}
                        info['profile_hooks']={name:{} for name in names}
                    if sampled and fault=='rule': info['profiles']['Desk']['filter']='private-other'
                    if sampled and fault=='hook': info['profile_hooks']['Desk']['activated']='private-other'
                elif request == {'command':'system_info'}:
                    Path('/run/fixture/inspected').touch()
                    info = dict(version='0.10.1' if fault!='old' else '0.9.0')
                elif request == {'command':'get_gpu_config','args':target}:
                    if not sampled and fault=='mux-change':
                        Path('/run/fixture/sys/devices/platform/asus-nb-wmi/gpu_mux_mode').write_text('0')
                    if not sampled and fault=='hotplug-change':
                        Path('/run/fixture/hotplug').write_text('1')
                    if not sampled and fault=='sleep-during-mode-check':
                        Path('/run/fixture/suspend-on-version').touch()
                    offset = 65 if sampled and fault == 'config' else 60
                    info = dict(nvidia_gpu_vf_curve={'7':dict(voltage=865,clockspeed_offset=offset),'9':dict(clockspeed_offset=-50)},private='private-setting',mem_clock_offsets={'0':777},power_mizer_mode='Auto')
                    if fault=='invalid-scalars': info.update(power_mizer_mode='private-mode',nvidia_thermal_options=None,power_cap=1e30)
                    if fault=='matching-scalars': info.update(power_mizer_mode='Adaptive',nvidia_thermal_options=dict(target_temperature=85),power_cap=95.0)
                    if (sampled and fault=='queue-writer') or (not sampled and fault=='queue-before-probe'):
                        import subprocess
                        subprocess.run(['${pkgs.systemd}/bin/systemctl','start','--no-block','writer-gate','nvidia-powerd'],check=True)
                    if sampled and fault in ('restart-writer','reload-writer'):
                        import subprocess
                        subprocess.run(['${pkgs.systemd}/bin/systemctl',fault.split('-')[0],'nvidia-powerd.service'],check=True)
                    if fault=='bad-state': info['mem_clock_offsets']['16']=0
                    if fault=='null-offset': info['mem_clock_offsets']['0']=None
                    if fault=='absent': info=None
                    if fault=='default': info=dict(fan_control_enabled=False)
                    if fault=='materialized': info=dict(fan_control_enabled=False) if sampled else None
                    if sampled and fault=='dropped': del info['private']
                    if sampled and fault=='added': info['private-field']=None
                elif request == {'command':'device_clocks_info','args':target}:
                    Path('/run/fixture/clocks').touch()
                    repeat = sampled
                    if repeat: Path('/run/fixture/repeated-clocks').touch()
                    sampled = True
                    points = [dict(index=7,freq=1850,voltage=865,base_voltage=862,base_freq=1780,freq_offset=60),dict(index=12,freq=1920,voltage=900,base_voltage=900,base_freq=1920,freq_offset=0)]
                    if fault=='empty': points=[]
                    if fault=='clock-drift' and repeat: points[0]['freq_offset']+=1
                    if fault=='replace':
                        os.rename(endpoint,endpoint+'.saved')
                        replacement=socket.socket(socket.AF_UNIX)
                        replacement.bind(endpoint)
                    if fault=='switch': Path('/run/fixture/state').write_text('busy')
                    if fault=='lost-backend': Path('/run/fixture/state').write_text('old')
                    if fault=='permissions': os.chmod('/run/tuf-lact',0o755)
                    if fault=='sleep': Path('/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status').write_text('suspended')
                    offsets={'1':dict(min=-500,max=500,current=888)}
                    if fault!='missing-p0': offsets['0']=dict(min=-10,max=65,current=777)
                    if fault=='partial-p0': del offsets['0']['current']
                    info = dict(table=dict(type='nvidia',value=dict(gpu_vf_curve=points,gpu_offsets=offsets)))
                else:
                    Path('/run/fixture/unexpected').touch()
                    break
                if fault=='positional-profiles' and request['command']=='list_profiles':
                    info=list(info.values())
                reply = json.dumps(dict(status='ok',data=info))
                if request['command']=='system_info':
                    if fault=='positional-reply': reply=json.dumps(['ok',info])
                    if fault=='mixed-reply': reply=json.dumps(dict(status='ok',data=info,error='private-error'))
                if fault=='duplicate-setting':
                    reply=reply.replace('"0": 777','"0": null, "0": 777')
                if fault=='duplicate-clock':
                    reply=reply.replace('"freq_offset": 60','"freq_offset": -99, "freq_offset": 60')
                if fault=='duplicate-hook' and sampled:
                    reply=reply.replace('"activated":','"activated": "private-other", "activated":')
                conn.sendall((reply+'\n').encode())
  '';
  backend = pkgs.writeText "graphics-fixture.py" ''
    import asyncio
    from pathlib import Path
    from dbus_next.aio import MessageBus
    from dbus_next import BusType
    from dbus_next.service import ServiceInterface, method
    name = 'org.supergfxctl.Daemon'
    def state():
        return Path('/run/fixture/state').read_text().strip()
    class Graphics(ServiceInterface):
        @method()
        def Version(self) -> 's':
            suspend = Path('/run/fixture/suspend-on-version')
            if suspend.exists():
                suspend.unlink()
                Path('/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status').write_text('suspended')
            return '5.2.7' if state() != 'old' else '5.0.0'
        @method()
        def Vendor(self) -> 's':
            vendor=Path('/run/fixture/vendor')
            return vendor.read_text().strip() if vendor.exists() else 'Nvidia'
        @method()
        def Mode(self) -> 'u':
            return {'mux':5,'mismatch':5,'integrated':1}.get(state(),0)
        @method()
        def Config(self) -> '(ubbbbtu)':
            policy=Path('/run/fixture/hotplug')
            hotplug=int(policy.read_text()) if policy.exists() else 2
            return [{'mux':5,'integrated':1}.get(state(),0),False,False,False,False,180,hotplug]
        @method()
        def Supported(self) -> 'au':
            return [5] if state() == 'mux' else [0,1,5]
        @method()
        def PendingMode(self) -> 'u':
            return {'busy':1,'reboot':5,'invalid':7}.get(state(),6)
        @method()
        def PendingUserAction(self) -> 'u':
            return {'busy':0,'reboot':1,'action':1}.get(state(),4)
        @method()
        def SetMode(self, mode: 'u') -> 'u':
            Path('/run/fixture/unexpected').touch()
            return 0
    async def main():
        bus = await MessageBus(bus_type=BusType.SYSTEM).connect()
        bus.export('/org/supergfxctl/Gfx', Graphics(name))
        await bus.request_name(name)
        await bus.wait_for_disconnect()
    asyncio.run(main())
  '';
  nvml = pkgs.runCommand "fixture-nvml" { nativeBuildInputs = [ pkgs.stdenv.cc ]; } ''
    mkdir -p $out/lib
    cc -shared -fPIC -x c -o $out/lib/libnvidia-ml.so.1 - <<'EOF'
    typedef struct { char legacy[16]; unsigned domain,bus,device,id,sub; char addr[32]; } Pci;
    static int ready;
    int nvmlInit_v2(void) { ready=1; return 0; }
    int nvmlInitWithFlags(unsigned flags) { ready=0; return flags == 2 ? 0 : 2; }
    int nvmlShutdown(void) { return 0; }
    int nvmlDeviceGetHandleByPciBusId_v2(const char *id, void **gpu) {
      if (!ready) return 6;
      if (__builtin_strcmp(id,"0000:${nvBus}:00.0")) return 2;
      static int device;
      *gpu=&device;
      return 0;
    }
    extern int access(const char *, int);
    int nvmlDeviceGetPciInfo_v3(void *d, Pci *p) {
      *p=(Pci){.id=0x286010de,.sub=0xabcd1043,.bus=${if replacement then "1" else "2"},.addr="00000000:${nvBus}:00.0"};
      ${pkgs.lib.optionalString private audit.pci}
      return 0;
    }
    int nvmlDeviceGetPerformanceState(void *d, unsigned *v) { *v=4; return 0; }
    ${pkgs.lib.optionalString private audit.driver}
    int loaded(void) { return !access("/run/fixture/${if replacement then "peer/" else ""}load",0) && !access("/run/fixture/active",0); }
    int nvmlDeviceGetPowerUsage(void *d, unsigned *v) { *v=loaded()?85000:12340; return 0; }
    ${if trial then powerd.telemetry else ''
    int nvmlDeviceGetCurrentClocksThrottleReasons(void *d,unsigned long long *v) {
      if (!access("/run/fixture/no-events",0)) return 3;
      if (!access("/run/fixture/unknown-events",0)) { *v=1ULL<<40; return 0; }
      *v=access("/run/fixture/throttle",0) ? 1 : 8;
      return 0;
    }
    int nvmlDeviceGetPowerManagementLimit(void *d, unsigned *v) { *v=95000; return 0; }
    int nvmlDeviceGetEnforcedPowerLimit(void *d, unsigned *v) { *v=80000; return 0; }
    ''}
    int nvmlDeviceGetPowerManagementDefaultLimit(void *d, unsigned *v) { *v=55000; return 0; }
    int nvmlDeviceGetPowerManagementLimitConstraints(void *d, unsigned *a, unsigned *b) { *a=15000; *b=140000; return 0; }
    EOF
  '';
  bindings = [ "/run/fixture/sys/bus/pci/devices:/sys/bus/pci/devices" "/run/fixture/sys/class/dmi/id:/sys/class/dmi/id" "/run/fixture/cpuinfo:/proc/cpuinfo" ];
in pkgs.testers.runNixOSTest {
  name = if private then "tuf-lact-audit" else if partialBoot then "tuf-partial-boot" else if guiHandoff then "tuf-gui-handoff" else if legacyHandoff then "tuf-render-handoff" else if render then "tuf-render" else if handoff then "tuf-powerd-handoff" else if replacement then "tuf-powerd-replacement" else if trial then "tuf-powerd" else "tuf-graphics";
  nodes.machine = { lib, config, ... }: let
    legacy = config.services.tuf-control.mode == "legacy";
    candidate = config.isSpecialisation && !legacy;
  in {
    imports = [ ./module.nix ] ++ lib.optional legacyHandoff transition.module
      ++ lib.optional (trialGui && !handoff) ./test-asusd-owner.nix;
    environment.etc."tuf-control/render" = lib.mkIf (render && !legacy) { source = workload.launcher; };
    users.users.operator.isNormalUser = true;
    users.users.outsider.isNormalUser = true;
    services.tuf-control = { enable = true; mode = if legacyHandoff then "legacy" else "managed"; takeOwnership = legacy; niriSession = trialGui && !guiHandoff; privateLactAudit = private; lactCurve = !trial; nvmlProbe = !handoff || candidate; nativeCooling = trial; dynamicBoostTrial = trial && (!handoff || candidate); users = [ "operator" ]; inherit package; };
    services.tuf-control.managedCpu = trial && replacement;
    services.tuf-control.dynamicBoostSession = trial && replacement;
    powerManagement.cpuFreqGovernor = lib.mkIf replacement (lib.mkForce null);
    boot.extraModulePackages = lib.mkIf replacement (lib.mkForce []);
    boot.kernelModules = lib.mkIf replacement (lib.mkForce []);
    specialisation.tuf-managed.configuration = lib.mkIf (handoff && !config.isSpecialisation) {
      services.tuf-control.mode = lib.mkForce "managed";
      services.tuf-control.dynamicBoostManualSequence = lib.mkIf (!render && (partialBoot || !guiHandoff)) 1;
    };
    systemd.services.asus-shutdown = lib.mkIf private {
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; ExecStart = "${pkgs.coreutils}/bin/true"; };
    };
    systemd.services.writer-gate = lib.mkIf private {
      serviceConfig = { Type = "oneshot"; ExecStart = "${pkgs.coreutils}/bin/sleep infinity"; };
    };
    systemd.services.nvidia-powerd = if private then {
      after = [ "writer-gate.service" ];
      serviceConfig.ExecStart = "${pkgs.coreutils}/bin/sleep infinity";
      serviceConfig.NotifyAccess = "all";
      serviceConfig.ExecReload = pkgs.writeShellScript "handoff-writer" ''
        ${pkgs.coreutils}/bin/sleep infinity &
        ${pkgs.systemd}/bin/systemd-notify --pid="$!"
      '';
    } else lib.mkIf (handoff && !candidate) {
      after = [ "supergfxd.service" ];
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        Type = "dbus";
        BusName = "nvidia.powerd.server";
        ExecStart = "${powerd.driver}/bin/nvidia-powerd";
      };
    };
    hardware.nvidia.package = lib.mkIf trial powerd.driver;
    virtualisation.memorySize = if trial && !trialGui then 1024 else 2048;
    fonts.packages = lib.optional (!trial || trialGui) pkgs.dejavu_fonts;
    services.dbus.packages = [ (pkgs.writeTextDir "share/dbus-1/system.d/gfx.conf" ''
      <busconfig><policy user="root"><allow own="org.supergfxctl.Daemon"/><allow own="nvidia.powerd.server"/><allow send_destination="org.supergfxctl.Daemon"/></policy></busconfig>
    '') ];
    systemd.services.fixture = {
      after = lib.optional private "nvidia-powerd.service";
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        d=/run/fixture/sys
        mkdir -p $d/{bus/pci/devices,class/dmi/id}
        echo 'model name: AMD Ryzen 9 8945H' >/run/fixture/cpuinfo
        echo FA507UI >$d/class/dmi/id/product_name
        echo FA507UI >$d/class/dmi/id/board_name
        echo hybrid >/run/fixture/state
        mkdir -p $d/devices/platform/asus-nb-wmi
        echo 1 >$d/devices/platform/asus-nb-wmi/gpu_mux_mode
        echo 0 >$d/devices/platform/asus-nb-wmi/dgpu_disable
        for attr in gpu_mux_mode dgpu_disable; do
          dir=$d/class/firmware-attributes/asus-armoury/attributes/$attr
          mkdir -p "$dir"
          ln $d/devices/platform/asus-nb-wmi/$attr "$dir/current_value"
        done
        cd $d/bus/pci/devices
        gpu() {
          mkdir -p "$1/power"
          echo 0x030000 >"$1/class"
          echo "$2" >"$1/vendor"
          echo "$3" >"$1/device"
          ln -s "$4" "$1/driver"
          echo "$5" >"$1/power/runtime_status"
        }
        gpu 0000:${nvBus}:00.0 0x10de 0x2860 nvidia suspended
        gpu 0000:03:00.0 0x1002 0x15bf amdgpu active
        gpu 0000:02:00.1 0x10de 0x22bd snd_hda_intel suspended
        echo 0x040300 >0000:02:00.1/class
        panel=0000:${nvBus}:00.0/drm/card7/card7-eDP-1
        mkdir -p $panel
        echo connected >$panel/status
        echo enabled >$panel/enabled
        echo 21 >0000:03:00.0/gpu_busy_percent
        ${lib.optionalString replacement ''
          mv 0000:03:00.0 0000:66:00.0
          echo 0x1900 >0000:66:00.0/device
          panel=0000:66:00.0/drm/card1/card1-eDP-1
          mkdir -p $panel
          echo disconnected >$panel/status
          echo disabled >$panel/enabled
          mv 0000:02:00.1 0000:01:00.1
          smu=$d/kernel/ryzen_smu_drv
          battery=$d/class/power_supply/BAT9
          mkdir -p $smu $battery $d/class/power_supply/ACAD
          echo Mains >$d/class/power_supply/ACAD/type
          echo 0.1.7 >$smu/drv_version
          touch $smu/smn $smu/pm_table $smu/pm_table_size
          echo Battery >$battery/type
          echo 'Not charging' >$battery/status
          echo 1 >$battery/present
          echo 80 >$battery/charge_control_end_threshold
          mkdir /run/fixture/peer
          chown operator /run/fixture/peer
        ''}
        ${lib.optionalString trial powerd.sensors}
      '';
    };
    services.lact = lib.mkIf private { enable = true; package = audit.package; };
    systemd.services.lactd = lib.mkIf (!trial) {
      wantedBy = lib.mkIf private (lib.mkForce []);
      serviceConfig.ExecStart = lib.mkIf (!private) "${python}/bin/python ${profiles}";
    };
    systemd.services.supergfxd = {
      wantedBy = lib.optional handoff "multi-user.target";
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      serviceConfig = { Type = "dbus"; BusName = "org.supergfxctl.Daemon"; ExecStart = "${python}/bin/python ${backend}"; };
    };
    systemd.services.tuf-controld = lib.mkIf (!legacy) {
      environment = lib.optionalAttrs render { TUF_RENDER = "${workload.launcher}"; };
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      serviceConfig.BindReadOnlyPaths = if trial then [ "/run/fixture/sys:/sys" "/run/fixture/cpuinfo:/proc/cpuinfo" ] else bindings ++ [ "/run/fixture/sys/devices/platform:/sys/devices/platform" ];
    };
    systemd.services."tuf-nvml@" = lib.mkIf config.services.tuf-control.nvmlProbe {
      serviceConfig.BindReadOnlyPaths = bindings ++ [ "${nvml}:/run/opengl-driver" ];
    };
  };
  testScript = ''
    import json
    machine.start(${pkgs.lib.optionalString (!trial && !private) "allow_reboot=True"})
    def op(args):
        return "su -s /bin/sh operator -c 'tufctl gpu " + args + " --json'"
    def run(args='status'):
        return json.loads(machine.succeed(op(args)))
    def accepted():
        return int(machine.succeed('systemctl show tuf-nvml.socket -p NAccepted --value'))
  '' + (if legacyHandoff then transition.enter else ''
    machine.wait_for_unit('tuf-controld.service')
    machine.wait_until_succeeds(op('status'),timeout=20)
    machine.fail('su -s /bin/sh outsider -c "tufctl gpu status"')
  '' + pkgs.lib.optionalString handoff powerd.enter) + ''
    machine.wait_for_unit('tuf-nvml.socket')
    machine.succeed('test $(stat -c %a /run/tuf-nvml.sock) = 600')
  '' + (if private then audit.script else if legacyHandoff then transition.leave else if render then workload.script else if handoff then powerd.leave else if replacement then powerd.replacement else if trial then powerd.script else ''
    assert run()['supergfxd'] is None
    machine.fail('systemctl is-active supergfxd')
    machine.fail('systemctl is-active lactd')
    machine.succeed('systemctl start supergfxd')
    machine.succeed('systemctl start lactd')
    machine.wait_until_succeeds('test -S /run/lactd.sock', timeout=10)
    info = run()
    assert info['lact']==dict(names=['Desk'],selected=None,with_hooks=['Desk'],auto_switch=False),info
    assert 'private-' not in json.dumps(info)
    assert info['devices'][0]['edp'] is None and info['last_transition'] is None,info
    gpu='/run/fixture/sys/bus/pci/devices/0000:02:00.0'
    machine.fail(op('curve'))
    machine.fail(op('curve --apply'))
    machine.fail(op('audit'))
    machine.succeed('echo active >'+gpu+'/power/runtime_status; echo busy >/run/fixture/state')
    machine.fail(op('curve'))
    machine.succeed('echo hybrid >/run/fixture/state')
    machine.fail(op('curve'))
    machine.succeed('test ! -e /run/fixture/inspected && test ! -e /run/fixture/clocks')
    machine.succeed('echo 0x1043 >'+gpu+'/subsystem_vendor; echo 0xabcd >'+gpu+'/subsystem_device')
    assert run()['can_read_curve']
    machine.succeed('test ! -e /run/fixture/inspected && echo old >/run/fixture/lact-case')
    machine.fail(op('curve'))
    machine.succeed('test -e /run/fixture/inspected && test ! -e /run/fixture/clocks')
    for fault in ['profile','priority','config','materialized','dropped','added','empty','switch','sleep','duplicate-setting','duplicate-clock','duplicate-hook']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        machine.fail(op('curve'))
        machine.succeed('echo active >'+gpu+'/power/runtime_status; echo hybrid >/run/fixture/state')
    for fault in ['absent','default']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        sample=run('curve')['vf_curve']
        assert sample['config_present']==(fault=='default') and not sample['writable'],sample
        assert ('no_gpu_config' in sample['evidence']['exposures'])==(fault=='absent'),sample
        assert all(r['configured'] is None for r in sample['points']),sample
    for fault in ['missing-p0','partial-p0']:
        machine.succeed('echo '+fault+' >/run/fixture/lact-case')
        assert run('curve')['vf_curve']['evidence']['graphics_p0'] is None
    machine.succeed('rm /run/fixture/lact-case')
    data=run('curve')
    assert data['vf_curve']['writable'] is False and data['writable'] is False,data
    assert 'private-' not in json.dumps(data) and 'nvml' not in data,data
    points=data['vf_curve']['points']
    assert [(r['index'],r['comparison']) for r in points]==[(7,'matches'),(9,'missing_point'),(12,'no_setting')],points
    assert points[0]['reported']['offset_mhz']==60 and points[0]['reported']['base_voltage_mv']==862,points
    machine.succeed(op('curve')+' >/tmp/sample.json')
    machine.succeed(op('draft /tmp/sample.json 7 12 shift -15')+' >/tmp/draft.json')
    draft=run('draft /tmp/draft.json')
    assert draft['changes']==[dict(index=7,delta_mhz=-15),dict(index=12,delta_mhz=-15)],draft
    assert draft['points']==points and not draft['writable'] and 'lact' not in draft,draft
    assert draft['format']=='tuf-vf-draft-v2' and draft['evidence']==data['vf_curve']['evidence']
    assert draft['evidence']['graphics_p0']==dict(min_mhz=-10,max_mhz=65),draft
    assert set(draft['evidence']['exposures'])=={'other_settings','power_mizer','memory_offsets','profile_hooks'},draft
    assert '777' not in json.dumps(draft) and 'private' not in json.dumps(draft)
    machine.succeed('rm /run/fixture/inspected /run/fixture/clocks')
    original=run('review /tmp/sample.json')['points'][0]
    assert not original['changed'] and not original['proposal'] and original['baseline']==['base_discrepancy'],original
    report=run('review /tmp/draft.json')
    assert report['offline'] and not any(report[k] for k in ('writable','rollback_verified','exclusive_owner_verified'))
    a,b,c=report['points']
    assert a['baseline']==original['baseline'] and a['proposed_offset_mhz']==45 and 'base_discrepancy' in a['proposal'],a
    assert b['baseline']==['missing_point','missing_anchor','outside_p0'],b
    assert b['reported_offset_mhz'] is None and b['original_offset_mhz']==b['proposed_offset_mhz']==-50,b
    assert not b['changed'] and not b['proposal'],b
    assert c['original_offset_mhz'] is None and c['proposed_offset_mhz']==-15 and 'outside_p0' in c['proposal'],c
    machine.fail(op('review /tmp/draft.json --apply'))
    assert run('draft /tmp/draft.json 7 12 flatten 7')['changes'][1]['delta_mhz']==-85
    assert run('draft /tmp/draft.json 7 12 restore')['changes']==[]
    imported=run('draft /tmp/draft.json 7 7 configured')
    assert imported['changes']==[dict(index=12,delta_mhz=-15)] and imported['points']==points
    assert imported['evidence']==draft['evidence'] and not imported['writable']
    machine.fail(op('draft /tmp/draft.json 7 12 configured'))
    machine.fail(op('draft /tmp/draft.json 7 7 configured --apply'))
    machine.fail(op('draft /tmp/draft.json 7 9 shift -15'))
    machine.fail(op('draft /tmp/draft.json 7 12 restore --apply'))
    machine.succeed('mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix')
    machine.succeed('su -s /bin/sh operator -c "timeout 35 ${editor}"',timeout=45)
    machine.succeed('test ! -e /run/fixture/inspected && test ! -e /run/fixture/clocks')
    assert accepted()==0 and 'vf_curve' not in run()
    machine.succeed('echo suspended >'+gpu+'/power/runtime_status')
    machine.succeed('chmod 666 /run/lactd.sock')
    assert run()['lact'] is None
    machine.succeed('systemctl stop lactd')
    s = run()
    assert s['devices'][1]['amd']['busy_percent'] == 21 and not s['can_probe'], s
    assert s['devices'][0]['external'] is None
    assert s['devices'][0]['edp'] is None and s['last_transition']['progress']=='cleared_without_target',s
    assert s['services']['supergfxd.service'] == 'active' and s['supergfxd']['reported'] == 'Hybrid', s
    assert s['previews'][1]['action'] == 'Logout' and s['previews'][1]['blockers'], s
    panel_block='Hybrid to Integrated requires a connected, enabled internal panel on AMD'
    assert panel_block in s['previews'][1]['blockers'],s['previews'][1]
    for source in ['hybrid','integrated']:
        machine.succeed('echo '+source+' >/run/fixture/state')
        previews=run()['previews']
        hybrid=previews[0]
        if source=='integrated':
            assert hybrid['action']=='Logout' and any('fallback to Integrated can kill GPU clients' in b for b in hybrid['blockers']),hybrid
        else:
            assert hybrid['action']=='Nothing' and not hybrid['blockers'],hybrid
            assert any('Backend can kill GPU clients' in b for b in previews[1]['blockers']),previews
        preview=previews[2]
        assert preview['target']=='AsusMuxDgpu' and preview['action']=='Reboot',preview
        notes=' '.join(preview['warnings'])
        assert 'before reboot without waiting for logout' in notes and 'nvidia-powerd' in notes,notes
        assert ('modprobe' in notes)==(source=='integrated'),notes
    terminal = "su -s /bin/sh operator -c '${pkgs.util-linux}/bin/script -qec \"tufctl gpu status\" /dev/null'"
    output=machine.succeed(terminal)
    assert s['nvidia_audio']==[dict(address='0000:02:00.1',vendor='10de',device='22bd',driver='snd_hda_intel',runtime='suspended')],s
    assert 'NVIDIA audio 10de:22bd · 0000:02:00.1 · snd_hda_intel · suspended' in output,output
    assert 'restore the NVIDIA Vulkan ICD and start nvidia-powerd' in output and 'modprobe' in output,output
    assert 'Configured dGPU hotplug · None' in output and 're-enable the dGPU' not in output,output
    assert 'Blocked: If Hybrid fails, fallback to Integrated can kill GPU clients' in output,output
    for code,policy,label in [(0,'Std','PCI slot power'),(1,'Asus','ASUS firmware')]:
        machine.succeed('echo '+str(code)+' >/run/fixture/hotplug')
        status=run()
        assert status['supergfxd']['hotplug_type']==policy,status
        for preview in status['previews']:
            assert (label in ' '.join(preview['warnings']))==(preview['target']!='Integrated'),preview
        assert 'Configured dGPU hotplug · '+label in machine.succeed(terminal)
    machine.succeed('rm /run/fixture/hotplug; echo hybrid >/run/fixture/state; test ! -e /run/fixture/unexpected')
    assert 'Blocked: '+panel_block in machine.succeed(terminal)
    panel='/run/fixture/sys/bus/pci/devices/0000:03:00.0/drm/card3/card3-eDP-2'
    machine.succeed(f'mkdir -p {panel}; echo connected >{panel}/status; echo enabled >{panel}/enabled')
    routed=run()
    assert routed['devices'][0]['runtime']=='suspended'
    assert panel_block not in routed['previews'][1]['blockers']
    assert any('Backend can kill GPU clients' in b for b in routed['previews'][1]['blockers'])
    machine.succeed(f'echo disabled >{panel}/enabled')
    assert panel_block in run()['previews'][1]['blockers']
    machine.succeed(f'rm -r {panel}')
    assert accepted()==0
    machine.fail(op('probe'))
    machine.fail(op('mode Integrated'))
    machine.fail(op('probe --apply'))
    machine.succeed('echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status')
    machine.succeed('echo 3 >/run/fixture/hotplug')
    invalid=run()
    assert invalid['supergfxd'] is None and invalid['previews'] is None and not invalid['can_probe'],invalid
    machine.fail(op('probe'))
    assert accepted()==0
    machine.succeed('rm /run/fixture/hotplug; echo busy >/run/fixture/state')
    port='/run/fixture/sys/bus/pci/devices/0000:02:00.0/drm/card7/card7-DP-1'
    machine.succeed(f'mkdir {port}; echo connected >{port}/status; echo enabled >{port}/enabled')
    attached=run()
    assert attached['devices'][0]['external']==[dict(connector='card7-DP-1',status='connected',enabled=True)]
    assert panel_block in attached['previews'][1]['blockers']
    loss='Integrated may disconnect an enabled external display on NVIDIA'
    for preview in attached['previews']:
        assert (loss in preview['blockers'])==(preview['target']=='Integrated'),preview
    assert 'Blocked: '+loss in machine.succeed(terminal)
    assert 'card7-DP-1 · connected · Encoder enabled (cached DRM)' in machine.succeed(terminal)
    machine.succeed(f'echo disconnected >{port}/status; echo disabled >{port}/enabled')
    assert 'card7-DP-1 · disconnected · Encoder disabled (cached DRM)' in machine.succeed(terminal)
    assert loss not in run()['previews'][1]['blockers']
    assert accepted()==0
    s = run()
    assert s['supergfxd']['pending'] == 'Integrated' and s['supergfxd']['required'] == 'Logout',s
    machine.fail(op('probe'))
    assert s['last_transition']==dict(target='Integrated',action='Logout',progress='pending'),s
    assert s['devices'][0]['edp']==[dict(connector='card7-eDP-1',status='connected',enabled=True)],s
    machine.succeed('echo hybrid >/run/fixture/state')
    assert run()['last_transition']['progress']=='cleared_without_target'
    machine.succeed('echo reboot >/run/fixture/state')
    assert run()['last_transition']==dict(target='AsusMuxDgpu',action='Reboot',progress='pending')
    for state in ['action','mismatch']:
        machine.succeed('echo '+state+' >/run/fixture/state')
        conflict=run()
        assert conflict['last_transition']==dict(target='AsusMuxDgpu',action='Reboot',progress='conflicting_reports'),conflict
        if state=='mismatch':
            assert conflict['supergfxd']['reported']=='AsusMuxDgpu' and conflict['supergfxd']['configured']=='Hybrid'
            assert len(conflict['previews'])==3
            for preview in conflict['previews']:
                assert preview['action'] is None and not preview['warnings'],preview
                assert 'Reported and configured modes disagree' in preview['blockers'],preview
            output=machine.succeed(terminal)
            assert 'Preview only · AsusMuxDgpu → Unavailable' in output and 'Blocked: Reported and configured modes disagree' in output,output
        machine.fail(op('probe'))
    mux='/run/fixture/sys/devices/platform/asus-nb-wmi/gpu_mux_mode'
    machine.succeed('echo 0 >'+mux+'; echo mux >/run/fixture/state')
    assert run()['last_transition']['progress']=='target_reported'
    machine.succeed('echo 1 >'+mux+'; echo busy >/run/fixture/state')
    assert run()['last_transition']['progress']=='pending'
    machine.succeed('echo hybrid >/run/fixture/state; systemctl restart supergfxd')
    assert run()['last_transition']['progress']=='observation_interrupted'
    for state in ['old','invalid']:
        machine.succeed('echo '+state+' >/run/fixture/state')
        s=run()
        assert s['supergfxd'] is None and s['last_transition']['progress']=='backend_unavailable',s
        machine.fail(op('probe'))
    machine.succeed('echo mux >/run/fixture/state')
    conflict=run()
    assert conflict['supergfxd']['reported']==conflict['supergfxd']['configured']=='AsusMuxDgpu'
    assert conflict['asus_graphics']==dict(mux_optimus=True,dgpu_disabled=False) and not conflict['can_probe']
    for preview in conflict['previews']:
        assert preview['action'] is None and 'ASUS MUX does not report dedicated graphics' in preview['blockers'],preview
    machine.fail(op('probe'))
    machine.succeed('rm '+mux)
    missing=run()
    assert missing['asus_graphics']['mux_optimus'] is None and not missing['can_probe']
    assert 'ASUS MUX · Unavailable' in machine.succeed(terminal)
    machine.succeed('echo 0 >'+mux)
    s = run()
    assert s['asus_graphics']==dict(mux_optimus=False,dgpu_disabled=False)
    assert 'ASUS MUX · Dedicated · dGPU disabled: No' in machine.succeed(terminal)
    assert s['can_probe'] and s['supergfxd']['supported'] == ['AsusMuxDgpu'],s
    assert s['previews'][0]['action']=='Reboot' and s['previews'][0]['blockers'],s
    hybrid,integrated,dedicated=s['previews']
    assert integrated['action']=='Reboot' and 'Leaving dedicated initially changes only the MUX' in integrated['warnings']
    assert any('Integrated startup' in b and 'kill GPU clients' in b for b in integrated['blockers'])
    assert not any('Integrated startup' in b for p in [hybrid,dedicated] for b in p['blockers'])
    assert any('Hybrid startup' in w for w in hybrid['warnings']) and not dedicated['warnings']
    output=machine.succeed(terminal)
    assert 'Blocked: Integrated startup can stop the NVIDIA power service, kill GPU clients' in output,output
    assert 'Note: Hybrid startup may rescan PCI' in output,output
    assert accepted()==0
    machine.succeed('echo AMD >/run/fixture/vendor')
    mismatch=run()
    for preview in mismatch['previews']:
        assert ('supergfxd dGPU vendor does not match NVIDIA' in preview['blockers'])==(preview['target']!='AsusMuxDgpu'),preview
    assert mismatch['supergfxd']['vendor']=='AMD' and mismatch['active_nvidia']=='0000:02:00.0'
    assert mismatch['can_probe'] and not mismatch['writable']
    output=machine.succeed(terminal)
    assert 'supergfxd dGPU vendor · AMD' in output and 'Blocked: supergfxd dGPU vendor does not match NVIDIA' in output
    machine.succeed('echo unrecognized-vendor >/run/fixture/vendor')
    unknown=run()
    assert 'vendor' not in unknown['supergfxd'] and 'unrecognized-vendor' not in json.dumps(unknown)
    assert 'supergfxd dGPU vendor not confirmed' in unknown['previews'][0]['blockers']
    machine.succeed('rm /run/fixture/vendor')
    assert run()['supergfxd']['vendor']=='Nvidia' and accepted()==0
    machine.succeed(op('status')+' >/var/tmp/dedicated.json')
    machine.fail(op('limit 95 --apply'))
    machine.fail(op('mode AsusMuxDgpu'))
    s = run('probe')
    n = s['nvml']
    assert n["pstate"] == "P4", n
    assert [n[k+'_mw'] for k in ['draw','driver_limit','enforced_limit','default_limit','min_limit','max_limit']]==[12340,95000,80000,55000,15000,140000], n
    assert n['temperature_c'] is None and s['dynamic_boost_active'] is None and s['manual_cap_mw'] is None and not s['writable'],s
    assert n['hardware_or_thermal_slowdown'] is False and 'GPU_IDLE' in n['throttle_reasons'],n
    probe_terminal = "su -s /bin/sh operator -c '${pkgs.util-linux}/bin/script -qec \"tufctl gpu probe\" /dev/null'"
    for fault,expected in [('unknown-events','unrecognized NVML clock event mask 0x10000000000'),('no-events','NVML clock events unavailable:'),('throttle','hardware throttling or thermal slowdown:')]:
        machine.succeed('touch /run/fixture/'+fault)
        output=machine.succeed(probe_terminal)
        assert 'Clock limits:' in output and expected in output and 'GPU_IDLE' not in output,output
        machine.succeed('rm /run/fixture/'+fault)
    machine.succeed('rm -r /run/fixture/sys/bus/pci/devices/0000:02:00.0')
    assert not run()['can_probe'] and accepted()==4
    machine.fail(op('probe'))
    machine.succeed('test ! -e /run/fixture/unexpected')
    machine.succeed('systemctl restart tuf-controld')
    machine.wait_until_succeeds(op('status'), timeout=20)
    machine.succeed('echo 1 >'+mux+'; echo action >/run/fixture/state')
    action = run()
    assert action['last_transition']==dict(target=None,action='Reboot',progress='action_pending'),action
    output=machine.succeed(terminal)
    assert 'target unavailable (Reboot)' in output and 'Backend action pending' in output,output
    machine.succeed('echo hybrid >/run/fixture/state')
    assert run()['last_transition']['progress'] == 'cleared_without_target'
    machine.succeed('echo reboot >/run/fixture/state')
    assert run()['last_transition']==dict(target='AsusMuxDgpu',action='Reboot',progress='pending')
    boot=machine.succeed('cat /proc/sys/kernel/random/boot_id')
    machine.reboot()
    machine.wait_for_unit('tuf-controld.service',timeout=40)
    machine.wait_until_succeeds(op('status'),timeout=20)
    assert machine.succeed('cat /proc/sys/kernel/random/boot_id')!=boot
    assert run()['last_transition'] is None
    machine.fail('systemctl is-active supergfxd')
    machine.succeed('systemctl start supergfxd')
    machine.succeed('mkdir -p /run/systemd/system/tuf-controld.service.d /run/tuf-mux /var/lib/tuf-mux; chmod 700 /run/tuf-mux /var/lib/tuf-mux')
    machine.succeed('printf "[Service]\\nEnvironment=TUF_GRAPHICS_SWITCH=${pkgs.callPackage ./supergfxctl {}}/bin/supergfxd\\nReadWritePaths=/run/tuf-mux\\nBindReadOnlyPaths=/run/fixture/sys/class:/sys/class\\n" >/run/systemd/system/tuf-controld.service.d/mux.conf; systemctl daemon-reload; systemctl restart tuf-controld')
    machine.wait_until_succeeds(op('status'),timeout=20)
    fake=run()
    assert fake['graphics_switch_enabled'] and fake['supergfxd']['vendor']=='Nvidia' and not fake['can_switch'],fake
    machine.fail(op('switch dedicated --confirm'))
    machine.succeed('test ! -e /run/fixture/unexpected && test ! -e /run/tuf-mux/permit && test ! -e /var/lib/tuf-mux/unresolved.json')
    apu='/run/fixture/sys/bus/pci/devices/0000:03:00.0/drm/card3/card3-DP-1'
    machine.succeed(f'mkdir -p {apu}; echo connected >{apu}/status; echo enabled >{apu}/enabled')
    fresh=run()
    assert fresh['supergfxd']['reported']==fresh['supergfxd']['configured']=='Hybrid'
    assert fresh['last_transition'] is None and not fresh['can_probe'] and not fresh['writable']
    assert fresh['devices'][0]['runtime']=='suspended' and fresh['devices'][0]['external'] is None
    assert panel_block in fresh['previews'][1]['blockers']
    assert fresh['devices'][1]['external']==[dict(connector='card3-DP-1',status='connected',enabled=True)]
    machine.succeed(op('status')+' >/tmp/after.json')
    machine.succeed('systemctl stop tuf-controld && test ! -S /run/tuf-control/control.sock')
    comparison=run('compare /var/tmp/dedicated.json /tmp/after.json')
    assert comparison['mode']=='different' and comparison['connectors']=='incomplete',comparison
    assert comparison['adapters']=='same' and comparison['runtime']=='different',comparison
    assert comparison['before']['runtime']['0000:02:00.0']=='active'
    assert comparison['after']['runtime']=={'0000:02:00.0':'suspended','0000:03:00.0':'active'}
    assert not comparison['restoration_verified'] and not comparison['writable'] and comparison['offline']
    output=machine.succeed(terminal.replace('gpu status','gpu compare /var/tmp/dedicated.json /tmp/after.json'))
    assert 'AsusMuxDgpu → Hybrid' in output and 'Cached DRM connectors: incomplete' in output,output
    assert '0000:03:00.0 DP-1 · not observed → connected, enabled' in output,output
    assert 'GPU runtime power: different' in output and '0000:02:00.0 · active → suspended' in output,output
    machine.fail(op('compare /var/tmp/dedicated.json /tmp/after.json --apply'))
    machine.wait_for_unit('tuf-nvml.socket')
    assert accepted()==0
    machine.succeed('test ! -e /run/fixture/unexpected')
  '');
}
