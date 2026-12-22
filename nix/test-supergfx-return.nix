{ fixture, flags }:
''
  def isolated(disabled_boot=False):
      machine.wait_for_unit('multi-user.target',timeout=45)
      check_boot()
      machine.fail('systemctl is-active graphical.target')
      machine.fail('systemctl is-active fixture-return')
      machine.fail('command -v tuf-controld')
      machine.succeed('test ! -e /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock')
      for unit in ['supergfxd.service','nvidia-powerd.service','tuf-controld.service','tuf-controld.socket','tuf-clean-shutdown.service']:
          assert machine.succeed('systemctl show -p LoadState --value '+unit).strip()=='masked',unit
          machine.fail('systemctl start '+unit)
      if not disabled_boot:
          unchanged()
  def observe():
      sample=json.loads(machine.succeed('unshare -m --propagation private sh -ec "mount --bind /run/gfx/sys /sys; mount --bind /run/gfx/cpuinfo /proc/cpuinfo; exec runuser -u operator -- tuf-recover inspect"'))
      assert sample['recovery_boot'] and sample['supported'],sample
      return sample
  def inspect(optimus,amd_panel):
      sample=observe()
      assert sample['asus_graphics']==dict(mux_optimus=optimus,dgpu_disabled=False),sample
      check_routes(sample['graphics']['devices'],amd_panel)
  isolated()
  enable='${fixture}/bin/enable-fixture'
  disabled=wmi+'dgpu_disable'
  disabled_mirror=mirror.replace('gpu_mux_mode','dgpu_disable')
  rescan='/run/gfx/sys/bus/pci/rescan'
  panel=amd+'drm/card2/card2-eDP-2/'
  def return_evidence(expected):
      sample=observe()
      assert sample['dgpu_return']==expected,sample
      assert read(mux)==read(mirror)=='1'
      assert read(panel+'status')=='connected' and read(panel+'enabled')=='enabled'
      assert read('/run/gfx/commands')=="" and read(amd+'power/control')=='on'
      machine.succeed('sha256sum --quiet -c /run/gfx/checkpoint && test -z "$(ls -A /run/gfx/modprobe)"')
      machine.fail('systemctl is-active fixture-return')
      machine.fail('systemctl is-active supergfxd')
      machine.fail('systemctl is-active nvidia-powerd')
  flags='${flags}/bin/enable-fixture'
  origin=read(boot_id)
  marker='/var/lib/disable-attempt'
  machine.succeed(f'umask 077; echo "{origin} disable" >{marker}; sync {marker}')
  machine.succeed(f'rm {audio.rstrip("/")} {nv.rstrip("/")}')
  return_evidence('incomplete_pci_pair')
  machine.succeed(flags+' disable')
  return_evidence('disabled_absent')
  assert read(rescan)=='untouched'
  machine.succeed(f'cp {disabled} /var/lib/fake-disable')
  machine.reboot()
  isolated(disabled_boot=True)
  recovery=read(boot_id)
  assert recovery!=origin and read(marker)==origin+' disable'
  return_evidence('disabled_absent')
  assert read(disabled)==read(disabled_mirror)=='1' and read(rescan)=='untouched'
  machine.fail('systemctl start fixture-return')
  machine.succeed(f'test ! -e {journal} && test ! -e {permit}')
  return_evidence('disabled_absent')
  def recover_enable(as_user=None):
      cmd='unshare -m --propagation private sh -ec "mount --bind /run/gfx/sys /sys; mount --bind /run/gfx/cpuinfo /proc/cpuinfo; exec '
      cmd+=(f'runuser -u {as_user} -- ' if as_user else "")+'tuf-recover enable-dgpu"'
      return machine.execute(cmd)
  dgpu_run='/run/tuf-recover-dgpu'
  dgpu_state='/var/lib/tuf-recover-dgpu'
  rc,out=recover_enable()
  assert rc==1 and 'rejected' in out,out
  machine.succeed(f'install -d -m 700 {dgpu_run} {dgpu_state}')
  rc,out=recover_enable('operator')
  assert rc==1 and 'requires root' in out,out
  machine.succeed(f'umask 077; echo "{origin} enable-dgpu" >{dgpu_run}/permit')
  rc,out=recover_enable()
  assert rc==1 and 'permit mismatch' in out,out
  machine.succeed(f'umask 077; echo "{recovery} disable-dgpu" >{dgpu_run}/permit')
  rc,out=recover_enable()
  assert rc==1 and 'permit mismatch' in out,out
  machine.succeed(f'umask 077; echo "{recovery} enable-dgpu" >{dgpu_run}/permit; chmod 644 {dgpu_run}/permit')
  rc,out=recover_enable()
  assert rc==1 and 'invalid recovery permit' in out,out
  machine.succeed(f'chmod 600 {dgpu_run}/permit')
  rc,out=machine.execute('flock /run/tuf-control.lock unshare -m --propagation private sh -ec "mount --bind /run/gfx/sys /sys; mount --bind /run/gfx/cpuinfo /proc/cpuinfo; exec tuf-recover enable-dgpu"')
  assert rc==1 and 'busy' in out,out
  machine.succeed(f'rm {disabled_mirror}; echo 0 >{disabled_mirror}')
  rc,out=recover_enable()
  assert rc==1 and 'disabled_absent' in out and read(disabled)=='1',out
  machine.succeed(f'rm {disabled_mirror}; ln {disabled} {disabled_mirror}')
  extra=pci+'0000:01:00.2'
  machine.succeed(f'mkdir {extra}; echo 0x0c0330 >{extra}/class')
  rc,out=recover_enable()
  assert rc==1 and 'PCI branch' in out and read(disabled)=='1',out
  machine.succeed(f'test -f {dgpu_run}/permit && test ! -e {dgpu_state}/unresolved && rm {extra}/class && rmdir {extra}')
  rc,out=recover_enable()
  rep=json.loads(out)
  assert rc==2 and rep['outcome']=='recovery_incomplete' and rep['flag_cleared'] is True and rep['after']=='incomplete_pci_pair' and rep['pci_rescan_requested'] is False,rep
  assert read(disabled)==read(disabled_mirror)=='0' and read(rescan)=='untouched'
  assert read(marker)==origin+' disable'
  machine.succeed(f'test ! -e {dgpu_run}/permit && test "$(cat {dgpu_run}/claimed)" = "{recovery} enable-dgpu" && test "$(cat {dgpu_state}/unresolved)" = "{recovery} enable-dgpu"')
  return_evidence('incomplete_pci_pair')
  machine.succeed(f'umask 077; echo "{recovery} enable-dgpu" >{dgpu_run}/permit')
  rc,out=recover_enable()
  assert rc==1 and 'unresolved' in out,out
  machine.succeed(f'cp {disabled} /var/lib/fake-disable')
  machine.reboot()
  isolated()
  returned=read(boot_id)
  assert returned not in (origin,recovery) and read(marker)==origin+' disable'
  return_evidence('hybrid_bindings_observed')
  machine.succeed(f'install -d -m 700 {dgpu_run}; umask 077; echo "{returned} enable-dgpu" >{dgpu_run}/permit')
  rc,out=recover_enable()
  assert rc==1 and 'unresolved' in out,out
  machine.succeed(f'mv {dgpu_state}/unresolved {dgpu_state}/unresolved.reviewed')
  rc,out=recover_enable()
  assert rc==1 and 'disabled_absent' in out,out
  machine.succeed(f'rm {dgpu_run}/permit; mv {marker} {marker}.reviewed')
  machine.succeed(f'mv {nv.rstrip("/")} /run/gfx/display; mv {audio.rstrip("/")} /run/gfx/sound; echo 1 >{disabled}')
  return_evidence('disabled_absent')
  machine.fail('systemctl start fixture-return')
  machine.succeed(f'test ! -e {journal} && test ! -e {permit}')
  machine.succeed(f'rm {rescan}; mkdir {rescan}')
  machine.fail(enable)
  assert read(disabled)==read(disabled_mirror)=='0'
  return_evidence('incomplete_pci_pair')
  machine.succeed(f'rmdir {rescan}; echo untouched >{rescan}')
  machine.succeed(enable)
  assert read(rescan)=='untouched'
  return_evidence('incomplete_pci_pair')
  machine.succeed(f'echo 1 >{disabled}; rm {disabled_mirror}; echo 1 >{disabled_mirror}')
  return_evidence('disabled_absent')
  machine.succeed(enable)
  assert read(disabled)=='0' and read(disabled_mirror)=='1' and read(rescan)=='1'
  return_evidence('firmware_conflict')
  machine.succeed(f'rm {disabled_mirror}; ln {disabled} {disabled_mirror}; echo untouched >{rescan}; echo 1 >{disabled}')
  return_evidence('disabled_absent')
  machine.succeed(enable)
  assert read(disabled)==read(disabled_mirror)=='0' and read(rescan)=='1'
  return_evidence('incomplete_pci_pair')
  machine.succeed(f'mv /run/gfx/display {nv.rstrip("/")}')
  return_evidence('incomplete_pci_pair')
  machine.succeed(f'mv /run/gfx/sound {audio.rstrip("/")}; rm {audio}driver')
  return_evidence('bindings_unconfirmed')
  machine.succeed(f'ln -s snd_hda_intel {audio}driver; echo suspended >{audio}power/runtime_status')
  return_evidence('hybrid_bindings_observed')
  assert read(rescan)=='1'
  machine.succeed(f'echo untouched >{rescan}')
  unchanged()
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
