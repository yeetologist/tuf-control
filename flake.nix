{
  description = "TUF Control for the ASUS FA507UI";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  outputs = {self, nixpkgs}: let
    system = "x86_64-linux";
    pkgs = nixpkgs.legacyPackages.${system};
    app = pkgs.callPackage ./nix/package.nix {};
    testHost = nixpkgs.lib.nixosSystem {
      inherit system;
      modules = [ ./nix/module.nix { services.tuf-control.enable = true; system.stateVersion = "26.05"; } ];
    };
  in {
    packages.${system} = { default = app; tuf-control = app; tufctl = app; tuf-controld = app; };
    devShells.${system}.default = import ./shell.nix { inherit pkgs; };
    nixosModules.default = import ./nix/module.nix;
    checks.${system} = {
      package = app;
      module = assert testHost.config.systemd.sockets.tuf-controld.socketConfig.Accept;
        assert !testHost.config.services.power-profiles-daemon.enable;
        pkgs.runCommand "tuf-module-check" {} "touch $out";
    };
  };
}
