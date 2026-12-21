{ pkgs, package }:
let
  python = pkgs.python3.withPackages (p: [ p.dbus-next ]);
  writer = pkgs.writeText "charge-writer.py" ''
    import asyncio
    from dbus_next.aio import MessageBus
    from dbus_next import BusType
    async def main():
        bus = await MessageBus(bus_type=BusType.SYSTEM).connect()
        await bus.request_name('xyz.ljones.Asusd')
        await bus.wait_for_disconnect()
    asyncio.run(main())
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-upower";
  nodes.machine = { lib, ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "managed"; inherit package; };
    services.upower.enable = true;
    services.dbus.packages = [ (pkgs.writeTextDir "share/dbus-1/system.d/test-asusd.conf" ''
      <busconfig><policy user="root"><allow own="xyz.ljones.Asusd"/></policy></busconfig>
    '') ];
    systemd.services.fixture-charge-writer.serviceConfig = {
      Type = "dbus";
      BusName = "xyz.ljones.Asusd";
      ExecStart = "${python}/bin/python ${writer}";
    };
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [ "-smbios type=2,product=FA507UI" ];
    boot.kernelModules = [ "test_power" ];
    services.udev.extraRules = lib.mkBefore ''
      SUBSYSTEM=="power_supply", KERNEL=="test_battery", ENV{CHARGE_LIMIT}="75,80", ENV{TUF_TEST_CHARGE}="1"
    '';
    systemd.tmpfiles.rules = [
      "d /run/fixture/power/test_battery 0755 root root -"
      "f /run/fixture/power/test_battery/type 0644 root root - Battery"
      "f /run/fixture/power/test_battery/present 0644 root root - 1"
      "f /run/fixture/power/test_battery/charge_control_end_threshold 0644 root root - 100"
      "f /run/fixture/cpuinfo 0644 root root - model name: AMD Ryzen 9 8945H"
      "f /run/fixture/product 0644 root root - FA507UI"
      "f /run/fixture/types 0644 root root - Standard"
      "d /var/lib/upower 0755 root root -"
      "f /var/lib/upower/charging-threshold-status 0600 root root - 1"
    ];
    systemd.services.upower.serviceConfig.BindReadOnlyPaths = [
      "-/run/fixture/types:/sys/class/power_supply/test_battery/charge_types"
    ];
    systemd.services.tuf-controld.serviceConfig = {
      BindReadOnlyPaths = [
        "/run/fixture/product:/sys/class/dmi/id/product_name"
        "/run/fixture/cpuinfo:/proc/cpuinfo"
      ];
      BindPaths = [ "/run/fixture/power:/sys/class/power_supply" ];
    };
  };
  testScript = ''
    import json
    machine.start()
    machine.wait_for_unit("multi-user.target", timeout=45)
    machine.succeed("test $(cat /sys/class/dmi/id/board_name) = FA507UI")
    props = machine.succeed("udevadm info -q property -p /sys/class/power_supply/test_battery")
    assert "TUF_TEST_CHARGE=1" in props and "CHARGE_LIMIT=" not in props, props
    machine.succeed("systemctl start upower.service")
    machine.wait_for_unit("upower.service", timeout=30)
    path = "/org/freedesktop/UPower/devices/battery_test_battery"
    telemetry = machine.succeed(f"upower -i {path}")
    assert "percentage:" in telemetry and "test_battery" in telemetry, telemetry
    prop = f"busctl get-property org.freedesktop.UPower {path} org.freedesktop.UPower.Device ChargeThresholdSupported"
    assert machine.succeed(prop).strip() == "b false"
    machine.succeed("systemctl restart tuf-controld")
    machine.wait_until_succeeds("tufctl battery status", timeout=10)
    def status():
        return json.loads(machine.succeed("tufctl battery status --json"))
    before = status()
    assert before["upower"]["state"] == "no_control" and before["writable"], before
    assert before["upower"]["saved_enabled"], before
    def ownership():
        return json.loads(machine.succeed("tufctl capabilities --json"))["control_map"]["charge"]["state"]
    assert ownership()=="managed"
    machine.succeed('systemctl start fixture-charge-writer')
    assert 'xyz.ljones.Asusd' in machine.fail('tufctl battery set 80 2>&1')
    assert ownership()=="shared" and not status()["writable"]
    assert status()["upower"]["state"]=="no_control"
    machine.succeed('test ! -e /var/lib/tuf-control-central/battery.json && test $(cat /run/fixture/power/test_battery/charge_control_end_threshold) = 100')
    machine.succeed('systemctl is-active fixture-charge-writer && systemctl stop fixture-charge-writer')
    machine.succeed("tufctl battery set 80")
    machine.succeed("systemctl stop upower.service")
    machine.fail("tufctl battery restore")
    blocked = status()
    assert blocked["owner"] == "unknown" and not blocked["writable"], blocked
    assert ownership()=="unknown"
    machine.succeed("systemctl is-active tuf-controld.service")
    machine.fail("systemctl is-active upower.service")
    machine.succeed("systemctl start upower.service")
    machine.wait_until_succeeds("tufctl battery status | grep -q no_control", timeout=20)
    machine.succeed("tufctl battery restore")
    machine.succeed("test $(cat /run/fixture/power/test_battery/charge_control_end_threshold) = 100")
    machine.succeed("test $(cat /var/lib/upower/charging-threshold-status) = 1")
    rule = "/run/udev/rules.d/99-z-test.rules"
    machine.succeed("mkdir -p /run/udev/rules.d")
    machine.succeed(f"echo 'SUBSYSTEM==\"power_supply\", KERNEL==\"test_battery\", ENV{{CHARGE_LIMIT}}=\"75,80\"' > {rule}")
    machine.succeed("udevadm control --reload && udevadm trigger -s power_supply --settle")
    machine.succeed("systemctl restart upower.service")
    machine.wait_until_succeeds("tufctl battery status --json | grep -q competing", timeout=20)
    assert machine.succeed(prop).strip() == "b true"
    conflict = status()
    assert conflict["owner"] == "shared" and not conflict["writable"], conflict
    assert ownership()=="shared"
    assert conflict["upower"]["end_percent"] == 80, conflict
    machine.fail("tufctl battery set 60")
    machine.succeed("test $(cat /run/fixture/power/test_battery/charge_control_end_threshold) = 100")
  '';
}
