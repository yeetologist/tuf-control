pkgs:
if pkgs.lib.versionAtLeast pkgs.rustc.version "1.100" then pkgs.rustPackages
else pkgs.rustPackages_1_100 or (throw "GPUI 0.3 requires Rust 1.100. Update nixpkgs or remove tuf-control.inputs.nixpkgs.follows.")
