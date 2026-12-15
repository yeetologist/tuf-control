{ pkgs ? import <nixpkgs> {} }:
with pkgs;
let rustTools = import ./nix/toolchain.nix pkgs; libs = [ libxkbcommon libxcb libx11 wayland vulkan-loader fontconfig freetype openssl ];
in mkShell {
  nativeBuildInputs = [ pkg-config ] ++ (with rustTools; [ cargo rustc rustfmt clippy ]);
  buildInputs = libs;
  LD_LIBRARY_PATH = lib.makeLibraryPath libs + ":/run/opengl-driver/lib";
}
