{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "tuf-hda-return";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [
      "-audiodev none,id=silent"
      "-device intel-hda,id=target,addr=0x12"
      "-device hda-output,bus=target.0,audiodev=silent"
      "-device intel-hda,id=peer,addr=0x13"
      "-device hda-output,bus=peer.0,audiodev=silent"
    ];
  };
  testScript = ''
    machine.start()
    machine.wait_for_unit('multi-user.target')
    machine.fail('systemctl is-active graphical.target')
    machine.fail('systemctl is-active supergfxd')
    machine.fail('systemctl is-active nvidia-powerd')
    driver='/sys/bus/pci/drivers/snd_hda_intel'
    target='0000:00:12.0'
    peer='0000:00:13.0'
    def control(addr):
        pci='/sys/bus/pci/devices/'+addr
        assert machine.succeed(f'cat {pci}/vendor {pci}/device {pci}/class').split()==['0x8086','0x2668','0x040300']
        machine.wait_until_succeeds(f'test "$(readlink -e {pci}/driver)" = {driver}',timeout=10)
        machine.wait_until_succeeds(f'test -f {pci}/sound/card*/controlC*/dev',timeout=10)
        name=machine.succeed(f'basename {pci}/sound/card*/controlC*').strip()
        assert name.startswith('controlC') and name[8:].isdigit()
        machine.succeed('test -c /dev/snd/'+name)
        return '/dev/snd/'+name
    node=control(target)
    other=control(peer)
    assert node!=other
    machine.succeed(f"(exec 8<{node} && touch /run/held; timeout 20 sh -c 'until test -e /run/release; do sleep .1; done'; exec 8<&-) </dev/null >/run/holder.log 2>&1 &")
    machine.wait_until_succeeds('test -e /run/held',timeout=5)
    machine.succeed(f'(echo {target} >{driver}/unbind && touch /run/detached) </dev/null >/run/detach.log 2>&1 &')
    machine.wait_until_succeeds(f'test ! -e {node}',timeout=5)
    machine.succeed('sleep 1; test ! -e /run/detached && test ! -e /run/release')
    machine.succeed(f'test -c {other} && touch /run/release')
    machine.wait_until_succeeds('test -e /run/detached',timeout=5)
    assert control(peer)==other
    machine.succeed(f'test ! -L /sys/bus/pci/devices/{target}/driver')
    machine.succeed(f'echo {target} >{driver}/bind')
    assert control(target)!=control(peer)
  '';
}
