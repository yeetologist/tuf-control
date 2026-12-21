{ pkgs }:
let
  guest = (pkgs.callPackage ./recovery-package.nix {}).overrideAttrs (old: {
    pname = "tuf-pci-guest";
    cargoBuildFlags = old.cargoBuildFlags ++ [ "--features" "guest-pci" "--bin" "tuf-pci-guest" ];
    cargoTestFlags = old.cargoTestFlags ++ [ "--features" "guest-pci" ];
  });
  node = shared: { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    boot.kernelParams = [ "tuf_control.pci_fixture=1" ];
    users.users.operator.isNormalUser = true;
    environment.systemPackages = [ pkgs.util-linux ];
    systemd.tmpfiles.rules = [
      "d /run/tuf-pci-guest 0700 root root -"
      "d /var/lib/tuf-pci-guest 0700 root root -"
    ];
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [
      "-device pci-bridge,id=pair,chassis_nr=1,addr=0x12"
      "-device virtio-rng-pci,bus=pair,addr=0x1.0,multifunction=on"
      "-device virtio-rng-pci,bus=pair,addr=0x1.1"
      "-device pci-bridge,id=neighbor,chassis_nr=2,addr=0x13"
      "-device pci-testdev,bus=neighbor,addr=0x1.0"
    ] ++ pkgs.lib.optional shared "-device pci-testdev,bus=pair,addr=0x2.0";
  };
in pkgs.testers.runNixOSTest {
  name = "tuf-guarded-pci";
  nodes = { isolated = node false; shared = node true; };
  testScript = ''
    action='${guest}/bin/tuf-pci-guest'
    bridge='/sys/devices/pci0000:00/0000:00:12.0'
    bus=bridge+'/pci_bus/0000:01'
    first=bridge+'/0000:01:01.0'
    second=bridge+'/0000:01:01.1'
    neighbor='/sys/bus/pci/devices/0000:02:01.0'
    baseline='/run/tuf-pci-guest/baseline'
    permit='/run/tuf-pci-guest/permit'
    claimed='/run/tuf-pci-guest/claimed'
    journal='/var/lib/tuf-pci-guest/unresolved'
    def read(m,path):
        return m.succeed('cat '+path).strip()
    def boot(m):
        m.wait_for_unit('multi-user.target',timeout=60)
        for name in ['supergfxd','nvidia-powerd','tuf-controld','graphical.target']:
            m.fail('systemctl is-active '+name)
        m.fail('command -v tuf-pci-guest')
        assert read(m,bridge+'/vendor')=='0x1b36' and read(m,bridge+'/device')=='0x0001'
        for path in [first,second]:
            assert read(m,path+'/vendor')=='0x1af4' and read(m,path+'/device')=='0x1005'
            m.succeed(f'test "$(basename $(readlink {path}/driver))" = virtio-pci')
        assert read(m,neighbor+'/vendor')=='0x1b36' and read(m,neighbor+'/device')=='0x0005'
    def detach(m):
        m.succeed(f'echo 1 >{neighbor}/remove; echo 1 >{second}/remove')
        m.succeed(f'test ! -e {neighbor} && test ! -e {second}')
    def issue(m):
        token=m.succeed(f'stat -c %d:%i {bridge}; stat -c %i {bus} {bus}/rescan').splitlines()
        ids=m.succeed(f'stat -c %i {first} {second}').splitlines()
        return read(m,'/proc/sys/kernel/random/boot_id')+' '+':'.join(token)+' '+' '.join(ids)+' rescan-pair'
    def arm(m,value):
        m.succeed(f'umask 077; echo "{value}" >{permit}')
    def rejected(m):
        m.fail(action)
        m.succeed(f'test ! -e {second} && test ! -e {neighbor} && test ! -e {claimed} && test ! -e {journal}')
    def attempted(m,value):
        assert read(m,journal)==read(m,claimed)==value
        m.succeed(f'test ! -e {permit} && test ! -e {neighbor} && test "$(stat -c %u:%a {journal})" = 0:600')
        m.fail(f'runuser -u operator -- cat {journal}')
    shared.start()
    boot(shared)
    extra=bridge+'/0000:01:02.0'
    assert read(shared,extra+'/vendor')=='0x1b36' and read(shared,extra+'/device')=='0x0005'
    token=issue(shared)
    shared.fail(action+' capture')
    shared.succeed(f'test ! -e {baseline}')
    detach(shared)
    arm(shared,token)
    rejected(shared)
    shared.succeed(f'echo 1 >{extra}/remove')
    shared.fail(action+' capture')
    rejected(shared)
    shared.succeed(f'test ! -e {extra}')
    isolated.start(allow_reboot=True)
    boot(isolated)
    token=issue(isolated)
    driver='/sys/bus/pci/drivers/virtio-pci'
    def link(path):
        return isolated.succeed(f'readlink -e {path}/driver').strip()
    assert link(first)==link(second)==driver
    isolated.succeed(f'echo 0000:01:01.1 >{driver}/unbind')
    isolated.succeed(f'test -d {second} && test ! -e {second}/driver')
    assert link(first)==driver
    isolated.fail(action+' capture')
    isolated.succeed(f'test ! -e {baseline}')
    isolated.succeed(f'echo 0000:01:01.1 >{driver}/bind')
    assert link(first)==link(second)==driver
    isolated.succeed(action+' capture')
    assert read(isolated,baseline)+' rescan-pair'==token
    isolated.fail(action+' capture')
    arm(isolated,token)
    isolated.fail(action)
    isolated.succeed(f'rm {permit}')
    detach(isolated)
    rejected(isolated)
    for invalid in ['old-boot '+token,token.replace(' rescan',':0 rescan'),token+' extra']:
        arm(isolated,invalid)
        rejected(isolated)
    arm(isolated,token)
    isolated.fail('runuser -u operator -- '+action)
    isolated.fail('flock /run/tuf-control.lock '+action)
    isolated.fail(action+' extra')
    isolated.succeed(f'chmod 644 {permit}')
    rejected(isolated)
    isolated.succeed(f'chmod 600 {permit}; rm {permit}')
    rejected(isolated)
    arm(isolated,token)
    assert isolated.succeed(action).strip()=='guest pair bound; review required'
    attempted(isolated,token)
    for path in [first,second]:
        isolated.succeed(f'test "$(basename $(readlink {path}/driver))" = virtio-pci')
    isolated.reboot()
    boot(isolated)
    fresh=issue(isolated)
    assert fresh!=token and read(isolated,journal)==token
    arm(isolated,fresh)
    isolated.fail(action+' capture')
    isolated.fail(action)
    isolated.succeed(f'test ! -e {baseline} && test ! -e {claimed} && test -e {second}')
    isolated.succeed(f'mv {journal} {journal}.reviewed; rm {permit}')
    isolated.succeed(action+' capture')
    detach(isolated)
    isolated.succeed(f'echo 1 >{first}/remove')
    arm(isolated,token)
    rejected(isolated)
    arm(isolated,fresh)
    assert isolated.succeed(action).strip()=='guest pair bound; review required'
    attempted(isolated,fresh)
    for path in [first,second]:
        isolated.succeed(f'test "$(basename $(readlink {path}/driver))" = virtio-pci')
  '';
}
