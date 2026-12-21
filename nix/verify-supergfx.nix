{ config, lib, pkgs, ... }:
let
  cfg = config.services.tuf-control;
  verifier = pkgs.callPackage ./supergfxctl { verificationOnly = true; };
in {
  imports = [ ./console-isolation.nix ];
  assertions = [{
    assertion = cfg.enable && cfg.mode == "observe" && !cfg.testBoots && !cfg.niriSession;
    message = "Dedicated GPU verification requires a standalone Observe console.";
  }];
  boot.kernelParams = [ "tuf_control.verify_gpu=1" ];
  services.dbus.packages = [ verifier ];
  systemd.tmpfiles.rules = [ "d /run/tuf-mux 0700 root root -" ];
  systemd.services.tuf-supergfx-verify = {
    description = "FA507UI Dedicated graphics readback only";
    unitConfig.ConditionKernelCommandLine = "tuf_control.verify_gpu=1";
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
}
