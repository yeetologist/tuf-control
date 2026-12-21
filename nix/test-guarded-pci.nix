{ pkgs }:
let
  flags = pkgs.callPackage ./supergfxctl/enable-fixture.nix { splitScan = true; };
  guest = (pkgs.callPackage ./recovery-package.nix {}).overrideAttrs (old: {
    pname = "tuf-pci-guest";
    cargoBuildFlags = old.cargoBuildFlags ++ [ "--features" "guest-pci" "--bin" "tuf-pci-guest" ];
    cargoTestFlags = old.cargoTestFlags ++ [ "--features" "guest-pci" ];
  });
  node = kind: { ... }: {
    imports = [ ./module.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    boot.kernelParams = [ (if kind == "mixed" then "tuf_control.pci_fixture=mixed-hda" else "tuf_control.pci_fixture=1") ];
    users.users.operator.isNormalUser = true;
    environment.systemPackages = [ pkgs.util-linux ];
    systemd.tmpfiles.rules = [
      "d /run/tuf-pci-guest 0700 root root -"
      "d /var/lib/tuf-pci-guest 0700 root root -"
    ];
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [
      "-device pci-bridge,id=pair,chassis_nr=1,addr=0x12"
    ] ++ (if kind == "mixed" then [
      "-audiodev none,id=silent"
      "-device pci-testdev,bus=pair,addr=0x1.0,multifunction=on"
      "-device intel-hda,id=sound,bus=pair,addr=0x1.1"
      "-device hda-output,bus=sound.0,audiodev=silent"
      "-device intel-hda,id=peer,addr=0x14"
      "-device hda-output,bus=peer.0,audiodev=silent"
    ] else [
      "-device virtio-rng-pci,bus=pair,addr=0x1.0,multifunction=on"
      "-device virtio-rng-pci,bus=pair,addr=0x1.1"
    ]) ++ [
      "-device pci-bridge,id=neighbor,chassis_nr=2,addr=0x13"
      "-device pci-testdev,bus=neighbor,addr=0x1.0"
    ] ++ pkgs.lib.optional (kind == "shared") "-device pci-testdev,bus=pair,addr=0x2.0";
  };
in pkgs.testers.runNixOSTest {
  name = "tuf-guarded-pci";
  nodes = { isolated = node "isolated"; shared = node "shared"; mixed = node "mixed"; interrupted = node "mixed"; };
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
        kind='mixed-hda' if m is mixed or m is interrupted else 'virtio'
        return read(m,'/proc/sys/kernel/random/boot_id')+' '+kind+':'+':'.join(token)+' '+' '.join(ids)+' rescan-pair'
    def arm(m,value):
        m.succeed(f'umask 077; echo "{value}" >{permit}')
    def rejected(m):
        m.fail(action)
        m.succeed(f'test ! -e {second} && test ! -e {neighbor} && test ! -e {claimed} && test ! -e {journal}')
    def attempted(m,value):
        assert read(m,journal)==read(m,claimed)==value
        m.succeed(f'test ! -e {permit} && test ! -e {neighbor} && test "$(stat -c %u:%a {journal})" = 0:600')
        m.fail(f'runuser -u operator -- cat {journal}')
    mixed.start()
    mixed.wait_for_unit('multi-user.target')
    peer='/sys/bus/pci/devices/0000:00:14.0'
    def sound(path):
        assert read(mixed,path+'/vendor')=='0x8086' and read(mixed,path+'/device')=='0x2668'
        mixed.wait_until_succeeds(f'test "$(readlink -e {path}/driver)" = /sys/bus/pci/drivers/snd_hda_intel && test -f {path}/sound/card*/pcmC*D0p/dev',timeout=10)
        return mixed.succeed(f'stat -c %d:%i {path}/sound/card*/controlC*').strip()
    assert read(mixed,first+'/vendor')=='0x1b36' and read(mixed,first+'/device')=='0x0005'
    mixed.succeed(f'test ! -L {first}/driver')
    original_card=sound(second)
    original_peer=sound(peer)
    mixed.succeed(f'mkdir /run/empty-sound; mount --bind /run/empty-sound {second}/sound')
    mixed.fail(action+' capture')
    mixed.succeed(f'test ! -e {baseline} && umount {second}/sound')
    assert sound(peer)==original_peer
    token=issue(mixed)
    mixed.succeed(action+' capture')
    assert read(mixed,baseline)==token
    assert read(mixed,neighbor+'/vendor')=='0x1b36' and read(mixed,neighbor+'/device')=='0x0005'
    detach(mixed)
    mixed.succeed(f'echo 1 >{first}/remove; test ! -e {first}')
    arm(mixed,token.replace('mixed-hda:', 'virtio:'))
    rejected(mixed)
    mixed.succeed(f'test ! -e {first}')
    arm(mixed,token)
    assert mixed.succeed(action).strip()=='unbound endpoint and HDA playback observed; review required'
    attempted(mixed,token)
    assert read(mixed,first+'/vendor')=='0x1b36' and read(mixed,first+'/device')=='0x0005'
    mixed.succeed(f'test ! -L {first}/driver')
    assert sound(second)!=original_card
    assert sound(peer)==original_peer
    mixed.fail(action+' capture')
    mixed.fail(action)
    assert read(mixed,journal)==token
    mixed.succeed(f'mv {journal} {journal}.reviewed; mv {claimed} {claimed}.reviewed; mv {baseline} {baseline}.reviewed')
    mixed.succeed(f'mv {claimed}.reviewed {claimed}.missing')
    mixed.fail(action+' capture')
    mixed.succeed(f'test ! -e {baseline}; mv {claimed}.missing {claimed}.reviewed; cp -p {journal}.reviewed {journal}.saved; echo corrupt >{journal}.reviewed')
    mixed.fail(action+' capture')
    mixed.succeed(f'test ! -e {baseline}; mv {journal}.saved {journal}.reviewed')
    second_card=sound(second)
    same_leg=issue(mixed)
    assert same_leg.split()[0]==token.split()[0] and same_leg!=token
    fresh=same_leg.removesuffix('rescan-pair')+'rescan-after-enable'
    mixed.succeed(action+' capture')
    assert read(mixed,baseline)==fresh
    mixed.succeed(f'echo 1 >{second}/remove; test ! -e {second} && test -d {first}')
    assert sound(peer)==original_peer
    mixed.succeed(f'echo 1 >{first}/remove; test ! -e {first}')
    arm(mixed,token)
    rejected(mixed)
    mixed.succeed(f'test ! -e {first}')
    arm(mixed,same_leg)
    mixed.succeed(f'for f in {journal} {claimed} {baseline}; do mv "$f.reviewed" "$f.hidden"; done')
    rejected(mixed)
    mixed.succeed(f'for f in {journal} {claimed} {baseline}; do mv "$f.hidden" "$f.reviewed"; done')
    rejected(mixed)
    mixed.succeed(f'test ! -e {first}')
    flag_action='${flags}/bin/enable-fixture'
    wmi='/run/gfx/sys/devices/platform/asus-nb-wmi'
    attrs='/run/gfx/sys/class/firmware-attributes/asus-armoury/attributes'
    global_scan='/run/gfx/sys/bus/pci/rescan'
    mixed.succeed(f'mkdir -p {wmi} {attrs}/{{gpu_mux_mode,dgpu_disable}} $(dirname {global_scan}); echo untouched >{global_scan}')
    mixed.succeed(f'echo 1 >{wmi}/gpu_mux_mode; echo 0 >{wmi}/dgpu_disable; echo 1 >{attrs}/gpu_mux_mode/current_value; echo 0 >{attrs}/dgpu_disable/current_value')
    def flag_state(value):
        return (read(mixed,wmi+'/gpu_mux_mode')==read(mixed,attrs+'/gpu_mux_mode/current_value')=='1'
                and read(mixed,wmi+'/dgpu_disable')==read(mixed,attrs+'/dgpu_disable/current_value')==value)
    def absent():
        mixed.succeed(f'test ! -e {first} && test ! -e {second} && test ! -e {neighbor}')
        assert sound(peer)==original_peer and read(mixed,global_scan)=='untouched'
    mixed.fail(flag_action)
    mixed.fail(flag_action+' enable extra')
    assert flag_state('0')
    absent()
    mixed.succeed('mkdir -p /run/gfx/sys/class/dmi/id; echo FA507UI >/run/gfx/sys/class/dmi/id/board_name')
    def blocked_scan():
        arm(mixed,fresh)
        rejected(mixed)
        absent()
        assert read(mixed,permit)==fresh
        mixed.succeed(f'rm {permit}')
    mixed.succeed(flag_action+' disable')
    assert not flag_state('1') and read(mixed,wmi+'/dgpu_disable')=='1'
    blocked_scan()
    mixed.succeed(f'echo 1 >{attrs}/dgpu_disable/current_value')
    assert flag_state('1')
    blocked_scan()
    mixed.succeed(flag_action+' enable')
    assert not flag_state('0') and read(mixed,wmi+'/dgpu_disable')=='0'
    blocked_scan()
    mixed.succeed(f'echo 0 >{attrs}/dgpu_disable/current_value')
    assert flag_state('0')
    absent()
    mixed.succeed(f'echo 0 >{wmi}/gpu_mux_mode; echo 0 >{attrs}/gpu_mux_mode/current_value')
    blocked_scan()
    mixed.succeed(f'echo 1 >{wmi}/gpu_mux_mode; rm {attrs}/gpu_mux_mode/current_value')
    blocked_scan()
    mixed.succeed(f'echo 1 >{attrs}/gpu_mux_mode/current_value')
    assert flag_state('0')
    arm(mixed,fresh)
    assert mixed.succeed(action).strip()=='unbound endpoint and HDA playback observed; review required'
    attempted(mixed,fresh)
    assert read(mixed,journal+'.reviewed')==read(mixed,claimed+'.reviewed')==token
    mixed.succeed(f'test ! -L {first}/driver')
    assert sound(second)!=second_card
    assert sound(peer)==original_peer
    assert flag_state('0') and read(mixed,global_scan)=='untouched'
    mixed.shutdown()
    interrupted.start(allow_reboot=True)
    interrupted.wait_for_unit('multi-user.target')
    first_token=issue(interrupted)
    interrupted.succeed(action+' capture')
    detach(interrupted)
    interrupted.succeed(f'echo 1 >{first}/remove')
    arm(interrupted,first_token)
    interrupted.succeed(action)
    attempted(interrupted,first_token)
    interrupted.succeed(f'test ! -L {first}/driver && test -f {second}/sound/card*/pcmC*D0p/dev')
    interrupted.succeed(f'for f in {journal} {claimed} {baseline}; do mv "$f" "$f.reviewed"; done')
    next_token=issue(interrupted).removesuffix('rescan-pair')+'rescan-after-enable'
    interrupted.succeed(action+' capture')
    interrupted.succeed(f'echo 1 >{second}/remove; echo 1 >{first}/remove')
    interrupted.succeed(f'mkdir -p {wmi} {attrs}/{{gpu_mux_mode,dgpu_disable}} /run/gfx/sys/class/dmi/id; echo FA507UI >/run/gfx/sys/class/dmi/id/board_name')
    mirror=attrs+'/dgpu_disable/current_value'
    interrupted.succeed(f'echo 1 >{wmi}/gpu_mux_mode; echo 0 >{wmi}/dgpu_disable; echo 1 >{attrs}/gpu_mux_mode/current_value; mkfifo {mirror}')
    arm(interrupted,next_token)
    interrupted.succeed(f'(rc=0; {action} || rc=$?; echo $rc >/run/rc) </dev/null >/run/output 2>&1 &')
    interrupted.succeed(f'timeout 10 sh -ec "exec 3>{mirror}; rm {mirror}; echo 1 >{mirror}; echo 0 >&3"')
    interrupted.wait_until_succeeds('test -s /run/rc',timeout=10)
    assert read(interrupted,'/run/rc')=='1'
    attempted(interrupted,next_token)
    interrupted.succeed(f'test ! -e {first} && test ! -e {second} && echo 0 >{mirror}')
    arm(interrupted,next_token)
    interrupted.fail(action)
    interrupted.succeed(f'test ! -e {first} && test ! -e {second}')
    interrupted.reboot()
    interrupted.wait_for_unit('multi-user.target')
    assert issue(interrupted).split()[0]!=next_token.split()[0]
    assert read(interrupted,journal)==next_token and read(interrupted,journal+'.reviewed')==first_token
    interrupted.fail(action+' capture')
    interrupted.fail(action)
    interrupted.succeed(f'test ! -e {baseline} && test ! -e {claimed} && test ! -e {permit}')
    interrupted.shutdown()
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
    assert read(isolated,baseline)==token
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
