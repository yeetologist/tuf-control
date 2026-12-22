{ muxConsole }:
''
  machine.wait_for_unit('multi-user.target',timeout=45)
  machine.wait_for_unit('tuf-controld.service')
  check_boot()
  machine.fail('systemctl is-active graphical.target')
  mode='${muxConsole}'
  hybrid=mode=='Hybrid'
  target='AsusMuxDgpu' if hybrid else 'Hybrid'
  before,after=('1','0') if hybrid else ('0','1')
  assert 'tuf_control.mux_console='+mode in read('/proc/cmdline').split()
  for unit in ['nvidia-powerd.service','tlp.service','tuf-controld.socket','tuf-clean-shutdown.service']:
      assert machine.succeed('systemctl show -p LoadState --value '+unit).strip()=='masked',unit
  def status():
      return json.loads(machine.succeed("su -s /bin/sh operator -c 'tufctl gpu status --json'"))
  assert not status()['can_switch']
  machine.succeed('echo unexpected >/etc/supergfxd.conf')
  machine.succeed(f'echo {after} >{mux}')
  machine.fail('systemctl start supergfxd')
  assert read(mux)==after and read('/etc/supergfxd.conf')=='unexpected'
  machine.succeed(f'echo {before} >{mux}; systemctl start supergfxd')
  pid=machine.succeed('systemctl show -p MainPID --value supergfxd').strip()
  mounts=read('/proc/'+pid+'/mountinfo').splitlines()
  for path,expected in [('/sys','ro'),('/etc/supergfxd.conf','ro'),('/sys/devices/platform/asus-nb-wmi/gpu_mux_mode','rw')]:
      assert expected in [line.split()[5] for line in mounts if line.split()[4]==path][-1].split(','),path
  assert json.loads(read('/proc/'+pid+'/root/etc/supergfxd.conf'))['mode']==mode
  info=status()
  check_routes(info['devices'],hybrid)
  assert info['can_switch'] and info['switchable_targets']==[target],info
  reply=json.loads(machine.succeed(f"su -s /bin/sh operator -c 'tufctl gpu switch {target} --confirm --json'"))
  assert reply['switched']['target']==target and reply['switched']['review_required'],reply
  assert reply['switched']['write_acknowledged'] and reply['switched']['target_readback'] and reply['switched']['reboot_required'],reply
  assert read(mux)==read(mirror)==after and read('/etc/supergfxd.conf')=='unexpected'
  assert json.loads(read(journal))['target']==target
  unchanged()
''
