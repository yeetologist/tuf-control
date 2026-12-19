{ config, lib, ... }:
let
  cfg = config.services.tuf-control;
  isolated = builtins.elem cfg.mode [ "baseline" "managed" "recovery" ];
in {
  config = lib.mkIf (cfg.enable && isolated && config.services.upower.enable) {
    services.udev.extraRules = ''
      ACTION!="remove", SUBSYSTEM=="power_supply", ATTR{type}=="Battery", ENV{POWER_SUPPLY_SCOPE}!="Device", ATTR{[dmi/id]board_name}=="FA507UI", ENV{CHARGE_LIMIT}=""
    '';
  };
}
