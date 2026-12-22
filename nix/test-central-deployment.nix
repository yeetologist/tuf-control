{ pkgs, package }:
pkgs.testers.runNixOSTest {
  name = "tuf-central-deployment";
  nodes.central = { lib, ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    users.users.outsider.isNormalUser = true;
    services.upower.enable = true;
    powerManagement.cpuFreqGovernor = lib.mkForce null;
    boot.extraModulePackages = lib.mkForce [];
    boot.kernelModules = lib.mkForce [];
    services.tuf-control = {
      enable = true;
      mode = "managed";
      nativeCooling = true;
      managedCpu = true;
      nativeAccessories = true;
      niriSession = true;
      nvmlProbe = true;
      graphicsSwitch = true;
      recoveryBoot = true;
      users = [ "operator" ];
      inherit package;
    };
    specialisation.tuf-known-good.configuration = {
      services.tuf-control = {
        mode = lib.mkForce "observe";
        nativeCooling = lib.mkForce false;
        managedCpu = lib.mkForce false;
        nativeAccessories = lib.mkForce false;
        niriSession = lib.mkForce false;
        nvmlProbe = lib.mkForce false;
        graphicsSwitch = lib.mkForce false;
        recoveryBoot = lib.mkForce false;
      };
    };
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    import json
    central.start()
    central.wait_for_unit("tuf-controld.service")
    central.wait_until_succeeds("test -S /run/tuf-control/control.sock")
    central.wait_until_succeeds("test -S /run/tuf-control/power.sock")
    central.wait_until_succeeds("test -S /run/tuf-nvml.sock")

    central.succeed("test $(stat -c %a:%G /run/tuf-control/control.sock) = 660:tuf-control")
    central.succeed("test $(stat -c %a:%U /run/tuf-control/power.sock) = 600:root")
    central.succeed("test $(stat -c %a:%U /run/tuf-nvml.sock) = 600:root")
    central.succeed("test ! -e /run/tuf-control.sock")
    central.succeed("test $(stat -c %a:%U /var/lib/tuf-control-central) = 700:root")
    central.succeed("test ! -e /var/lib/tuf-control")

    central.fail("su -s /bin/sh outsider -c 'tufctl status --json'")
    def operator(cmd):
        return "su -s /bin/sh operator -c 'tufctl " + cmd + " --json'"

    masked_units = [
        "asusd.service", "asus-shutdown.service", "tlp.service", "lactd.service",
        "power-profiles-daemon.service", "auto-cpufreq.service", "tuned.service",
        "tuf-restore.service", "tuf-initialize.service",
        "tuf-controld.socket", "tuf-controld@test.service",
    ]
    for unit in masked_units:
        load = central.succeed(f"systemctl show -P LoadState {unit}").strip()
        active = central.succeed(f"systemctl show -P ActiveState {unit}").strip()
        assert load == "masked" and active == "inactive", (unit, load, active)

    for absent in ["tuf-clean-shutdown.service", "tuf-power.timer"]:
        load = central.succeed(f"systemctl show -P LoadState {absent}").strip()
        active = central.succeed(f"systemctl show -P ActiveState {absent}").strip()
        assert load == "not-found" and active == "inactive", (absent, load, active)

    central.succeed("readlink -f /etc/systemd/system/tuf-controld@.service | grep -qx /dev/null")
    for blocked in ["asusd.service", "lactd.service", "tlp.service", "tuned.service", "tuf-restore.service"]:
        central.fail(f"systemctl start {blocked}")

    central.succeed("test -z \"$(find /run/systemd/system -maxdepth 1 -type l 2>/dev/null)\"")
    central.succeed("test ! -e /etc/asusd/asusd.ron && test ! -e /etc/asusd/asusd.ron.before-tuf")
    rules = central.succeed("cat /etc/udev/rules.d/99-local.rules")
    assert "tuf-controld power-event" in rules and 'ENV{CHARGE_LIMIT}=""' in rules, rules
    assert "tuf-power.timer" not in rules, rules
    assert central.succeed("systemctl show -P LoadState tuf-resample.service").strip() == "loaded"
    assert central.succeed("systemctl show -P LoadState supergfxd.service").strip() == "loaded"
    assert central.succeed("systemctl show -P ActiveState supergfxd.service").strip() == "inactive"
    assert central.succeed("systemctl show -P Restart supergfxd.service").strip() == "no"

    status = json.loads(central.succeed(operator("status")))
    assert status["mode"] == "managed", status
    assert not status["supported"], status
    assert not status["battery"]["writable"], status
    caps = json.loads(central.succeed(operator("capabilities")))
    assert caps["mode"] == "managed" and not caps["supported"], caps
    cmap = caps["control_map"]
    assert cmap["charge"]["state"] != "managed", cmap["charge"]
    assert cmap["cooling"]["state"] in ("unmanaged", "unavailable", "unknown"), cmap["cooling"]
    assert cmap["cpu_limits"]["state"] == "unmanaged", cmap["cpu_limits"]
    assert cmap["display"]["state"] == "unmanaged", cmap["display"]
    assert cmap["gpu_tuning"]["state"] == "unmanaged", cmap["gpu_tuning"]
    assert cmap["gpu_switching"]["state"] == "unmanaged", cmap["gpu_switching"]
    central.fail(operator("battery set 80"))

    spec_dir = "/run/current-system/specialisation"
    central.succeed(f"test -d {spec_dir}/tuf-recovery")
    central.succeed(f"test ! -e {spec_dir}/tuf-baseline && test ! -e {spec_dir}/tuf-managed")
    central.succeed(f"grep -q 'tuf_control.recovery=1' {spec_dir}/tuf-recovery/kernel-params")
    central.fail("grep -q 'tuf_control.recovery=1' /proc/cmdline")
    central.succeed(f"test -x {spec_dir}/tuf-recovery/sw/bin/tuf-recover")
    central.succeed(f"test ! -e {spec_dir}/tuf-recovery/sw/bin/tuf-controld")
    central.succeed(f"test ! -e {spec_dir}/tuf-recovery/sw/bin/tuf-control")
    central.succeed(f"readlink -f {spec_dir}/tuf-recovery/etc/systemd/system/tuf-controld.service | grep -qx /dev/null")
    central.succeed(f"readlink -f {spec_dir}/tuf-recovery/etc/systemd/system/default.target | grep -q multi-user.target")

    central.succeed(f"{spec_dir}/tuf-known-good/bin/switch-to-configuration test")
    central.wait_for_unit("tuf-controld.service")
    central.wait_until_succeeds("test -S /run/tuf-control/control.sock")
    rolled = json.loads(central.succeed(operator("status")))
    assert rolled["mode"] == "observe" and not rolled["supported"], rolled
    assert central.succeed("systemctl show -P ActiveState tuf-nvml.socket").strip() == "inactive"
    central.succeed("test ! -e /run/tuf-nvml.sock")
    central.succeed("test ! -e /run/tuf-control.sock")
  '';
}
