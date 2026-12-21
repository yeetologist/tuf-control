{ pkgs, package }:
pkgs.testers.runNixOSTest {
  name = "tuf-accessories";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    users.users.outsider.isNormalUser = true;
    services.tuf-control = {
      enable = true;
      inherit package;
      mode = "managed";
      nativeCooling = true;
      nativeAccessories = true;
      users = [ "operator" ];
    };
    environment.systemPackages = [ pkgs.jq ];
    virtualisation.memorySize = 1024;
    systemd.services.fixture = {
      serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
      script = ''
        root=/run/fixture/sys
        led=devices/platform/asus-nb-wmi/leds/asus::kbd_backlight
        armoury=devices/virtual/firmware-attributes/asus-armoury
        panel=$armoury/attributes/panel_overdrive
        mkdir -p $root/{class/dmi/id,class/leds,class/firmware-attributes,$led,$panel}
        echo 'model name: AMD Ryzen 9 8945H' >/run/fixture/cpuinfo
        cd $root
        echo FA507UI >class/dmi/id/product_name
        echo FA507UI >class/dmi/id/board_name
        ln -s ../../$led class/leds/asus::kbd_backlight
        ln -s ../../$armoury class/firmware-attributes/asus-armoury
        echo 0 >$led/brightness
        echo 3 >$led/max_brightness
        echo '[none] timer' >$led/trigger
        echo 'cmd mode red green blue speed' >$led/kbd_rgb_mode_index
        echo untouched >$led/kbd_rgb_mode
        echo untouched >$led/kbd_rgb_state
        echo 1 >$panel/current_value
        echo enumeration >$panel/type
        echo '0;1' >$panel/possible_values
      '';
    };
    systemd.services.tuf-controld = {
      after = [ "fixture.service" ];
      requires = [ "fixture.service" ];
      serviceConfig = {
        BindReadOnlyPaths = [ "/run/fixture/cpuinfo:/proc/cpuinfo" ];
        BindPaths = [ "/run/fixture/sys:/sys" ];
        ReadWritePaths = [ "/run/fixture/sys" ];
      };
    };
  };
  testScript = ''
    import json, shlex
    machine.start()
    machine.wait_for_unit("tuf-controld.service")
    def cmd(args):
        return "su -s /bin/sh operator -c " + shlex.quote("tufctl accessories " + args + " --json")
    def run(args):
        return json.loads(machine.succeed(cmd(args)))
    led = "/run/fixture/sys/class/leds/asus::kbd_backlight"
    panel = "/run/fixture/sys/class/firmware-attributes/asus-armoury/attributes/panel_overdrive"
    machine.wait_until_succeeds(cmd("status"), timeout=15)
    machine.fail("systemctl start tuf-controld.socket")
    machine.fail("su -s /bin/sh outsider -c 'tufctl accessories brightness 2 --apply'")
    status = run("status")
    assert status["enabled"] and all(status[d]["writable"] for d in ["brightness","overdrive","rgb"]), status
    def roles():
        return json.loads(machine.succeed(cmd("status").replace("accessories status","capabilities")))["control_map"]
    initial=roles()
    assert all(initial[d]["state"]=="manual" for d in ["brightness","overdrive","rgb"])
    assert initial["rgb"]["verification"]=="acknowledgement only"
    for preview in ["brightness 2", "overdrive off", "rgb static '#123456'"]:
        assert not run(preview)["applied"]
    machine.succeed('touch /run/tuf-control.sock')
    assert 'legacy controller socket still present' in machine.fail(cmd('brightness 2 --apply')+' 2>&1')
    machine.succeed('test -f /run/tuf-control.sock && rm /run/tuf-control.sock')
    machine.fail(cmd("brightness 4 --apply"))
    machine.fail(cmd("rgb static '#xx1234' --apply"))
    machine.fail(cmd("brightness restore --apply"))
    machine.succeed(f'test $(cat {led}/brightness) = 0 && test $(cat {led}/kbd_rgb_mode) = untouched && test $(cat {panel}/current_value) = 1')
    machine.succeed("test ! -e /var/lib/tuf-control-central/brightness.json")
    assert run("brightness 2 --apply")["observed"] == 2
    assert not run("brightness 2 --apply")["changed"]
    assert run("overdrive off --apply")["observed"] == 0
    machine.succeed(f'test $(cat {led}/brightness) = 2 && test $(cat {panel}/current_value) = 0')
    machine.succeed("systemctl restart tuf-controld")
    machine.wait_until_succeeds(cmd("status"), timeout=15)
    assert run("brightness restore --apply")["observed"] == 0
    assert run("overdrive restore --apply")["observed"] == 1
    machine.fail(cmd("overdrive restore --apply"))
    receipt = run("rgb breathe '#12abfe' slow --apply")
    assert receipt["command_accepted"] and receipt["observed"] is None and not receipt["verified"] and receipt["visual_confirmation_required"], receipt
    machine.succeed(f'test "$(cat {led}/kbd_rgb_mode)" = "0 1 18 171 254 0" && test $(cat {led}/kbd_rgb_state) = untouched')
    machine.succeed(f'rm {led}/kbd_rgb_mode; systemctl start tuf-resample')
    machine.wait_until_succeeds(cmd("status") + " | jq -e '.rgb.writable == false and (.rgb.error | type == \"string\")'", timeout=10)
    status = run("status")
    assert not status["rgb"]["writable"] and status["brightness"]["writable"] and status["overdrive"]["writable"], status
    lost=roles()
    assert lost["rgb"]["state"]=="unavailable" and lost["brightness"]["state"]=="manual"
    machine.fail(cmd("rgb rainbow-wave fast --apply"))
    machine.succeed(f'test $(cat {led}/brightness) = 0 && test $(cat {panel}/current_value) = 1')
  '';
}
