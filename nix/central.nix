{ config, lib, pkgs, ... }:
let
  cfg = config.services.tuf-control;
  managed = cfg.mode == "managed";
  private = managed && cfg.privateLactAudit;
  render = managed && cfg.renderTrial;
  launcher = import ./render.nix { inherit pkgs; };
  trial = managed && cfg.dynamicBoostTrial;
  driver = "${lib.getBin config.hardware.nvidia.package}/bin/nvidia-powerd";
  sessionLauncher = pkgs.writeShellScript "tuf-boost-session" ''
    test "$WATCHDOG_USEC" = 8000000 || exit 1
    ${cfg.package}/bin/tuf-controld boost-guard "$1" &
    unset WATCHDOG_USEC WATCHDOG_PID NOTIFY_SOCKET
    exec ${driver}
  '';
  powerService = session: {
      description = if session then "Supervised TUF NVIDIA Dynamic Boost session" else "Bounded TUF NVIDIA Dynamic Boost trial";
      path = [ pkgs.util-linux ];
      restartIfChanged = false;
      unitConfig = {
        StopPropagatedFrom = "tuf-controld.service";
        CollectMode = "inactive-or-failed";
        JobTimeoutSec = 5;
      };
      after = [ "tuf-controld.service" ];
      conflicts = [ "sleep.target" ];
      before = [ "sleep.target" ];
      serviceConfig = {
        Type = "dbus";
        BusName = "nvidia.powerd.server";
        ExecStart = if session then "${sessionLauncher} %i" else driver;
        Restart = "no";
        TimeoutStartSec = 4;
        TimeoutStopSec = 4;
        RuntimeMaxSec = if session then 3601 else 16;
        NoNewPrivileges = true;
        ProtectHome = true;
        PrivateTmp = true;
      } // lib.optionalAttrs session {
        RuntimeDirectory = "tuf-boost-%i";
        RuntimeDirectoryMode = "0700";
        UMask = "0077";
        NotifyAccess = "all";
        WatchdogSec = 8;
        WatchdogSignal = "SIGTERM";
      };
    };
  supervised = cfg.dynamicBoostManualSequence != null;
  graphicsSwitch = managed && cfg.graphicsSwitch;
  muxBackend = pkgs.callPackage ./supergfxctl {};
  nvml = managed && cfg.nvmlProbe;
  accessories = managed && cfg.nativeAccessories;
  cpu = managed && cfg.managedCpu;
  thermal = managed && cfg.nativeCooling;
  writers = [ "asusd.service" "asus-shutdown.service" "tlp.service" "lactd.service" "power-profiles-daemon.service" "auto-cpufreq.service" "tuned.service" "tuf-restore.service" "tuf-initialize.service" ];
  legacyUnits = [ "tuf-controld.socket" "tuf-controld@.service" ];
  baseline = cfg.mode == "baseline";
  isolated = managed || baseline;
in {
  config = lib.mkIf (cfg.enable && cfg.mode != "legacy" && cfg.mode != "recovery") {
    boot.extraModulePackages = lib.optional cpu config.boot.kernelPackages.ryzen-smu;
    boot.kernelModules = lib.optional cpu "ryzen_smu";
    environment.etc."tuf-control/render" = lib.mkIf render { source = launcher; };
    assertions = [
      {
        assertion = !cfg.dynamicBoostSession || (trial && cpu && !supervised);
        message = "Dynamic Boost sessions require managedCpu, dynamicBoostTrial and no manual sequence restriction.";
      }
      {
        assertion = !graphicsSwitch || !config.services.supergfxd.enable;
        message = "TUF graphics switching requires the pinned FA507UI backend, not stock supergfxd.";
      }
      {
        assertion = !private || (cfg.lactCurve && nvml && config.services.lact.enable && config.services.lact.package.version == "0.10.1" && !config.hardware.nvidia.dynamicBoost.enable);
        message = "Private LACT audit requires explicitly enabled LACT 0.10.1, lactCurve, nvmlProbe and no NVIDIA Dynamic Boost service.";
      }
      {
        assertion = !(managed && cfg.lactCurve && thermal);
        message = "LACT V/F inspection is incompatible with nativeCooling isolation.";
      }
      {
        assertion = !render || (trial && pkgs.furmark.version == "2.10.2");
        message = "renderTrial requires dynamicBoostTrial and separately licensed FurMark 2.10.2.";
      }
      {
        assertion = !supervised || (trial && !render);
        message = "dynamicBoostManualSequence requires Managed dynamicBoostTrial without renderTrial.";
      }
      {
        assertion = !trial || (nvml && thermal && !config.hardware.nvidia.dynamicBoost.enable);
        message = "Dynamic Boost trials require nativeCooling, nvmlProbe and the stock hardware.nvidia.dynamicBoost service disabled.";
      }
      {
        assertion = !accessories || thermal;
        message = "ASUS accessory control requires isolated nativeCooling deployment.";
      }
      {
        assertion = !cpu || (thermal && config.powerManagement.cpuFreqGovernor == null);
        message = "Managed CPU control requires nativeCooling and no NixOS CPU governor writer.";
      }
      {
        assertion = !cfg.takeOwnership;
        message = "takeOwnership is legacy-only. Central modes never edit ASUS configuration.";
      }
      {
        assertion = !isolated || (!config.services.asusd.enable && !config.services.tlp.enable);
        message = "Disable asusd and TLP before using an isolated TUF battery backend.";
      }
      {
        assertion = !(baseline || thermal) || (!config.services.tuned.enable && !config.services.lact.enable && !config.services.power-profiles-daemon.enable && !config.services.auto-cpufreq.enable && !config.programs.gamemode.enable);
        message = "TUF baseline and native cooling require competing tuning and profile services disabled.";
      }
    ];
    services.udev.extraRules = ''
      ACTION=="add|change|remove", SUBSYSTEM=="power_supply", KERNEL=="ACAD|ucsi-source-psy-*", RUN+="${cfg.package}/bin/tuf-controld power-event"
    '';
    environment.systemPackages = [ cfg.package ];
    users.groups.tuf-control = {};
    users.users = lib.genAttrs cfg.users (_: { extraGroups = [ "tuf-control" ]; });
    services.dbus.packages = lib.optional trial (lib.getBin config.hardware.nvidia.package) ++ lib.optional graphicsSwitch muxBackend;
    systemd.services.supergfxd = lib.mkIf graphicsSwitch {
      description = "Explicit FA507UI Hybrid/Dedicated staging only";
      environment.IS_SERVICE = "1";
      serviceConfig = {
        Type = "dbus";
        BusName = "org.supergfxctl.Daemon";
        Group = "tuf-control";
        ExecStart = "${muxBackend}/bin/supergfxd";
        Restart = "no";
        StateDirectory = "tuf-mux";
        StateDirectoryMode = "0700";
        NoNewPrivileges = true;
        CapabilityBoundingSet = "";
        PrivateDevices = true;
        PrivateNetwork = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelModules = true;
        ReadWritePaths = [ "/run/tuf-mux" "/sys/devices/platform/asus-nb-wmi/gpu_mux_mode" ];
        RestrictAddressFamilies = [ "AF_UNIX" ];
      };
    };
    systemd.services."tuf-powerd@" = lib.mkIf trial (powerService false);
    systemd.services."tuf-powerd-session@" = lib.mkIf cfg.dynamicBoostSession (powerService true);
    systemd.units = lib.mkIf thermal
      ((lib.genAttrs writers (_: { enable = lib.mkForce false; }))
        // (lib.genAttrs (legacyUnits ++ lib.optional trial "nvidia-powerd.service") (_: { enable = lib.mkForce false; })));
    systemd.user.services.tuf-session = lib.mkIf cfg.niriSession {
      description = "TUF Control Niri session";
      wantedBy = [ "graphical-session.target" ];
      partOf = [ "graphical-session.target" ];
      after = [ "niri.service" ];
      unitConfig.ConditionEnvironment = "NIRI_SOCKET";
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/tuf-session";
        UMask = "0077";
        Restart = "on-failure";
        RestartSec = 2;
        NoNewPrivileges = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
      };
    };
    systemd.sockets.tuf-nvml = lib.mkIf nvml {
      wantedBy = [ "sockets.target" ];
      socketConfig = {
        ListenStream = "/run/tuf-nvml.sock";
        Accept = true;
        SocketMode = "0600";
        MaxConnections = 1;
        RemoveOnStop = true;
      };
    };
    systemd.services."tuf-nvml@" = lib.mkIf nvml {
      description = "Single active NVIDIA telemetry sample";
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/tuf-controld nvml-sample";
        StandardInput = "socket";
        StandardOutput = "socket";
        StandardError = "journal";
        DynamicUser = true;
        User = "tuf-nvml";
        SupplementaryGroups = [ "video" ];
        NoNewPrivileges = true;
        CapabilityBoundingSet = "";
        PrivateDevices = true;
        BindPaths = [ "-/dev/nvidiactl" "-/dev/nvidia0" ];
        DevicePolicy = "closed";
        DeviceAllow = [ "/dev/nvidiactl rw" "/dev/nvidia0 rw" ];
        PrivateNetwork = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        RuntimeMaxSec = 5;
        TimeoutStopSec = 1;
      };
    };
    systemd.services.lactd = lib.mkIf private {
      environment.LACT_DAEMON_SOCKET_PATH = "/run/tuf-lact/lactd.sock";
      serviceConfig = {
        RuntimeDirectory = "tuf-lact";
        RuntimeDirectoryMode = "0700";
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" "AF_NETLINK" ];
        NoNewPrivileges = true;
      };
    };
    systemd.services.tuf-resample = {
      description = "Refresh passive TUF observations after sleep";
      wantedBy = [ "suspend.target" "hibernate.target" "hybrid-sleep.target" "suspend-then-hibernate.target" ];
      after = [ "systemd-suspend.service" "systemd-hibernate.service" "systemd-hybrid-sleep.service" "systemd-suspend-then-hibernate.service" ];
      serviceConfig = { Type = "oneshot"; ExecStart = "${cfg.package}/bin/tuf-controld resume-event"; };
    };
    systemd.services.tuf-controld = {
      description = "TUF Control persistent controller (${cfg.mode})";
      wantedBy = [ "multi-user.target" ];
      environment = lib.optionalAttrs config.services.upower.enable { TUF_UPOWER_EXPECTED = "1"; }
        // lib.optionalAttrs render { TUF_RENDER = "${launcher}"; }
        // lib.optionalAttrs trial { TUF_POWERD_TRIAL = if supervised then "manual" else "1"; }
        // lib.optionalAttrs cfg.dynamicBoostSession { TUF_POWERD_SESSION = "1"; }
        // lib.optionalAttrs supervised { TUF_POWERD_MANUAL_SEQUENCE = toString cfg.dynamicBoostManualSequence; }
        // lib.optionalAttrs private {
          TUF_LACT_PRIVATE = "1";
          TUF_LACT_FRAGMENT = "${config.services.lact.package}/lib/systemd/system/lactd.service";
          TUF_LACT_OVERRIDE = "${config.systemd.units."lactd.service".unit}/lactd.service";
        }
        // lib.optionalAttrs (managed && cfg.lactCurve) { TUF_LACT_CURVE = "1"; }
        // lib.optionalAttrs graphicsSwitch { TUF_GRAPHICS_SWITCH = "${muxBackend}/bin/supergfxd"; }
        // lib.optionalAttrs nvml { TUF_NVML = "1"; }
        // lib.optionalAttrs accessories { TUF_ACCESSORIES = "1"; }
        // lib.optionalAttrs cfg.niriSession { TUF_NIRI = "1"; }
        // lib.optionalAttrs cpu { TUF_RYZENADJ = "${pkgs.ryzenadj}/bin/ryzenadj"; }
        // lib.optionalAttrs thermal { TUF_NATIVE_COOLING = "1"; };
      conflicts = if thermal then writers else lib.optionals isolated [ "asusd.service" "tlp.service" ];
      after = if thermal then writers else lib.optionals isolated [ "asusd.service" "tlp.service" ];
      unitConfig = {
        StartLimitIntervalSec = 60;
        StartLimitBurst = 3;
      };
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/tuf-controld ${cfg.mode}";
        Group = "tuf-control";
        RuntimeDirectory = "tuf-control";
        RuntimeDirectoryMode = "0750";
        UMask = "0077";
        Restart = "on-failure";
        RestartSec = 2;
        TimeoutStopSec = 5;
        PrivateDevices = true;
        PrivateNetwork = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = !managed;
        CapabilityBoundingSet = "";
        RestrictAddressFamilies = [ "AF_UNIX" ];
      } // lib.optionalAttrs managed {
        StateDirectory = "tuf-control-central";
        StateDirectoryMode = "0700";
        ReadWritePaths = [ "/run/tuf-control.lock" ] ++ lib.optionals graphicsSwitch [ "/run/tuf-mux" "-/var/lib/tuf-mux" ];
      };
    };
    systemd.tmpfiles.rules = lib.optional managed "f /run/tuf-control.lock 0600 root root -" ++ lib.optional graphicsSwitch "d /run/tuf-mux 0700 root root -" ++ lib.optional graphicsSwitch "d /var/lib/tuf-mux 0700 root root -";
  };
}
