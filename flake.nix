{
  description = "Native Quickshell wallpaper picker";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      runtimePath = pkgs.lib.makeBinPath [
        pkgs.bash
        pkgs.coreutils
        pkgs.imagemagick
      ];

      picker = pkgs.stdenv.mkDerivation {
        pname = "wallpaper-picker";
        version = "1.0.0";

        src = ./.;

        nativeBuildInputs = [
          pkgs.makeWrapper
        ];

        installPhase = ''
          runHook preInstall

          mkdir -p "$out/share/wallpaper-picker" "$out/bin"
          cp -r \
            shell.qml \
            Config.qml \
            WallpaperCard.qml \
            Carousel.qml \
            FilterBar.qml \
            scripts \
            "$out/share/wallpaper-picker/"

          makeWrapper ${pkgs.quickshell}/bin/qs "$out/bin/wallpaper-picker" \
            --add-flags "-p $out/share/wallpaper-picker/shell.qml" \
            --prefix PATH : ${runtimePath}

          runHook postInstall
        '';

        meta = {
          description = "Native Quickshell wallpaper picker for Hyprland and Noctalia";
          license = pkgs.lib.licenses.mit;
          platforms = [ system ];
        };
      };
    in
    {
      packages.${system}.default = picker;

      apps.${system}.default = {
        type = "app";
        program = "${picker}/bin/wallpaper-picker";
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [
          pkgs.cargo
          pkgs.clippy
          pkgs.pkg-config
          pkgs.rustc
          pkgs.rustfmt
          pkgs.libxkbcommon
        ];
      };
    };
}
