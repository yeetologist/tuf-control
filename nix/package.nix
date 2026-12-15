{pkgs, lib, pkg-config, libxkbcommon, libxcb, libx11, wayland, vulkan-loader, fontconfig, freetype, openssl, makeWrapper}:
let libs = [ libxkbcommon libxcb libx11 wayland vulkan-loader fontconfig freetype openssl ]; in
(import ./toolchain.nix pkgs).rustPlatform.buildRustPackage {
  pname = "tuf-control";
  version = "0.1.0";
  src = lib.fileset.toSource { root = ../.; fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../crates ./renderer.sh ./tuf-control.desktop ]; };
  cargoLock.lockFile = ../Cargo.lock;
  nativeBuildInputs = [ pkg-config makeWrapper ];
  buildInputs = libs;
  buildType = "debug";
  checkType = "debug";
  cargoBuildFlags = [ "--workspace" ];
  cargoTestFlags = [ "--workspace" ];
  postInstall = ''
    wrapProgram $out/bin/tuf-control --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath libs}:/run/opengl-driver/lib --run "$(cat nix/renderer.sh)"
    install -Dm644 nix/tuf-control.desktop $out/share/applications/tuf-control.desktop
  '';
}
