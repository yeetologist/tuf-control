{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "tuf-recover";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../crates ../compat ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "-p" "tuf-recover" ];
  cargoTestFlags = [ "-p" "tuf-recover" ];
  meta.mainProgram = "tuf-recover";
}
