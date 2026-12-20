{ pkgs, package }:
pkgs.testers.runNixOSTest {
  name = "tuf-legacy-order";
  nodes.machine = { lib, ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "legacy"; inherit package; };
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
    machine.succeed('touch /var/lib/tuf-control/interrupted')
    machine.fail('systemctl start tuf-restore.service')
    machine.succeed('test -e /var/lib/tuf-control/interrupted && test $(wc -l </run/restores) = 2')
    machine.succeed('journalctl -b -u tuf-restore.service -o cat | grep "automatic restore blocked by interrupted transaction"')
  '';
}
