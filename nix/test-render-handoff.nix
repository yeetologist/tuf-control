{ pkgs, workload, render, partialBoot }:
let
  gui = import ./test-powerd-gui.nix { inherit pkgs; delayedRefresh = false; };
  manual = ''
    machine.succeed('test ! -e /etc/tuf-control/render && mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix')
    assert run('probe')['nvml']['enforced_limit_mw']==55000
    machine.succeed('su -s /bin/sh operator -c "timeout 40 ${gui}"',timeout=45)
    j=run('powerd status')['journal']
    assert j['stage']=='restored' and j['reason']=='explicit revert' and j['render'] is None,j
    if partial:
        assert run('powerd status')['manual_only']
        samples=accepted()
        assert 'outside the supervised manual sequence' in machine.fail(op('powerd trial --apply')+' 2>&1')
        assert run('powerd status')['journal']==j and accepted()==samples
    machine.succeed('flock -n /run/tuf-control.lock true')
  '';
  restoreMask = if partialBoot then "tuf-restore.power" else "tuf-restore.service";
  masks = [ "asusd.service" "asus-shutdown.service" "lactd.service" "tuf-initialize.service" restoreMask "tuf-power.timer" ];
in {
  module = { config, lib, ... }: {
    boot.kernelParams = map (unit: "systemd.mask=${unit}") masks;
    services.supergfxd.enable = lib.mkForce false;
    services.asusd.enable = lib.mkForce false;
    services.lact.enable = lib.mkForce false;
    specialisation.current-legacy.configuration = lib.mkIf (render && !config.isSpecialisation) {
      environment.etc."tuf-fixture-current".text = "legacy-running";
    };
    systemd.services = lib.mkIf (config.services.tuf-control.mode == "legacy") (lib.genAttrs [ "asusd" "asus-shutdown" "lactd" ] (_: {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = { Type = "oneshot"; ExecStart = "${pkgs.coreutils}/bin/touch /run/fixture/unexpected"; };
    }) // lib.optionalAttrs partialBoot {
      tuf-restore = {
        after = [ "fixture.service" ];
        requires = [ "fixture.service" ];
        serviceConfig = {
          BindReadOnlyPaths = [ "/run/fixture/sys/class/power_supply:/sys/class/power_supply" ];
          ExecStartPost = pkgs.writeShellScript "count-restore" ''
            echo completed >>/run/restores
          '';
        };
      };
    });
  };
  enter = ''
    booted=machine.succeed('realpath /run/booted-system').strip()
    candidate=booted+'/specialisation/tuf-managed'
    guard='/run/systemd/system/nvidia-powerd.service.d/90-tuf-handoff.conf'
    legacy='/var/lib/tuf-control'
    def prop(unit,key):
        return machine.succeed('systemctl show -P '+key+' '+unit).strip()
    restore='tuf-restore.service'
    partial=${if partialBoot then "True" else "False"}
    restore_guard='/run/systemd/system/tuf-restore.service.d/90-tuf-handoff.conf'
    def guarded_restore():
        assert prop(restore,'DropInPaths')==restore_guard
        assert prop(restore,'ActiveState')=='inactive' and not prop(restore,'Job')
        assert prop(restore,'ConditionResult')=='no'
        assert machine.succeed('cat /run/restores').splitlines()==['completed']
    def masks():
        for unit in ${builtins.toJSON masks}:
            if unit=='tuf-restore.power':
                unit+='.service'
            assert prop(unit,'LoadState')=='masked' and prop(unit,'ActiveState')=='inactive',unit
            machine.succeed('test "$(readlink /run/systemd/generator.early/'+unit+')" = /dev/null')
    def preserved():
        machine.succeed('test ! -e /run/fixture/unexpected')
        assert prop('supergfxd','InvocationID')==gfx
        machine.succeed('sha256sum -c /run/baseline')
        masks()
    def clean():
        preserved()
        machine.succeed('test ! -e /run/fixture/active')
        assert prop('nvidia-powerd','MainPID')=='0'
    def active_stock():
        machine.wait_for_unit('nvidia-powerd.service')
        machine.succeed('systemctl is-enabled nvidia-powerd && test -e /run/fixture/active')
        assert prop('nvidia-powerd','SubState')=='running'
        assert not prop('nvidia-powerd','DropInPaths')
        pid=prop('nvidia-powerd','MainPID')
        assert int(pid)>1
        owner=machine.succeed('busctl --system --auto-start=no call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetConnectionUnixProcessID s nvidia.powerd.server').strip()
        assert owner=='u '+pid,owner
        invocation=prop('nvidia-powerd','InvocationID')
        assert invocation and int(invocation,16)!=0
        return invocation
    def change(path):
        machine.succeed(path+'/bin/switch-to-configuration test >&2')
        machine.succeed(f'test "$(realpath /run/current-system)" = "$(realpath {path})"')
    def starts():
        return int(machine.succeed('wc -l </run/fixture/starts'))
    def legacy_ready(stock_state='inactive'):
        machine.wait_for_unit('tuf-clean-shutdown.service')
        machine.wait_for_unit('tuf-controld.socket')
        machine.succeed('test -S /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock && test ! -e /run/tuf-nvml.sock')
        machine.succeed('test ! -e /etc/tuf-control/render && systemctl is-enabled nvidia-powerd')
        assert prop('tuf-clean-shutdown','SubState')=='exited'
        assert prop('tuf-controld.socket','SubState')=='listening'
        assert prop('nvidia-powerd','ActiveState')==stock_state
        machine.fail(op('render'))
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit('nvidia-powerd.service')
    rendered=${if render then "True" else "False"}
    if rendered:
        change(booted+'/specialisation/current-legacy')
    original=machine.succeed('realpath /run/current-system').strip()
    assert (original!=booted)==rendered
    if rendered:
        machine.succeed('test -e /etc/tuf-fixture-current')
    gfx=prop('supergfxd','InvocationID')
    initial_stock=active_stock()
    legacy_ready('active')
    machine.succeed('systemctl stop nvidia-powerd.service')
    legacy_ready()
    masks()
    assert starts()==1
    if partial:
        machine.wait_until_succeeds('test -e /run/restores',timeout=10)
        assert prop(restore,'LoadState')=='loaded' and not prop(restore,'DropInPaths')
        assert 'no automatic policy' in machine.succeed('journalctl -b -u '+restore+' -o cat')
        assert machine.succeed('cat /run/restores').splitlines()==['completed']
    machine.succeed('echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status; echo mux >/run/fixture/state')
    machine.succeed('echo preserve >'+legacy+'/sentinel; find /run/fixture/sys -type f -exec sha256sum {} + >/run/baseline; sha256sum '+legacy+'/sentinel >>/run/baseline')
    machine.succeed('systemctl stop tuf-controld.socket')
    machine.wait_until_succeeds('test ! -e /run/tuf-control.sock && ! systemctl is-active "tuf-controld@*.service"',timeout=5)
    machine.succeed('test ! -e '+legacy+'/undervolted && test ! -e '+legacy+'/interrupted && flock -n /run/tuf-control.lock true')
    machine.succeed(f'mkdir $(dirname {guard}) && printf "[Unit]\\nConditionPathExists=!/run/current-system\\n" >{guard} && systemctl daemon-reload')
    machine.succeed('systemctl start nvidia-powerd')
    assert prop('nvidia-powerd','ConditionResult')=='no' and starts()==1
    clean()
    if partial:
        machine.succeed(f'mkdir $(dirname {restore_guard}) && printf "[Unit]\\nConditionPathExists=!/\\n" >{restore_guard} && systemctl daemon-reload')
        machine.succeed('systemctl start '+restore)
        guarded_restore()
        initial_skip=int(prop(restore,'ConditionTimestampMonotonic'))
        assert initial_skip>0
    else:
        assert prop(restore,'LoadState')=='masked'
    change(candidate)
    assert prop(restore,'LoadState')=='masked'
    machine.succeed('test ! -e /etc/tuf-fixture-current')
    machine.wait_for_unit('tuf-controld.service')
    machine.wait_until_succeeds(op('status'),timeout=15)
    assert prop('tuf-controld.socket','LoadState')=='masked'
    assert prop('nvidia-powerd','LoadState')=='masked'
    assert prop('tuf-clean-shutdown','ActiveState')=='inactive'
    machine.succeed('test ! -e /run/tuf-control.sock && test -S /run/tuf-control/control.sock')
    machine.fail('systemctl start tuf-controld.socket')
    assert starts()==1 and run('powerd status')['render_enabled']==rendered
    assert not run('powerd trial')['applied'] and accepted()==0
    machine.succeed('systemd-run --unit=tuf-clean-shutdown --remain-after-exit --service-type=oneshot /run/current-system/sw/bin/true')
    code,why=machine.execute(op('powerd trial')+' 2>&1')
    assert code!=0 and 'competing power service' in why,why
    machine.succeed('systemctl is-active tuf-clean-shutdown && systemctl stop tuf-clean-shutdown')
    machine.succeed('${pkgs.python3}/bin/python -c "import socket;s=socket.socket(socket.AF_UNIX);s.bind(\'/run/tuf-control.sock\')"')
    code,why=machine.execute(op('powerd trial')+' 2>&1')
    assert code!=0 and 'legacy controller socket still present' in why,why
    machine.succeed('test -S /run/tuf-control.sock && rm /run/tuf-control.sock')
    assert not run('powerd trial')['applied'] and accepted()==0 and starts()==1
    clean()
  '';
  leave = (if render then workload.setup + workload.success else manual) + ''
    assert starts()==2
    assert run('probe')['nvml']['enforced_limit_mw']==55000
    clean()
    machine.succeed('sha256sum /var/lib/tuf-control-central/powerd.json >>/run/baseline')
    change(original)
    if rendered:
        machine.succeed('test -e /etc/tuf-fixture-current')
    assert machine.succeed('realpath /run/booted-system').strip()==booted
    legacy_ready()
    assert prop('nvidia-powerd','ConditionResult')=='no'
    if partial:
        guarded_restore()
        assert int(prop(restore,'ConditionTimestampMonotonic'))>initial_skip
    assert starts()==2
    clean()
    machine.succeed(f'rm {guard} && rmdir $(dirname {guard}) && systemctl daemon-reload')
    assert not prop('nvidia-powerd','DropInPaths')
    legacy_ready()
    clean()
    assert starts()==2
    if partial:
        guarded_restore()
        machine.succeed(f'rm {restore_guard} && rmdir $(dirname {restore_guard}) && systemctl daemon-reload')
        assert prop(restore,'LoadState')=='loaded' and not prop(restore,'DropInPaths')
        assert prop(restore,'ActiveState')=='inactive' and not prop(restore,'Job')
        assert machine.succeed('cat /run/restores').splitlines()==['completed']
        clean()
    if rendered:
        machine.succeed('systemctl start nvidia-powerd.service')
        assert active_stock()!=initial_stock and starts()==3
        legacy_ready('active')
        preserved()
    machine.succeed('flock -n /run/tuf-control.lock true')
  '';
}
