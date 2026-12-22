{ pkgs }:
let
  simulate = pkgs.writeText "pair-fixture.py" ''
    from pathlib import Path
    import time,sys
    root=Path('/run/pair/sys')
    bridge=root/'devices/pci0000:00/0000:00:01.1'
    pci=root/'bus/pci/devices'
    scan=bridge/'pci_bus/0000:01/rescan'
    flag=root/'devices/platform/asus-nb-wmi/dgpu_disable'
    expected=sys.argv[1]
    def wait(path,value):
        deadline=time.monotonic()+40
        while path.read_text().strip()!=value:
            if time.monotonic()>deadline: raise RuntimeError(str(path))
            time.sleep(.01)
    for n in [1,0]:
        name='0000:01:00.'+str(n)
        wait(bridge/name/'remove','1')
        assert flag.read_text().strip()=='0' and scan.read_text()=='0'
        assert n==0 or (bridge/'0000:01:00.0/remove').read_text()=='0'
        (pci/name).unlink()
        (bridge/name).rename(root/name)
    if expected=='eco':
        wait(flag,'1')
        assert scan.read_text()=='0'
        sys.exit(0)
    if expected in ['firmware','no-return']:
        wait(flag,'1')
        assert scan.read_text()=='0'
        wait(flag,'0')
    wait(scan,'1')
    assert flag.read_text().strip()=='0'
    if expected=='no-return':
        Path('/run/scan-observed').touch()
        sys.exit(0)
    for n in [0,1]:
        name='0000:01:00.'+str(n)
        (root/name/'remove').unlink()
        (root/name/'remove').write_text('0')
        (root/name).rename(bridge/name)
        (pci/name).symlink_to('../../../devices/pci0000:00/0000:00:01.1/'+name)
    Path('/run/'+expected+'-complete').touch()
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-pair";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ./recovery-audio-isolation.nix ];
    services.tuf-control = { enable = true; mode = "recovery"; };
    boot.kernelParams = [ "tuf_control.pair_trial=1" ];
    users.users.operator = { isNormalUser = true; uid = 1000; };
    virtualisation.memorySize = 1024;
    environment.systemPackages = [ pkgs.util-linux ];
  };
  testScript = ''
    import json,shlex,time
    machine.start(allow_reboot=True)
    machine.wait_for_unit('multi-user.target')
    machine.succeed('loginctl enable-linger operator')
    machine.wait_for_unit('user@1000.service')
    machine.wait_until_succeeds('systemctl --user --machine=operator@.host is-active sockets.target',timeout=15)
    s='/run/pair/sys'
    b=s+'/devices/pci0000:00/0000:00:01.1'
    bus=b+'/pci_bus/0000:01'
    p=s+'/bus/pci/devices'
    g=b+'/0000:01:00.0'
    h=b+'/0000:01:00.1'
    amd=p+'/0000:66:00.0'
    w=s+'/devices/platform/asus-nb-wmi'
    run='/run/tuf-recover-pair'
    state='/var/lib/tuf-recover-pair'
    files={}
    def attrs(path,**values):
        for k,v in values.items(): files[path+'/'+k]=str(v)
    def link(name,target):
        machine.succeed(f'mkdir -p $(dirname {name}); ln -s /sys/{target.removeprefix(s+"/")} {name}')
    attrs(s+'/class/dmi/id',board_name='FA507UI',product_name='FA507UI',bios_version='FA507UI.313')
    attrs(s+'/class/power_supply/ACAD',online=1)
    attrs('/run/pair',cpuinfo='model name: AMD Ryzen 9 8945H')
    attrs(b,vendor='0x1022',device='0x14ed',subsystem_vendor='0x1043',subsystem_device='0x1c23',secondary_bus_number=1,subordinate_bus_number=1)
    files[b+'/class']='0x060400'
    attrs(bus,rescan='0')
    attrs(w,gpu_mux_mode=1,dgpu_disable=0)
    for d,v,k,cls in [(amd,'1002','1900','030000'),(h,'10de','22bd','040300'),(g,'10de','2860','030000'),(p+'/0000:66:00.1','1002','1640','040300'),(p+'/0000:66:00.6','1022','15e3','040300')]:
        attrs(d,vendor='0x'+v,device='0x'+k,driver_override='(null)')
        files[d+'/class']='0x'+cls
        if d in [g,h]: attrs(d,remove='0',subsystem_vendor='0x1043',subsystem_device='0x35a8')
        if cls=='040300':
            i={'22bd':7,'1640':1,'15e3':2}[k]
            link(d+'/driver',s+'/bus/pci/drivers/snd_hda_intel')
            card=d+'/sound/card'+str(i)
            attrs(card,number=i)
            attrs(card+'/controlC'+str(i),dev=f'116:{i}')
            for j,port in enumerate({7:['3p','7p','8p','9p'],1:['3p'],2:['0p','0c']}[i]): attrs(card+f'/pcmC{i}D{port}',dev=f'116:{i*20+j}')
    for d in [amd,b,g,h,p+'/0000:66:00.1',p+'/0000:66:00.6']: attrs(d+'/power',runtime_status='active',control='auto')
    attrs(amd+'/drm/card1/card1-eDP-1',status='connected',enabled='enabled')
    attrs(amd+'/drm/card1/card1-DP-3',status='disconnected',enabled='disabled')
    dep=s+'/devices/virtual/devlink/pci:0000:01:00.0--pci:0000:01:00.1'
    attrs(dep,runtime_pm=1)
    machine.succeed('; '.join(f'mkdir -p $(dirname {path}); echo {shlex.quote(data)} >{path}' for path,data in files.items()))
    machine.succeed(f'mkdir -p {s}/bus/pci/drivers/snd_hda_intel; install -d -m700 {state} {run} {run}/pair {run}/firmware; printf 0 >{bus}/rescan; printf 0 >{g}/remove; printf 0 >{h}/remove')
    for d in [g,h,b]: link(p+'/'+d.split('/')[-1],d)
    link(s+'/class/pci_bus/0000:01',bus)
    link(s+'/class/graphics/fb0/device',amd)
    link(amd+'/driver',s+'/bus/pci/drivers/amdgpu')
    link(dep+'/consumer',h)
    link(dep+'/supplier',g)
    link(g+'/consumer:pci:0000:01:00.1',dep)
    link(h+'/supplier:pci:0000:01:00.0',dep)
    for name in ['gpu_mux_mode','dgpu_disable']: link(s+'/class/firmware-attributes/asus-armoury/attributes/'+name+'/current_value',w+'/'+name)
    def call(cmd,rc=0):
        result,out=machine.execute(f"unshare -m --propagation private sh -ec 'mount --bind /run/pair/cpuinfo /proc/cpuinfo; mount --bind {s} /sys; exec tuf-recover {cmd}'",timeout=50)
        if result != rc: print(machine.execute('cat /run/model.log'))
        assert result==rc,(cmd,result,out)
        return json.loads(out)
    def observed_pair():
        accepted=0
        for _ in range(6):
            report=call('inspect')
            if report['nvidia_audio_clients']=='incomplete':
                print('Transient descriptor visibility:',report)
                accepted=0
            else:
                assert report['amd_console']=='pair_observed',report
                accepted+=1
                if accepted==3: return
            time.sleep(.2)
        raise AssertionError(report)
    observed_pair()
    call('preview-firmware',1)
    machine.succeed(f'touch {run}/pair/permit; chmod 600 {run}/pair/permit')
    call('trial-pair',1)
    machine.succeed(f'mkdir {b}/0000:01:00.2')
    call('preview-pair',1)
    machine.succeed(f'rmdir {b}/0000:01:00.2; touch /run/pipewire-0')
    call('preview-pair',1)
    machine.succeed(f'rm /run/pipewire-0; echo connected >{amd}/drm/card1/card1-DP-3/status')
    call('preview-pair',1)
    machine.succeed(f'echo disconnected >{amd}/drm/card1/card1-DP-3/status; test ! -e {state}/pair.intent; test "$(cat {h}/remove)" = 0')
    def cycle(leg):
        proposal=call('preview-'+leg)
        permit=run+'/'+leg+'/permit'
        machine.succeed('umask 077; printf %s '+shlex.quote(proposal['consent'])+' >'+permit)
        machine.succeed(f'${pkgs.python3}/bin/python ${simulate} {leg} >/run/model.log 2>&1 </dev/null &')
        reply=call('trial-'+leg,2)
        assert reply['firmware_cycle']==(leg=='firmware') and reply['scoped_scan'] and reply['review_required'] and reply['peers_unchanged'],reply
        machine.succeed(f'test ! -e {permit} && test -e /run/{leg}-complete && test -s {state}/{leg}.observed && test -s {state}/{leg}.intent')
        call('trial-'+leg,1)
    cycle('pair')
    call('preview-firmware',1)
    machine.succeed(f'cp {state}/pair.observed {run}/reviewed; printf 0 >{bus}/rescan; echo 0 >{dep}/runtime_pm')
    call('preview-firmware',1)
    machine.succeed(f'echo 1 >{dep}/runtime_pm')
    machine.succeed(f'echo on >{amd}/power/control')
    call('preview-firmware',1)
    machine.succeed(f'echo auto >{amd}/power/control')
    cycle('firmware')
    observed_pair()
    machine.succeed(f'test $(cat {w}/dgpu_disable) = 0 && test $(cat {w}/gpu_mux_mode) = 1')
    machine.succeed(f'install -d -m700 {run}/eco; printf 0 >{bus}/rescan')
    call('preview-eco',1)
    machine.succeed(f'cp {state}/firmware.observed {run}/firmware-reviewed')
    proposal=call('preview-eco')
    machine.succeed(f'cp {run}/firmware/claimed {run}/eco/permit')
    call('trial-eco',1)
    machine.succeed(f'test ! -e {state}/eco.intent && test $(cat {h}/remove) = 0')
    machine.succeed('umask 077; printf %s '+shlex.quote(proposal['consent'])+' >'+run+'/eco/permit')
    machine.succeed('${pkgs.python3}/bin/python ${simulate} eco >/run/model.log 2>&1 </dev/null &')
    hold=call('trial-eco',2)
    assert hold['eco_observed'] and not hold['scoped_scan'] and not hold['pair_observed'],hold
    call('trial-eco',1)
    call('verify-eco',1)
    boot=machine.succeed('cat /proc/sys/kernel/random/boot_id').strip()
    machine.succeed(f'test $(cat {bus}/rescan) = 0 && test $(cat {w}/dgpu_disable) = 1 && test $(cat {w}/gpu_mux_mode) = 1 && cp -a /run/pair /var/lib/fake-pair')
    machine.reboot()
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit('user@1000.service')
    machine.wait_until_succeeds('systemctl --user --machine=operator@.host is-active sockets.target',timeout=15)
    new=machine.succeed('cat /proc/sys/kernel/random/boot_id').strip()
    assert boot!=new
    machine.succeed(f'test ! -e {run} && cp -a /var/lib/fake-pair /run/pair && install -d -m700 {run} {run}/eco')
    call('trial-eco',1)
    machine.succeed(f'echo 0 >{w}/dgpu_disable')
    call('verify-eco',1)
    machine.succeed(f'echo 1 >{w}/dgpu_disable; mv {state}/eco.observed {state}/saved')
    call('verify-eco',1)
    machine.succeed(f'mv {state}/saved {state}/eco.observed; mkdir {b}/0000:01:00.2')
    call('verify-eco',1)
    machine.succeed(f'rmdir {b}/0000:01:00.2')
    persisted=call('verify-eco')
    assert persisted['origin_boot']==boot and persisted['observed_boot']==new and persisted['eco_observed'] and not persisted['applied'],persisted
    machine.succeed(f'test $(cat {bus}/rescan) = 0 && test $(cat {w}/dgpu_disable) = 1 && test $(cat {w}/gpu_mux_mode) = 1')
    session='/run/tuf-recover-dgpu'
    machine.succeed(f'install -d -m700 {session} /var/lib/tuf-recover-dgpu; umask 077; echo "{boot} enable-dgpu" >{session}/permit')
    call('enable-dgpu',1)
    machine.succeed(f'test $(cat {w}/dgpu_disable) = 1 && echo "{new} enable-dgpu" >{session}/permit')
    restored=call('enable-dgpu',2)
    assert restored['flag_cleared'] and not restored['pci_rescan_requested'] and restored['review_required'],restored
    machine.succeed(f'test $(cat {bus}/rescan) = 0 && test $(cat {w}/dgpu_disable) = 0 && test $(cat {w}/gpu_mux_mode) = 1')
    machine.succeed(f'mv /var/lib/tuf-recover-dgpu /var/lib/dgpu-reviewed; mv {session} {session}.reviewed; install -d -m700 {session} /var/lib/tuf-recover-dgpu; echo 1 >{w}/dgpu_disable; umask 077; echo "{new} enable-missing-bridge {boot} eco" >{session}/permit')
    call('enable-missing-bridge',1)
    machine.succeed(f'mv {b} /run/hidden-bridge')
    call('enable-missing-bridge',1)
    machine.succeed(f'rm {p}/0000:00:01.1 {s}/class/pci_bus/0000:01; echo 0x1234 >{amd}/device')
    call('enable-missing-bridge',1)
    machine.succeed(f'echo 0x1900 >{amd}/device; echo connected >{amd}/drm/card1/card1-DP-3/status')
    call('enable-missing-bridge',1)
    machine.succeed(f'echo disconnected >{amd}/drm/card1/card1-DP-3/status; mkdir {p}/0000:01:00.2')
    call('enable-missing-bridge',1)
    machine.succeed(f'rmdir {p}/0000:01:00.2; test -s {session}/permit && test ! -e /var/lib/tuf-recover-dgpu/unresolved && test $(cat {w}/dgpu_disable) = 1')
    call('enable-dgpu',1)
    machine.succeed(f'echo "{new} enable-dgpu" >{session}/permit')
    call('enable-missing-bridge',1)
    machine.succeed(f'echo "{new} enable-missing-bridge {boot} eco" >{session}/permit')
    fallback=call('enable-missing-bridge',2)
    assert fallback['flag_cleared'] and fallback['missing_bridge_recovery'] and not fallback['pci_rescan_requested'] and fallback['review_required'],fallback
    call('enable-missing-bridge',1)
    machine.succeed(f'test $(cat {w}/dgpu_disable) = 0 && test $(cat {w}/gpu_mux_mode) = 1 && test $(cat /run/hidden-bridge/pci_bus/0000:01/rescan) = 0 && test -s /var/lib/tuf-recover-dgpu/unresolved')
    machine.succeed(f'mv /var/lib/tuf-recover-dgpu /var/lib/bridge-reviewed; mv /run/hidden-bridge {b}')
    link(p+'/0000:00:01.1',b)
    link(s+'/class/pci_bus/0000:01',bus)
    for d in [g,h]:
        name=d.split('/')[-1]
        machine.succeed(f'mv {s}/{name} {d}; printf 0 >{d}/remove')
        link(p+'/'+name,d)
    observed_pair()
    machine.succeed(f'mv {state} {state}.reviewed; mv {run} {run}.previous; install -d -m700 {state} {run} {run}/pair; printf 0 >{bus}/rescan')
    cycle('pair')
    machine.succeed(f'cp {state}/pair.observed {run}/reviewed; install -d -m700 {run}/firmware; printf 0 >{bus}/rescan')
    proposal=call('preview-firmware')
    machine.succeed('umask 077; printf %s '+shlex.quote(proposal['consent'])+' >'+run+'/firmware/permit')
    machine.succeed('${pkgs.python3}/bin/python ${simulate} no-return >/run/model.log 2>&1 </dev/null &')
    failed=call('trial-firmware',1)
    assert failed['outcome']=='recovery_incomplete' and failed['review_required'] and 'do not retry' in failed['error'],failed
    assert failed['dgpu_return']=='incomplete_pci_pair' and failed['dgpu_branch']=='empty_observed' and failed['amd_console']=='empty_flag_clear',failed
    assert failed['asus_graphics']==failed['armoury_graphics']==dict(mux_optimus=True,dgpu_disabled=False),failed
    advice=failed['dgpu_recovery']
    assert advice['state']=='flag_clear_pair_absent' and not advice['retry_allowed'] and advice['fallback']=='supervised_safe_reboot',failed
    machine.succeed(f'test -f /run/scan-observed && test $(cat {bus}/rescan) = 1 && cmp {run}/firmware/claimed {state}/firmware.intent && test ! -e {state}/firmware.observed')
    machine.succeed(f'sha256sum {state}/* >/var/lib/failed-intent; printf 0 >{bus}/rescan')
    assert call('inspect')['dgpu_recovery']==advice
    call('trial-firmware',1)
    call('enable-dgpu',1)
    machine.succeed(f'test $(cat {bus}/rescan) = 0 && test $(cat {w}/dgpu_disable) = 0 && sha256sum -c /var/lib/failed-intent && cp -a /run/pair /var/lib/no-return')
    machine.reboot()
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit('user@1000.service')
    machine.wait_until_succeeds('systemctl --user --machine=operator@.host is-active sockets.target',timeout=15)
    machine.succeed(f'test ! -e {run} && cp -a /var/lib/no-return /run/pair')
    for d in [g,h]:
        name=d.split('/')[-1]
        machine.succeed(f'mv {s}/{name} {d}; printf 0 >{d}/remove')
        link(p+'/'+name,d)
    link(g+'/driver',s+'/bus/pci/drivers/nvidia')
    returned=call('inspect')
    assert returned['dgpu_return']=='hybrid_bindings_observed' and returned['dgpu_branch']=='pair_observed' and returned['dgpu_recovery'] is None,returned
    machine.succeed(f'sha256sum -c /var/lib/failed-intent && test ! -e {state}/firmware.observed && test $(cat {bus}/rescan) = 0')
    machine.succeed(f'rm {g}/driver; mv {state} {state}.failed; install -d -m700 {state} {run} {run}/pair')
    proposal=call('preview-pair')
    machine.succeed('umask 077; printf %s '+shlex.quote(proposal['consent'])+' >'+run+'/pair/permit')
    machine.succeed(f"unshare -m --propagation private sh -ec 'mount --bind /run/pair/cpuinfo /proc/cpuinfo; mount --bind {s} /sys; exec tuf-recover trial-pair' >/run/interrupted 2>&1 </dev/null & echo $! >/run/trial-pid")
    machine.wait_until_succeeds(f'test $(cat {h}/remove) = 1',timeout=10)
    machine.succeed(f'kill -KILL $(cat /run/trial-pid) && test -s {state}/pair.intent && test ! -e {state}/pair.observed && test $(cat {g}/remove) = 0 && test $(cat {bus}/rescan) = 0')
    machine.succeed(f'mv {run} {run}.lost; install -d -m700 {run} {run}/pair {run}/firmware')
    for leg in ['pair','firmware']:
        refusal=call('preview-'+leg,1)
        assert 'error' in refusal and 'lock' not in refusal['error'],refusal
  '';
}
