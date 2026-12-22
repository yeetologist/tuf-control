{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "tuf-recovery";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    users.users.operator.isNormalUser = true;
    virtualisation.memorySize = 1024;
    environment.systemPackages = [ pkgs.util-linux ];
    systemd.tmpfiles.rules = [
      "d /var/lib/tuf-control 0700 root root -"
      "d /var/lib/tuf-control-central 0700 root root -"
      "f /var/lib/tuf-control/config.json 0600 root root - broken"
      "f /var/lib/tuf-control/undervolted 0600 root root - older-boot"
      "f /var/lib/tuf-control/interrupted 0600 root root - unresolved"
      "f /var/lib/tuf-control-central/battery.json 0600 root root - broken"
      "f /var/lib/tuf-control-central/conservation.json 0600 root root - 80"
    ];
  };
  testScript = ''
    import json
    machine.start()
    machine.wait_for_unit("multi-user.target")
    machine.succeed("test ! -e /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock")
    machine.fail("command -v tuf-controld")
    machine.fail("command -v tuf-control")
    machine.fail("systemctl start tuf-controld.service")
    machine.fail("systemctl start tuf-controld.socket")
    machine.fail("su -s /bin/sh operator -c 'tuf-recover safe'")
    machine.fail("tuf-recover safe extra")
    machine.succeed("su -s /bin/sh operator -c 'tuf-recover inspect'")
    machine.succeed("test $(readlink /etc/systemd/system/default.target) = multi-user.target")
    machine.fail("systemctl is-active graphical.target")
    machine.succeed("cd /var/lib; sha256sum tuf-control/* tuf-control-central/* > /run/markers")
    original = json.loads(machine.succeed("tuf-recover inspect"))
    assert original["recovery_boot"] and not original["supported"], original
    rc, output = machine.execute("tuf-recover safe")
    assert rc == 1 and "unsupported laptop" in output, output
    sys = "/run/fixture/sys"
    fans = sys + "/devices/platform/asus-nb-wmi/hwmon/hwmon42"
    boost = sys + "/devices/system/cpu/cpufreq/boost"
    battery = sys + "/class/power_supply/BAT9"
    machine.succeed(f"mkdir -p {sys}/class/dmi/id {sys}/class/hwmon {fans} $(dirname {boost}) {battery}")
    machine.succeed(f"echo FA507UI > {sys}/class/dmi/id/product_name; echo FA507UI > {sys}/class/dmi/id/board_name")
    machine.succeed("echo 'model name: AMD Ryzen 9 8945H' > /run/fixture/cpuinfo")
    machine.succeed(f"ln -s ../../devices/platform/asus-nb-wmi/hwmon/hwmon42 {sys}/class/hwmon/hwmon42")
    machine.succeed(f"echo asus_custom_fan_curve > {fans}/name; echo 1 > {fans}/pwm1_enable; echo 1 > {fans}/pwm2_enable; echo 1 > {boost}")
    machine.succeed(f"echo Battery > {battery}/type; echo 1 > {battery}/present; echo 80 > {battery}/charge_control_end_threshold")
    def fixture(args):
        return f"unshare -m --propagation private sh -ec 'mount --bind /run/fixture/cpuinfo /proc/cpuinfo; mount --bind {sys} /sys; exec tuf-recover {args}'"
    before = json.loads(machine.succeed(fixture("inspect")))
    assert before["supported"] and before["boost"] and before["fans"]["gpu_enabled"], before
    assert before["battery"]["threshold_percent"] == 80, before
    assert before["asus_graphics"] == dict(mux_optimus=None, dgpu_disabled=None)
    assert "error" in before["graphics"]
    wmi = sys + "/devices/platform/asus-nb-wmi"
    gpu = sys + "/bus/pci/devices/0000:01:00.0"
    panel = gpu + "/drm/card1/card1-eDP-1"
    machine.succeed(f"mkdir -p {panel} {gpu}/power; ln -s nvidia {gpu}/driver")
    machine.succeed(f"echo 0x030000 >{gpu}/class; echo 0x10de >{gpu}/vendor; echo 0x2860 >{gpu}/device")
    machine.succeed(f"echo 0 >{wmi}/gpu_mux_mode; echo 0 >{wmi}/dgpu_disable; echo active >{gpu}/power/runtime_status")
    machine.succeed(f"echo connected >{panel}/status; echo enabled >{panel}/enabled")
    def observe():
        return json.loads(machine.succeed(fixture('inspect').replace('exec tuf-recover', 'exec runuser -u operator -- tuf-recover')))
    dedicated = observe()
    assert dedicated['asus_graphics'] == dict(mux_optimus=False, dgpu_disabled=False)
    assert dedicated['graphics']['active_nvidia'] == '0000:01:00.0'
    assert dedicated['graphics']['devices'][0]['edp'] == [dict(connector='card1-eDP-1',status='connected',enabled=True)]
    machine.succeed(f"echo 1 >{wmi}/gpu_mux_mode; echo suspended >{gpu}/power/runtime_status")
    sleeping = observe()
    assert sleeping['asus_graphics'] == dict(mux_optimus=True, dgpu_disabled=False)
    assert sleeping['graphics']['active_nvidia'] is None and sleeping['graphics']['devices'][0]['edp'] is None
    radeon = sys + "/bus/pci/devices/0000:66:00.0"
    internal = radeon + "/drm/card2/card2-eDP-2"
    external = gpu + "/drm/card1/card1-DP-1"
    machine.succeed(f"mkdir -p {internal} {external} {radeon}/power; ln -s amdgpu {radeon}/driver")
    machine.succeed(f"echo 0x030000 >{radeon}/class; echo 0x1002 >{radeon}/vendor; echo 0x1900 >{radeon}/device")
    machine.succeed(f"echo active >{radeon}/power/runtime_status; echo 0x030200 >{gpu}/class")
    machine.succeed(f"cp {panel}/{{status,enabled}} {internal}/; cp {panel}/{{status,enabled}} {external}/")
    machine.succeed(f"echo disconnected >{panel}/status; echo disabled >{panel}/enabled")
    def routes(optimus, adapter, runtime):
        data = observe()
        assert data['supported'] and data['recovery_boot'] and data['asus_graphics'] == dict(mux_optimus=optimus,dgpu_disabled=False),data
        cards = data['graphics']['devices']
        assert [(c['vendor'],c['device'],c['driver'],c['runtime']) for c in cards] == [('10de','2860','nvidia',runtime),('1002','1900','amdgpu','active')],cards
        enabled = [(c['address'], p['connector']) for c in cards for p in c['edp'] or [] if p['enabled'] and p['status']=='connected']
        assert enabled == [adapter],enabled
        if runtime=='active':
            inactive = cards[0 if optimus else 1]['edp']
            name = 'card1-eDP-1' if optimus else 'card2-eDP-2'
            assert inactive == [dict(connector=name,status='disconnected',enabled=False)],inactive
        dp = cards[0]['external']
        assert dp == (None if runtime=='suspended' else [dict(connector='card1-DP-1',status='connected',enabled=True)]),dp
        machine.fail('systemctl is-active supergfxd.service')
    routes(True, ('0000:66:00.0','card2-eDP-2'), 'suspended')
    machine.succeed(f"echo active >{gpu}/power/runtime_status")
    routes(True, ('0000:66:00.0','card2-eDP-2'), 'active')
    machine.succeed(f"echo 0x030000 >{gpu}/class")
    routes(True, ('0000:66:00.0','card2-eDP-2'), 'active')
    machine.succeed(f"echo 0 >{wmi}/gpu_mux_mode; echo connected >{panel}/status; echo enabled >{panel}/enabled")
    machine.succeed(f"echo disconnected >{internal}/status; echo disabled >{internal}/enabled")
    routes(False, ('0000:01:00.0','card1-eDP-1'), 'active')
    audio = sys + "/bus/pci/devices/0000:01:00.1"
    machine.succeed(f"mkdir -p {audio}/power; ln -s snd_hda_intel {audio}/driver; echo 0x040300 >{audio}/class")
    machine.succeed(f"echo 0x10de >{audio}/vendor; echo 0x22bd >{audio}/device; echo suspended >{audio}/power/runtime_status")
    machine.succeed(f"echo 1 >{wmi}/gpu_mux_mode; echo connected >{internal}/status; echo enabled >{internal}/enabled; mv {gpu} /run/display")
    partial = observe()
    assert [c['driver'] for c in partial['graphics']['devices']] == ['amdgpu'],partial
    assert partial['graphics']['nvidia_audio'] == [dict(address='0000:01:00.1', vendor='10de', device='22bd', driver='snd_hda_intel', runtime='suspended')],partial['graphics']
    armoury = sys + '/class/firmware-attributes/asus-armoury/attributes'
    machine.succeed(f'mkdir -p {armoury}/{{gpu_mux_mode,dgpu_disable}}; echo 1 >{armoury}/gpu_mux_mode/current_value; echo 0 >{armoury}/dgpu_disable/current_value')
    assert observe()['dgpu_return']=='incomplete_pci_pair'
    assert partial['graphics']['active_nvidia'] is None and partial['asus_graphics']==sleeping['asus_graphics']
    machine.succeed(f"mv {audio} /run/audio; echo 1 >{wmi}/dgpu_disable")
    absent = observe()
    assert absent['asus_graphics']==dict(mux_optimus=True,dgpu_disabled=True)
    assert absent['graphics']['nvidia_audio']==[] and absent['graphics']['devices']==partial['graphics']['devices']
    assert absent['dgpu_return']=='firmware_conflict',absent
    machine.succeed(f'echo 1 >{armoury}/dgpu_disable/current_value')
    assert observe()['dgpu_return']=='disabled_absent'
    machine.succeed(f'echo 0 >{wmi}/dgpu_disable; echo 0 >{armoury}/dgpu_disable/current_value')
    assert observe()['dgpu_return']=='incomplete_pci_pair'
    machine.succeed(f'mv /run/display {gpu}; mv /run/audio {audio}')
    machine.succeed(f"echo disabled >{panel}/enabled; echo disconnected >{panel}/status")
    routes(True, ('0000:66:00.0','card2-eDP-2'), 'active')
    assert observe()['graphics']['nvidia_audio']==partial['graphics']['nvidia_audio']
    assert observe()['dgpu_return']=='hybrid_bindings_observed'
    assert observe()['nvidia_audio_endpoints'] is None
    card=audio+'/sound/card7'
    machine.succeed(f'mkdir -p {card}/controlC7; echo 7 >{card}/number; echo 116:10 >{card}/controlC7/dev')
    assert observe()['nvidia_audio_endpoints']==dict(playback=[],capture=[])
    for minor,endpoint in enumerate(['9p','7p','8p','3p','0c']):
        machine.succeed(f'mkdir {card}/pcmC7D{endpoint}; echo 116:{minor} >{card}/pcmC7D{endpoint}/dev')
    assert observe()['nvidia_audio_endpoints']==dict(playback=[3,7,8,9],capture=[0])
    machine.succeed(f'mv {card}/pcmC7D3p {card}/pcmC8D3p')
    assert observe()['nvidia_audio_endpoints'] is None
    machine.succeed(f'mv {card}/pcmC8D3p {card}/pcmC7D3p')
    bridge=sys+'/devices/pci0000:00/0000:00:01.1'
    branch=bridge+'/pci_bus/0000:01'
    machine.succeed(f'mkdir -p {branch} {sys}/class/pci_bus; echo untouched >{branch}/rescan')
    machine.succeed(f'ln -s ../../devices/pci0000:00/0000:00:01.1/pci_bus/0000:01 {sys}/class/pci_bus/0000:01')
    machine.succeed(f'ln -s ../../../devices/pci0000:00/0000:00:01.1 {sys}/bus/pci/devices/0000:00:01.1')
    machine.succeed(f'echo 0x060400 >{bridge}/class; echo 0x1022 >{bridge}/vendor; echo 0x14ed >{bridge}/device')
    machine.succeed(f'echo 0x1043 >{bridge}/subsystem_vendor; echo 0x1c23 >{bridge}/subsystem_device')
    machine.succeed(f'echo 1 >{bridge}/secondary_bus_number; echo 1 >{bridge}/subordinate_bus_number')
    assert observe()['dgpu_branch']=='unconfirmed'
    for path in [gpu,audio]:
        name=path.split('/')[-1]
        machine.succeed(f'echo 0x1043 >{path}/subsystem_vendor; echo 0x35a8 >{path}/subsystem_device')
        machine.succeed(f'mv {path} {bridge}/; ln -s ../../../devices/pci0000:00/0000:00:01.1/{name} {path}')
    assert observe()['dgpu_branch']=='pair_observed'
    assert observe()['nvidia_audio_runtime_link'] is None
    link=sys+'/devices/virtual/devlink/pci:0000:01:00.0--pci:0000:01:00.1'
    supplier=audio+'/supplier:pci:0000:01:00.0'
    consumer=gpu+'/consumer:pci:0000:01:00.1'
    def join_link(name, target):
        machine.succeed(f'ln -s /sys/{target.removeprefix(sys+"/")} {name}')
    machine.succeed(f'mkdir -p {link}; echo 1 >{link}/runtime_pm')
    join_link(supplier,link)
    join_link(link+'/supplier',gpu)
    join_link(link+'/consumer',audio)
    assert observe()['nvidia_audio_runtime_link'] is None
    join_link(consumer,link)
    assert observe()['nvidia_audio_runtime_link'] is True
    machine.succeed(f'echo 0 >{link}/runtime_pm')
    assert observe()['nvidia_audio_runtime_link'] is False
    machine.succeed(f'echo 2 >{link}/runtime_pm')
    assert observe()['nvidia_audio_runtime_link'] is None
    machine.succeed(f'echo 1 >{link}/runtime_pm; rm {link}/supplier')
    join_link(link+'/supplier',radeon)
    assert observe()['nvidia_audio_runtime_link'] is None
    machine.succeed(f'rm {link}/supplier')
    join_link(link+'/supplier',gpu)
    machine.succeed(f'echo 2 >{bridge}/subordinate_bus_number')
    assert observe()['nvidia_audio_runtime_link'] is None
    assert observe()['dgpu_branch']=='unconfirmed'
    machine.succeed(f'echo 1 >{bridge}/subordinate_bus_number; echo 0xabcd >{audio}/subsystem_device')
    assert observe()['dgpu_branch']=='unconfirmed'
    machine.succeed(f'echo 0x35a8 >{audio}/subsystem_device; mkdir {bridge}/0000:01:02.0')
    assert observe()['dgpu_branch']=='unconfirmed'
    machine.succeed(f'rmdir {bridge}/0000:01:02.0; rm {audio}; mv {bridge}/0000:01:00.1 /run/missing-audio')
    assert observe()['dgpu_branch']=='display_only'
    assert observe()['nvidia_audio_runtime_link'] is None
    machine.succeed(f'rm {gpu}; mv {bridge}/0000:01:00.0 /run/missing-display')
    assert observe()['dgpu_branch']=='empty_observed'
    machine.succeed(f'mv /run/missing-audio {bridge}/0000:01:00.1; ln -s ../../../devices/pci0000:00/0000:00:01.1/0000:01:00.1 {audio}')
    assert observe()['dgpu_branch']=='audio_only'
    machine.succeed(f'mv /run/missing-display {bridge}/0000:01:00.0; ln -s ../../../devices/pci0000:00/0000:00:01.1/0000:01:00.0 {gpu}')
    assert observe()['dgpu_branch']=='pair_observed'
    machine.succeed(f'test "$(cat {branch}/rescan)" = untouched')
    machine.succeed(f'rm {gpu}/driver')
    assert observe()['dgpu_return']=='bindings_unconfirmed'
    assert observe()['nvidia_audio_runtime_link'] is True
    ac=sys+'/class/power_supply/ACAD'
    dp=radeon+'/drm/card2/card2-DP-3'
    machine.succeed(f'mkdir -p {ac} {dp}; echo 1 >{ac}/online; echo disconnected >{dp}/status; echo disabled >{dp}/enabled')
    def checkpoint(expected):
        sample=json.loads(machine.succeed(fixture('inspect')))
        assert sample['amd_console']==expected,sample
        advice=sample['dgpu_recovery']
        if expected=='empty_flag_clear':
            assert advice['state']=='flag_clear_pair_absent' and not advice['retry_allowed'] and advice['review_required'],sample
            assert advice['fallback']=='supervised_safe_reboot' and 'do not retry' in advice['message'],sample
        else:
            assert advice is None,sample
        machine.succeed(f'test "$(cat {branch}/rescan)" = untouched')
    checkpoint('unconfirmed')
    machine.succeed(f'mv {card}/pcmC7D0c /run/capture')
    checkpoint('pair_observed')
    machine.succeed(f'echo connected >{dp}/status')
    checkpoint('unconfirmed')
    machine.succeed(f'echo disconnected >{dp}/status')
    for firmware in [False,True]:
        checkpoint('pair_observed')
        machine.succeed(f'rm {audio}; mv {bridge}/0000:01:00.1 /run/missing-audio')
        checkpoint('display_only')
        machine.succeed(f'rm {gpu}; mv {bridge}/0000:01:00.0 /run/missing-display')
        checkpoint('empty_flag_clear')
        if firmware:
            for flag,expected in [(1,'empty_flag_set'),(0,'empty_flag_clear')]:
                machine.succeed(f'echo {flag} >{wmi}/dgpu_disable')
                checkpoint('unconfirmed')
                machine.succeed(f'echo {flag} >{armoury}/dgpu_disable/current_value')
                checkpoint(expected)
        machine.succeed(f'mv /run/missing-display {bridge}/0000:01:00.0; ln -s ../../../devices/pci0000:00/0000:00:01.1/0000:01:00.0 {gpu}')
        checkpoint('display_only')
        machine.succeed(f'mv /run/missing-audio {bridge}/0000:01:00.1; ln -s ../../../devices/pci0000:00/0000:00:01.1/0000:01:00.1 {audio}')
        machine.succeed(f'echo 0 >{link}/runtime_pm')
        checkpoint('unconfirmed')
        machine.succeed(f'echo 1 >{link}/runtime_pm')
        checkpoint('pair_observed')
    machine.succeed(f'ln -s nvidia {gpu}/driver')
    checkpoint('unconfirmed')
    assert observe()['dgpu_return']=='hybrid_bindings_observed'
    machine.succeed(f'echo disabled >{internal}/enabled')
    assert observe()['dgpu_return']=='amd_panel_unconfirmed'
    machine.succeed(f'echo enabled >{internal}/enabled; rm {armoury}/dgpu_disable/current_value')
    assert observe()['dgpu_return']=='firmware_unavailable'
    machine.succeed(f"echo suspended >{gpu}/power/runtime_status")
    machine.succeed(f"rm {gpu}/class")
    incomplete = observe()
    assert 'error' in incomplete['graphics'] and incomplete['asus_graphics']==sleeping['asus_graphics']
    machine.succeed(f"sha256sum {wmi}/gpu_mux_mode {wmi}/dgpu_disable {gpu}/power/runtime_status >/run/graphics-before")
    machine.succeed("touch /run/tuf-control.sock")
    rc, output = machine.execute(fixture("safe"))
    assert rc == 1 and "socket still present" in output, output
    machine.succeed("rm /run/tuf-control.sock")
    rc, output = machine.execute("flock /run/tuf-control.lock " + fixture("safe"))
    assert rc == 1 and "busy" in output, output
    machine.succeed(f"test $(cat {boost}) = 1 && test $(cat {fans}/pwm1_enable) = 1")
    rc, output = machine.execute(fixture("safe"))
    assert rc == 2, output
    report = json.loads(output)
    assert report["outcome"] == "recovery_incomplete" and report["boost"]["verified"], report
    assert report["custom_curves"]["verified"] and "gpu_tuning" in report["unverified"], report
    machine.succeed(f"test $(cat {boost}) = 0 && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    machine.succeed(f"echo 1 > {boost}; rm {fans}/pwm2_enable")
    rc, output = machine.execute(fixture("safe"))
    report = json.loads(output)
    assert rc == 2 and not report["custom_curves"]["verified"] and report["boost"]["verified"], report
    machine.succeed(f"test $(cat {boost}) = 0 && test $(cat {battery}/charge_control_end_threshold) = 80")
    machine.succeed("sha256sum -c /run/graphics-before")
    machine.fail("systemctl start supergfxd.service")
    machine.fail("systemctl start nvidia-powerd.service")
    machine.succeed("cd /var/lib; sha256sum -c /run/markers; test $(cat tuf-control/undervolted) = older-boot")
  '';
}
