{ pkgs, package, backend }:
let
  fake = pkgs.runCommand "supergfx-test-commands" {} ''
    mkdir -p $out/bin
    for name in systemctl modprobe rmmod lsof; do
      ln -s ${pkgs.writeShellScript "record-supergfx-command" ''
        printf '%s %s\n' "''${0##*/}" "$*" >>/run/gfx/commands
      ''} $out/bin/$name
    done
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-supergfx";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "observe"; users = [ "operator" ]; inherit package; };
    users.users.operator.isNormalUser = true;
    services.dbus.packages = [ backend ];
    environment.systemPackages = [ backend ];
    systemd.services.fixture = {
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        set -eu
        mkdir -p /run/gfx/modprobe /run/gfx/sys
        cd /run/gfx/sys
        mkdir -p class/dmi/id devices/platform/asus-nb-wmi bus/pci/devices fs/cgroup
        echo FA507UI >class/dmi/id/board_name
        echo 'ASUSTeK COMPUTER INC.' >class/dmi/id/sys_vendor
        echo FA507UI >class/dmi/id/product_name
        echo 0 >devices/platform/asus-nb-wmi/gpu_mux_mode
        echo 0 >devices/platform/asus-nb-wmi/dgpu_disable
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
        panel=$d/drm/card1/card1-eDP-1
        mkdir -p "$panel"
        echo connected >"$panel/status"
        echo enabled >"$panel/enabled"
        echo 'model name: AMD Ryzen 9 8945H' >/run/gfx/cpuinfo
        echo '{"mode":"AsusMuxDgpu","vfio_enable":false,"vfio_save":false,"always_reboot":false,"no_logind":false,"logout_timeout_s":180,"hotplug_type":"None"}' >/run/gfx/config
      '';
    };
    systemd.services.tuf-controld = {
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      serviceConfig.BindReadOnlyPaths = [ "/run/gfx/sys:/sys" "/run/gfx/cpuinfo:/proc/cpuinfo" ];
    };
    systemd.services.supergfxd = {
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      environment.IS_SERVICE = "1";
      serviceConfig = {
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
    machine.start()
    machine.wait_for_unit('tuf-controld.service')
    status="su -s /bin/sh operator -c 'tufctl gpu status --json'"
    pci='/run/gfx/sys/bus/pci/devices/'
    wmi='/run/gfx/sys/devices/platform/asus-nb-wmi/'
    nv=pci+'0000:01:00.0/'
    audio=pci+'0000:01:00.1/'
    amd=pci+'0000:66:00.0/'
    def read(path):
        return machine.succeed('cat '+path).strip()
    def start(mode):
        machine.succeed('systemctl start supergfxd')
        machine.wait_until_succeeds('test "$(supergfxctl --vendor)" = Nvidia',timeout=10)
        sample=json.loads(machine.succeed(status))
        gfx=sample['supergfxd']
        assert gfx['vendor']=='Nvidia' and gfx['reported']==gfx['configured']==mode,gfx
        assert gfx['pending'] is None and gfx['required']=='Nothing'
        assert sample['active_nvidia']=='0000:01:00.0' and not sample['writable']
        assert not any('dGPU vendor' in reason for p in sample['previews'] for reason in p['blockers'])
        assert read(nv+'power/control')==read(audio+'power/control')=='auto'
        assert read(amd+'power/control')=='on'
        assert read('/run/gfx/sys/bus/pci/rescan')==('1' if mode=='Hybrid' else 'untouched')
        routes=[(a['address'],p['connector']) for a in sample['devices'] for p in a['edp'] or [] if p['enabled']]
        assert routes==([('0000:01:00.0','card1-eDP-1')] if mode=='AsusMuxDgpu' else [('0000:66:00.0','card1-eDP-1')]),routes
    def request(mode,flag):
        out=machine.succeed('supergfxctl --mode '+mode)
        assert 'reboot is required' in out,out
        machine.wait_until_succeeds(f'test "$(cat {wmi}gpu_mux_mode)" = {flag}',timeout=5)
        machine.wait_until_succeeds(f'grep -q "{mode}" /run/gfx/config',timeout=5)
        sample=json.loads(machine.succeed(status))
        assert sample['supergfxd']['configured']==mode and sample['supergfxd']['pending'] is None,sample
        assert sample['asus_graphics']['mux_optimus']==(flag==1)
        assert read(wmi+'dgpu_disable')=='0' and read(amd+'power/control')=='on'
        machine.succeed('systemctl stop supergfxd; echo untouched >/run/gfx/sys/bus/pci/rescan')
    start('AsusMuxDgpu')
    assert read(wmi+'gpu_mux_mode')=='0'
    assert 'systemctl start nvidia-powerd.service' in read('/run/gfx/commands')
    request('Hybrid',1)
    machine.succeed('echo 0x030200 >'+nv+'class; mv '+nv+'drm '+amd+'drm')
    start('Hybrid')
    request('AsusMuxDgpu',0)
    machine.succeed('echo 0x030000 >'+nv+'class; mv '+amd+'drm '+nv+'drm')
    start('AsusMuxDgpu')
    machine.succeed('systemctl stop supergfxd')
    commands=read('/run/gfx/commands').splitlines()
    assert commands.count('systemctl start nvidia-powerd.service')==4,commands
    assert all(c.startswith('modprobe nvidia') or c=='systemctl start nvidia-powerd.service' for c in commands),commands
    machine.succeed('echo untouched >/run/gfx/sys/bus/pci/rescan')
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
    machine.succeed('sha256sum /run/gfx/config /run/gfx/commands >/run/gfx/checkpoint')
    machine.fail('systemctl start supergfxd && sleep 1 && systemctl is-active supergfxd')
    machine.succeed('sha256sum -c /run/gfx/checkpoint; test "$(cat /run/gfx/sys/bus/pci/rescan)" = untouched')
  '';
}
