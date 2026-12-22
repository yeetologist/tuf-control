''
  machine.wait_for_unit('tuf-controld.service')
  status="su -s /bin/sh operator -c 'tufctl gpu status --json'"
  def cmap(cmd='capabilities --json'):
      return json.loads(machine.succeed("su -s /bin/sh operator -c 'tufctl "+cmd+"'"))['control_map']
  machine.fail('systemctl is-active supergfxd')
  initial_map=cmap()
  assert initial_map['gpu_switching']['state']=='guarded_staging' and initial_map['gpu_switching']['backend']=='pinned supergfxd',initial_map
  assert initial_map==cmap('status --json')
  assert initial_map==cmap('inspect --json')
  assert 'live gpu status required' in initial_map['gpu_switching']['verification']
  machine.fail('systemctl is-active supergfxd')
  def switch_cmd(args):
      return f"su -s /bin/sh operator -c 'tufctl gpu switch {args}'"
  def start(mode):
      machine.succeed('systemctl start supergfxd')
      machine.wait_until_succeeds('test "$(supergfxctl --vendor)" = Nvidia',timeout=10)
      sample=json.loads(machine.succeed(status))
      gfx=sample['supergfxd']
      assert gfx['vendor']=='Nvidia' and gfx['reported']==gfx['configured']==mode,gfx
      assert sample['graphics_switch_enabled'] is True,sample
      unchanged()
      check_routes(sample['devices'],mode=='Hybrid')
      return sample
  def run_leg(target_arg,target_mode,source_mode,flag):
      boot=read(boot_id)
      sample=start(source_mode)
      assert sample['can_switch'] is True and sample['switchable_targets']==[target_mode],sample
      for marker in ['/var/lib/tuf-recover-pair/pair.intent','/var/lib/tuf-recover-dgpu/unresolved','/var/lib/tuf-bench/active.json','/var/lib/tuf-control/interrupted','/var/lib/tuf-control/undervolted']:
          machine.succeed(f'mkdir -p $(dirname {marker}); echo interrupted >{marker}')
          blocked=json.loads(machine.succeed(status))
          assert not blocked['can_switch'] and blocked['switchable_targets']==[],blocked
          machine.fail(switch_cmd(target_arg+' --confirm'))
          assert read(marker)=='interrupted' and read(mux)==str(1-flag)
          machine.succeed(f'test ! -e {permit} && test ! -e {journal} && rm {marker}')
      machine.fail(switch_cmd(target_arg))
      machine.fail(switch_cmd('integrated --confirm'))
      machine.fail(switch_cmd(('dedicated' if flag else 'hybrid')+' --confirm'))
      assert read(mux)==str(1-flag)
      machine.succeed('test ! -e /run/tuf-mux/permit && test ! -e /run/tuf-mux/attempted && test ! -e '+journal)
      reply=json.loads(machine.succeed(switch_cmd(target_arg+' --confirm --json')))
      assert reply['switched']==dict(source=source_mode,target=target_mode,required_action='Reboot',review_required=True,write_acknowledged=True,reboot_required=True,target_readback=False),reply
      assert reply['asus_graphics']==dict(mux_optimus=not flag,dgpu_disabled=False),reply
      assert reply['supergfxd']['reported']==reply['supergfxd']['configured']==source_mode
      check_routes(reply['devices'],source_mode=='Hybrid')
      assert reply['can_switch'] is False and reply['switchable_targets']==[],reply
      assert reply['supergfxd']['pending']==target_mode and reply['supergfxd']['required']=='Reboot',reply['supergfxd']
      assert reply['last_transition']==dict(target=target_mode,action='Reboot',progress='pending'),reply['last_transition']
      assert read(mux)==read(mirror)==str(1-flag) and read('/run/tuf-mux/next')==str(flag)
      pending=json.loads(machine.succeed(status))
      assert pending['supergfxd']==reply['supergfxd'] and not pending['can_switch'],pending
      machine.succeed(f'echo {flag} >{mux}')
      assert json.loads(machine.succeed(status))['supergfxd'] is None
      machine.succeed(f'echo {1-flag} >{mux}')
      record=dict(boot=boot,source=source_mode,target=target_mode,stage='attempted')
      assert json.loads(read(journal))==record
      machine.succeed(f'test ! -e {permit} && test -f /run/tuf-mux/attempted')
      machine.fail(switch_cmd(target_arg+' --confirm'))
      machine.fail(switch_cmd(('dedicated' if flag else 'hybrid')+' --confirm'))
      review=f'tufctl gpu review-mux {target_arg} {boot} --confirm --json'
      machine.fail(review)
      machine.succeed('cp /run/tuf-mux/next /var/lib/fake-mux')
      machine.reboot()
      machine.wait_for_unit('tuf-controld.service',timeout=45)
      assert boot!=read(boot_id)
      check_boot()
      post=start(target_mode)
      assert post['can_switch'] is False and post['switchable_targets']==[],post
      assert cmap()['gpu_switching']['state']=='review'
      machine.fail(switch_cmd(('dedicated' if flag else 'hybrid')+' --confirm'))
      assert read(mux)==read(mirror)==str(flag)
      assert json.loads(read(journal))==record
      archive=f'/var/lib/tuf-mux/reviewed-{boot}.json'
      machine.fail(f"su -s /bin/sh operator -c '{review}'")
      machine.fail(review.replace(boot,read(boot_id)))
      machine.fail(review.replace(target_arg,source_mode))
      machine.fail(review.replace('--confirm',""))
      machine.fail(review.replace(boot,'../bad'))
      panel=(amd+'drm/card2/card2-eDP-2/' if flag else nv+'drm/card1/card1-eDP-1/')+'enabled'
      machine.succeed('echo disabled >'+panel)
      machine.fail(review)
      machine.succeed('echo enabled >'+panel+'; mv '+audio+'driver /run/old-driver')
      machine.fail(review)
      machine.succeed(f'mv /run/old-driver {audio}driver; touch {archive}')
      machine.fail(review)
      assert json.loads(read(journal))==record and read(archive)==""
      machine.succeed('rm '+archive)
      receipt=json.loads(machine.succeed(review))
      assert receipt==dict(archived=True,source=source_mode,target=target_mode,hardware_write=False,observed_after_reboot=True),receipt
      machine.succeed(f'test ! -e {journal} && test ! -e {permit} && test ! -e /run/tuf-mux/attempted')
      machine.wait_until_succeeds("su -s /bin/sh operator -c 'tufctl capabilities --json' | grep -q guarded_staging",timeout=20)
      assert json.loads(read(archive))==record
      machine.fail(review)
      assert read(mux)==read(mirror)==str(flag)
      unchanged()
  check_boot()
  run_leg('hybrid','Hybrid','AsusMuxDgpu',1)
  run_leg('dedicated','AsusMuxDgpu','Hybrid',0)
''
