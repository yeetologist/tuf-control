{ pkgs }:
let
  python = pkgs.python3.withPackages (p: [ p.python-xlib ]);
  close = pkgs.writeText "close-window.py" ''
    import sys
    from Xlib import X, display, protocol
    d = display.Display()
    w = d.create_resource_object('window', int(sys.argv[1]))
    w.send_event(protocol.event.ClientMessage(
        window=w, client_type=d.intern_atom('WM_PROTOCOLS'),
        data=(32, [d.intern_atom('WM_DELETE_WINDOW'), X.CurrentTime, 0, 0, 0])))
    d.sync()
  '';
in pkgs.writeShellScript "test-offline-curve" ''
  set -euo pipefail
  [[ $EUID != 0 ]]
  ${python}/bin/python3 - <<'PY'
  import json, os, subprocess, tempfile
  from pathlib import Path
  def reject(path):
      for args, code in [(['tufctl','gpu','draft'],1), (['tufctl','gpu','review'],1), (['tuf-control','--vf-draft'],2)]:
          result = subprocess.run([*args, path], capture_output=True, timeout=4)
          assert result.returncode == code and not result.stdout and b'expected' in result.stderr.lower(), result
  original = Path('/tmp/draft.json').read_text()
  with tempfile.TemporaryDirectory() as directory:
      path = Path(directory) / 'ambiguous.json'
      for key, extra in [('writable', '"writable":true,'), ('offset_mhz', r'"offset_\u006dhz":-99,')]:
          field = json.dumps(key) + ':'
          bad = original.replace(field, extra + field, 1)
          assert bad != original and json.loads(bad) == json.loads(original)
          path.write_text(bad)
          reject(path)
          assert path.read_text() == bad
      snapshot = json.loads(Path('/tmp/sample.json').read_text())
      evidence = snapshot['vf_curve']['evidence']
      exposures = evidence['exposures']
      for bad in [[[-10,65],exposures],dict(evidence,graphics_p0=[-10,65]),dict(evidence,exposures=exposures*2),dict(exposures=exposures)]:
          snapshot['vf_curve']['evidence'] = bad
          path.write_text(json.dumps(snapshot))
          reject(path)
      path.unlink()
      path.symlink_to('/tmp/draft.json')
      reject(path)
      path.unlink()
      os.mkfifo(path)
      reject(path)
      path.unlink()
      path.write_bytes(original.encode().ljust(262144, b' '))
      subprocess.run(['tufctl','gpu','review',path,'--json'], check=True, stdout=subprocess.DEVNULL, timeout=4)
      with path.open('ab') as file:
          file.write(b' ')
      reject(path)
  PY
  export DISPLAY=:9 XDG_RUNTIME_DIR=$(mktemp -d) LP_NUM_THREADS=2
  export VK_DRIVER_FILES=${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json
  export PATH=${pkgs.lib.makeBinPath [ pkgs.xdotool pkgs.xclip pkgs.jq ]}:$PATH
  ${pkgs.xvfb}/bin/Xvfb :9 -screen 0 1280x900x24 -nolisten tcp -noreset -ac &
  server=$!
  trap 'kill "$server"' EXIT
  for i in {1..50}; do [[ -S /tmp/.X11-unix/X9 ]] && break; sleep .1; done
  tuf-control --gpu-compare /tmp/sample.json /tmp/sample.json &
  comparison=$!
  window=$(timeout 12 xdotool search --sync --onlyvisible --name 'Offline graphics comparison')
  ${python}/bin/python3 ${close} "$window"
  wait "$comparison"
  jq '.active_nvidia="0000:01:00.0"' /tmp/sample.json >/tmp/import.json
  cat >/tmp/config.yaml <<'YAML'
  gpus:
    10DE:2860-1043:35A8-0000:01:00.0:
      mem_clock_offsets: {0: 777}
      nvidia_gpu_vf_curve:
        7: {voltage: 865, clockspeed_offset: 50}
  YAML
  tufctl gpu import-lact /tmp/import.json /tmp/config.yaml >/tmp/imported.json
  jq -e '.changes==[{"index":7,"delta_mhz":-10}] and .writable==false and .points[0].reported.offset_mhz==60' /tmp/imported.json
  tuf-control --vf-import-lact /tmp/import.json /tmp/config.yaml &
  imported=$!
  window=$(timeout 12 xdotool search --sync --onlyvisible --name 'Offline V/F draft')
  xdotool windowfocus "$window"
  sleep .6
  xdotool key ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e --slurpfile expected /tmp/imported.json '. == $expected[0]'
  ${python}/bin/python3 ${close} "$window"
  wait "$imported"
  tuf-control --vf-draft /tmp/draft.json &
  editor=$!
  window=$(timeout 12 xdotool search --sync --onlyvisible --name 'Offline V/F draft')
  xdotool windowfocus "$window"
  sleep .6
  xdotool key --delay 150 l ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e '.changes == [{"index":12,"delta_mhz":-15}] and .writable == false'
  xdotool key --delay 150 ctrl+z v shift+Right shift+Up ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e '.changes == [] and .writable == false and .evidence.graphics_p0.min_mhz == -10'
  xdotool key --delay 150 ctrl+z ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e --slurpfile input /tmp/draft.json '. == $input[0]'
  xdotool key --delay 150 ctrl+shift+z ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e '.changes == []'
  request_close() {
    ${python}/bin/python3 ${close} "$window"
    sleep .5
  }
  request_close
  kill -0 "$editor"
  xdotool key --delay 150 Escape Up ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e '.changes == [{"index":7,"delta_mhz":1},{"index":12,"delta_mhz":1}]'
  xdotool key --delay 150 Escape Up ctrl+c
  sleep .5
  timeout 3 xclip -o -sel clipboard | jq -e '.changes == [{"index":7,"delta_mhz":1},{"index":12,"delta_mhz":2}]'
  request_close
  kill -0 "$editor"
  xdotool key ctrl+Down
  request_close
  kill -0 "$editor"
  request_close
  wait "$editor"
''
