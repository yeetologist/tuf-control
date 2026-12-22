{ pkgs, package }:
let
  adapter = pkgs.runCommand "tuf-managed-acceptance-adapter.aml" { nativeBuildInputs = [ pkgs.acpica-tools ]; } ''
    cat > adapter.asl <<'ASL'
    DefinitionBlock ("", "SSDT", 2, "TUFTST", "ADAPTER", 1) {
        Scope (\_SB) {
            Device (ACAD) {
                Name (_HID, "ACPI0003")
                Method (_PSR, 0) { Return (One) }
            }
        }
    }
    ASL
    iasl adapter.asl
    cp adapter.aml "$out"
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-managed-acceptance";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    users.users.outsider.isNormalUser = true;
    services.tuf-control = {
      enable = true;
      inherit package;
      mode = "managed";
      nativeCooling = true;
      users = [ "operator" ];
    };
    virtualisation.memorySize = 1024;
    boot.kernelModules = [ "ac" ];
    virtualisation.qemu.options = [ "-acpitable file=${adapter}" ];
    systemd.services.fixture = {
      serviceConfig.Type = "oneshot";
      serviceConfig.RemainAfterExit = true;
      script = ''
        root=/run/fixture/sys
        hw=devices/platform/asus-nb-wmi/hwmon/hwmon5
        mkdir -p $root/{class/dmi/id,class/hwmon,class/power_supply/ACAD,class/power_supply/BAT9,firmware/acpi,$hw}
        echo 'model name: AMD Ryzen 9 8945H' >/run/fixture/cpuinfo
        cd $root
        echo FA507UI >class/dmi/id/product_name
        echo FA507UI >class/dmi/id/board_name
        echo Mains >class/power_supply/ACAD/type
        echo 1 >class/power_supply/ACAD/online
        echo Battery >class/power_supply/BAT9/type
        echo 1 >class/power_supply/BAT9/present
        echo 80 >class/power_supply/BAT9/charge_control_end_threshold
        echo balanced >firmware/acpi/platform_profile
        echo quiet balanced performance >firmware/acpi/platform_profile_choices
        ln -s ../../$hw class/hwmon/hwmon5
        echo asus_custom_fan_curve >$hw/name
        for n in 1 2; do
          echo 2 >$hw/pwm''${n}_enable
          for i in {1..8}; do
            echo 0 >$hw/pwm''${n}_auto_point''${i}_temp
            echo 0 >$hw/pwm''${n}_auto_point''${i}_pwm
          done
        done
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
    machine.start(allow_reboot=True)
    machine.wait_for_unit("tuf-controld.service", timeout=40)
    machine.wait_until_succeeds("test -S /run/tuf-control/control.sock", timeout=20)
    machine.succeed("test $(stat -c %a:%G /run/tuf-control/control.sock) = 660:tuf-control")
    machine.succeed("test $(stat -c %a /run/tuf-control/power.sock) = 600")
    machine.fail("su -s /bin/sh outsider -c 'tufctl status --json'")
    machine.fail("su -s /bin/sh operator -c 'tuf-controld power-event'")
    machine.fail("su -s /bin/sh operator -c 'tuf-controld resume-event'")
    machine.succeed("test $(cat /sys/class/power_supply/ACAD/type) = Mains")
    machine.fail("systemctl start asusd.service")
    def op(cmd):
        return "su -s /bin/sh operator -c " + shlex.quote("tufctl " + cmd + " --json")
    def j(cmd):
        return json.loads(machine.succeed(op(cmd)))
    profile = "/run/fixture/sys/firmware/acpi/platform_profile"
    fans = "/run/fixture/sys/class/hwmon/hwmon5"
    acad = "/run/fixture/sys/class/power_supply/ACAD/online"
    bat = "/run/fixture/sys/class/power_supply/BAT9/charge_control_end_threshold"
    journal = "/var/lib/tuf-control-central/cooling.json"
    trigger = "udevadm trigger --action=change --settle /sys/class/power_supply/ACAD"
    machine.wait_until_succeeds(op("status"), timeout=20)
    st = j("status")
    assert st["mode"] == "managed" and st["supported"], st
    assert st["cooling"]["owner"] == "tuf-control" and st["cooling"]["writable"], st
    assert st["battery"]["writable"] and st["battery"]["threshold_percent"] == 80, st
    ex = j("explain")
    assert ex["decision"]["reason"] == "disabled" and ex["source"] == "ac" and ex["source_confirmed"], ex
    assert ex.get("workload_restore") is None, ex
    machine.succeed(f"test ! -e {journal} && test ! -e /var/lib/tuf-control-central/policy.json")
    j("battery save 80")
    store = j("policy status")["store"]
    store["workloads"]["desk"] = dict(
        name="Desk",
        required=["platform", "cooling"],
        base=dict(
            platform=dict(mode="set", value="quiet"),
            cooling=dict(mode="factory"),
            cpu=dict(mode="unmanaged"),
            gpu=dict(mode="unmanaged"),
            display_hz=dict(mode="unmanaged"),
        ),
    )
    machine.succeed("echo " + shlex.quote(json.dumps(store)) + " >/run/desk-policy.json")
    rev = j("policy save /run/desk-policy.json")["revision"]
    machine.succeed(f"grep -qx balanced {profile} && test ! -e {journal}")
    activate = f"workload activate desk {rev}"
    apply_cmd = activate + " --apply"
    machine.fail(op(apply_cmd))
    sel = j("automation preview select desk")
    assert sel["coverage"]["activation_available"] and not sel["applied"], sel
    prop = j(activate)
    assert not prop["applied"] and prop["preview"] == sel["manual_activation"], prop
    machine.succeed(f"grep -qx balanced {profile} && test ! -e {journal}")
    assert "revision changed" in machine.fail(op(f"workload activate desk {rev + 1} --apply") + " 2>&1")
    machine.fail(op(f"workload activate balanced {rev} --apply"))
    machine.fail("flock -n /run/tuf-control.lock " + op(apply_cmd))
    j("battery full-once")
    machine.succeed(f"test $(cat {bat}) = 100")
    assert "One-time full charge" in machine.fail(op(apply_cmd) + " 2>&1")
    j("battery cancel")
    machine.succeed(f"test $(cat {bat}) = 80")
    before_factory = j("cooling status")["observed"]
    receipt = j(apply_cmd)
    assert receipt["workload_applied"] and receipt["cooling_verified"] and receipt["changed"], receipt
    assert receipt["workload"] == "desk" and receipt["revision"] == rev and not receipt["automatic_restore"], receipt
    rid = receipt["restore_id"]
    machine.succeed(f"grep -qx quiet {profile} && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    dup = j(apply_cmd)
    assert dup["workload_applied"] and not dup["changed"], dup
    assert j("explain")["workload_restore"]["id"] == rid
    j("automation preview release")
    assert j("explain")["decision"]["reason"] == "disabled"
    assert j("explain")["workload_restore"]["id"] == rid
    machine.succeed(f"grep -qx quiet {profile}")
    machine.fail(op(apply_cmd))
    machine.fail(op("workload restore stale-id --apply"))
    undo = f"workload restore {rid}"
    preview_undo = j(undo)
    assert not preview_undo["applied"] and preview_undo["preview"]["restore"] == before_factory, preview_undo
    machine.succeed(f"grep -qx quiet {profile}")
    restored = j(undo + " --apply")
    assert restored["workload_restored"] and restored["changed"] and restored["observed"] == before_factory, restored
    machine.succeed(f"grep -qx balanced {profile} && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    machine.fail(op(undo + " --apply"))
    assert j("explain").get("workload_restore") is None
    j("cooling workload gaming --apply")
    before_custom = j("cooling status")["observed"]
    assert before_custom["profile"] == "performance" and before_custom["cpu"]["enabled"] and before_custom["gpu"]["enabled"], before_custom
    j("automation preview select desk")
    custom_receipt = j(apply_cmd)
    custom_rid = custom_receipt["restore_id"]
    machine.succeed(f"grep -qx quiet {profile} && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    custom_restored = j(f"workload restore {custom_rid} --apply")
    assert custom_restored["workload_restored"] and custom_restored["observed"] == before_custom, custom_restored
    machine.succeed(f"grep -qx performance {profile} && test $(cat {fans}/pwm1_enable) = 1 && test $(cat {fans}/pwm2_enable) = 1")
    machine.fail(op(f"workload restore {custom_rid} --apply"))
    j("cooling factory balanced --apply")
    j("automation preview select desk")
    loss_rid = j(apply_cmd)["restore_id"]
    machine.succeed(f"echo 0 > {acad} && {trigger}")
    machine.wait_until_succeeds(op("explain") + " | grep -F '\"source\": \"battery\"'", timeout=4)
    on_bat = j("explain")
    assert on_bat["source"] == "battery" and on_bat["source_confirmed"], on_bat
    assert on_bat.get("manual_lifetime") is None and on_bat.get("workload_restore") is None and not on_bat["applied"], on_bat
    machine.succeed(f"grep -qx quiet {profile} && test $(cat {bat}) = 80")
    machine.fail(op(apply_cmd))
    machine.fail(op(f"workload restore {loss_rid} --apply"))
    machine.succeed(f"echo 1 > {acad} && {trigger}")
    machine.wait_until_succeeds(op("explain") + " | grep -F 'External power not confirmed'", timeout=4)
    returning = j("explain")
    assert returning["source"] == "ac" and not returning["source_confirmed"] and returning.get("workload_restore") is None, returning
    unconf = j("automation preview select desk")
    assert not unconf["coverage"]["activation_available"] and "confirming" in unconf["coverage"]["activation_blocker"], unconf
    machine.fail(op(apply_cmd))
    machine.wait_until_succeeds(op("explain") + " | grep -F '\"source_confirmed\": true'", timeout=12)
    confirmed = j("explain")
    assert confirmed["source"] == "ac" and confirmed["source_confirmed"] and not confirmed["applied"], confirmed
    assert confirmed.get("workload_restore") is None, confirmed
    machine.fail(op(f"workload restore {loss_rid} --apply"))
    j("cooling factory balanced --apply")
    j("automation preview select desk")
    wake_rid = j(apply_cmd)["restore_id"]
    machine.succeed("systemctl start tuf-resample.service")
    machine.wait_until_succeeds(op("explain") + " | grep -F '\"source_confirmed\": false'", timeout=4)
    woke = j("explain")
    assert woke["source"] == "ac" and not woke["source_confirmed"], woke
    assert woke.get("manual_lifetime") is None and woke.get("workload_restore") is None and not woke["applied"], woke
    machine.succeed(f"grep -qx quiet {profile}")
    machine.fail(op(apply_cmd))
    machine.fail(op(f"workload restore {wake_rid} --apply"))
    machine.wait_until_succeeds(op("explain") + " | grep -F '\"source_confirmed\": true'", timeout=12)
    assert j("explain").get("workload_restore") is None and not j("explain")["applied"]
    machine.fail(op(f"workload restore {wake_rid} --apply"))
    j("cooling factory balanced --apply")
    j("automation preview select desk")
    restart_rid = j(apply_cmd)["restore_id"]
    machine.succeed("systemctl restart tuf-controld.service")
    machine.wait_until_succeeds(op("explain"), timeout=20)
    after_restart = j("explain")
    assert after_restart["decision"]["reason"] == "disabled" and after_restart.get("workload_restore") is None, after_restart
    assert not after_restart["applied"], after_restart
    machine.succeed(f"grep -qx quiet {profile}")
    machine.fail(op(f"workload restore {restart_rid} --apply"))
    machine.fail(op(apply_cmd))
    cs = j("cooling status")
    assert cs["writable"] and cs["observed"]["profile"] == "quiet" and cs["journal"]["stage"] == "verified", cs
    j("cooling factory balanced --apply")
    j("automation preview select desk")
    reboot_rid = j(apply_cmd)["restore_id"]
    boot_before = machine.succeed("cat /proc/sys/kernel/random/boot_id").strip()
    machine.reboot()
    machine.wait_for_unit("tuf-controld.service", timeout=40)
    machine.wait_until_succeeds(op("explain"), timeout=20)
    boot_after = machine.succeed("cat /proc/sys/kernel/random/boot_id").strip()
    assert boot_after != boot_before
    machine.succeed(f"grep -qx balanced {profile} && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    after_boot = j("explain")
    assert after_boot["decision"]["reason"] == "disabled" and after_boot["source"] == "ac" and after_boot["source_confirmed"], after_boot
    assert after_boot.get("workload_restore") is None and not after_boot["applied"], after_boot
    pol = j("policy status")
    assert pol["persisted"] and pol["store"]["revision"] == rev and "desk" in pol["store"]["workloads"], pol
    machine.fail(op(f"workload restore {reboot_rid} --apply"))
    machine.fail(op(apply_cmd))
    j("automation preview select desk")
    post_boot_rid = j(apply_cmd)["restore_id"]
    machine.succeed(f"grep -qx quiet {profile}")
    j(f"workload restore {post_boot_rid} --apply")
    machine.succeed(f"grep -qx balanced {profile}")
    assert json.loads(machine.succeed(f"cat {journal}"))["boot"] == boot_after
    machine.succeed("systemctl stop tuf-controld.service")
    broken = json.loads(machine.succeed(f"cat {journal}"))
    broken["stage"] = "pending"
    machine.succeed("echo " + shlex.quote(json.dumps(broken)) + f" > {journal}")
    machine.succeed("systemctl start tuf-controld.service")
    machine.wait_until_succeeds(op("cooling status"), timeout=20)
    broken_cs = j("cooling status")
    assert not broken_cs["writable"] and broken_cs["journal"]["stage"] == "pending", broken_cs
    broken_ex = j("explain")
    assert broken_ex["decision"]["reason"] == "recovery" and broken_ex.get("session_blocker") is not None, broken_ex
    machine.fail(op(apply_cmd))
    machine.fail(op("cooling factory quiet --apply"))
    machine.succeed(f"grep -qx balanced {profile}")
    assert json.loads(machine.succeed(f"cat {journal}"))["stage"] == "pending"
  '';
}
