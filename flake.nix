{
  description = "TUF Control for the ASUS FA507UI";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  outputs = {self, nixpkgs}: let
    system = "x86_64-linux";
    pkgs = nixpkgs.legacyPackages.${system};
    backend = pkgs.callPackage ./nix/supergfxctl {};
    verifier = verifyMode: pkgs.callPackage ./nix/supergfxctl { inherit verifyMode; };
    app = pkgs.callPackage ./nix/package.nix {};
    recovery = pkgs.callPackage ./nix/recovery-package.nix {};
    identity = pkgs.callPackage ./nix/supergfxctl/identify-package.nix { inherit backend; };
    testHost = options: (nixpkgs.lib.nixosSystem {
      inherit system;
      modules = [ ./nix/module.nix { services.tuf-control = { enable = true; } // options; system.stateVersion = "26.05"; } ];
    }).config;
    observe = testHost {};
    managed = testHost { mode = "managed"; };
    baseline = testHost { mode = "baseline"; };
    legacy = testHost { takeOwnership = true; testBoots = true; };
    testBoot = name: legacy.specialisation.${name}.configuration;
    rescue = testBoot "tuf-recovery";
    central = c: let units = c.systemd.services; in
      units ? tuf-controld && !(c.systemd.sockets ? tuf-controld)
      && !(units ? tuf-initialize) && !(units ? tuf-restore)
      && !(c.systemd.timers ? tuf-power)
      && !c.services.asusd.enable && !c.services.lact.enable;
  in {
    packages.${system} = {
      tuf-recover = recovery;
      supergfxctl-fa507ui = backend;
      supergfx-verify-fa507ui = verifier "AsusMuxDgpu";
      supergfx-verify-hybrid-fa507ui = verifier "Hybrid";
      supergfx-identify-fa507ui = identity;
      test-supergfx-verify = import ./nix/test-supergfx.nix { inherit pkgs; package = app; verifyMode = "AsusMuxDgpu"; };
      test-supergfx-verify-hybrid = import ./nix/test-supergfx.nix { inherit pkgs; package = app; verifyMode = "Hybrid"; };
      test-supergfx-return = import ./nix/test-supergfx.nix { inherit pkgs backend; package = app; console = true; };
      test-supergfx = import ./nix/test-supergfx.nix { inherit pkgs backend; package = app; };
      test-mux-dedicated = import ./nix/test-supergfx.nix { inherit pkgs backend; package = app; controllerSwitch = true; muxConsole = "AsusMuxDgpu"; };
      test-mux-hybrid = import ./nix/test-supergfx.nix { inherit pkgs backend; package = app; controllerSwitch = true; muxConsole = "Hybrid"; };
      test-supergfx-switch = import ./nix/test-supergfx.nix { inherit pkgs backend; package = app; controllerSwitch = true; };
      tuf-session = app;
      default = app; tuf-control = app; tufctl = app; tuf-controld = app;
      test-legacy-order = import ./nix/test-legacy-order.nix { inherit pkgs; package = app; };
      test-controller = import ./nix/test.nix { inherit pkgs; package = app; };
      test-automation = import ./nix/test-automation.nix { inherit pkgs; package = app; };
      test-cooling = import ./nix/test-cooling.nix { inherit pkgs; package = app; };
      test-cpu = import ./nix/test-cpu.nix { inherit pkgs; package = app; };
      test-session = import ./nix/test-session.nix { inherit pkgs; package = app; };
      test-partial-boot = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; guiHandoff = true; handoff = true; partialBoot = true; };
      test-gui-handoff = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; guiHandoff = true; handoff = true; };
      test-render-handoff = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; render = true; handoff = true; };
      test-render = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; render = true; };
      test-powerd-handoff = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; handoff = true; };
      test-powerd-replacement = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; replacement = true; };
      test-powerd = import ./nix/test-graphics.nix { inherit pkgs; package = app; trial = true; };
      test-lact-audit = import ./nix/test-graphics.nix { inherit pkgs; package = app; private = true; };
      test-graphics = import ./nix/test-graphics.nix { inherit pkgs; package = app; };
      test-accessories = import ./nix/test-accessories.nix { inherit pkgs; package = app; };
      test-upower = import ./nix/test-upower.nix { inherit pkgs; package = app; };
      test-pci-return = import ./nix/test-pci-return.nix { inherit pkgs; };
      test-guarded-pci = import ./nix/test-guarded-pci.nix { inherit pkgs; };
      test-pair = import ./nix/test-pair.nix { inherit pkgs; };
      test-hda-return = import ./nix/test-hda-return.nix { inherit pkgs; };
      test-audio-isolation = import ./nix/test-audio-isolation.nix { inherit pkgs; };
      test-recovery = import ./nix/test-recovery.nix { inherit pkgs; };
      test-central-deployment = import ./nix/test-central-deployment.nix { inherit pkgs; package = app; };
    };
    devShells.${system}.default = import ./shell.nix { inherit pkgs; };
    nixosModules.default = import ./nix/module.nix;

    checks.${system} = {
      package = app;
      inherit recovery;
      central-deployment = import ./nix/check-central-deployment.nix { inherit nixpkgs pkgs system; };
      module = assert legacy.systemd.sockets.tuf-controld.socketConfig.Accept;
        assert (testBoot "tuf-baseline").services.tuf-control.mode == "baseline";
        assert (testBoot "tuf-managed").services.tuf-control.mode == "managed";
        assert (testBoot "tuf-managed").services.supergfxd.enable;
        assert rescue.services.tuf-control.mode == "recovery";
        assert rescue.systemd.defaultUnit == "multi-user.target";
        assert !rescue.services.supergfxd.enable && !rescue.hardware.nvidia.dynamicBoost.enable;
        assert !(rescue.systemd.services ? tuf-controld) && !(rescue.systemd.sockets ? tuf-controld);
        assert !rescue.systemd.units."tuf-controld.service".enable;
        assert !rescue.systemd.units."tuf-restore.service".enable;
        assert !rescue.systemd.units."asusd.service".enable;
        assert !(builtins.elem "tuf_control.recovery=1" legacy.boot.kernelParams);
        assert central (testBoot "tuf-baseline") && central (testBoot "tuf-managed");
        assert !(managed.systemd.services ? "tuf-powerd@") && !(observe.systemd.services ? "tuf-powerd@");
        assert !(managed.systemd.sockets ? tuf-nvml) && !(observe.systemd.sockets ? tuf-nvml);
        assert central observe && central managed && central baseline;
        assert observe.services.tuf-control.mode == "observe";
        assert observe.systemd.services.tuf-controld.serviceConfig.ProtectKernelTunables;
        assert managed.systemd.services.tuf-controld.serviceConfig.StateDirectory == "tuf-control-central";
        pkgs.runCommand "tuf-module-check" {} "touch $out";
    };
  };
}
