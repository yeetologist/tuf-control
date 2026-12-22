{lib, rustPlatform, pkg-config, libxkbcommon, libxcb, libx11, wayland, vulkan-loader, fontconfig, freetype, openssl, makeWrapper, mesa}:
let libs = [ libxkbcommon libxcb libx11 wayland vulkan-loader fontconfig freetype openssl ]; in
rustPlatform.buildRustPackage {
  pname = "tuf-control";
  version = "0.1.0";
  src = lib.fileset.toSource { root = ../.; fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../crates ../compat ./renderer.sh ./tuf-control.desktop ]; };
  cargoLock.lockFile = ../Cargo.lock;
  nativeBuildInputs = [ pkg-config makeWrapper ];
  buildInputs = libs;
  buildType = "debug";
  checkType = "debug";
  cargoBuildFlags = [ "--workspace" ];
  cargoTestFlags = [ "--workspace" ];
  preCheck = ''
    export LD_LIBRARY_PATH=${lib.makeLibraryPath [ vulkan-loader ]}
    export VK_DRIVER_FILES=${mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json
    export VK_ICD_FILENAMES="$VK_DRIVER_FILES" TUF_TEST_LAVAPIPE=1 LP_NUM_THREADS=4
  '';
  postInstall = ''
    wrapProgram $out/bin/tuf-gpu-bench --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ vulkan-loader ]}:/run/opengl-driver/lib
    wrapProgram $out/bin/tuf-control --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath libs}:/run/opengl-driver/lib --run "$(cat nix/renderer.sh)"
    install -Dm644 nix/tuf-control.desktop $out/share/applications/tuf-control.desktop
  '';
}
