{ pkgs }:
let
  display = pkgs.writeShellScript "tuf-render-display" ''
    set -euo pipefail
    value=$(${pkgs.coreutils}/bin/timeout -s KILL 0.5 ${pkgs.xprop}/bin/xprop -root -len 1 RESOURCE_MANAGER 2>/dev/null)
    [[ $value == 'RESOURCE_MANAGER(STRING) = "'?*'"' ]]
  '';
  watch = pkgs.writeShellScript "tuf-watch-render" ''
    set -euo pipefail
    [[ $EUID != 0 ]]
    IFS= read -r -n 1 -t 1 pulse && [[ $pulse == Y ]] || exit 1
    ${display} </dev/null || exit 78
    ${pkgs.furmark}/bin/furmark --demo furmark-vk --gpu-index 0 \
      --width 800 --height 600 --no-resize --max-time 5 --no-score-box --print-render-speed </dev/null &
    renderer=$!
    while kill -0 "$renderer" 2>/dev/null; do
      if ! IFS= read -r -n 1 -t 1 pulse || [[ $pulse != Y ]]; then
        kill -KILL "$renderer" 2>/dev/null || true
        exit 1
      fi
    done
    wait "$renderer" && exit 0
    status=$?
    log=/tmp/furmark-furmark.log
    if [[ -f $log && ! -L $log && -r $log ]]; then
      ${pkgs.coreutils}/bin/head -c 65536 "$log" | ${pkgs.gawk}/bin/awk '
        /\[GpuMonitor\] DRM: scanning GPUs/ { stage="monitor" }
        /\[Vulkan2\] \[ GPU 0 \]/ { stage="vulkan" }
        /FurMark \(GeeXLab engine\) started ok[.]/ { stage="engine" }
        /cannot open default display!/ { stage="display-error" }
        /Display size: width=[0-9]+, height=[0-9]+/ { stage="display" }
        /X11 window resolution: [0-9]+x[0-9]+/ { stage="window" }
        /frame [0-9]+ ; FPS:/ { stage="frame" }
        END { if (stage) printf "\ntuf-render-log:%s\n", stage }
      ' || true
    fi
    exit "$status"
  '';
in pkgs.writeShellScript "tuf-render" ''
  set -euo pipefail
  [[ $EUID != 0 && $EUID == "$UID" && $DISPLAY =~ ^:[0-9]{1,3}$ && $1 =~ ^0000:[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]$ ]]
  x=/tmp/.X11-unix/X''${DISPLAY#:}
  icd=/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json
  pci=/sys/bus/pci/devices/$1
  [[ -S $x && -r $icd && $(<"$pci/power/runtime_status") == active ]]
  [[ $(<"$pci/vendor") == 0x10de && $(<"$pci/device") == 0x2860 ]]
  render=$(${pkgs.coreutils}/bin/realpath -e "/dev/dri/by-path/pci-$1-render")
  card=$(${pkgs.coreutils}/bin/realpath -e "/dev/dri/by-path/pci-$1-card")
  [[ $render =~ ^/dev/dri/renderD[0-9]+$ && $card =~ ^/dev/dri/card[0-9]+$ ]]
  for node in /dev/nvidiactl /dev/nvidia0 /dev/nvidia-modeset "$card" "$render"; do
    [[ -c $node && -r $node && -w $node ]]
  done
  [[ -x ${pkgs.furmark}/bin/furmark ]]
  if [[ $# == 2 && $2 == check ]]; then exit 0; fi
  if [[ $# == 2 && $2 == check-display ]]; then
    exec ${pkgs.coreutils}/bin/timeout -s KILL 1 ${pkgs.bubblewrap}/bin/bwrap \
      --die-with-parent --unshare-user --unshare-net --unshare-pid --new-session \
      --clearenv --setenv HOME /tmp/home --setenv DISPLAY "$DISPLAY" --setenv LANG C \
      --ro-bind /nix/store /nix/store --dev /dev --tmpfs /tmp --dir /tmp/home --ro-bind "$x" "$x" ${display}
  fi
  [[ $# == 1 ]]
  exec ${pkgs.bubblewrap}/bin/bwrap --die-with-parent --unshare-user --unshare-net --unshare-pid --new-session \
    --clearenv --setenv HOME /tmp/home --setenv DISPLAY "$DISPLAY" --setenv LANG C --setenv XDG_RUNTIME_DIR /tmp/session \
    --setenv __GL_SHADER_DISK_CACHE 0 --setenv VK_DRIVER_FILES "$icd" --setenv VK_ICD_FILENAMES "$icd" \
    --setenv LD_LIBRARY_PATH /run/opengl-driver/lib:${pkgs.vulkan-loader}/lib --setenv USER test --setenv PATH /run/bin \
    --ro-bind /run/current-system/sw/bin /run/bin --ro-bind /etc/os-release /etc/os-release --ro-bind /nix/store /nix/store \
    --ro-bind /sys /sys --proc /proc --ro-bind /proc/driver/nvidia /proc/driver/nvidia --dev /dev \
    --dev-bind /dev/nvidiactl /dev/nvidiactl --dev-bind /dev/nvidia0 /dev/nvidia0 --dev-bind /dev/nvidia-modeset /dev/nvidia-modeset \
    --dev-bind "$render" "$render" --dev-bind "$card" "$card" --ro-bind /run/opengl-driver /run/opengl-driver \
    --tmpfs /tmp --dir /tmp/home --perms 0700 --dir /tmp/session --ro-bind "$x" "$x" --chdir /tmp/home \
    ${pkgs.coreutils}/bin/timeout -s KILL 8 ${watch}
''
