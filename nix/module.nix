{config,pkgs,lib,...}:
let
  cfg = config.services.tuf-control;
  daemon = cfg.package;
  sandbox = {
      StateDirectory = "tuf-control";
      StateDirectoryMode = "0700";
      UMask = "0077";
      NoNewPrivileges = true;
      ProtectHome = true;
      ProtectSystem = "full";
      PrivateTmp = true;
      PrivateNetwork = true;
      PrivateDevices = true;
      CapabilityBoundingSet = "";
      ProtectKernelModules = true;
      RestrictAddressFamilies = [ "AF_UNIX" ];
  };
in {
  imports = [ ./central.nix ./charge-isolation.nix ./recovery.nix ./specialisations.nix ];
  options.services.tuf-control = {
    mode = lib.mkOption {
      type = lib.types.enum [ "legacy" "observe" "baseline" "managed" "recovery" ];
      default = if cfg.takeOwnership then "legacy" else "observe";
      description = "Observe by default; legacy keeps the old stack. Managed controls charging. Recovery boots without the controller for explicit offline repairs.";
    };
    enable = lib.mkEnableOption "FA507UI TUF Control";
    renderTrial = lib.mkEnableOption "supervised user-mode FurMark Vulkan verification with Managed Dynamic Boost";
    dynamicBoostTrial = lib.mkEnableOption "isolated 15-second NVIDIA Dynamic Boost trials on Managed AC";
    dynamicBoostSession = lib.mkEnableOption "manual watchdog-supervised NVIDIA Dynamic Boost sessions on Managed AC";
    dynamicBoostManualSequence = lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      default = null;
      description = "Restrict supervised Dynamic Boost to the specified next journal sequence and manual service-only trials.";
    };
    privateLactAudit = lib.mkEnableOption "private LACT socket and read-only GPU recovery audit (changes access and restarts an explicitly enabled LACT service on deployment)";
    lactCurve = lib.mkEnableOption "on-demand, read-only LACT NVIDIA V/F inspection in Managed mode without native cooling";
    nvmlProbe = lib.mkEnableOption "isolated on-demand active NVIDIA telemetry in Managed mode";
    graphicsSwitch = lib.mkEnableOption "guarded Hybrid/Dedicated graphics switching through the staged supergfxd backend in Managed mode";
    nativeAccessories = lib.mkEnableOption "experimental managed FA507UI overdrive and keyboard controls";
    niriSession = lib.mkEnableOption "unprivileged Niri display session and guarded Managed display trials";
    managedCpu = lib.mkEnableOption "experimental manual AC CPU transactions with RyzenAdj and verified native cooling";
    nativeCooling = lib.mkEnableOption "experimental managed ASUS profile and coordinated CPU/GPU curve transactions";
    users = lib.mkOption { type = lib.types.listOf lib.types.str; default = []; };
    package = lib.mkOption { type = lib.types.package; default = pkgs.callPackage ./package.nix {}; };
    takeOwnership = lib.mkEnableOption "coordinate ASUS EPP and platform switching; back up asusd.ron first";
  };
  config = lib.mkIf (cfg.enable && cfg.mode == "legacy") {
  assertions = [
    { assertion = !config.services.power-profiles-daemon.enable && !config.services.tlp.enable && !config.services.auto-cpufreq.enable;
      message = "Disable competing CPU profile services before enabling TUF Control."; }
  ];
  services.asusd.enable = true;
  services.supergfxd.enable = true;
  services.lact.enable = true;
  environment.systemPackages = [ daemon pkgs.ryzenadj ];
  boot.extraModulePackages = [ config.boot.kernelPackages.ryzen-smu ];
  boot.kernelModules = [ "ryzen_smu" ];
  users.users = lib.genAttrs cfg.users (_: {extraGroups = [ "tuf-control" ];});
  systemd.services.tuf-initialize = {
    description = "FA507UI boot fallback and platform ownership";
    before = [ "asusd.service" "tuf-restore.service" ];
    wantedBy = [ "multi-user.target" ];
    serviceConfig = {Type = "oneshot"; RemainAfterExit = true;};
    script = ''
      ${pkgs.gnugrep}/bin/grep -q FA507UI /sys/class/dmi/id/product_name || exit 0
      ${pkgs.gnugrep}/bin/grep -q 8945H /proc/cpuinfo || exit 0
      echo 0 > /sys/devices/system/cpu/cpufreq/boost
      ${lib.optionalString cfg.takeOwnership ''
        file=/etc/asusd/asusd.ron
        if test -f "$file"; then
          cp -n "$file" "$file.before-tuf" || test -f "$file.before-tuf"
          ${pkgs.gnused}/bin/sed -i -E 's/(platform_profile_linked_epp|change_platform_profile_on_ac|change_platform_profile_on_battery): true/\1: false/' "$file"
        fi
      ''}
    '';
  };
  services.udev.extraRules = ''
    ACTION=="change", SUBSYSTEM=="power_supply", KERNEL=="ACAD|ucsi-source-psy-*", RUN+="${pkgs.systemd}/bin/systemctl --no-block restart tuf-power.timer"
  '';
  systemd.timers.tuf-power.timerConfig = {
    OnActiveSec = "4s";
    AccuracySec = "1s";
    Unit = "tuf-restore.service";
  };
  systemd.services.tuf-restore = {
    description = "Restore TUF workload policy";
    wantedBy = [ "multi-user.target" "suspend.target" "hibernate.target" "hybrid-sleep.target" "suspend-then-hibernate.target" ];
    after = [ "multi-user.target" "asusd.service" "lactd.service" "systemd-suspend.service" "systemd-hibernate.service" "systemd-hybrid-sleep.service" "systemd-suspend-then-hibernate.service" "tuf-clean-shutdown.service" ];

    serviceConfig = sandbox // {
      Type = "oneshot";
      ExecStartPre = "${pkgs.coreutils}/bin/sleep 2";
      ExecStart = "${daemon}/bin/tuf-controld auto";
      TimeoutStartSec = 55;
    };
  };
  systemd.services.tuf-clean-shutdown = {
    description = "Clear TUF undervolt marker on orderly shutdown";
    wantedBy = [ "multi-user.target" ];
    serviceConfig = sandbox // {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${pkgs.coreutils}/bin/true";
      ExecStop = "${daemon}/bin/tuf-controld shutdown";
    };
  };
  users.groups.tuf-control = {};
  systemd.sockets.tuf-controld = lib.mkIf (cfg.mode == "legacy") {
    wantedBy = [ "sockets.target" ];
    socketConfig = {
      ListenStream = "/run/tuf-control.sock";
      Accept = true;
      SocketMode = "0660";
      SocketGroup = "tuf-control";
      MaxConnections = 4;
      RemoveOnStop = true;
    };
  };
  systemd.services."tuf-controld@" = lib.mkIf (cfg.mode == "legacy") {
    description = "TUF workload profile request";
    serviceConfig = sandbox // {
      ExecStart = "${daemon}/bin/tuf-controld";
      StandardInput = "socket";
      StandardOutput = "socket";
      StandardError = "journal";
      RuntimeMaxSec = 45;
      TimeoutStopSec = 2;
    };
  };
};
}
