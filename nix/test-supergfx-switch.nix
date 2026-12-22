''
  machine.wait_for_unit('tuf-controld.service')
  status="su -s /bin/sh operator -c 'tufctl gpu status --json'"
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
      for marker in ['/var/lib/tuf-bench/active.json','/var/lib/tuf-control/interrupted','/var/lib/tuf-control/undervolted']:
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
      assert reply['switched']==dict(source=source_mode,target=target_mode,required_action='Reboot',review_required=True),reply
      assert reply['can_switch'] is False and reply['switchable_targets']==[],reply
      assert reply['supergfxd']['pending']==target_mode and reply['supergfxd']['required']=='Reboot',reply['supergfxd']
      assert reply['last_transition']==dict(target=target_mode,action='Reboot',progress='pending'),reply['last_transition']
      assert read(mux)==read(mirror)==str(flag)
      record=dict(boot=boot,source=source_mode,target=target_mode,stage='attempted')
      assert json.loads(read(journal))==record
      machine.succeed(f'test ! -e {permit} && test -f /run/tuf-mux/attempted')
      machine.fail(switch_cmd(target_arg+' --confirm'))
      machine.fail(switch_cmd(('dedicated' if flag else 'hybrid')+' --confirm'))
      machine.succeed('cp '+mux+' /var/lib/fake-mux')
      machine.reboot()
      machine.wait_for_unit('tuf-controld.service',timeout=45)
      assert boot!=read(boot_id)
      check_boot()
      post=start(target_mode)
      assert post['can_switch'] is False and post['switchable_targets']==[],post
      machine.fail(switch_cmd(('dedicated' if flag else 'hybrid')+' --confirm'))
      assert read(mux)==read(mirror)==str(flag)
      assert json.loads(read(journal))==record
      machine.succeed(f'mv {journal} {journal}.{boot}')
  check_boot()
  run_leg('hybrid','Hybrid','AsusMuxDgpu',1)
  run_leg('dedicated','AsusMuxDgpu','Hybrid',0)
''
