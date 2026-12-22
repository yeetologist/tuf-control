{ pkgs, package, backend ? null, console ? false, verifyMode ? null, controllerSwitch ? false, muxConsole ? null }:
let
  verify = verifyMode != null;
  trial = muxConsole != null;
  deferred = controllerSwitch && !trial;
  deferredBackend = backend.overrideAttrs (old: {
    postPatch = old.postPatch + ''
      substituteInPlace src/special_asus.rs --replace-fail 'asus_gpu_toggle(igpu_on, ASUS_GPU_MUX_PATH)?;' 'asus_gpu_toggle(igpu_on, "/run/tuf-mux/next")?;'
    '';
  });
  hybrid = verifyMode == "Hybrid" || muxConsole == "Hybrid";
  masks = [ "asusd.service" "asus-shutdown.service" "lactd.service" "tuf-initialize.service" "tuf-restore.service" "tuf-power.timer" ];
  fake = pkgs.runCommand "supergfx-test-commands" {} ''
    mkdir -p $out/bin
    for name in systemctl modprobe rmmod lsof; do
      ln -s ${pkgs.writeShellScript "record-supergfx-command" ''
        printf '%s %s\n' "''${0##*/}" "$*" >>/run/gfx/commands
      ''} $out/bin/$name
    done
  '';
in pkgs.testers.runNixOSTest {
  name = if trial then "tuf-mux-console-${muxConsole}" else if verify then "tuf-supergfx-verify${pkgs.lib.optionalString hybrid "-hybrid"}" else if console then "tuf-supergfx-return" else if controllerSwitch then "tuf-supergfx-switch" else "tuf-supergfx";
  nodes.machine = { ... }: {
    boot.kernelParams = map (unit: "systemd.mask=${unit}") masks;
    imports = [ ./module.nix ] ++ pkgs.lib.optional verify ./verify-supergfx.nix ++ pkgs.lib.optional trial ./mux-console.nix;
    services.tuf-control = { enable = true; mode = if console then "recovery" else if controllerSwitch then "managed" else "observe"; users = [ "operator" ]; inherit package; } // pkgs.lib.optionalAttrs controllerSwitch { graphicsSwitch = true; } // pkgs.lib.optionalAttrs trial { muxConsoleMode = muxConsole; } // pkgs.lib.optionalAttrs verify { verifyGraphicsMode = verifyMode; };
    users.users.operator.isNormalUser = true;
    services.dbus.packages = pkgs.lib.optional (!verify && !controllerSwitch) backend;
    environment.systemPackages = [ pkgs.util-linux ] ++ pkgs.lib.optional (!verify) backend;
    systemd.services.fixture = {
      wantedBy = pkgs.lib.optional console "multi-user.target";
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        set -eu
        mkdir -p /run/gfx/modprobe /run/gfx/sys
        mkdir -p -m700 /run/tuf-mux
        touch /run/gfx/commands
        ${pkgs.lib.optionalString deferred "touch /run/tuf-mux/next"}
        cd /run/gfx/sys
        mkdir -p class/dmi/id devices/platform/asus-nb-wmi bus/pci/devices fs/cgroup
        echo FA507UI >class/dmi/id/board_name
        echo 'ASUSTeK COMPUTER INC.' >class/dmi/id/sys_vendor
        echo FA507UI >class/dmi/id/product_name
        if ! test -f /var/lib/fake-mux; then echo ${if console || hybrid then "1" else "0"} >/var/lib/fake-mux; fi
        cp /var/lib/fake-mux devices/platform/asus-nb-wmi/gpu_mux_mode
        if ! test -f /var/lib/fake-disable; then echo 0 >/var/lib/fake-disable; fi
        cp /var/lib/fake-disable devices/platform/asus-nb-wmi/dgpu_disable
        for attr in gpu_mux_mode dgpu_disable; do
          dir=class/firmware-attributes/asus-armoury/attributes/$attr
          mkdir -p "$dir"
          ln devices/platform/asus-nb-wmi/$attr "$dir/current_value"
        done
        echo untouched >bus/pci/rescan
        device() {
          d=devices/pci0000:00/$1
          mkdir -p "$d/power"
          ln -s "../../../$d" "bus/pci/devices/$1"
          echo "$2" >"$d/vendor"
          echo "$3" >"$d/device"
          echo "$4" >"$d/class"
          echo 0x1043 >"$d/subsystem_vendor"
          echo 0x35a8 >"$d/subsystem_device"
          echo active >"$d/power/runtime_status"
          echo on >"$d/power/control"
          ln -s "$5" "$d/driver"
        }
        device 0000:66:00.0 0x1002 0x1900 0x030000 amdgpu
        device 0000:01:00.1 0x10de 0x22bd 0x040300 snd_hda_intel
        device 0000:01:00.0 0x10de 0x2860 0x030000 nvidia
        port() {
          mkdir -p "$1"
          echo "$2" >"$1/status"
          echo "$3" >"$1/enabled"
        }
        port "$d/drm/card1/card1-DP-1" connected enabled
        nv_panel=$d/drm/card1/card1-eDP-1
        amd_panel=devices/pci0000:00/0000:66:00.0/drm/card2/card2-eDP-2
        if test "$(cat /var/lib/fake-mux)" = 1; then
          mode=Hybrid
          ${pkgs.lib.optionalString (!console && !verify) ''echo 0x030200 >"$d/class"''}
          port "$nv_panel" disconnected disabled
          port "$amd_panel" connected enabled
        else
          mode=AsusMuxDgpu
          port "$nv_panel" connected enabled
          port "$amd_panel" disconnected disabled
        fi
        if test "$(cat /var/lib/fake-disable)" = 1; then
          rm bus/pci/devices/0000:01:00.{0,1}
          bridge=devices/pci0000:00/0000:00:01.1
          mkdir -p "$bridge/pci_bus/0000:01" class/pci_bus
          ln -s "../../../$bridge" bus/pci/devices/0000:00:01.1
          ln -s "../../$bridge/pci_bus/0000:01" class/pci_bus/0000:01
          echo 0x060400 >"$bridge/class"
          echo 0x1022 >"$bridge/vendor"
          echo 0x14ed >"$bridge/device"
          echo 0x1043 >"$bridge/subsystem_vendor"
          echo 0x1c23 >"$bridge/subsystem_device"
          echo 1 >"$bridge/secondary_bus_number"
          echo 1 >"$bridge/subordinate_bus_number"
        fi
        echo 'model name: AMD Ryzen 9 8945H' >/run/gfx/cpuinfo
        echo '{"mode":"'"$mode"'","vfio_enable":false,"vfio_save":false,"always_reboot":false,"no_logind":false,"logout_timeout_s":180,"hotplug_type":"None"}' >/run/gfx/config
      '';
    };
    systemd.services.tuf-controld = pkgs.lib.mkIf (!console) {
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      environment = pkgs.lib.mkIf deferred { TUF_GRAPHICS_SWITCH = pkgs.lib.mkForce "${deferredBackend}/bin/supergfxd"; };
      serviceConfig.BindReadOnlyPaths = [ "/run/gfx/sys:/sys" "/run/gfx/cpuinfo:/proc/cpuinfo" ];
    };
    systemd.services.${if verify then "tuf-supergfx-verify" else if console then "fixture-return" else "supergfxd"} = {
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      unitConfig.StartLimitIntervalSec = 0;
      environment.PATH = pkgs.lib.mkIf controllerSwitch (pkgs.lib.mkForce "${fake}/bin");
      serviceConfig = if controllerSwitch then {
        ExecStart = pkgs.lib.mkIf deferred (pkgs.lib.mkForce "${deferredBackend}/bin/supergfxd");
        BindPaths = [ "/run/gfx/sys:/sys" "/run/gfx/modprobe:/etc/modprobe.d" ] ++ pkgs.lib.optional (!trial) "/run/gfx/config:/etc/supergfxd.conf";
      } else if verify then {
        BindReadOnlyPaths = map (dir: "/run/gfx/sys/${dir}:/sys/${dir}") [ "bus" "class" "devices" ];
      } else {
        Environment = "IS_SERVICE=1";
        StateDirectory = "tuf-mux";
        StateDirectoryMode = "0700";
        Type = "dbus";
        BusName = "org.supergfxctl.Daemon";
        ExecStart = pkgs.writeShellScript "fixture-supergfxd" ''
          export PATH=${fake}/bin
          exec ${backend}/bin/supergfxd
        '';
        BindPaths = [ "/run/gfx/sys:/sys" "/run/gfx/config:/etc/supergfxd.conf" "/run/gfx/modprobe:/etc/modprobe.d" ];
        PrivateDevices = true;
        CapabilityBoundingSet = "";
      };
    };
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    import json
    machine.start(allow_reboot=True)
    pci='/run/gfx/sys/bus/pci/devices/'
    wmi='/run/gfx/sys/devices/platform/asus-nb-wmi/'
    nv=pci+'0000:01:00.0/'
    audio=pci+'0000:01:00.1/'
    amd=pci+'0000:66:00.0/'
    def read(path):
        return machine.succeed('cat '+path).strip()
    def check_boot():
        for unit in ${builtins.toJSON masks}:
            machine.succeed(f'test "$(readlink /run/systemd/generator.early/{unit})" = /dev/null')
            assert machine.succeed('systemctl show -p LoadState --value '+unit).strip()=='masked'
            machine.fail('systemctl is-active '+unit)
        machine.fail('systemctl is-active supergfxd')
        machine.succeed('test ! -e /run/tuf-mux/attempted && test ! -e /run/tuf-mux/permit')
        machine.succeed('sha256sum /run/gfx/config /run/gfx/commands >/run/gfx/checkpoint')
    def unchanged():
        machine.succeed('sha256sum -c /run/gfx/checkpoint && test -z "$(ls -A /run/gfx/modprobe)"')
        assert read('/run/gfx/commands')==""
        assert read(nv+'power/control')==read(audio+'power/control')==read(amd+'power/control')=='on'
        assert read('/run/gfx/sys/bus/pci/rescan')=='untouched' and read(wmi+'dgpu_disable')=='0'
    def check_routes(cards,amd_panel):
        active=[(a['address'],p['connector']) for a in cards for p in a['edp'] or [] if p['enabled'] and p['status']=='connected']
        assert active==([('0000:66:00.0','card2-eDP-2')] if amd_panel else [('0000:01:00.0','card1-eDP-1')]),active
        external=[(a['address'],p['connector']) for a in cards for p in a['external'] or [] if p['enabled'] and p['status']=='connected']
        assert external==[('0000:01:00.0','card1-DP-1')],external
    def owner():
        value=machine.succeed('busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s org.supergfxctl.Daemon')
        return value.split('"')[1]
    boot_id='/proc/sys/kernel/random/boot_id'
    permit='/run/tuf-mux/permit'
    journal='/var/lib/tuf-mux/unresolved.json'
    mux=wmi+'gpu_mux_mode'
    mirror='/run/gfx/sys/class/firmware-attributes/asus-armoury/attributes/gpu_mux_mode/current_value'
    def arm(mode):
        machine.succeed(f'echo "{read(boot_id)} {owner()} {mode}" >{permit}')
    def call():
        return 'busctl call '+owner()+' /org/supergfxctl/Gfx org.supergfxctl.Daemon '
  '' + (if verify then import ./test-supergfx-verify.nix { inherit verifyMode; } else if console then import ./test-supergfx-return.nix {
    fixture = pkgs.callPackage ./supergfxctl/enable-fixture.nix {};
    flags = pkgs.callPackage ./supergfxctl/enable-fixture.nix { splitScan = true; };
  } else if trial then import ./test-mux-console.nix { inherit muxConsole; } else if controllerSwitch then import ./test-supergfx-switch.nix else ''
    machine.wait_for_unit('tuf-controld.service')
    status="su -s /bin/sh operator -c 'tufctl gpu status --json'"
    def start(mode):
        machine.succeed('systemctl start supergfxd')
        machine.wait_until_succeeds('test "$(supergfxctl --vendor)" = Nvidia',timeout=10)
        sample=json.loads(machine.succeed(status))
        gfx=sample['supergfxd']
        assert gfx['vendor']=='Nvidia' and gfx['reported']==gfx['configured']==mode,gfx
        assert gfx['pending'] is None and gfx['required']=='Nothing'
        assert sample['active_nvidia']=='0000:01:00.0' and not sample['writable']
        assert not any('dGPU vendor' in reason for p in sample['previews'] for reason in p['blockers'])
        assert gfx['supported']==['Hybrid','AsusMuxDgpu'],gfx
        for preview in sample['previews']:
            assert any('external display on NVIDIA' in b for b in preview['blockers'])==(preview['target']=='Integrated'),preview
        unchanged()
        check_routes(sample['devices'],mode=='Hybrid')
    def stage(mode,flag):
        boot=read(boot_id)
        source='AsusMuxDgpu' if flag else 'Hybrid'
        command=call()+'SetMode u '+('0' if flag else '5')
        machine.fail(command)
        arm(source)
        machine.fail(command)
        arm(mode)
        machine.fail('supergfxctl --mode '+mode)
        machine.fail('su -s /bin/sh operator -c "'+command+'"')
        machine.fail(call()+"SetConfig '(ubbbbtu)' 0 true false false false 180 2")
        for n in [1,2,3,4,6,5 if flag else 0]:
            machine.fail(call()+'SetMode u '+str(n))
        assert read(mux)==str(1-flag)
        machine.succeed('test ! -e /run/tuf-mux/attempted')
        unchanged()
        machine.succeed('test ! -e '+journal)
        assert machine.succeed(command).strip()=='u 1'
        record=dict(boot=boot,source=source,target=mode,stage='attempted')
        assert json.loads(read(journal))==record
        machine.succeed(f'test "$(stat -c %u:%a {journal})" = 0:600')
        machine.fail('su -s /bin/sh operator -c "cat '+journal+'"')
        assert read(mux)==read(mirror)==str(flag)
        sample=json.loads(machine.succeed(status))
        gfx=sample['supergfxd']
        assert gfx['reported']==gfx['configured']==source and gfx['pending']==mode and gfx['required']=='Reboot',gfx
        assert sample['asus_graphics']['mux_optimus']==(flag==1) and not sample['can_probe']
        assert sample['last_transition']==dict(target=mode,action='Reboot',progress='pending')
        check_routes(sample['devices'],source=='Hybrid')
        for path,value in [(mux,str(1-flag)),(nv+'device','0x1111'),(wmi+'dgpu_disable','1')]:
            original=read(path)
            machine.succeed(f'echo {value} >{path}')
            drift=json.loads(machine.succeed(status))
            assert drift['supergfxd'] is None and drift['previews'] is None,drift['supergfxd']
            assert drift['last_transition']==dict(target=mode,action='Reboot',progress='backend_unavailable')
            machine.fail(call()+'Mode')
            machine.fail(command)
            assert read(path)==value
            machine.succeed(f'echo {original} >{path}')
            assert json.loads(machine.succeed(status))['supergfxd']==gfx
        machine.succeed('mv /run/tuf-mux/attempted /run/gfx/saved-attempt')
        machine.fail(call()+'Mode')
        machine.succeed('mv /run/gfx/saved-attempt /run/tuf-mux/attempted')
        assert read(mux)==read(mirror)==str(flag)
        machine.fail(command)
        machine.fail('systemctl restart supergfxd')
        machine.succeed('test -f /run/tuf-mux/attempted')
        unchanged()
        machine.succeed('cp '+mux+' /var/lib/fake-mux')
        machine.reboot()
        machine.wait_for_unit('tuf-controld.service',timeout=45)
        assert boot!=read(boot_id)
        check_boot()
        assert read(mux)==str(flag)
        start(mode)
        assert json.loads(machine.succeed(status))['last_transition'] is None
        arm(source)
        machine.fail(call()+'SetMode u '+('5' if flag else '0'))
        assert read(mux)==read(mirror)==str(flag)
        machine.succeed('test ! -e /run/tuf-mux/attempted && rm '+permit)
        assert json.loads(read(journal))==record
        machine.succeed(f'mv {journal} {journal}.{boot}')
    check_boot()
    start('AsusMuxDgpu')
    arm('Hybrid')
    machine.succeed('systemctl stop supergfxd')
    start('AsusMuxDgpu')
    machine.fail(call()+'SetMode u 0')
    machine.succeed('rm '+permit)
    arm('Hybrid')
    machine.succeed('chmod 755 /var/lib/tuf-mux')
    machine.fail(call()+'SetMode u 0')
    machine.succeed('chmod 700 /var/lib/tuf-mux; echo broken >'+journal)
    machine.fail(call()+'SetMode u 0')
    assert read(journal)=='broken' and read(mux)=='0'
    machine.succeed('test ! -e /run/tuf-mux/attempted && rm '+journal+' '+permit)
    stage('Hybrid',1)
    stage('AsusMuxDgpu',0)
    machine.succeed('systemctl stop supergfxd')
    identify='unshare --mount --propagation private sh -ec "mount --bind /run/gfx/sys /sys; supergfx-identify"'
    assert len(machine.succeed(identify).splitlines())==2
    for file,value in [('class/dmi/id/board_name','other'),('devices/platform/asus-nb-wmi/dgpu_disable','1'),('devices/platform/asus-nb-wmi/gpu_mux_mode','2'),('bus/pci/devices/0000:01:00.0/device','0x1111'),('bus/pci/devices/0000:01:00.1/subsystem_device','0x0000')]:
        path='/run/gfx/sys/'+file
        old=read(path)
        machine.succeed(f'echo {value} >{path}')
        machine.fail(identify)
        machine.succeed(f'echo {old} >{path}')
    machine.succeed('mv '+audio.rstrip('/')+' /run/gfx/saved-audio')
    machine.fail(identify)
    machine.succeed('mv /run/gfx/saved-audio '+audio.rstrip('/')+'; cp -r '+audio+' '+pci+'0000:02:00.1')
    machine.fail(identify)
    machine.fail('systemctl start supergfxd')
    machine.succeed('rm -r '+pci+'0000:02:00.1')
    machine.succeed('cp /run/gfx/config /run/gfx/original; sed -i s/AsusMuxDgpu/Integrated/ /run/gfx/config')
    machine.fail('systemctl start supergfxd')
    machine.succeed('mv /run/gfx/original /run/gfx/config')
    start('AsusMuxDgpu')
    arm('Hybrid')
    machine.succeed('rm '+mirror+'; echo 1 >'+mirror)
    machine.fail(call()+'SetMode u 0')
    assert read(mux)=='0'
    machine.succeed('test ! -e /run/tuf-mux/attempted && echo 0 >'+mirror)
    machine.fail(call()+'SetMode u 0')
    assert read(mux)=='1' and read(mirror)=='0'
    interrupted=dict(boot=read(boot_id),source='AsusMuxDgpu',target='Hybrid',stage='attempted')
    assert json.loads(read(journal))==interrupted
    machine.fail(call()+'Mode')
    machine.fail(call()+'SetMode u 0')
    machine.fail('systemctl restart supergfxd')
    unchanged()
    machine.succeed('cp '+mux+' /var/lib/fake-mux')
    machine.reboot()
    machine.wait_for_unit('tuf-controld.service',timeout=45)
    check_boot()
    start('Hybrid')
    arm('AsusMuxDgpu')
    machine.fail(call()+'SetMode u 5')
    assert read(mux)==read(mirror)=='1' and json.loads(read(journal))==interrupted
    unchanged()
  '');
}
