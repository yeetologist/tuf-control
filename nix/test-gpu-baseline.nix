{ pkgs }:
let
  sensor = pkgs.writeText "gpu-sensor.py" ''
    import json, pathlib, socket
    root=pathlib.Path('/run/cpu')
    with socket.socket(socket.AF_UNIX) as service:
        service.bind('/run/tuf-nvml.sock')
        service.listen()
        while True:
            peer,_=service.accept()
            with peer:
                address=peer.recv(128).decode()
                assert address=='0000:01:00.0'
                fault=(root/'gpu-state').read_text().strip()
                capped=fault=='capped'
                slowdown=fault in ['HW_POWER_BRAKE_SLOWDOWN','HW_THERMAL_SLOWDOWN','SW_THERMAL_SLOWDOWN']
                data=dict(address=address, temperature_c={'hot':76,'limit':88,'capped':87}.get(fault,50),
                    graphics_mhz=1920,software_power_cap=capped,
                    default_limit_mw=55000,enforced_limit_mw=55000,driver_limit_mw=None,
                    busy_percent=98 if fault=='load' or capped else 4,draw_mw=54000 if capped else 14000,
                    hardware_or_thermal_slowdown=slowdown,throttle_query_error=None,
                    unrecognized_throttle_mask=None,throttle_reasons=fault if slowdown else 'SW_POWER_CAP' if capped else 'GPU_IDLE')
                peer.sendall(json.dumps(data).encode()+b'\n')
  '';
  peer = pkgs.writeText "gpu-peer.py" ''
    import json, socket, sys, time, pathlib
    state=pathlib.Path('/run/cpu/gpu-state')
    with socket.socket(socket.AF_UNIX) as peer:
        peer.settimeout(3)
        peer.connect('/run/tuf-control/control.sock')
        case=sys.argv[1]
        request=dict(op='benchmark_gpu')
        if case=='capped':request['mode']='standard'
        elif case not in ['drop','hot','load']:request['mode']='stress15'
        peer.sendall(json.dumps(dict(version=1,request=request)).encode()+bytes(1))
        def message():
            tag=peer.recv(1)
            if tag==b'{':return json.loads(tag+peer.makefile('rb').read())
            if tag==b'T':
                size=int.from_bytes(peer.recv(2,socket.MSG_WAITALL),'little')
                reading=json.loads(peer.recv(size,socket.MSG_WAITALL))
                if reading['power_capped']:
                    assert reading['graphics_mhz']==1920 and reading['sample']['gpu']['temperature_c']==87
                return reading['sample']['at_ms']
            assert tag==b'P',tag
            stamp=peer.recv(8,socket.MSG_WAITALL)
            assert len(stamp)==8
            return int.from_bytes(stamp,'little')
        start=message()
        assert isinstance(start,int),start
        if case=='drop': sys.exit(0)
        state.write_text(case)
        try:
            if case in ['hot','limit']:
                assert 'temperature' in message()['error']
            elif 'SLOWDOWN' in case:
                assert case in message()['error']
            elif case=='early':
                peer.sendall(b'F')
                assert 'incomplete' in message()['error']
            elif case=='wake':
                while True:
                    item=message()
                    if isinstance(item,dict):
                        assert 'system wake' in item['error'],item
                        break
            else:
                previous=start
                duration=60000 if case=='capped' else 5000
                while previous-start<duration:
                    stamp=message()
                    assert isinstance(stamp,int) and previous<stamp,stamp
                    previous=stamp
                peer.sendall(b'F')
                data=message()['result']
                assert data['fixture']=='filaments-v1' and data['saturation_observed'] and not data['applied']
                assert data['environment_rechecked'] and data['elapsed_ms']>=5000
                assert 'report' not in data and not data['stability_verified']
                if case=='capped':
                    assert data['mode']=='standard' and data['peak_gpu_c']==87 and data['elapsed_ms']>=60000
                    assert data['power_capped_samples']>=45 and data['sample_count']>=data['power_capped_samples']
                    assert 'samples' not in data and len(json.dumps(data))<4096
                else:
                    assert data['peak_gpu_c']==50 and data['mode']=='quick' and len(data['samples'])>=5
        finally:
            state.write_text('idle')
  '';
in {
  service = {
    requires = [ "fixture.service" ];
    after = [ "fixture.service" ];
    serviceConfig = {
      ExecStart = "${pkgs.python3}/bin/python ${sensor}";
      UMask = "0077";
    };
  };
  script = ''
    with subtest('Native GPU baseline: preview, headroom, disconnect, abort and supervised completion'):
        state='/run/cpu/gpu-state'
        preview=json.loads(machine.succeed(op('bench gpu')))
        assert not preview['started'] and not preview['applied'] and 'Filaments' in preview['scope']
        for option,duration in [('quick',5),('standard',60),('stress 5',300),('stress 15',900),('stress 30',1800),('stress 60',3600)]:
            info=json.loads(machine.succeed(op('bench gpu '+option)))
            assert not info['started'] and info['duration_seconds']==duration
        for invalid in ['stress','stress 0','stress 120','standard --apply','stress 5 --confirm-stress --confirm-stress']:
            machine.fail(op('bench gpu '+invalid))
        cmd=op('bench gpu --confirm-stress')+' 2>&1'
        machine.fail(op('bench gpu --apply'))
        machine.fail('tufctl bench gpu --confirm-stress')
        machine.succeed('echo hot >'+state)
        assert 'temperature' in machine.fail(cmd)
        machine.succeed('echo idle >'+state)
        ac='/run/cpu/sys/class/power_supply/ACAD/online'
        machine.succeed('echo 0 >'+ac)
        assert 'conventional AC' in machine.fail(cmd)
        machine.succeed('echo 1 >'+ac)
        for case in ['drop','hot','load','early','limit','HW_POWER_BRAKE_SLOWDOWN','HW_THERMAL_SLOWDOWN','SW_THERMAL_SLOWDOWN','capped']:
            machine.succeed("su -s /bin/sh operator -c '${pkgs.python3}/bin/python ${peer} "+case+"'")
            machine.wait_until_succeeds('flock -n /run/tuf-control.lock true',timeout=4)
        wake="su -s /bin/sh operator -c '${pkgs.python3}/bin/python ${peer} wake'"
        machine.succeed('(set +e; '+wake+'; echo $? >/tmp/gpu-wake-code) </dev/null >/tmp/gpu-wake-log 2>&1 &')
        machine.wait_until_succeeds('grep -qx wake '+state,timeout=5)
        machine.succeed('sleep 6; tuf-controld resume-event')
        machine.wait_until_succeeds('test -s /tmp/gpu-wake-code',timeout=5)
        machine.succeed('grep -qx 0 /tmp/gpu-wake-code || { cat /tmp/gpu-wake-log; exit 1; }')
        machine.wait_until_succeeds('flock -n /run/tuf-control.lock true',timeout=4)
        machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal} && grep -qx balanced /run/cpu/sys/firmware/acpi/platform_profile')
  '';
}
