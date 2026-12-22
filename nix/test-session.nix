{ pkgs, package }:
let
  compositor = pkgs.writeText "niri-fixture.py" ''
    import json, os, socket, time, threading, select
    from pathlib import Path
    root = Path(os.environ["XDG_RUNTIME_DIR"])
    listener = socket.socket(socket.AF_UNIX)
    (root / "niri.test.sock").unlink(missing_ok=True)
    listener.bind(str(root / "niri.test.sock"))
    listener.listen()
    def mode(rate):
        return dict(width=1920, height=1080, refresh_rate=rate, is_preferred=rate==59940)
    def output(name):
        layout = dict(x=200 if name=="eDP-8" else -1720, y=0, width=1536, height=864, scale=1.25, transform="Normal")
        return dict(name=name, make="Fake", model="Fixture", modes=[mode(59940),mode(165003)], current_mode=0, is_custom_mode=False, logical=layout, vrr_supported=True, vrr_enabled=False)
    panel = output("eDP-8")
    outputs = {"eDP-8":panel,"DP-2":output("DP-2")}
    def events(stream):
        with stream:
            windows = [dict(id=1,app_id="org.test.Writer",is_focused=True,title="private doc"),dict(id=2,app_id="other-private",is_focused=False)]
            def send(data):
                stream.sendall((json.dumps(data)+"\n").encode())
            send(dict(Ok="Handled"))
            send(dict(WindowsChanged=dict(windows=windows)))
            time.sleep(0.15)
            windows[0]['title'] = 'updated private doc'
            send(dict(WindowOpenedOrChanged=dict(window=windows[0])))
            if (root / 'transient').exists():
                send(dict(WindowFocusChanged=dict(id=2)))
                send(dict(WindowFocusChanged=dict(id=1)))
            try:
                while not select.select([stream],[],[],0.02)[0]:
                    event=root / 'event'
                    if event.exists():
                        send(json.loads(event.read_text()))
                        event.unlink()
                assert stream.recv(1) == b""
            except ConnectionResetError:
                pass
            with (root / "closed").open("a") as log:
                print("closed",file=log)
    while True:
        client, _ = listener.accept()
        with client, client.makefile('r') as f:
            for line in f:
                req = json.loads(line)
                if req == "EventStream":
                    with (root / "streams").open("a") as log:
                        print("stream",file=log)
                    threading.Thread(target=events,args=(client.dup(),),daemon=True).start()
                    break
                if req == "Outputs":
                    reply = dict(Outputs=outputs)
                elif req == "Windows":
                    with (root / "samples").open("a") as log:
                        print("sample",file=log)
                    switch = root / "switch-focus"
                    focused = not switch.exists()
                    switch.unlink(missing_ok=True)
                    reply = dict(Windows=[dict(app_id="org.test.Writer",is_focused=focused,title="private doc"),dict(app_id="other-private",is_focused=not focused)])
                else:
                    assert req["Output"]["output"] == "eDP-8"
                    a = req["Output"]["action"]
                    if "Mode" in a:
                        m = a["Mode"]["mode"]["Specific"]
                        assert m["width"] == 1920 and m["height"] == 1080
                        panel["current_mode"] = [59.94,165.003].index(m["refresh"])
                        time.sleep(0.65)
                    else:
                        v = a["Vrr"]["vrr"]
                        assert v["on_demand"] is False
                        panel["vrr_enabled"] = v["vrr"]
                    with (root / "commands").open("a") as log:
                        print(line.strip(), file=log)
                    reply = dict(OutputConfigChanged="Applied")
                client.sendall((json.dumps(dict(Ok=reply))+"\n").encode())
  '';
in pkgs.testers.runNixOSTest {
  name = "tuf-session";
  nodes.machine = { ... }: {
    imports = [ ./module.nix ];
    users.users.operator = { isNormalUser = true; uid = 1100; linger = true; };
    services.tuf-control = { enable = true; inherit package; mode = "managed"; niriSession = true; users = [ "operator" ]; };
    systemd.tmpfiles.rules = [
      "d /run/fixture/power/ACAD 0755 root root -"
      "f /run/fixture/power/ACAD/type 0644 root root - Mains"
      "d /run/fixture/power/BAT9 0755 root root -"
      "f /run/fixture/power/BAT9/type 0644 root root - Battery"
      "f /run/fixture/power/BAT9/present 0644 root root - 1"
      "f /run/fixture/power/BAT9/charge_control_end_threshold 0644 root root - 80"
      "f /run/fixture/power/ACAD/online 0644 root root - 1"
      "f /run/fixture/cpuinfo 0644 root root - model name: AMD Ryzen 9 8945H"
      "d /run/fixture/dmi 0755 root root -"
      "f /run/fixture/dmi/product_name 0644 root root - FA507UI"
      "f /run/fixture/dmi/board_name 0644 root root - FA507UI"
    ];
    systemd.services.tuf-controld.serviceConfig.BindReadOnlyPaths = [
      "/run/fixture/dmi:/sys/class/dmi/id"
      "/run/fixture/cpuinfo:/proc/cpuinfo"
      "/run/fixture/power:/sys/class/power_supply"
    ];
    systemd.user.services.fake-niri.serviceConfig.ExecStart = "${pkgs.python3}/bin/python ${compositor}";
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    import json
    machine.start()
    machine.wait_for_unit("tuf-controld.service")
    machine.wait_for_unit("user@1100.service")
    def user(cmd):
        return "su -s /bin/sh operator -c 'export XDG_RUNTIME_DIR=/run/user/1100; " + cmd + "'"
    def op(args):
        return user("tufctl display " + args + " --json")
    def display(args):
        return json.loads(machine.succeed(op(args)))
    machine.fail("tuf-session")
    machine.fail(op("status"))
    machine.succeed(user("systemctl --user set-environment NIRI_SOCKET=/run/user/1100/niri.test.sock; systemctl --user start tuf-session"))
    machine.wait_until_succeeds("test -S /run/user/1100/tuf-session.sock", timeout=10)
    machine.fail(op("refresh 165.003 --apply"))
    machine.succeed(user("systemctl --user start fake-niri"))
    machine.wait_until_succeeds(op("status"), timeout=20)
    status = display("status")
    assert status["panel"] == "eDP-8" and status["writable"], status
    before = status["desktop"]
    marker = "/var/lib/tuf-bench/active.json"
    machine.succeed("mkdir -m700 /var/lib/tuf-bench; echo interrupted >"+marker)
    blocked = display("status")
    assert not blocked["writable"] and "benchmark" in blocked["policy_error"],blocked
    machine.fail(op("refresh 165.003 --apply"))
    machine.succeed("grep -qx interrupted "+marker+" && rm "+marker)
    locked = json.loads(machine.succeed("flock -n /run/tuf-control.lock "+op("status")))
    assert not locked["writable"] and "transaction or benchmark" in locked["policy_error"],locked
    import shlex
    apps = user("tufctl explain --apps --json")
    machine.fail(apps)
    watch="tufctl explain --apps --watch --json"
    machine.fail(user(watch))
    machine.succeed('test ! -e /run/user/1100/streams')
    store = json.loads(machine.succeed(user("tufctl policy status --json")))["store"]
    store["permissions"]["automatic_switching"] = True
    store["rules"] = [dict(id="opened",workload="compile",priority=20,when=dict(running="org.test.Writer")),dict(id="front",workload="gaming",priority=80,when=dict(focused="org.test.Writer"))]
    machine.succeed("echo "+shlex.quote(json.dumps(store))+" >/tmp/store.json")
    machine.succeed(user("tufctl policy save /tmp/store.json --json"))
    plain = user("tufctl explain --json")
    original = json.loads(machine.succeed(plain))
    assert original["application_rules"] and not original["application_sample"] and not original["matches"]
    machine.succeed("test ! -e /run/user/1100/samples")
    result = json.loads(machine.succeed(apps))
    assert result["application_sample"] and not result["applied"] and result["decision"].get("rule")=="front", result
    assert [m["id"] for m in result["matches"]] == ["front","opened"]
    assert all(private not in json.dumps(result) for private in ["org.test.Writer","other-private","private doc"])
    assert "application_interval_ms" not in result
    stable = user("tufctl explain --apps --stable --json")
    pair = json.loads(machine.succeed(stable))
    assert 500 <= pair["application_interval_ms"] <= 1500 and pair["decision"] == result["decision"], pair
    assert "Two matching window samples" in pair["lines"][0] and not pair["applied"]
    assert all(private not in json.dumps(pair) for private in ["org.test.Writer","other-private","private doc"])
    machine.succeed("touch /run/user/1100/transient")
    assert "focus changed" in machine.fail(stable+" 2>&1")
    machine.succeed("rm /run/user/1100/transient; touch /run/user/1100/switch-focus")
    assert "focus changed" in machine.fail(stable+" 2>&1")
    assert json.loads(machine.succeed(plain))["decision"] == original["decision"]
    root='/run/user/1100/'
    def start_watch():
        machine.succeed(user('cd '+root+'; rm -f watch-code; ('+watch+' >watch-log 2>watch-err; echo $? >watch-code) </dev/null >/dev/null 2>&1 &'))
        machine.wait_until_succeeds('test -s '+root+'watch-log',timeout=8)
        return watched()
    def watched():
        rows=[json.loads(line) for line in machine.succeed('cat '+root+'watch-log').splitlines()]
        for row in rows:
            assert row['application_watch'] and row['preview_only'] and row['application_sample'] and not row['applied'],row
            assert 'manual_activation' not in row and all(v not in json.dumps(row) for v in ['other-private','private doc','org.test.Writer']),row
        return rows[-1]
    def event(message,rule):
        before=len(machine.succeed('cat '+root+'watch-log').splitlines())
        machine.succeed('cd '+root+'; echo '+shlex.quote(json.dumps(message))+' >next; mv next event')
        machine.wait_until_succeeds(f'cd {root}; test ! -e event && test $(wc -l <watch-log) -gt {before}',timeout=5)
        assert watched()['decision'].get('rule')==rule,watched()
    def stopped():
        machine.wait_until_succeeds('cd '+root+'; test -s watch-code && test $(cat watch-code) != 0',timeout=8)
        machine.succeed('cd '+root+'; ! grep -Eq "private|org.test.Writer" watch-err')
    assert start_watch()['decision']['rule']=='front'
    assert 'already active' in machine.fail(user(watch)+' 2>&1')
    assert display('status')['writable']
    event(dict(WindowFocusChanged=dict(id=2)),'opened')
    event(dict(WindowClosed=dict(id=1)),None)
    event(dict(WindowOpenedOrChanged=dict(window=dict(id=4,app_id='org.test.Writer',is_focused=True,title='private doc'))),'front')
    assert json.loads(machine.succeed(plain))['decision']==original['decision']
    machine.succeed(user('systemctl --user stop fake-niri'))
    stopped()
    machine.succeed(user('systemctl --user start fake-niri'))
    machine.wait_until_succeeds(op('status'),timeout=10)
    restarted=display('status')['desktop']
    assert restarted['compositor_pid']!=before['compositor_pid'] and restarted['outputs']==before['outputs']
    before=restarted
    assert start_watch()['decision']['rule']=='front'
    store=json.loads(machine.succeed(user('tufctl policy status --json')))['store']
    store['rules'][1]['priority']=81
    machine.succeed('echo '+shlex.quote(json.dumps(store))+' >/tmp/store.json')
    machine.succeed(user('tufctl policy save /tmp/store.json --json'))
    stopped()
    assert start_watch()['revision']==2
    machine.succeed('test $(wc -l <'+root+'samples) = 7 && test ! -e '+root+'commands')
    machine.fail(op("refresh 165 --apply"))
    assert display("refresh 165.003")["target"]["current_mode"] == 1
    assert not display("refresh 59.940 --apply")["changed"]
    machine.succeed("test ! -e /run/user/1100/commands")
    trial = display("refresh 165.003 --apply")
    assert trial["verified"] and not trial["kept"]
    stopped()
    machine.fail(user(watch))
    machine.fail(op("vrr on --apply"))
    machine.fail(op("keep invalid"))
    machine.fail(apps)
    active = display("status")
    assert not active["writable"] and active["pending"]["matches"] and active["desktop"]["outputs"]["eDP-8"]["current_mode"] == 1
    machine.succeed("echo interrupted >"+marker)
    machine.fail(op("keep " + trial["pending_id"]))
    assert display("revert " + trial["pending_id"])["restored"]
    machine.succeed("grep -qx interrupted "+marker+" && rm "+marker)
    assert display("status")["desktop"] == before
    trial = display("vrr on --apply")
    assert display("keep " + trial["pending_id"])["kept"]
    assert display("status")["desktop"]["outputs"]["eDP-8"]["vrr_enabled"]
    trial = display("vrr off --apply")
    machine.wait_until_succeeds("test ! -e /run/user/1100/tuf-display-pending.json", timeout=21)
    assert display("status")["desktop"]["outputs"]["eDP-8"]["vrr_enabled"]
    machine.fail(op("keep " + trial["pending_id"]))
    display("refresh 165.003 --apply")
    machine.succeed(user("systemctl --user restart tuf-session"))
    machine.wait_until_succeeds(op("status"), timeout=10)
    interrupted = display("status")
    assert not interrupted["writable"] and "interrupted" in interrupted["error"]
    machine.fail(op("refresh 59.940 --apply"))
    machine.fail(apps)
    machine.succeed("test $(wc -l </run/user/1100/samples) = 7")
    machine.fail(user(watch))
    machine.succeed("test $(wc -l </run/user/1100/streams) = 6")
    machine.succeed("test $(wc -l </run/user/1100/closed) = 5")
    machine.succeed("test $(wc -l </run/user/1100/commands) = 6")
  '';
}
