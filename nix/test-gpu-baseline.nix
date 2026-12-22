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
                data=dict(address=address, temperature_c=76 if fault=='hot' else 50,
                    default_limit_mw=55000,enforced_limit_mw=55000,driver_limit_mw=None,
                    busy_percent=98 if fault=='load' else 4,draw_mw=14000,
                    hardware_or_thermal_slowdown=False,throttle_query_error=None,
                    unrecognized_throttle_mask=None,throttle_reasons='GPU_IDLE')
                peer.sendall(json.dumps(data).encode()+b'\n')
  '';
  peer = pkgs.writeText "gpu-peer.py" ''
    import json, socket, sys, time, pathlib
    state=pathlib.Path('/run/cpu/gpu-state')
    with socket.socket(socket.AF_UNIX) as peer:
        peer.settimeout(3)
        peer.connect('/run/tuf-control/control.sock')
        peer.sendall(json.dumps(dict(version=1,request=dict(op='benchmark_gpu'))).encode()+bytes(1))
        def message():
            tag=peer.recv(1)
            if tag==b'{':return json.loads(tag+peer.makefile('rb').read())
            assert tag==b'P',tag
            stamp=peer.recv(8,socket.MSG_WAITALL)
            assert len(stamp)==8
            return int.from_bytes(stamp,'little')
        start=message()
        assert isinstance(start,int),start
        if sys.argv[1]=='drop': sys.exit(0)
        state.write_text(sys.argv[1])
        try:
            if sys.argv[1]=='hot':
                assert 'temperature' in message()['error']
            else:
                previous=start
                while previous-start<5000:
                    stamp=message()
                    assert isinstance(stamp,int) and previous<stamp,stamp
                    previous=stamp
                peer.sendall(b'F')
                data=message()['result']
                assert data['fixture']=='filaments-v1' and data['saturation_observed'] and not data['applied']
                assert data['environment_rechecked'] and data['elapsed_ms']>=5000
                assert data['peak_gpu_c']==50 and 'report' not in data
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
        for case in ['drop','hot','load']:
            machine.succeed("su -s /bin/sh operator -c '${pkgs.python3}/bin/python ${peer} "+case+"'")
            machine.wait_until_succeeds('flock -n /run/tuf-control.lock true',timeout=4)
        machine.succeed(f'test ! -e {smu}/commands && test ! -e {journal} && grep -qx balanced /run/cpu/sys/firmware/acpi/platform_profile')
  '';
}
