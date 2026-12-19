{
  description = "TUF Control for the ASUS FA507UI";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  outputs = {self, nixpkgs}: let
    system = "x86_64-linux";
    pkgs = nixpkgs.legacyPackages.${system};
    app = pkgs.callPackage ./nix/package.nix {};
    testHost = options: (nixpkgs.lib.nixosSystem {
      inherit system;
      modules = [ ./nix/module.nix { services.tuf-control = { enable = true; } // options; system.stateVersion = "26.05"; } ];
    }).config;
    observe = testHost {};
    managed = testHost { mode = "managed"; };
    baseline = testHost { mode = "baseline"; };
    legacy = testHost { takeOwnership = true; testBoots = true; };
    testBoot = name: legacy.specialisation.${name}.configuration;
    central = c: let units = c.systemd.services; in
      units ? tuf-controld && !(c.systemd.sockets ? tuf-controld)
      && !(units ? tuf-initialize) && !(units ? tuf-restore)
      && !(c.systemd.timers ? tuf-power)
      && !c.services.asusd.enable && !c.services.lact.enable;
  in {
    packages.${system} = {
      default = app; tuf-control = app; tufctl = app; tuf-controld = app;
      test-controller = import ./nix/test.nix { inherit pkgs; package = app; };
      test-upower = import ./nix/test-upower.nix { inherit pkgs; package = app; };
    };
    devShells.${system}.default = import ./shell.nix { inherit pkgs; };
    nixosModules.default = import ./nix/module.nix;

    checks.${system} = {
      package = app;
      module = assert legacy.systemd.sockets.tuf-controld.socketConfig.Accept;
        assert (testBoot "tuf-baseline").services.tuf-control.mode == "baseline";
        assert (testBoot "tuf-managed").services.tuf-control.mode == "managed";
        assert (testBoot "tuf-managed").services.supergfxd.enable;
        assert central (testBoot "tuf-baseline") && central (testBoot "tuf-managed");
        assert central observe && central managed && central baseline;
        assert observe.services.tuf-control.mode == "observe";
        assert observe.systemd.services.tuf-controld.serviceConfig.ProtectKernelTunables;
        assert managed.systemd.services.tuf-controld.serviceConfig.StateDirectory == "tuf-control-central";
        pkgs.runCommand "tuf-module-check" {} "touch $out";
    };
  };
}
