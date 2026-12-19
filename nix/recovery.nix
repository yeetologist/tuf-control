{ config, lib, pkgs, ... }:
let
  cfg = config.services.tuf-control;
  writers = [
    "tuf-controld.service" "tuf-controld.socket" "tuf-controld@.service"
    "tuf-restore.service" "tuf-initialize.service" "tuf-clean-shutdown.service" "tuf-power.timer"
    "asusd.service" "asus-shutdown.service" "tlp.service" "lactd.service"
    "power-profiles-daemon.service" "auto-cpufreq.service" "tuned.service"
    "supergfxd.service" "nvidia-powerd.service"
  ];
in {
  config = lib.mkIf (cfg.enable && cfg.mode == "recovery") {
    assertions = [{
      assertion = !cfg.takeOwnership;
      message = "Recovery cannot run legacy ownership hooks.";
    }];
    environment.systemPackages = [ (pkgs.callPackage ./recovery-package.nix {}) ];
    boot.kernelParams = [ "tuf_control.recovery=1" ];
    systemd.defaultUnit = lib.mkForce "multi-user.target";
    systemd.units = lib.genAttrs writers (_: { enable = lib.mkForce false; });
    systemd.tmpfiles.rules = [ "f /run/tuf-control.lock 0600 root root -" ];
    services.displayManager.noctalia-greeter.enable = lib.mkForce false;
    services.greetd.enable = lib.mkForce false;
    services.asusd.enable = lib.mkForce false;
    services.tlp.enable = lib.mkForce false;
    services.lact.enable = lib.mkForce false;
    services.tuned.enable = lib.mkForce false;
    services.auto-cpufreq.enable = lib.mkForce false;
    services.power-profiles-daemon.enable = lib.mkForce false;
    services.supergfxd.enable = lib.mkForce false;
    hardware.nvidia.dynamicBoost.enable = lib.mkForce false;
    programs.gamemode.enable = lib.mkForce false;
  };
}
