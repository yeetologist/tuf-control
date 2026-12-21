{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "tuf-hda-return";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    environment.systemPackages = [ pkgs.util-linux ];
    users.users.operator.isNormalUser = true;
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
    import json
    machine.start(allow_reboot=True)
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
    fixture='/run/fixture'
    machine.succeed(f'mkdir -p {fixture}/sys/class/dmi/id {fixture}/sys/bus/pci/devices/0000:01:00.1/sound')
    machine.succeed(f'echo FA507UI >{fixture}/sys/class/dmi/id/board_name; echo FA507UI >{fixture}/sys/class/dmi/id/product_name; echo "model name: AMD Ryzen 9 8945H" >{fixture}/cpuinfo')
    audio=fixture+'/sys/bus/pci/devices/0000:01:00.1'
    machine.succeed(f'echo 0x040300 >{audio}/class; echo 0x10de >{audio}/vendor; echo 0x22bd >{audio}/device; ln -s snd_hda_intel {audio}/driver; mkdir {audio}/power; echo suspended >{audio}/power/runtime_status')
    def observe(user=False):
        prefix='runuser -u operator -- ' if user else ""
        command=f'unshare -m --propagation private sh -ec "mount --bind /sys/bus/pci/devices/{target}/sound {audio}/sound; mount --rbind {fixture}/sys /sys; mount --bind {fixture}/cpuinfo /proc/cpuinfo; exec {prefix}tuf-recover inspect"'
        sample=json.loads(machine.succeed(command))
        print("audio client result:",sample["nvidia_audio_clients"])
        assert sample['supported'] and sample['graphics']['nvidia_audio'][0]['runtime']=='suspended'
        endpoints=sample['nvidia_audio_endpoints']
        assert endpoints['playback']==[0] and endpoints['capture']==[],endpoints
        return sample['nvidia_audio_clients']
    assert observe()=='none_observed'
    assert observe(True)=='incomplete'
    machine.succeed(f"(exec 7<{other} && touch /run/peer-held; timeout 30 sh -c 'until test -e /run/release; do sleep .1; done'; exec 7<&-) </dev/null >/run/peer.log 2>&1 &")
    machine.wait_until_succeeds('test -e /run/peer-held',timeout=5)
    assert observe()=='none_observed'
    machine.succeed(f"(exec 8<{node} && touch /run/held; timeout 20 sh -c 'until test -e /run/release; do sleep .1; done'; exec 8<&-) </dev/null >/run/holder.log 2>&1 &")
    machine.wait_until_succeeds('test -e /run/held',timeout=5)
    assert observe()=='in_use'
    machine.succeed(f'(echo {target} >{driver}/unbind && touch /run/detached) </dev/null >/run/detach.log 2>&1 &')
    machine.wait_until_succeeds(f'test ! -e {node}',timeout=5)
    machine.succeed('sleep 1; test ! -e /run/detached && test ! -e /run/release')
    machine.succeed(f'test -c {other} && touch /run/release')
    machine.wait_until_succeeds('test -e /run/detached',timeout=5)
    assert control(peer)==other
    machine.succeed(f'test ! -L /sys/bus/pci/devices/{target}/driver')
    machine.succeed(f'echo {target} >{driver}/bind')
    assert control(target)!=control(peer)
    assert observe()=='none_observed'
    boot=machine.succeed('cat /proc/sys/kernel/random/boot_id').strip()
    machine.succeed(f'echo {target} >{driver}/unbind')
    machine.succeed(f'test ! -L /sys/bus/pci/devices/{target}/driver && test ! -e /sys/bus/pci/devices/{target}/sound')
    assert control(peer)==other
    machine.reboot()
    machine.wait_for_unit('multi-user.target',timeout=60)
    assert machine.succeed('cat /proc/sys/kernel/random/boot_id').strip()!=boot
    machine.fail('systemctl is-active graphical.target')
    machine.fail('systemctl is-active supergfxd')
    machine.fail('systemctl is-active nvidia-powerd')
    assert control(target)!=control(peer)
    for addr in [target,peer]:
        machine.wait_until_succeeds(f'test -f /sys/bus/pci/devices/{addr}/sound/card*/pcmC*D0p/dev',timeout=10)
  '';
}
