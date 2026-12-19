{ config, lib, ... }:
let
  cfg = config.services.tuf-control;
  managed = cfg.mode == "managed";
  baseline = cfg.mode == "baseline";
  isolated = managed || baseline;
in {
  config = lib.mkIf (cfg.enable && cfg.mode != "legacy") {
    assertions = [
      {
        assertion = !cfg.takeOwnership;
        message = "takeOwnership is legacy-only. Central modes never edit ASUS configuration.";
      }
      {
        assertion = !isolated || (!config.services.asusd.enable && !config.services.tlp.enable);
        message = "Disable asusd and TLP before using an isolated TUF battery backend.";
      }
      {
        assertion = !baseline || (!config.services.lact.enable && !config.services.power-profiles-daemon.enable && !config.services.auto-cpufreq.enable && !config.programs.gamemode.enable);
        message = "TUF baseline requires LACT, power-profiles-daemon, auto-cpufreq and GameMode disabled.";
      }
    ];
    services.udev.extraRules = ''
      ACTION=="add|change|remove", SUBSYSTEM=="power_supply", KERNEL=="ACAD|ucsi-source-psy-*", RUN+="${cfg.package}/bin/tuf-controld power-event"
    '' + lib.optionalString (isolated && config.services.upower.enable) ''
      ACTION!="remove", SUBSYSTEM=="power_supply", ATTR{type}=="Battery", ENV{POWER_SUPPLY_SCOPE}!="Device", ATTR{[dmi/id]board_name}=="FA507UI", ENV{CHARGE_LIMIT}=""
    '';
    environment.systemPackages = [ cfg.package ];
    users.groups.tuf-control = {};
    users.users = lib.genAttrs cfg.users (_: { extraGroups = [ "tuf-control" ]; });
    systemd.services.tuf-controld = {
      description = "TUF Control persistent controller (${cfg.mode})";
      wantedBy = [ "multi-user.target" ];
      environment = lib.optionalAttrs config.services.upower.enable { TUF_UPOWER_EXPECTED = "1"; };
      conflicts = lib.optionals isolated [ "asusd.service" "tlp.service" ];
      after = lib.optionals isolated [ "asusd.service" "tlp.service" ];
      unitConfig = {
        StartLimitIntervalSec = 60;
        StartLimitBurst = 3;
      };
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/tuf-controld ${cfg.mode}";
        Group = "tuf-control";
        RuntimeDirectory = "tuf-control";
        RuntimeDirectoryMode = "0750";
        UMask = "0077";
        Restart = "on-failure";
        RestartSec = 2;
        TimeoutStopSec = 5;
        PrivateDevices = true;
        PrivateNetwork = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = !managed;
        CapabilityBoundingSet = "";
        RestrictAddressFamilies = [ "AF_UNIX" ];
      } // lib.optionalAttrs managed {
        StateDirectory = "tuf-control-central";
        StateDirectoryMode = "0700";
        ReadWritePaths = [ "/run/tuf-control.lock" ];
      };
    };
    systemd.tmpfiles.rules = lib.optional managed "f /run/tuf-control.lock 0600 root root -";
  };
}
