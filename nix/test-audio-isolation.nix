{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "tuf-audio-isolation";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ./recovery-audio-isolation.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    services.pipewire = { enable = true; pulse.enable = true; wireplumber.enable = true; };
    users.users.operator = { isNormalUser = true; uid = 1000; };
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    machine.start()
    machine.wait_for_unit('multi-user.target')
    machine.fail('systemctl is-active graphical.target')
    machine.succeed('loginctl enable-linger operator')
    machine.wait_for_unit('user@1000.service')
    user='systemctl --user --machine=operator@.host '
    machine.wait_until_succeeds(user+'is-active sockets.target',timeout=15)
    for command in [user, 'systemctl ']:
        for unit in ['pipewire.socket','pipewire-pulse.socket','pipewire.service','pipewire-pulse.service','wireplumber.service','wireplumber@main.service','pipewire-session-manager.service','pulseaudio.service','pulseaudio.socket']:
            status=machine.succeed(command+'show -p LoadState,ActiveState,Job '+unit)
            assert set(status.splitlines())=={'LoadState=masked','ActiveState=inactive','Job='},(unit,status)
            machine.fail(command+'start '+unit)
    machine.succeed('test ! -S /run/user/1000/pipewire-0 && test ! -S /run/user/1000/pulse/native')
  '';
}
