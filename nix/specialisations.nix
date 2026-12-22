{ config, lib, ... }:
let
  cfg = config.services.tuf-control;
  isolated = mode: {
    configuration = {
      services.tuf-control = {
        mode = lib.mkForce mode;
        takeOwnership = lib.mkForce false;
      };
      services.asusd.enable = lib.mkForce false;
      services.tlp.enable = lib.mkForce false;
      services.lact.enable = lib.mkForce false;
      services.tuned.enable = lib.mkForce false;
      services.auto-cpufreq.enable = lib.mkForce false;
      services.power-profiles-daemon.enable = lib.mkForce false;
      programs.gamemode.enable = lib.mkForce false;
      services.supergfxd.enable = lib.mkDefault config.services.supergfxd.enable;
    };
  };
in {
  options.services.tuf-control.testBoots = lib.mkEnableOption "isolated TUF baseline, managed and console recovery boot entries";
  config = lib.mkIf (cfg.enable && cfg.testBoots && !config.isSpecialisation) {
    specialisation.tuf-baseline = isolated "baseline";
    specialisation.tuf-managed = isolated "managed";
    specialisation.tuf-recovery.configuration.services.tuf-control = {
      mode = lib.mkForce "recovery";
      takeOwnership = lib.mkForce false;
    };
  };
}
