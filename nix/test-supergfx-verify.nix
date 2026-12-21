{ verifyMode }:
''
  machine.wait_for_unit('multi-user.target',timeout=45)
  check_boot()
  unit='tuf-supergfx-verify.service'
  mode='${verifyMode}'
  hybrid=mode=='Hybrid'
  flag,other=('1','0') if hybrid else ('0','1')
  status="su -s /bin/sh operator -c 'tufctl gpu status --json'"
  def sample():
      return json.loads(machine.succeed(status))
  def unavailable():
      data=sample()
      assert data['supergfxd'] is None and not data['writable'],data
  machine.fail('systemctl is-active graphical.target')
  for name in ['supergfxd','supergfxctl','supergfx-verify']:
      machine.fail('command -v '+name)
  for name in ['supergfxd.service','nvidia-powerd.service','tuf-controld.socket','tuf-clean-shutdown.service']:
      assert machine.succeed('systemctl show -p LoadState --value '+name).strip()=='masked',name
  unavailable()
  machine.fail('systemctl is-active '+unit)
  machine.succeed('systemctl start '+unit)
  pid=machine.succeed('systemctl show -p MainPID --value '+unit).strip()
  mounts=read('/proc/'+pid+'/mountinfo').splitlines()
  for path in ['/sys','/sys/devices','/sys/class','/sys/bus','/run/tuf-mux']:
      assert 'ro' in [line.split()[5] for line in mounts if line.split()[4]==path][-1].split(','),path
  data=sample()
  gfx=data['supergfxd']
  assert gfx['vendor']=='Nvidia' and gfx['configured']==gfx['reported']==mode,gfx
  assert gfx['supported']==[mode] and gfx['pending'] is None and gfx['required']=='Nothing',gfx
  assert data['active_nvidia']=='0000:01:00.0' and not data['writable']
  assert not data['can_probe'] and not data['can_read_curve'] and not data['can_audit']
  for preview in data['previews']:
      if preview['target']!=mode:
          assert 'Target not advertised in the current mode' in preview['blockers'],preview
  assert data['asus_graphics']==dict(mux_optimus=hybrid,dgpu_disabled=False)
  check_routes(data['devices'],hybrid)
  arm('AsusMuxDgpu' if hybrid else 'Hybrid')
  methods=machine.succeed('busctl introspect '+owner()+' /org/supergfxctl/Gfx org.supergfxctl.Daemon')
  assert '.Mode' in methods and '.Set' not in methods,methods
  machine.fail(call()+'SetMode u '+('5' if hybrid else '0'))
  machine.fail(call()+"SetConfig '(ubbbbtu)' 0 true false false false 180 2")
  assert read(mux)==read(mirror)==flag
  machine.succeed('test ! -e /run/tuf-mux/attempted && rm '+permit)
  unchanged()
  machine.succeed(f'rm {mirror}; echo {other} >{mirror}')
  machine.fail(call()+'Mode')
  machine.fail(call()+'Supported')
  unavailable()
  machine.succeed('systemctl stop '+unit)
  machine.fail('systemctl start '+unit)
  machine.succeed(f'echo {other} >{mux}')
  machine.fail('systemctl start '+unit)
  machine.succeed(f'echo {flag} >{mux}; echo {flag} >{mirror}; touch /run/tuf-mux/attempted')
  machine.fail('systemctl start '+unit)
  machine.succeed('rm /run/tuf-mux/attempted; systemctl start '+unit)
  machine.succeed('echo 0x1111 >'+nv+'device')
  machine.fail(call()+'Mode')
  unavailable()
  machine.succeed('systemctl stop '+unit)
  machine.fail('systemctl start '+unit)
  unchanged()
''
