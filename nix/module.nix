{ pkgs, ... }:
let
  daemon = pkgs.runCommand "tuf-controld" {
    nativeBuildInputs = [ pkgs.rustc pkgs.stdenv.cc ];
    TUF_RYZENADJ = "${pkgs.ryzenadj}/bin/ryzenadj";
  } ''
    mkdir -p src/bin $out/bin
    cp ${../src/limits.rs} src/limits.rs
    cp ${../src/bin/tuf-controld.rs} src/bin/tuf-controld.rs
    rustc --edition=2024 --cfg standalone --test src/bin/tuf-controld.rs -o tests
    ./tests
    rustc --edition=2024 --cfg standalone -O src/bin/tuf-controld.rs -o $out/bin/tuf-controld
  '';
  sandbox = {
      StateDirectory = "tuf-control";
      StateDirectoryMode = "0700";
      UMask = "0077";
      NoNewPrivileges = true;
      ProtectHome = true;
      ProtectSystem = "full";
      PrivateTmp = true;
      PrivateNetwork = true;
      PrivateDevices = true;
      CapabilityBoundingSet = "";
      ProtectKernelModules = true;
      RestrictAddressFamilies = [ "AF_UNIX" ];
  };
in {
  # Restart the short timer, not a running CPU transaction.
  services.udev.extraRules = ''
    ACTION=="change", SUBSYSTEM=="power_supply", KERNEL=="ACAD|ucsi-source-psy-*", RUN+="${pkgs.systemd}/bin/systemctl --no-block restart tuf-power.timer"
  '';
  systemd.timers.tuf-power.timerConfig = {
    OnActiveSec = "4s";
    AccuracySec = "1s";
    Unit = "tuf-restore.service";
  };
  systemd.services.tuf-restore = {
    description = "Restore TUF CPU policy";
    wantedBy = [ "multi-user.target" "suspend.target" "hibernate.target" "hybrid-sleep.target" "suspend-then-hibernate.target" ];
    after = [ "asusd.service" "power-profiles-daemon.service" "systemd-suspend.service" "systemd-hibernate.service" "systemd-hybrid-sleep.service" "systemd-suspend-then-hibernate.service" "tuf-clean-shutdown.service" ];
    unitConfig.ConditionPathExists = "/var/lib/tuf-control/policy";
    serviceConfig = sandbox // {
      Type = "oneshot";
      ExecStartPre = "${pkgs.coreutils}/bin/sleep 2";
      ExecStart = "${daemon}/bin/tuf-controld auto";
      TimeoutStartSec = 20;
    };
  };
  systemd.services.tuf-clean-shutdown = {
    description = "Clear TUF undervolt marker on orderly shutdown";
    wantedBy = [ "multi-user.target" ];
    serviceConfig = sandbox // {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${pkgs.coreutils}/bin/true";
      ExecStop = "${daemon}/bin/tuf-controld shutdown";
    };
  };
  users.groups.tuf-control = {};
  systemd.sockets.tuf-controld = {
    wantedBy = [ "sockets.target" ];
    socketConfig = {
      ListenStream = "/run/tuf-control.sock";
      Accept = true;
      SocketMode = "0660";
      SocketGroup = "tuf-control";
      MaxConnections = 4;
      RemoveOnStop = true;
    };
  };
  systemd.services."tuf-controld@" = {
    description = "TUF CPU profile request";
    serviceConfig = sandbox // {
      ExecStart = "${daemon}/bin/tuf-controld";
      StandardInput = "socket";
      StandardOutput = "socket";
      StandardError = "journal";
      RuntimeMaxSec = 15;
      TimeoutStopSec = 2;
    };
  };
}
