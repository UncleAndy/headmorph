{
  description = "HeadMorph development environment";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachSystem [ "x86_64-linux" "aarch64-linux" ] (system:
      let
        pkgs = import nixpkgs { inherit system; };

        pkgConfigPath = pkgs.lib.makeSearchPath "lib/pkgconfig" [
          pkgs.pipewire.dev
          pkgs.alsa-lib.dev
          pkgs.gtk4.dev
          pkgs.glib.dev
          pkgs.pango.dev
          pkgs.cairo.dev
          pkgs.gdk-pixbuf.dev
          pkgs.graphene.dev
          pkgs.harfbuzz.dev
          pkgs.vulkan-headers
        ];
      in {
        devShells.default = pkgs.mkShell {
          name = "headmorph-dev";

          nativeBuildInputs = with pkgs; [
            pkg-config
            clang
            rustc
            cargo
            rustfmt
            clippy
          ];

          buildInputs = with pkgs; [
            glibc.dev
            alsa-lib
            pipewire
            gtk4
          ];

          PKG_CONFIG_PATH = pkgConfigPath;
          BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${pkgs.glibc.dev}/include";
          LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
            pkgs.alsa-lib
            pkgs.pipewire
            pkgs.gtk4
          ];
        };
      });
}
