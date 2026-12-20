{ pkgs, workload }:
let
  masks = [ "asusd.service" "asus-shutdown.service" "lactd.service" "tuf-initialize.service" "tuf-restore.service" "tuf-power.timer" ];
in {
  module = { config, lib, ... }: {
    boot.kernelParams = map (unit: "systemd.mask=${unit}") masks;
    services.supergfxd.enable = lib.mkForce false;
    services.asusd.enable = lib.mkForce false;
    services.lact.enable = lib.mkForce false;
    systemd.services = lib.mkIf (!config.isSpecialisation) (lib.genAttrs [ "asusd" "asus-shutdown" "lactd" ] (_: {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = { Type = "oneshot"; ExecStart = "${pkgs.coreutils}/bin/touch /run/fixture/unexpected"; };
    }));
  };
  enter = ''
    original='/run/booted-system'
    candidate=original+'/specialisation/tuf-managed'
    guard='/run/systemd/system/nvidia-powerd.service.d/90-tuf-handoff.conf'
    legacy='/var/lib/tuf-control'
    def prop(unit,key):
        return machine.succeed('systemctl show -P '+key+' '+unit).strip()
    def masks():
        for unit in ${builtins.toJSON masks}:
            assert prop(unit,'LoadState')=='masked' and prop(unit,'ActiveState')=='inactive',unit
            machine.succeed('test "$(readlink /run/systemd/generator.early/'+unit+')" = /dev/null')
    def clean():
        machine.succeed('test ! -e /run/fixture/active && test ! -e /run/fixture/unexpected')
        assert prop('supergfxd','InvocationID')==gfx
        assert prop('nvidia-powerd','MainPID')=='0'
        machine.succeed('sha256sum -c /run/baseline')
        masks()
    def change(path):
        machine.succeed(path+'/bin/switch-to-configuration test >&2')
        machine.succeed(f'test "$(realpath /run/current-system)" = "$(realpath {path})"')
    def starts():
        return int(machine.succeed('wc -l </run/fixture/starts'))
    def legacy_ready():
        machine.wait_for_unit('tuf-clean-shutdown.service')
        machine.wait_for_unit('tuf-controld.socket')
        machine.succeed('test -S /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock && test ! -e /run/tuf-nvml.sock')
        machine.succeed('test ! -e /etc/tuf-control/render && systemctl is-enabled nvidia-powerd')
        assert prop('tuf-clean-shutdown','SubState')=='exited'
        assert prop('tuf-controld.socket','SubState')=='listening'
        assert prop('nvidia-powerd','ActiveState')=='inactive'
        machine.fail(op('render'))
    machine.wait_for_unit('multi-user.target')
    machine.wait_for_unit('nvidia-powerd.service')
    gfx=prop('supergfxd','InvocationID')
    machine.succeed('systemctl stop nvidia-powerd.service')
    legacy_ready()
    masks()
    assert starts()==1
    machine.succeed('echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status; echo mux >/run/fixture/state')
    machine.succeed('echo preserve >'+legacy+'/sentinel; find /run/fixture/sys -type f -exec sha256sum {} + >/run/baseline; sha256sum '+legacy+'/sentinel >>/run/baseline')
    machine.succeed('systemctl stop tuf-controld.socket')
    machine.wait_until_succeeds('test ! -e /run/tuf-control.sock && ! systemctl is-active "tuf-controld@*.service"',timeout=5)
    machine.succeed('test ! -e '+legacy+'/undervolted && test ! -e '+legacy+'/interrupted && flock -n /run/tuf-control.lock true')
    machine.succeed(f'mkdir $(dirname {guard}) && printf "[Unit]\\nConditionPathExists=!/run/current-system\\n" >{guard} && systemctl daemon-reload')
    machine.succeed('systemctl start nvidia-powerd')
    assert prop('nvidia-powerd','ConditionResult')=='no' and starts()==1
    clean()
    change(candidate)
    machine.wait_for_unit('tuf-controld.service')
    machine.wait_until_succeeds(op('status'),timeout=15)
    assert prop('tuf-controld.socket','LoadState')=='masked'
    assert prop('nvidia-powerd','LoadState')=='masked'
    assert prop('tuf-clean-shutdown','ActiveState')=='inactive'
    machine.succeed('test ! -e /run/tuf-control.sock && test -S /run/tuf-control/control.sock')
    machine.fail('systemctl start tuf-controld.socket')
    assert starts()==1 and run('powerd status')['render_enabled']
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
  leave = workload.setup + workload.success + ''
    assert starts()==2
    assert run('probe')['nvml']['enforced_limit_mw']==55000
    clean()
    machine.succeed('sha256sum /var/lib/tuf-control-central/powerd.json >>/run/baseline')
    change(original)
    legacy_ready()
    assert prop('nvidia-powerd','ConditionResult')=='no'
    assert starts()==2
    clean()
    machine.succeed(f'rm {guard} && rmdir $(dirname {guard}) && systemctl daemon-reload')
    assert not prop('nvidia-powerd','DropInPaths')
    legacy_ready()
    clean()
    assert starts()==2
    machine.succeed('flock -n /run/tuf-control.lock true')
  '';
}
