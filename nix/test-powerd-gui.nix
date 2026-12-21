{ pkgs, delayedRefresh ? true }:
let
  python = pkgs.python3.withPackages (p: [ p.python-xlib ]);
  controls = pkgs.writeText "trial-controls.py" ''
    import json, os, socket, subprocess, sys, time
    from Xlib import X, display
    delayed_refresh=${if delayedRefresh then "True" else "False"}
    d = display.Display()
    w = d.create_resource_object('window',int(sys.argv[1]))
    def status():
        return json.loads(subprocess.check_output(['tufctl','gpu','powerd','status','--json'],timeout=3))['journal']
    def stage(name):
        journal=status()
        return journal if journal and journal['stage']==name else None
    def button(color, wide):
        geometry=w.get_geometry()
        h=geometry.height
        strip=w.get_image(43,0,1,h,X.ZPixmap,0xffffffff).data
        other=w.get_image(geometry.width-60,0,1,h,X.ZPixmap,0xffffffff).data
        def matches(line,y):
            return line[y*4:y*4+3]==bytes.fromhex(color)
        runs=[]
        start=0
        for y in range(h):
            if not matches(strip,y):
                if y-start>=26 and matches(other,(y+start)//2)==wide:
                    runs.append((start+y)//2)
                start=y+1
        if wide:
            return runs[-1] if runs else None
        isolated=[y for y in runs if all(y==other_y or abs(y-other_y)>70 for other_y in runs)]
        return isolated[-1] if isolated else None
    def wait_for(read):
        end=time.monotonic()+6
        while time.monotonic()<end:
            result=read()
            if result:
                return result
            time.sleep(.15)
        raise AssertionError('GUI state did not arrive: '+str(status()))
    def click(y):
        subprocess.run(['xdotool','mousemove','--window',sys.argv[1],'50',str(y),'click','1','mousemove','--window',sys.argv[1],'5','5'],check=True)
    def scroll_down():
        subprocess.run(['xdotool','mousemove','--window',sys.argv[1],'15','500','click','--repeat','20','--delay','12','5'],check=True)
        time.sleep(.3)
    if not delayed_refresh:
        assert (w.get_geometry().width,w.get_geometry().height)==(940,800)
        scroll_down()
    assert status() is None
    def automation():
        return json.loads(subprocess.check_output(['tufctl','explain','--json'],timeout=3))
    assert not automation()['paused']
    click(wait_for(lambda: button('3f332a',False)))
    if not delayed_refresh:
        scroll_down()
    confirm=wait_for(lambda: button('bee470',True))
    assert status() is None and not automation()['paused']
    click(confirm)
    running=wait_for(lambda: stage('running'))
    assert running['workload'] is None and running['observed']['enforced_limit_mw']==90567,running
    def revert_button():
        y=button('bee470',True)
        return y if y!=confirm else None
    revert=wait_for(revert_button)
    if delayed_refresh:
        with socket.socket(socket.AF_UNIX) as session:
            session.bind(os.environ['XDG_RUNTIME_DIR']+'/tuf-session.sock')
            session.settimeout(7)
            session.listen()
            def refresh():
                client,_=session.accept()
                client.settimeout(2)
                assert json.loads(client.makefile('r').readline())=={'op':'status'}
                return client
            with refresh() as delayed:
                click(revert)
                restored=wait_for(lambda: stage('restored'))
                with refresh() as current:
                    current.sendall(b'{"result":{}}\n')
                wait_for(lambda: button('bee470',True) is None and button('3f332a',False))
                delayed.sendall(b'{"result":{}}\n')
                time.sleep(.4)
                assert button('bee470',True) is None
    else:
        click(revert)
        restored=wait_for(lambda: stage('restored'))
        info=json.loads(subprocess.check_output(['tufctl','gpu','powerd','status','--json'],timeout=3))
        if info.get('manual_only'):
            assert info['start_blocker']
            wait_for(lambda: button('bee470',True) is None and button('3f332a',False) is None)
        else:
            wait_for(lambda: button('bee470',True) is None and button('3f332a',False))
    assert restored['id']==running['id'] and restored['reason']=='explicit revert',restored
    assert restored['restoration_verified'] and restored['after']['enforced_limit_mw']==55000,restored
  '';
in pkgs.writeShellScript "test-powerd-gui" ''
  set -euo pipefail
  [[ $EUID != 0 ]]
  export DISPLAY=:9 XDG_RUNTIME_DIR=$(mktemp -d) LP_NUM_THREADS=2
  export VK_DRIVER_FILES=${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json
  export PATH=${pkgs.xdotool}/bin:$PATH
  ${pkgs.xvfb}/bin/Xvfb :9 -screen 0 1100x2000x24 -nolisten tcp -noreset -ac &
  server=$!
  trap 'kill "$server"' EXIT
  for i in {1..50}; do [[ -S /tmp/.X11-unix/X9 ]] && break; sleep .1; done
  tuf-control &
  gui=$!
  trap 'kill "$gui" "$server"' EXIT
  window=$(timeout 12 xdotool search --sync --onlyvisible --name 'TUF Control')
  xdotool windowmove "$window" 0 0 ${pkgs.lib.optionalString delayedRefresh ''windowsize "$window" 940 1860''} windowfocus "$window"
  sleep 1
  ${python}/bin/python3 ${controls} "$window"
''
