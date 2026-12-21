{ pkgs, package }:
pkgs.testers.runNixOSTest {
  name = "tuf-cooling";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ./test-asusd-owner.nix ];
    users.users.operator.isNormalUser = true;
    services.tuf-control = { enable = true; inherit package; mode = "managed"; nativeCooling = true; users = [ "operator" ]; };
    virtualisation.memorySize = 1024;
    systemd.services.fixture = {
      serviceConfig.Type = "oneshot";
      serviceConfig.RemainAfterExit = true;
      script = ''
        root=/run/fixture/sys
        hw=devices/platform/asus-nb-wmi/hwmon/hwmon5
        mkdir -p $root/{class/dmi/id,class/hwmon,class/power_supply/ACAD,firmware/acpi,$hw}
        echo 'model name: AMD Ryzen 9 8945H' >/run/fixture/cpuinfo
        cd $root
        echo FA507UI >class/dmi/id/product_name
        echo FA507UI >class/dmi/id/board_name
        echo 1 >class/power_supply/ACAD/online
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
    import json
    machine.start()
    machine.wait_for_unit("tuf-controld.service")
    def op(cmd):
        return "su -s /bin/sh operator -c 'tufctl cooling " + cmd + " --json'"
    machine.wait_until_succeeds(op("status"), timeout=20)
    status = json.loads(machine.succeed(op("status")))
    assert status["writable"] and status["cpu_rpm"] is None, status
    machine.fail("systemctl start asusd.service")
    machine.succeed("systemd-run --unit=tuf-clean-shutdown --remain-after-exit --service-type=oneshot /run/current-system/sw/bin/true")
    machine.succeed("systemctl is-active tuf-clean-shutdown && test $(systemctl show -P SubState tuf-clean-shutdown) = exited")
    assert 'competing power service' in machine.fail(op('workload gaming --apply')+' 2>&1')
    machine.succeed('test ! -e /var/lib/tuf-control-central/cooling.json && test $(cat /run/fixture/sys/firmware/acpi/platform_profile) = balanced')
    machine.succeed('systemctl is-active tuf-clean-shutdown && systemctl stop tuf-clean-shutdown')
    machine.succeed('systemctl start fixture-asusd-owner')
    assert 'xyz.ljones.Asusd' in machine.fail(op('workload gaming --apply')+' 2>&1')
    machine.succeed('test ! -e /var/lib/tuf-control-central/cooling.json && test $(cat /run/fixture/sys/firmware/acpi/platform_profile) = balanced')
    machine.succeed('systemctl is-active fixture-asusd-owner && systemctl stop fixture-asusd-owner')
    machine.succeed(op("workload gaming"))
    machine.succeed("test ! -e /var/lib/tuf-control-central/cooling.json")
    result = json.loads(machine.succeed(op("workload gaming --apply")))
    assert result["cooling_verified"] and not result["workload_applied"], result
    fans = "/run/fixture/sys/class/hwmon/hwmon5"
    profile = "/run/fixture/sys/firmware/acpi/platform_profile"
    machine.succeed(f"test $(cat {profile}) = performance && test $(cat {fans}/pwm1_auto_point1_pwm) = 6 && test $(cat {fans}/pwm2_auto_point1_pwm) = 3")
    machine.succeed(f"test $(cat {fans}/pwm1_enable) = 1 && test $(cat {fans}/pwm2_enable) = 1")
    machine.succeed("systemctl restart tuf-controld")
    machine.wait_until_succeeds(op("status"), timeout=20)
    machine.succeed(op("factory balanced --apply"))
    machine.succeed(f"test $(cat {profile}) = balanced && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    machine.succeed(f"test $(cat {fans}/pwm1_auto_point1_pwm) = 0 && test $(cat {fans}/pwm2_auto_point8_temp) = 0")
    journal = "/var/lib/tuf-control-central/cooling.json"
    machine.succeed("systemctl stop tuf-controld")
    legacy = json.loads(machine.succeed(f"cat {journal}"))
    del legacy["parent_inode"]
    legacy["identity"][0] += 1
    machine.succeed(f"echo '{json.dumps(legacy)}' > {journal}; systemctl start tuf-controld")
    machine.wait_until_succeeds(op("status") + " | grep factory_review", timeout=10)
    machine.fail(op("factory quiet --apply"))
    machine.succeed(op("revalidate"))
    assert not json.loads(machine.succeed(op("status")))["writable"]
    review = json.loads(machine.succeed(op("revalidate --apply")))
    assert review["revalidated"] and not review["hardware_changed"], review
    machine.succeed(f"test $(cat {profile}) = balanced && test $(cat {fans}/pwm1_enable) = 2 && test $(cat {fans}/pwm2_enable) = 2")
    machine.succeed(f"echo quiet > {profile}; systemctl start tuf-resample")
    machine.wait_until_succeeds(op("status") + " | grep drifted", timeout=10)
    machine.fail(op("factory balanced --apply"))
    machine.fail(op("revalidate --apply"))
    machine.succeed(f"test $(cat {profile}) = quiet")
  '';
}
