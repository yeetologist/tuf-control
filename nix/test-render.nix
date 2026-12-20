{ pkgs }:
let
  renderer = pkgs.writeShellScriptBin "furmark" ''
    set -eu
    [[ $EUID != 0 && $HOME == /tmp/home && ! -e /run/tuf-control && ! -e /sys/fixture-secret ]]
    [[ $VK_DRIVER_FILES == /run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json ]]
    [[ $* == '--demo furmark-vk --gpu-index 0 --width 800 --height 600 --no-resize --max-time 5 --no-score-box --print-render-speed' ]]
    [[ ! -e /run/opengl-driver/bad ]] || exit 0
    if [[ -e /run/opengl-driver/crash ]]; then
      ${pkgs.coreutils}/bin/sleep 0.8
      if [[ -e /run/opengl-driver/milestones ]]; then
        printf '%s\n' '[GpuMonitor] DRM: scanning GPUs...' '[Vulkan2] [ GPU 0 ]' \
          'FurMark (GeeXLab engine) started ok.' 'Display size: width=1280, height=800' \
          'private-log-sentinel' >/tmp/furmark-furmark.log
      fi
      exit 139
    fi
    ${pkgs.coreutils}/bin/sleep 5.05
    echo '[ Demo Quick Stats ]
    - demo : FurMark (VK) (built-in: YES)
    - renderer : NVIDIA GeForce RTX 4070 Laptop GPU
    - 3D API : Vulkan 1.4.351
    - resolution : 800x600
    - frames : 1102
    - duration : 5002 ms
    - FPS (min/avg/max) : 217 / 220 / 233
    - GPU 0: GeForce RTX 4070 Laptop GPU [10DE-2860]'
  '';
  original = import ./render.nix { pkgs = pkgs // { furmark = renderer; }; };
  launcher = pkgs.runCommand "test-render-launcher" {} ''
    substitute ${original} $out --replace-fail '/sys/bus/pci' '/run/fixture/sys/bus/pci' \
      --replace-fail '--ro-bind /proc/driver/nvidia /proc/driver/nvidia' "" \
      --replace-fail '/dev/nvidia' '/dev/fake-nvidia' --replace-fail '/dev/dri/' '/dev/test-dri/'
    chmod +x $out
  '';
  setup = ''
    machine.succeed('systemctl start supergfxd; echo active >/run/fixture/sys/bus/pci/devices/0000:02:00.0/power/runtime_status; echo mux >/run/fixture/state')
    machine.succeed('mkdir -p /tmp/.X11-unix /run/opengl-driver/share/vulkan/icd.d /dev/test-dri/by-path; touch /run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json')
    machine.succeed('for n in fake-nvidiactl fake-nvidia0 fake-nvidia-modeset test-dri/card1 test-dri/renderD128; do mknod -m 666 /dev/$n c 1 3; done; cd /dev/test-dri/by-path; ln -s ../card1 pci-0000:02:00.0-card; ln -s ../renderD128 pci-0000:02:00.0-render')
    machine.succeed('chmod 1777 /tmp/.X11-unix; systemd-run --unit=virtual-display --uid=operator ${pkgs.xvfb}/bin/Xvfb :8 -screen 0 1280x800x24 -nolisten tcp -noreset -ac')
    xprop_cmd='DISPLAY=:8 ${pkgs.xprop}/bin/xprop -root '
    machine.wait_until_succeeds(xprop_cmd+'-len 1 RESOURCE_MANAGER',timeout=10)
    cmd=op('render --apply --confirm-stress').replace('tufctl','DISPLAY=:8 tufctl')
    assert not json.loads(machine.succeed(cmd.replace(' --apply --confirm-stress',"")))['applied']
    for setting in ['-remove RESOURCE_MANAGER', '-f RESOURCE_MANAGER 8s -set RESOURCE_MANAGER ""', '-f RESOURCE_MANAGER 8u -set RESOURCE_MANAGER wrong']:
        machine.succeed(xprop_cmd+setting)
        code,reason=machine.execute(cmd+' 2>&1')
        assert code!=0 and 'RESOURCE_MANAGER unavailable; trial not started' in reason,reason
        assert accepted()==0 and run('powerd status')['journal'] is None
    machine.succeed(xprop_cmd+'-f RESOURCE_MANAGER 8s -set RESOURCE_MANAGER "Xft.dpi: 96"')
    def status():
        return run('powerd status')['journal']
    def restored():
        machine.wait_until_succeeds('grep -q restored /var/lib/tuf-control-central/powerd.json',timeout=12)
        machine.succeed('test ! -e /run/fixture/active && flock -n /run/tuf-control.lock true')
        machine.wait_until_fails('pgrep -u operator -f bin/furmark',timeout=3)
        j=status()
        assert j['restoration_verified'] and j['after']['enforced_limit_mw']==55000 and 'ticket' not in str(j),j
        return j
    def start():
        machine.succeed('rm -f /run/result; (set +e; '+cmd+' >/run/render-log 2>&1; echo $? >/run/result) </dev/null >/dev/null 2>&1 &')
        machine.wait_until_succeeds('pgrep -u operator -f bin/furmark || test -s /run/result',timeout=8)
        assert machine.execute('test -s /run/result')[0]!=0,machine.succeed('cat /run/render-log')
        j=status()
        assert j['stage']=='running' and 'ticket' not in str(j),j
        return j['id']
    def failed():
        machine.wait_until_succeeds('test -s /run/result',timeout=10)
        assert int(machine.succeed('cat /run/result'))!=0
        j=restored()
        assert not j['render']['client_completed'],j
        return j
  '';
  success = ''
    id=start()
    machine.fail('flock -n /run/tuf-control.lock true')
    machine.fail(op('probe'))
    machine.fail(op('powerd trial --apply'))
    machine.succeed('touch /run/fixture/load')
    machine.wait_until_succeeds('test -s /run/result',timeout=12)
    output_text=machine.succeed('cat /run/render-log')
    assert int(machine.succeed('cat /run/result'))==0,output_text
    report=json.loads(output_text)
    assert report['trial']['id']==id and report['report']['fps_avg']==220 and not report['stability_verified'],report
    assert 'ticket' not in output_text and restored()['render']['client_completed']
    machine.succeed('rm /run/fixture/load')
  '';
in {
  inherit launcher setup success;
  script = setup + ''
    machine.fail('DISPLAY=:8 tufctl gpu render --apply --confirm-stress')
    machine.fail(op('render --apply'))
    machine.fail(op('render --confirm-stress'))
    machine.fail(op('render'))
    assert not json.loads(machine.succeed(cmd.replace(' --apply --confirm-stress',"")))['applied']
    assert accepted()==0 and status() is None
    machine.succeed('touch /run/opengl-driver/bad')
    machine.fail(cmd)
    assert restored()['reason']=='explicit revert'
    machine.succeed('rm /run/opengl-driver/bad; touch /run/opengl-driver/crash')
    code,reason=machine.execute(cmd+' 2>&1')
    assert code!=0 and 'renderer failed: exit status: 139; baseline restored' in reason,reason
    aborted=restored()
    assert aborted['reason']=='explicit revert' and not aborted['render']['client_completed'],aborted
    assert len(aborted['render']['samples'])>=2 and aborted['raised_ceiling_observed'],aborted
    machine.succeed('touch /run/opengl-driver/milestones')
    code,reason=machine.execute(cmd+' 2>&1')
    assert code!=0 and 'renderer failed: exit status: 139; log: display size reported; baseline restored' in reason,reason
    assert 'private-log-sentinel' not in reason and not restored()['render']['client_completed'],reason
    machine.succeed('rm /run/opengl-driver/crash /run/opengl-driver/milestones')
  '' + success + ''
    machine.fail(cmd)
    assert restored()['reason']=='GPU load not verified'
    for fault,expected in [('throttle','HW_SLOWDOWN'),('no-events','NVML clock events unavailable'),('unknown-events','unrecognized NVML clock event mask 0x10000000000')]:
        id=start()
        machine.succeed('touch /run/fixture/load')
        machine.wait_until_succeeds('grep -q 85000 /var/lib/tuf-control-central/powerd.json',timeout=3)
        machine.succeed('touch /run/fixture/'+fault)
        j=failed()
        why=machine.succeed('cat /run/render-log')
        assert j['id']==id and expected in j['reason'] and j['reason'] in why,(j,why)
        assert 'baseline restored' in why and 'uncertain' not in why and 'ticket' not in why,why
        machine.succeed('rm /run/fixture/load /run/fixture/'+fault)
    id=start()
    run('powerd revert '+id)
    assert failed()['reason']=='explicit revert'
    start()
    machine.succeed('echo 0 >/run/fixture/sys/class/power_supply/ACAD/online')
    assert 'thermal headroom' in failed()['reason']
    machine.succeed('echo 1 >/run/fixture/sys/class/power_supply/ACAD/online')
    start()
    machine.succeed('pkill -STOP -u operator -x tufctl')
    machine.wait_until_fails('pgrep -u operator -f bin/furmark',timeout=3)
    assert restored()['reason']=='render heartbeat expired'
    suspended=machine.succeed('ps -eo pid,ppid,stat,comm')
    print('Stopped jobs', [line for line in suspended.splitlines() if ' T' in line])
    machine.succeed('pkill -CONT -u operator -x tufctl; pkill -CONT -x su || true')
    failed()
    start()
    machine.succeed('pkill -9 -u operator -x tufctl')
    assert failed()['reason']=='render heartbeat expired'
    start()
    machine.succeed('systemctl kill --kill-whom=main --signal=STOP tuf-controld.service')
    machine.wait_until_fails('pgrep -u operator -f bin/furmark',timeout=3)
    machine.succeed('systemctl kill --kill-whom=main --signal=CONT tuf-controld.service')
    failed()
    machine.succeed('test ! -e /run/fixture/unexpected')
  '';
}
