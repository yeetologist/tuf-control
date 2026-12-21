''
  def isolated():
      machine.wait_for_unit('multi-user.target',timeout=45)
      check_boot()
      machine.fail('systemctl is-active graphical.target')
      machine.fail('systemctl is-active fixture-return')
      machine.fail('command -v tuf-controld')
      machine.succeed('test ! -e /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock')
      for unit in ['supergfxd.service','nvidia-powerd.service','tuf-controld.service','tuf-controld.socket','tuf-clean-shutdown.service']:
          assert machine.succeed('systemctl show -p LoadState --value '+unit).strip()=='masked',unit
          machine.fail('systemctl start '+unit)
      unchanged()
  def inspect(optimus,amd_panel):
      sample=json.loads(machine.succeed('unshare -m --propagation private sh -ec "mount --bind /run/gfx/sys /sys; mount --bind /run/gfx/cpuinfo /proc/cpuinfo; exec runuser -u operator -- tuf-recover inspect"'))
      assert sample['recovery_boot'] and sample['supported'],sample
      assert sample['asus_graphics']==dict(mux_optimus=optimus,dgpu_disabled=False),sample
      check_routes(sample['graphics']['devices'],amd_panel)
  isolated()
  boot=read(boot_id)
  inspect(True,True)
  machine.succeed('systemctl start fixture-return')
  arm('AsusMuxDgpu')
  machine.succeed('rm '+permit)
  machine.fail(call()+'SetMode u 5')
  machine.succeed('test ! -e /run/tuf-mux/attempted')
  inspect(True,True)
  arm('AsusMuxDgpu')
  def withdraw(replace):
      machine.succeed('rm -f '+mirror+' /run/gfx/result; mkfifo '+mirror)
      machine.succeed('(rc=0; '+call()+'SetMode u 5 || rc=$?; echo $rc >/run/gfx/result) </dev/null >/run/gfx/reply 2>&1 &')
      change='mv '+permit+' /run/gfx/old; cp /run/gfx/old '+permit if replace else 'rm '+permit
      machine.succeed('timeout 10 sh -ec "exec 3>'+mirror+'; '+change+'; rm '+mirror+'; ln '+mux+' '+mirror+'; echo 1 >&3"')
      machine.wait_until_succeeds('test -s /run/gfx/result',timeout=10)
      assert read('/run/gfx/result')=='1' and 'GFX fail:' in read('/run/gfx/reply'),read('/run/gfx/reply')
      assert read(mux)==read(mirror)=='1'
      unchanged()
  withdraw(False)
  machine.succeed('test ! -e '+journal)
  machine.succeed('test ! -e /run/tuf-mux/attempted')
  inspect(True,True)
  arm('AsusMuxDgpu')
  assert machine.succeed(call()+'SetMode u 5').strip()=='u 1'
  machine.succeed('test ! -e '+permit+' && test -f /run/tuf-mux/attempted')
  machine.fail('rm '+permit)
  assert machine.succeed(call()+'PendingMode').strip()=='u 5'
  assert read(mirror)==read(mux)=='0'
  inspect(False,True)
  machine.succeed('systemctl stop fixture-return')
  machine.fail('systemctl start fixture-return')
  unchanged()
  machine.succeed('cp '+mux+' /var/lib/fake-mux')
  machine.reboot()
  isolated()
  assert read(boot_id)!=boot
  inspect(False,False)
  assert json.loads(read(journal))==dict(boot=boot,source='Hybrid',target='AsusMuxDgpu',stage='attempted')
  machine.succeed(f'mv {journal} {journal}.{boot}')
  machine.fail('systemctl is-active fixture-return')
  unchanged()
  machine.succeed('echo 1 >/var/lib/fake-mux')
  machine.reboot()
  isolated()
  machine.succeed('systemctl start fixture-return')
  arm('AsusMuxDgpu')
  withdraw(True)
  machine.succeed('test -f /run/tuf-mux/attempted')
  machine.fail(call()+'Mode')
  machine.fail(call()+'SetMode u 5')
  machine.fail('systemctl restart fixture-return')
  inspect(True,True)
''
