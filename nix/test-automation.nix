{ pkgs, package }:
let
  benchmark = ../docs/examples/benchmark.json;
  ordered = ../docs/examples/benchmark-session.json;
  example = ../docs/examples/automation.json;
  replay = ../docs/examples/automation-replay.json;
  gui = pkgs.writeShellScript "automation-gui" ''
    set -euo pipefail
    [[ $EUID != 0 ]]
    export DISPLAY=:9 XDG_RUNTIME_DIR=$(mktemp -d) LP_NUM_THREADS=2
    export VK_DRIVER_FILES=${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json
    export PATH=${pkgs.lib.makeBinPath [ pkgs.xdotool pkgs.xclip pkgs.jq ]}:$PATH
    ${pkgs.xvfb}/bin/Xvfb :9 -screen 0 1280x900x24 -nolisten tcp -noreset -ac &
    server=$!
    trap 'kill "$server"' EXIT
    for i in {1..50}; do [[ -S /tmp/.X11-unix/X9 ]] && break; sleep .1; done
    tuf-control --automation-simulate ${example} &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --name 'Offline automation')
    xdotool windowfocus "$window"
    sleep .6
    xdotool key ctrl+c
    sleep .4
    timeout 3 xclip -o -sel clipboard | jq -e --slurpfile expected <(tufctl automation simulate ${example} --json) '. == $expected[0]'
    xdotool key --delay 150 p ctrl+c
    sleep .4
    timeout 3 xclip -o -sel clipboard | jq -e '.decision.reason=="paused" and .snapshot==null and .applied==false'
    xdotool key Escape
    wait "$app"
    tuf-control --bench-compare ${ordered} --policies /tmp/base.json /tmp/next.json &
    comparison=$!
    window=$(timeout 12 xdotool search --sync --onlyvisible --name 'Offline benchmark comparison')
    xdotool windowfocus "$window"
    sleep .5
    xdotool key ctrl+c
    sleep .4
    timeout 3 xclip -o -sel clipboard | jq -e --slurpfile expected <(tufctl bench compare ${ordered} --policies /tmp/base.json /tmp/next.json --json) '. == $expected[0].lines'
    xdotool key Escape
    wait "$comparison"
    tuf-control --automation-replay ${replay} &
    timeline=$!
    window=$(timeout 12 xdotool search --sync --onlyvisible --name 'Offline automation replay')
    xdotool windowfocus "$window"
    sleep .5
    xdotool key ctrl+c
    sleep .4
    timeout 3 xclip -o -sel clipboard | jq -e --slurpfile expected <(tufctl automation replay ${replay} --json) '. == $expected[0].lines'
    xdotool key Escape
    wait "$timeline"
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-automation";
  nodes.machine = { ... }: {
    users.users.operator.isNormalUser = true;
    environment.systemPackages = [ package ];
    virtualisation.memorySize = 2048;
    fonts.packages = [ pkgs.dejavu_fonts ];
  };
  testScript = ''
    import json, shlex
    machine.start()
    machine.wait_for_unit('multi-user.target')
    def isolated():
        machine.succeed('test ! -e /run/tuf-control.sock && test ! -e /run/tuf-control/control.sock && test ! -e /var/lib/tuf-control-central')
    isolated()
    example='${example}'
    def user(command):
        return 'su -s /bin/sh operator -c '+shlex.quote(command)
    command='tufctl automation simulate '+example
    result=json.loads(machine.succeed(user(command+' --json')))
    assert result['offline'] and not result['writable'] and not result['applied']
    assert result['decision']['workload']=='render' and result['decision']['rule']=='render-on-ac'
    assert [r['id'] for r in result['matches']]==['render-on-ac','focused-editor']
    assert 'org.blender.Blender' not in json.dumps(result)
    machine.fail(user(command+' --apply'))
    def sample(data):
        machine.succeed('echo '+shlex.quote(data)+' >/tmp/scenario.json')
    for invalid in ['{"source":"ac","source":"battery"}', '{"source":"ac","command":"echo private"}', '{"source":"ac","apply":true}']:
        sample(invalid)
        machine.fail(user('tufctl automation simulate /tmp/scenario.json'))
        machine.fail(user('tuf-control --automation-simulate /tmp/scenario.json'))
    sample(json.dumps(dict(source='battery',automatic=True,now_ms=50,manual=dict(workload='gaming',lifetime=dict(until_ms=50)))))
    result=json.loads(machine.succeed(user('tufctl automation simulate /tmp/scenario.json --json')))
    assert result['manual_expired'] and result['decision']==dict(reason='source_default',workload='silent')
    timeline=json.loads(machine.succeed(user('tufctl automation replay ${replay} --json')))
    assert timeline['offline'] and not timeline['applied'] and not timeline['writable']
    assert 'org.test.Writer' not in json.dumps(timeline)
    steps=timeline['steps']
    assert [step['result']['decision']['reason'] for step in steps]==['rule','manual','source_default','command','manual','command','source_default','pinned','exclusive','recovery','pinned','paused','confirming_source','rule']
    assert steps[-2]['result']['snapshot'] is None and steps[-2]['result']['matches'][0]['id']=='on-ac'
    assert steps[0]['result']['decision']['rule']=='editor' and steps[-1]['result']['decision']['rule']=='on-ac'
    assert steps[6]['command_event']=='failed' and steps[6]['command'] is None
    assert steps[10]['paused'] and steps[10]['result']['source']=='battery'
    sample(json.dumps(dict(version=1,automatic=True,events=[
        dict(at_ms=0,source='ac',change=dict(action='select',workload='gaming')),
        dict(at_ms=30000,source='ac',wake=True),dict(at_ms=34000,source='ac')])))
    wake=json.loads(machine.succeed(user('tufctl automation replay /tmp/scenario.json --json')))
    assert [s['result']['decision']['reason'] for s in wake['steps']]==['manual','confirming_source','source_default']
    assert wake['steps'][1]['wake'] and any('System wake' in line for line in wake['lines'])
    sample(json.dumps(dict(version=1, automatic=True, events=[
        dict(at_ms=0, source='ac', change=dict(action='select', workload='gaming')),
        *[dict(at_ms=22813+offset, source='battery') for offset in [0,10,20]],
        *[dict(at_ms=42894+offset, source='ac') for offset in [0,10,461,3999,4009]]])))
    barrel=json.loads(machine.succeed(user('tufctl automation replay /tmp/scenario.json --json')))
    decisions=[step['result'] for step in barrel['steps']]
    assert [d['decision']['reason'] for d in decisions]==['manual']+['source_default']*3+['confirming_source']*4+['source_default']
    assert all(d['snapshot'] is None for d in decisions[4:8])
    assert decisions[-1]['snapshot'] is not None and not barrel['applied'] and not barrel['writable']
    machine.fail(user('tufctl automation replay ${replay} --apply'))
    sample(json.dumps(dict(version=1,events=[dict(at_ms=1,source='ac',command='exited')])))
    machine.fail(user('tufctl automation replay /tmp/scenario.json'))
    machine.fail(user('tuf-control --automation-replay /tmp/scenario.json'))
    bench = 'tufctl bench compare ${benchmark}'
    report = json.loads(machine.succeed(user(bench+' --json')))
    assert report['offline'] and not report['writable'] and report['repetitions']==3
    assert report['changed_cpu_settings']==['sustained_power_w']
    assert round(report['elapsed_ms']['delta_percent'],2)==-10 and report['package_mj']['delta_percent']==12.5
    ordered = json.loads(machine.succeed(user('tufctl bench compare ${ordered} --json')))
    assert ordered['version']==2 and 'warm-ups excluded' in ordered['lines'][-1]
    assert report['version']==1 and 'restoration unknown' in report['lines'][-1]
    for key in ['elapsed_ms','package_mj','peak_mc','start_mc','repetitions']:
        assert ordered[key]==report[key],key
    assert not report['policy_files_checked'] and not ordered['policy_files_checked']
    for side,path in [('baseline','/tmp/base.json'),('candidate','/tmp/next.json')]:
        cfg=ordered[side]
        base=dict(platform=dict(mode='set',value='balanced'),cooling=dict(mode='factory'),cpu=dict(mode='stock'),gpu=dict(mode='preserve'),display_hz=dict(mode='preserve'))
        work=dict(name='Build',base=base,variants=dict(ac=dict(cpu=dict(mode='preset',value='build'))))
        store=dict(version=2,revision=cfg['revision'],workloads={cfg['workload']:work},presets=dict(cpu=dict(build=cfg['cpu'])),source_defaults={})
        machine.succeed('echo '+shlex.quote(json.dumps(store))+' >'+path)
    policies=' --policies /tmp/base.json /tmp/next.json'
    for path in ['${benchmark}','${ordered}']:
        checked=json.loads(machine.succeed(user('tufctl bench compare '+path+policies+' --json')))
        assert checked['policy_files_checked'] and checked['elapsed_ms']==report['elapsed_ms']
    mismatch=json.loads(machine.succeed('cat ${ordered}'))
    mismatch['candidate']['cpu']['sustained_power_w']=29
    sample(json.dumps(mismatch))
    machine.fail(user('tufctl bench compare /tmp/scenario.json'+policies))
    machine.fail(user('tuf-control --bench-compare /tmp/scenario.json'+policies))
    for field,value in [('restoration','pending'),('outcome','interrupted'),('repetitions',4)]:
        bad=json.loads(machine.succeed('cat ${ordered}'))
        bad[field]=value
        sample(json.dumps(bad))
        machine.fail(user('tufctl bench compare /tmp/scenario.json'))
        machine.fail(user('tuf-control --bench-compare /tmp/scenario.json'))
    machine.fail(user(bench+' --apply'))
    experiment = json.loads(machine.succeed('cat ${benchmark}'))
    experiment['candidate']['runs'][1]['outcome']='incorrect'
    sample(json.dumps(experiment))
    machine.fail(user('tufctl bench compare /tmp/scenario.json'))
    machine.fail(user('tuf-control --bench-compare /tmp/scenario.json'))
    machine.succeed('mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix')
    machine.succeed(user('timeout 35 ${gui}'),timeout=45)
    isolated()
  '';
}
