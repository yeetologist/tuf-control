{ config, lib, pkgs, ... }:
let
  isolation = import ./console-isolation.nix { inherit lib; };
  cfg = config.services.tuf-control;
  mode = cfg.muxConsoleMode;
  flag = "tuf_control.mux_console=${mode}";
  expected = pkgs.writeText "tuf-mux-${mode}.json" (builtins.toJSON {
    inherit mode;
    vfio_enable = false;
    vfio_save = false;
    always_reboot = false;
    no_logind = false;
    logout_timeout_s = 180;
    hotplug_type = "None";
  });
in {
  imports = [ (isolation // { systemd = isolation.systemd // {
    units = removeAttrs isolation.systemd.units [ "supergfxd.service" ];
  }; }) ];
  options.services.tuf-control.muxConsoleMode = lib.mkOption {
    type = lib.types.enum [ "AsusMuxDgpu" "Hybrid" ];
    description = "Expected source mode for this standalone supervised MUX console.";
  };
  config = {
    assertions = [{
      assertion = cfg.enable && cfg.mode == "managed" && cfg.graphicsSwitch
        && !cfg.testBoots && !cfg.nativeCooling && !cfg.managedCpu && !cfg.niriSession
        && !cfg.lactCurve && !cfg.dynamicBoostTrial && !cfg.nativeAccessories;
      message = "A supervised MUX console needs standalone Managed graphics switching without tuning.";
    }];
    boot.kernelParams = [ flag ];
    systemd.services.tuf-controld = {
      unitConfig.ConditionKernelCommandLine = flag;
      serviceConfig.ProtectKernelTunables = lib.mkForce true;
    };
    systemd.services.supergfxd = {
      unitConfig.ConditionKernelCommandLine = flag;
      serviceConfig = {
        BindReadOnlyPaths = [ "${expected}:/etc/supergfxd.conf" ];
        ReadOnlyPaths = [ "/sys" ];
        TimeoutStartSec = 10;
      };
    };
  };
}
