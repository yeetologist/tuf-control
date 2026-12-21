{ config, lib, pkgs, ... }:
let
  cfg = config.services.tuf-control;
in {
  config = lib.mkIf (cfg.enable && cfg.mode == "recovery") (lib.mkMerge [ (import ./console-isolation.nix { inherit lib; }) {
    assertions = [{
      assertion = !cfg.takeOwnership;
      message = "Recovery cannot run legacy ownership hooks.";
    }];
    environment.systemPackages = [ (pkgs.callPackage ./recovery-package.nix {}) ];
    boot.kernelParams = [ "tuf_control.recovery=1" ];
    systemd.units."tuf-controld.service".enable = lib.mkForce false;
    systemd.tmpfiles.rules = [ "f /run/tuf-control.lock 0600 root root -" ];
  } ]);
}
