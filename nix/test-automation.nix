{ pkgs, package }:
let
  example = ../docs/examples/automation.json;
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
    machine.succeed('mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix')
    machine.succeed(user('timeout 35 ${gui}'),timeout=45)
    isolated()
  '';
}
