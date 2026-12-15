{ pkgs ? import <nixpkgs> {} }:
with pkgs;
let libs = [ libxkbcommon libxcb libx11 wayland vulkan-loader fontconfig freetype openssl ];
in mkShell {
  nativeBuildInputs = [ pkg-config cargo rustc rustfmt clippy ];
  buildInputs = libs;
  LD_LIBRARY_PATH = lib.makeLibraryPath libs + ":/run/opengl-driver/lib";
}
