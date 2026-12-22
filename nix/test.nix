{ pkgs, package }:
let
  adapter = pkgs.runCommand "tuf-test-adapter.aml" { nativeBuildInputs = [ pkgs.acpica-tools ]; } ''
    cat > adapter.asl <<'EOF'
    DefinitionBlock ("", "SSDT", 2, "TUFTST", "ADAPTER", 1) {
        Scope (\_SB) {
            Device (ACAD) {
                Name (_HID, "ACPI0003")
                Method (_PSR, 0) { Return (One) }
            }
        }
    }
    EOF
    iasl adapter.asl
    cp adapter.aml "$out"
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-observation";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    users.users.outsider.isNormalUser = true;
    services.tuf-control = { enable = true; inherit package; users = [ "operator" ]; };
    virtualisation.memorySize = 1024;
  };
  nodes.managed = { ... }: {
    imports = [ ./module.nix ];
    users.users.operator.isNormalUser = true;
    services.tuf-control = { enable = true; inherit package; mode = "managed"; users = [ "operator" ]; };
    virtualisation.memorySize = 1024;
    boot.kernelModules = [ "ac" ];
    virtualisation.qemu.options = [ "-acpitable file=${adapter}" ];
    systemd.tmpfiles.rules = [
      "d /run/fixture/power/ACAD 0755 root root -"
      "f /run/fixture/power/ACAD/type 0644 root root - Mains"
      "f /run/fixture/power/ACAD/online 0644 root root - 1"
      "d /run/fixture/power/BAT9 0755 root root -"
      "f /run/fixture/power/BAT9/type 0644 root root - Battery"
      "f /run/fixture/power/BAT9/present 0644 root root - 1"
      "f /run/fixture/power/BAT9/charge_control_end_threshold 0644 root root - 100"
      "f /run/fixture/cpuinfo 0644 root root - model name: AMD Ryzen 9 8945H"
      "f /run/fixture/product 0644 root root - FA507UI"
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
    import json, shlex
    machine.start()
    machine.wait_for_unit("tuf-controld.service")
    machine.wait_until_succeeds("test -S /run/tuf-control/control.sock")
    machine.succeed("test $(stat -c %a:%G /run/tuf-control/control.sock) = 660:tuf-control")
    machine.fail("su -s /bin/sh outsider -c 'tufctl status --json'")
    def operator(cmd):
        return "su -s /bin/sh operator -c 'tufctl " + cmd + " --json'"
    def run_user(command):
        return "su -s /bin/sh operator -c " + shlex.quote(command)
    scope = "tufctl run --preview-workload compile -- "
    machine.fail(run_user(scope + "touch /tmp/ran"))
    machine.succeed("test ! -e /tmp/ran")
    first = json.loads(machine.succeed(operator("status")))
    assert first["mode"] == "observe" and not first["supported"]
    assert not first["battery"]["writable"]
    rc, output = machine.execute("tuf-recover safe")
    assert rc == 1 and "tuf-recovery specialisation" in output, output
    machine.fail(operator("battery set 80"))
    machine.fail(operator("battery save 80"))
    machine.fail(operator("battery full-once"))
    machine.fail(operator("recover safe"))
    pol = json.loads(machine.succeed(operator("policy status")))
    assert not pol["persisted"] and not pol["writable"] and pol["store"]["revision"] == 0, pol
    plan = json.loads(machine.succeed(operator("policy plan gaming ac")))
    assert plan["workload_id"] == "gaming" and not plan["executable"], plan
    machine.fail(operator("policy restore 0"))
    machine.fail(operator("automation preview pause"))
    machine.succeed("test ! -e /var/lib/tuf-control-central/battery.json")
    machine.succeed("test ! -e /var/lib/tuf-control-central/policy.json")
    machine.succeed("systemctl restart tuf-controld.service")
    machine.wait_until_succeeds(operator("capabilities"))
    machine.succeed("test ! -e /run/tuf-control.sock")
    managed.start(allow_reboot=True)
    managed.wait_for_unit("tuf-controld.service", timeout=40)
    managed.wait_until_succeeds("test -S /run/tuf-control/control.sock", timeout=20)
    attr = "/run/fixture/power/BAT9/charge_control_end_threshold"
    before = json.loads(managed.succeed(operator("battery status")))
    assert before["name"] == "BAT9" and before["writable"], before
    assert before["threshold_percent"] == 100, before
    def preview(command):
        result = json.loads(managed.succeed(operator("automation preview " + command)))
        assert result["preview_only"] and not result["applied"], result
        return result
    def explain():
        return json.loads(managed.succeed(operator("explain")))
    assert explain()["decision"]["reason"] == "disabled"
    managed.fail(scope + "touch /tmp/ran")
    locked = "flock -n /run/tuf-control.lock " + run_user(scope + "touch /tmp/ran")
    assert "transaction or benchmark" in managed.fail(locked+" 2>&1")
    managed.succeed("test ! -e /tmp/ran && test ! -e /var/lib/tuf-bench/active.json")
    assert explain()["command_preview"] is None
    for bad in ["run compile", "run --preview compile", "run --preview-workload missing"]:
        managed.fail(run_user("tufctl " + bad + " -- touch /tmp/ran"))
    assert preview("pin gaming")["decision"] == dict(reason="pinned",workload="gaming")
    managed.fail(run_user(scope + "touch /tmp/ran"))
    managed.succeed("test ! -e /tmp/ran")
    assert preview("pause")["decision"]["reason"] == "pinned"
    assert preview("release")["decision"]["reason"] == "paused"
    assert preview("resume")["decision"]["reason"] == "disabled"
    def scoped(command):
        return run_user(scope + command + " 2>/tmp/scope.err")
    assert managed.succeed(scoped("id -un")).strip() == "operator"
    assert managed.succeed(scoped("echo --json 'a b' '$HOME'")).strip() == "--json a b $HOME"
    inside = json.loads(managed.succeed(scoped("tufctl explain --json")))
    assert inside["decision"] == dict(reason="command",workload="compile") and not inside["applied"]
    assert explain()["command_preview"] is None
    rc, _ = managed.execute(scoped("sh -c 'exit 37'"))
    assert rc == 37, rc
    managed.fail(scoped("/nonexistent/program"))
    assert explain()["decision"]["reason"] == "disabled"
    managed.fail(scoped(scope + "touch /tmp/ran"))
    managed.succeed("test ! -e /tmp/ran")
    kill_wrapper = "kill -KILL $PPID; tufctl explain --json >/tmp/after-kill"
    managed.fail(scoped("sh -c " + shlex.quote(kill_wrapper)))
    managed.wait_until_succeeds("grep disabled /tmp/after-kill",timeout=8)
    assert explain()["command_preview"] is None
    timed = preview("select compile 30")
    assert timed["manual_lifetime"]["until_ms"] == timed["now_ms"] + 1800000
    for bad in ["pin missing", "select compile 0", "select compile 1441", "pause --apply"]:
        managed.fail(operator("automation preview " + bad))
    assert explain()["decision"] == timed["decision"]
    assert json.loads(managed.succeed(operator("status")))["automation"]["decision"] == timed["decision"]
    managed.succeed(f"test $(cat {attr}) = 100 && test ! -e /var/lib/tuf-control-central/policy.json")
    managed.fail(operator("battery set 39"))
    managed.succeed(operator("battery set 80"))
    managed.succeed(f"test $(cat {attr}) = 80")
    managed.succeed("systemctl restart tuf-controld.service")
    managed.wait_until_succeeds(operator("status"), timeout=20)
    previous = json.loads(managed.succeed(operator("battery status")))
    assert previous["previous_percent"] == 100, previous
    assert explain()["decision"]["reason"] == "disabled"
    managed.succeed(operator("battery restore"))
    managed.succeed(f"test $(cat {attr}) = 100")
    managed.fail(operator("battery restore"))
    saved = json.loads(managed.succeed(operator("battery save 80")))
    assert saved["normal_percent"] == 80 and not saved["applied"], saved
    managed.succeed(f"test $(cat {attr}) = 100")
    managed.fail(operator("battery full-once"))
    managed.succeed(operator("battery set 80"))
    managed.succeed(operator("battery full-once 10"))
    managed.succeed(f"test $(cat {attr}) = 100")
    def guest_time():
        return float(managed.succeed("cat /proc/uptime").split()[0])
    started = guest_time()
    managed.succeed("systemctl restart tuf-controld.service")
    managed.wait_until_succeeds(operator("battery status"), timeout=20)
    resumed = json.loads(managed.succeed(operator("battery status")))
    assert resumed["normal_percent"] == 80 and resumed["full_once"]["minutes"] == 10, resumed
    managed.fail(operator("battery save 90"))
    managed.succeed(operator("battery cancel"))
    managed.succeed(f"test $(cat {attr}) = 80")
    managed.succeed(operator("battery full-once"))
    managed.succeed(f"test $(cat {attr}) = 100")
    managed.succeed("test $(stat -c %a /run/tuf-control/power.sock) = 600")
    managed.fail("su -s /bin/sh operator -c 'tuf-controld power-event'")
    managed.succeed("test $(cat /sys/class/power_supply/ACAD/type) = Mains")
    assert explain()["source"] == "ac"
    managed.succeed(f"test $(cat {attr}) = 100")
    trigger = "udevadm trigger --action=change --settle /sys/class/power_supply/ACAD"
    managed.succeed(f"echo 0 > /run/fixture/power/ACAD/online && {trigger}")
    managed.wait_until_succeeds(f"test $(cat {attr}) = 80", timeout=3)
    assert guest_time() - started < 5, "unplug was not verified before the fallback poll"
    managed.wait_until_succeeds(operator("battery status") + " | grep unplugged > /dev/null", timeout=10)
    restored = json.loads(managed.succeed(operator("battery status")))
    assert restored["journal"]["stage"] == "restored" and restored["journal"]["full"]["end"] == "unplugged", restored
    unplugged = explain()
    assert unplugged["source"] == "battery" and unplugged["source_confirmed"], unplugged
    managed.fail(operator("battery full-once"))
    managed.fail(operator("battery restore"))
    managed.succeed(f"echo 1 > /run/fixture/power/ACAD/online && {trigger}")
    managed.wait_until_succeeds(operator("explain") + " | grep -F 'External power not confirmed'", timeout=3)
    returning = explain()
    assert returning["source"] == "ac" and not returning["source_confirmed"] and not returning["applied"], returning
    managed.succeed(f"test $(cat {attr}) = 80")
    managed.succeed(operator("battery full-once 1"))
    managed.succeed(f"test $(cat {attr}) = 100")
    managed.wait_until_succeeds(f"test $(cat {attr}) = 80", timeout=80)
    managed.wait_until_succeeds(operator("battery status") + " | grep expired > /dev/null", timeout=10)
    expired = json.loads(managed.succeed(operator("battery status")))
    assert expired["journal"]["full"]["end"] == "expired" and expired["normal_percent"] == 80, expired
    managed.succeed(operator("battery full-once"))
    boot = managed.succeed("cat /proc/sys/kernel/random/boot_id")
    managed.reboot()
    managed.wait_for_unit("tuf-controld.service", timeout=40)
    managed.wait_until_succeeds(operator("battery status"), timeout=20)
    assert managed.succeed("cat /proc/sys/kernel/random/boot_id") != boot
    previous_boot = json.loads(managed.succeed(operator("battery status")))
    assert previous_boot["normal_percent"] == 80 and previous_boot["expired_session"], previous_boot
    assert "full_once" not in previous_boot, previous_boot
    managed.fail(operator("battery restore"))
    managed.succeed(f"test $(cat {attr}) = 100")
    managed.succeed(operator("battery set 80"))
    managed.succeed(f"test $(cat {attr}) = 80")
    managed.succeed("su -s /bin/sh operator -c 'tufctl defaults' > /tmp/v1.json")
    dry = json.loads(managed.succeed(operator("policy migrate /tmp/v1.json")))
    assert dry["dry_run"] and not dry["saved"], dry
    managed.succeed("test ! -e /var/lib/tuf-control-central/policy.json")
    mig = json.loads(managed.succeed(operator("policy migrate /tmp/v1.json --apply")))
    assert mig["saved"] and not mig["applied"] and mig["backup_saved"], mig
    managed.succeed("test -f /var/lib/tuf-control-central/policy-v1-backup.json")
    exp = json.loads(managed.succeed(operator("policy export gaming")))
    assert "turbo_rust" in exp["presets"]["cooling"], exp
    mplan = json.loads(managed.succeed(operator("policy plan compile")))
    assert mplan["source"] == "ac" and not mplan["executable"], mplan
    store = json.loads(managed.succeed(operator("policy status")))["store"]
    store["permissions"]["automatic_switching"] = True
    store["rules"] = [dict(id="on-ac", workload="compile", priority=40, when=dict(source="ac"))]
    managed.succeed("echo " + shlex.quote(json.dumps(store)) + " >/tmp/store.json")
    managed.succeed(operator("policy save /tmp/store.json"))
    result = explain()
    assert result["decision"] == dict(reason="rule", rule="on-ac", workload="compile"), result
    def adapter_burst(online, last_delay):
        managed.succeed(f"set -e; echo {online} > /run/fixture/power/ACAD/online; tuf-controld power-event; sleep 0.010; tuf-controld power-event; sleep {last_delay}; tuf-controld power-event")
    assert preview("select gaming")["decision"]["reason"] == "manual"
    adapter_burst(0, 0.010)
    managed.wait_until_succeeds(operator("explain") + " | grep source_default", timeout=12)
    battery = explain()
    assert battery["decision"]["workload"] == store["source_defaults"]["battery"]
    assert battery["source_confirmed"] and battery["manual_lifetime"] is None and not battery["applied"], battery
    adapter_burst(1, 0.451)
    managed.wait_until_succeeds(operator("explain") + " | grep confirming_source", timeout=3)
    pending = explain()
    assert pending["source"] == "ac" and not pending["source_confirmed"], pending
    assert pending["snapshot"] is None and pending["coverage"] is None and pending["manual_lifetime"] is None, pending
    assert pending["matches"][0]["id"] == "on-ac" and not pending["applied"]
    managed.wait_until_succeeds(operator("explain") + " | grep -F 'Rule: on-ac'", timeout=12)
    confirmed = explain()
    assert confirmed["source_confirmed"] and confirmed["decision"] == result["decision"] and not confirmed["applied"], confirmed
    assert preview("select gaming")["decision"]["reason"] == "manual"
    managed.succeed("tuf-controld power-event; systemctl start tuf-resample; tuf-controld power-event")
    managed.wait_until_succeeds(operator("explain") + " | grep confirming_source", timeout=3)
    wake = explain()
    assert not wake["source_confirmed"] and wake["manual_lifetime"] is None and wake["snapshot"] is None, wake
    managed.wait_until_succeeds(operator("explain") + " | grep -F 'Rule: on-ac'", timeout=12)
    assert explain()["source_confirmed"] and explain()["decision"] == result["decision"]
    managed.succeed(f"test $(cat {attr}) = 80")
  '';
}
