{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "tuf-pci-return";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [
      "-device pci-bridge,id=pair,chassis_nr=1,addr=0x12"
      "-device pci-testdev,bus=pair,addr=0x1.0,multifunction=on"
      "-device pci-testdev,bus=pair,addr=0x1.1"
      "-device pci-bridge,id=neighbor,chassis_nr=2,addr=0x13"
      "-device pci-testdev,bus=neighbor,addr=0x1.0"
    ];
  };
  testScript = ''
    machine.start()
    machine.wait_for_unit('multi-user.target')
    machine.fail('systemctl is-active graphical.target')
    machine.fail('systemctl is-active supergfxd')
    machine.fail('systemctl is-active nvidia-powerd')
    machine.fail('command -v tuf-controld')
    def read(path):
        return machine.succeed('cat '+path).strip()
    def bus(slot):
        bridge='/sys/bus/pci/devices/0000:00:'+slot+'.0'
        assert read(bridge+'/class')=='0x060400'
        number=int(read(bridge+'/secondary_bus_number'))
        assert 0<number<256 and int(read(bridge+'/subordinate_bus_number'))==number
        return bridge, f'0000:{number:02x}'
    first, a=bus('12')
    second, b=bus('13')
    assert a!=b
    def inventory(bridge, domain):
        machine.succeed(f'test -d {bridge}/pci_bus/{domain}')
        names=machine.succeed(f'ls -1 {bridge}/').split()
        return sorted(name for name in names if name.startswith(domain+':'))
    def check(pair, other):
        assert inventory(first,a)==[a+':01.'+str(n) for n in pair]
        assert inventory(second,b)==([b+':01.0'] if other else [])
        for addr in [a+':01.'+str(n) for n in pair]+([b+':01.0'] if other else []):
            path='/sys/bus/pci/devices/'+addr
            assert read(path+'/vendor')=='0x1b36' and read(path+'/device')=='0x0005'
            machine.succeed('test ! -L '+path+'/driver')
    def remove(addr):
        machine.succeed('echo 1 >/sys/bus/pci/devices/'+addr+'/remove')
    def scan(bridge,domain):
        machine.succeed(f'echo 1 >{bridge}/pci_bus/{domain}/rescan')
    check([0,1],True)
    remove(b+':01.0')
    remove(a+':01.1')
    check([0],False)
    scan(first,a)
    check([0,1],False)
    remove(a+':01.1')
    remove(a+':01.0')
    check([],False)
    scan(first,a)
    check([0,1],False)
    scan(second,b)
    check([0,1],True)
    remove(b+':01.0')
    remove(a+':01.1')
    check([0],False)
    machine.succeed(f'echo 1 >{first}/rescan')
    check([0,1],True)
    machine.fail('systemctl is-active supergfxd')
    machine.fail('systemctl is-active nvidia-powerd')
  '';
}
