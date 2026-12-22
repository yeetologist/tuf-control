{ nixpkgs, pkgs, system }:
let
  lib = nixpkgs.lib;
  evalHost = extra: (lib.nixosSystem {
    inherit system;
    modules = [
      ./module.nix
      { system.stateVersion = "26.05"; fileSystems."/" = { device = "nodev"; fsType = "ext4"; }; boot.loader.grub.enable = false; }
      extra
    ];
  }).config;
  failed = cfg: builtins.map (a: a.message) (builtins.filter (a: !a.assertion) cfg.assertions);
  expectFail = needle: extra:
    let msgs = failed (evalHost extra);
    in builtins.any (m: lib.hasInfix needle m) msgs;
  writers = [
    "asusd.service" "asus-shutdown.service" "tlp.service" "lactd.service"
    "power-profiles-daemon.service" "auto-cpufreq.service" "tuned.service"
    "tuf-restore.service" "tuf-initialize.service"
  ];
  legacyUnits = [ "tuf-controld.socket" "tuf-controld@.service" ];
  consoleWriters = writers ++ legacyUnits ++ [
    "tuf-clean-shutdown.service" "tuf-power.timer" "supergfxd.service" "nvidia-powerd.service"
  ];
  observe = evalHost { services.tuf-control.enable = true; };
  centralFull = evalHost {
    services.upower.enable = true;
    users.users.operator.isNormalUser = true;
    services.tuf-control = {
      enable = true;
      mode = "managed";
      nativeCooling = true;
      managedCpu = true;
      nativeAccessories = true;
      niriSession = true;
      nvmlProbe = true;
      graphicsSwitch = true;
      recoveryBoot = true;
      users = [ "operator" ];
    };
  };
  centralRecovery = centralFull.specialisation.tuf-recovery.configuration;
  centralPowerd = evalHost {
    hardware.nvidia.package = pkgs.emptyDirectory;
    services.tuf-control = {
      enable = true;
      mode = "managed";
      nativeCooling = true;
      nvmlProbe = true;
      dynamicBoostTrial = true;
      recoveryBoot = true;
    };
  };
  tunedLegacy = evalHost {
    services.tuned.enable = true;
    services.tuf-control = {
      enable = true;
      takeOwnership = true;
      testBoots = true;
    };
  };
  defaultsOk =
    failed observe == []
    && observe.services.tuf-control.mode == "observe"
    && !observe.services.tuf-control.takeOwnership
    && !observe.services.tuf-control.testBoots
    && !observe.services.tuf-control.recoveryBoot
    && !observe.services.tuf-control.nativeCooling
    && !observe.services.tuf-control.managedCpu
    && !observe.services.tuf-control.nativeAccessories
    && !observe.services.tuf-control.niriSession
    && !observe.services.tuf-control.nvmlProbe
    && !observe.services.tuf-control.graphicsSwitch
    && !observe.services.tuf-control.dynamicBoostTrial
    && !observe.services.tuf-control.renderTrial
    && !observe.services.tuf-control.lactCurve
    && !observe.services.tuf-control.privateLactAudit
    && observe.systemd.services.tuf-controld.serviceConfig.ProtectKernelTunables
    && !(observe.systemd.services.tuf-controld.serviceConfig ? StateDirectory)
    && !(observe.systemd.sockets ? tuf-controld)
    && !(observe.systemd.sockets ? tuf-nvml)
    && !(observe.systemd.services ? tuf-initialize)
    && !(observe.systemd.services ? tuf-restore)
    && !(observe.systemd.services ? tuf-clean-shutdown)
    && !(observe.systemd.timers ? tuf-power)
    && observe.specialisation == {};
  centralFullOk =
    let
      svc = centralFull.systemd.services.tuf-controld;
      sc = svc.serviceConfig;
      nvmlSock = centralFull.systemd.sockets.tuf-nvml.socketConfig;
      nvmlSvc = centralFull.systemd.services."tuf-nvml@".serviceConfig;
      muxSvc = centralFull.systemd.services.supergfxd.serviceConfig;
    in failed centralFull == []
    && centralFull.services.tuf-control.mode == "managed"
    && !centralFull.services.tuf-control.takeOwnership
    && !(centralFull.systemd.sockets ? tuf-controld)
    && nvmlSock.SocketMode == "0600"
    && nvmlSock.MaxConnections == 1
    && nvmlSock.RemoveOnStop
    && nvmlSvc.DynamicUser
    && nvmlSvc.DevicePolicy == "closed"
    && nvmlSvc.ProtectKernelTunables
    && sc.StateDirectory == "tuf-control-central"
    && sc.StateDirectoryMode == "0700"
    && sc.RuntimeDirectory == "tuf-control"
    && sc.RuntimeDirectoryMode == "0750"
    && sc.UMask == "0077"
    && sc.Group == "tuf-control"
    && sc.NoNewPrivileges
    && sc.PrivateNetwork
    && sc.PrivateDevices
    && sc.ProtectSystem == "strict"
    && sc.ProtectHome
    && sc.CapabilityBoundingSet == ""
    && muxSvc.Restart == "no"
    && muxSvc.StateDirectory == "tuf-mux"
    && muxSvc.StateDirectoryMode == "0700"
    && centralFull.systemd.user.services.tuf-session.unitConfig.ConditionEnvironment == "NIRI_SOCKET"
    && !(centralFull.systemd.services ? tuf-initialize)
    && !(centralFull.systemd.services ? tuf-restore)
    && !(centralFull.systemd.services ? tuf-clean-shutdown)
    && !(centralFull.systemd.services ? "tuf-controld@")
    && !(centralFull.systemd.timers ? tuf-power)
    && centralFull.systemd.services ? tuf-resample
    && lib.hasInfix "tuf-controld power-event" centralFull.services.udev.extraRules
    && lib.hasInfix ''ENV{CHARGE_LIMIT}=""'' centralFull.services.udev.extraRules
    && !centralFull.services.asusd.enable
    && !centralFull.services.tlp.enable
    && !centralFull.services.lact.enable
    && !centralFull.services.tuned.enable
    && !centralFull.services.power-profiles-daemon.enable
    && !centralFull.services.auto-cpufreq.enable
    && !centralFull.programs.gamemode.enable
    && !centralFull.services.supergfxd.enable
    && builtins.all (u: !centralFull.systemd.units.${u}.enable) (writers ++ legacyUnits)
    && builtins.all (u: builtins.elem u svc.conflicts) writers
    && builtins.all (u: builtins.elem u svc.after) writers
    && builtins.elem "ryzen_smu" centralFull.boot.kernelModules
    && builtins.attrNames centralFull.specialisation == [ "tuf-recovery" ]
    && failed centralRecovery == []
    && centralRecovery.services.tuf-control.mode == "recovery"
    && centralRecovery.systemd.defaultUnit == "multi-user.target"
    && builtins.elem "tuf_control.recovery=1" centralRecovery.boot.kernelParams
    && !(builtins.elem "tuf_control.recovery=1" centralFull.boot.kernelParams)
    && !(centralRecovery.systemd.services ? tuf-controld)
    && !centralRecovery.systemd.units."tuf-controld.service".enable
    && builtins.all (u: !centralRecovery.systemd.units.${u}.enable) consoleWriters;
  centralPowerdOk =
    failed centralPowerd == []
    && centralPowerd.systemd.services ? "tuf-powerd@"
    && centralPowerd.systemd.services."tuf-powerd@".serviceConfig.RuntimeMaxSec == 16
    && centralPowerd.systemd.services."tuf-powerd@".serviceConfig.Restart == "no"
    && !centralPowerd.systemd.units."nvidia-powerd.service".enable
    && !(builtins.elem "ryzen_smu" centralPowerd.boot.kernelModules);
  tunedSpecialisationsOk =
    failed tunedLegacy.specialisation.tuf-baseline.configuration == []
    && failed tunedLegacy.specialisation.tuf-managed.configuration == []
    && failed tunedLegacy.specialisation.tuf-recovery.configuration == []
    && !tunedLegacy.specialisation.tuf-baseline.configuration.services.tuned.enable
    && !tunedLegacy.specialisation.tuf-managed.configuration.services.tuned.enable;
  negativesOk =
    expectFail "no managedCpu" {
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; nvmlProbe = true; managedCpu = true; dynamicBoostTrial = true; };
    }
    && expectFail "hardware.nvidia.dynamicBoost" {
      hardware.nvidia.dynamicBoost.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; nvmlProbe = true; dynamicBoostTrial = true; };
    }
    && expectFail "incompatible with nativeCooling" {
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; lactCurve = true; };
    }
    && expectFail "competing tuning and profile services" {
      services.lact.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; };
    }
    && expectFail "incompatible with nativeCooling" {
      services.lact.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; lactCurve = true; nvmlProbe = true; privateLactAudit = true; };
    }
    && expectFail "not stock supergfxd" {
      services.supergfxd.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; graphicsSwitch = true; };
    }
    && expectFail "takeOwnership is legacy-only" {
      services.tuf-control = { enable = true; mode = "managed"; takeOwnership = true; };
    }
    && expectFail "Recovery cannot run legacy ownership hooks" {
      services.tuf-control = { enable = true; mode = "recovery"; takeOwnership = true; };
    }
    && expectFail "Disable asusd and TLP" {
      services.asusd.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; };
    }
    && expectFail "Disable asusd and TLP" {
      services.tlp.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; };
    }
    && expectFail "competing tuning and profile services" {
      services.tuned.enable = true;
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; };
    }
    && expectFail "Managed CPU control requires nativeCooling" {
      services.tuf-control = { enable = true; mode = "managed"; managedCpu = true; };
    }
    && expectFail "no NixOS CPU governor writer" {
      powerManagement.cpuFreqGovernor = "performance";
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; managedCpu = true; };
    }
    && expectFail "ASUS accessory control requires isolated nativeCooling" {
      services.tuf-control = { enable = true; mode = "managed"; nativeAccessories = true; };
    }
    && expectFail "renderTrial requires dynamicBoostTrial" {
      services.tuf-control = { enable = true; mode = "managed"; renderTrial = true; };
    }
    && expectFail "without renderTrial" {
      services.tuf-control = { enable = true; mode = "managed"; nativeCooling = true; nvmlProbe = true; dynamicBoostTrial = true; renderTrial = true; dynamicBoostManualSequence = 1; };
    }
    && expectFail "recoveryBoot cannot be nested" {
      services.tuf-control = { enable = true; mode = "recovery"; recoveryBoot = true; };
    };
in
  assert defaultsOk;
  assert centralFullOk;
  assert centralPowerdOk;
  assert tunedSpecialisationsOk;
  assert negativesOk;
  pkgs.runCommand "tuf-central-deployment-check" {} "touch $out"
