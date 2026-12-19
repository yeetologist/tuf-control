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
    machine.succeed("cd /var/lib; sha256sum -c /run/markers; test $(cat tuf-control/undervolted) = older-boot")
  '';
}
