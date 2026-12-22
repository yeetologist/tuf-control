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
  options.services.tuf-control = {
    testBoots = lib.mkEnableOption "isolated TUF baseline, managed and console recovery boot entries";
    recoveryBoot = lib.mkEnableOption "standalone console recovery boot entry";
  };
  config = lib.mkIf (cfg.enable && !config.isSpecialisation) {
    assertions = [{
      assertion = !(cfg.recoveryBoot && cfg.mode == "recovery");
      message = "recoveryBoot cannot be nested inside a standalone recovery console.";
    }];
    specialisation = lib.mkMerge [
      (lib.mkIf cfg.testBoots {
        tuf-baseline = isolated "baseline";
        tuf-managed = isolated "managed";
      })
      (lib.mkIf (cfg.testBoots || cfg.recoveryBoot) {
        tuf-recovery.configuration.services.tuf-control = {
          mode = lib.mkForce "recovery";
          takeOwnership = lib.mkForce false;
        };
      })
    ];
  };
}
