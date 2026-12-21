{ pkgs, package }:
pkgs.testers.runNixOSTest {
  name = "tuf-legacy-order";
  nodes.machine = { lib, ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "legacy"; users = [ "operator" ]; inherit package; };
    users.users.operator.isNormalUser = true;
    environment.systemPackages = [ (pkgs.writeShellScriptBin "supergfxctl" ''
      case "$*" in
        --vendor) cat /run/fixture/vendor ;;
        "-m Hybrid") touch /tmp/mode-request ;;
        *) exit 1 ;;
      esac
    '') ];
    systemd.services."tuf-controld@".serviceConfig.BindReadOnlyPaths = [ "/run/fixture/sys:/sys" ];
    services.asusd.enable = lib.mkForce false;
    services.supergfxd.enable = lib.mkForce false;
    services.lact.enable = lib.mkForce false;
    systemd.services.lactd = {
      wantedBy = [ "multi-user.target" ];
      after = [ "multi-user.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.coreutils}/bin/touch /run/lact-ready";
      };
    };
    systemd.tmpfiles.rules = [
      "f /run/fixture/sys/devices/system/cpu/cpufreq/boost 0444 root root - 1"
      "d /run/fixture/ACAD 0755 root root -"
      "f /run/fixture/ACAD/online 0644 root root - 1"
    ];
    systemd.services.tuf-restore.serviceConfig = {
      BindReadOnlyPaths = [ "/run/fixture:/sys/class/power_supply" ];
      ExecStartPost = pkgs.writeShellScript "record-restore" ''
        set -eu
        test -e /run/lact-ready
        echo completed >>/run/restores
      '';
    };
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    import json
    machine.start()
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit('lactd.service')
    machine.fail('journalctl -b -t systemd -o cat | grep -E "ordering cycle:.*tuf-restore.service"')
    machine.wait_until_succeeds('test -e /run/restores',timeout=10)
    assert machine.succeed('cat /run/restores').splitlines()==['completed']
    machine.succeed('systemctl restart tuf-power.timer')
    machine.wait_until_succeeds('test $(wc -l </run/restores) = 2',timeout=15)
    assert machine.succeed('journalctl -b -u tuf-restore.service -o cat').count('no automatic policy')==2
    machine.succeed('test ! -e /run/tuf-control.active && test ! -e /var/lib/tuf-control/config.json')
    switch='su -s /bin/sh operator -c "tufctl gpu mode Hybrid"'
    machine.succeed('echo AMD >/run/fixture/vendor')
    assert 'supergfxd dGPU vendor does not match NVIDIA' in machine.fail(switch+' 2>&1')
    for value in ['Unknown','ASUS dGPU disabled','Nvidia extra','unrecognized']:
        machine.succeed(f'echo "{value}" >/run/fixture/vendor')
        assert 'supergfxd dGPU vendor not confirmed' in machine.fail(switch+' 2>&1')
    machine.succeed('rm /run/fixture/vendor')
    assert 'supergfxd dGPU vendor not confirmed' in machine.fail(switch+' 2>&1')
    machine.succeed('test ! -e /tmp/mode-request && echo Nvidia >/run/fixture/vendor')
    machine.succeed(switch)
    machine.succeed('test -e /tmp/mode-request')
    marker='/var/lib/tuf-bench/active.json'
    machine.succeed('mkdir -m 700 /var/lib/tuf-bench && echo private >'+marker+' && flock -n /run/tuf-control.lock true')
    machine.fail('systemctl start tuf-restore.service')
    machine.succeed('journalctl -b -u tuf-restore.service -o cat | grep "legacy benchmark"')
    user='su -s /bin/sh operator -c '
    status=json.loads(machine.succeed(user+'"tufctl status --json"'))
    assert status['blocked'] and 'benchmark' in status['benchmark_blocker'] and 'private' not in json.dumps(status)
    for args in ['profile apply balanced', 'recover restore']:
        assert 'legacy benchmark' in machine.fail(user+'"tufctl '+args+'" 2>&1')
    machine.succeed('grep -qx private '+marker+' && test ! -e /var/lib/tuf-control/interrupted && test ! -e /var/lib/tuf-control/config.json && test ! -e /run/tuf-control.active')
    machine.succeed('rm '+marker)
    assert not json.loads(machine.succeed(user+'"tufctl status --json"'))['blocked']
    machine.succeed('touch /var/lib/tuf-control/interrupted')
    machine.fail('systemctl start tuf-restore.service')
    machine.succeed('test -e /var/lib/tuf-control/interrupted && test $(wc -l </run/restores) = 2')
    machine.succeed('journalctl -b -u tuf-restore.service -o cat | grep "automatic restore blocked by interrupted transaction"')
  '';
}
