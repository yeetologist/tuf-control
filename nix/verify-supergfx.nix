{ config, lib, pkgs, ... }:
let
  cfg = config.services.tuf-control;
  verifyMode = cfg.verifyGraphicsMode;
  flag = if verifyMode == "Hybrid" then "tuf_control.verify_gpu=hybrid" else "tuf_control.verify_gpu=1";
  verifier = pkgs.callPackage ./supergfxctl { inherit verifyMode; };
in {
  imports = [ ./console-isolation.nix ];
  options.services.tuf-control.verifyGraphicsMode = lib.mkOption {
    type = lib.types.enum [ "AsusMuxDgpu" "Hybrid" ];
    default = "AsusMuxDgpu";
    description = "Fixed expected firmware mode for the isolated graphics readback console.";
  };
  config = {
    assertions = [{
      assertion = cfg.enable && cfg.mode == "observe" && !cfg.testBoots && !cfg.niriSession;
      message = "GPU verification requires a standalone Observe console.";
    }];
    boot.kernelParams = [ flag ];
    services.dbus.packages = [ verifier ];
    systemd.tmpfiles.rules = [ "d /run/tuf-mux 0700 root root -" ];
    systemd.services.tuf-supergfx-verify = {
      description = "FA507UI ${verifyMode} graphics readback only";
      unitConfig.ConditionKernelCommandLine = flag;
      environment.IS_SERVICE = "1";
      serviceConfig = {
        Type = "dbus";
        BusName = "org.supergfxctl.Daemon";
        ExecStart = "${verifier}/bin/supergfx-verify";
        Restart = "no";
        TimeoutStartSec = 10;
        RuntimeMaxSec = 120;
        NoNewPrivileges = true;
        CapabilityBoundingSet = "";
        PrivateDevices = true;
        PrivateNetwork = true;
        ProtectHome = true;
        ProtectSystem = "strict";
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        ProtectControlGroups = true;
        ReadOnlyPaths = [ "/sys" "/run/tuf-mux" ];
        RestrictAddressFamilies = [ "AF_UNIX" ];
        RestrictNamespaces = true;
        SystemCallFilter = [ "@system-service" "~@mount" ];
      };
    };
  };
}
