{ config, lib, ... }:
let
  cfg = config.services.tuf-control;
  audioUnits = [
    "pipewire.socket" "pipewire-pulse.socket" "pipewire.service" "pipewire-pulse.service"
    "wireplumber.service" "wireplumber@.service" "pipewire-session-manager.service"
    "pulseaudio.socket" "pulseaudio.service"
  ];
  masks = lib.genAttrs audioUnits (_: { enable = lib.mkForce false; });
in {
  assertions = [{
    assertion = cfg.enable && cfg.mode == "recovery" && !cfg.testBoots;
    message = "Audio isolation requires a standalone TUF recovery console.";
  }];
  systemd.units = masks;
  systemd.user.units = masks;
}
