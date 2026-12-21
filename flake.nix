{
  description = "WallpaperPicker — native Rust wallpaper picker for Hyprland + Noctalia";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      lib = pkgs.lib;

      wallpaper-picker = pkgs.rustPlatform.buildRustPackage {
        pname = "wallpaper-picker";
        version = "1.0.0";

        src = lib.fileset.toSource {
          root = ./rs;
          fileset = lib.fileset.unions [
            ./rs/Cargo.toml
            ./rs/Cargo.lock
            ./rs/src
            ./rs/tests
          ];
        };

        cargoLock.lockFile = ./rs/Cargo.lock;
        cargoBuildFlags = [ "--locked" ];
        doCheck = true;

        nativeBuildInputs = [
          pkgs.makeWrapper
          pkgs.pkg-config
          pkgs.fontconfig
          pkgs.dejavu_fonts
        ];

        preCheck = ''
          export FONTCONFIG_FILE=${pkgs.makeFontsConf {
            fontDirectories = [
              pkgs.dejavu_fonts
            ];
          }}
        '';

        buildInputs = [
          pkgs.libxkbcommon
        ];

        postInstall = ''
          wrapProgram $out/bin/wallpaper-picker \
            --prefix PATH : ${lib.makeBinPath [ pkgs.fontconfig ]}
        '';

        meta = {
          description = "Native Wayland wallpaper picker for Hyprland and Noctalia";
          license = lib.licenses.mit;
          mainProgram = "wallpaper-picker";
          platforms = [ system ];
        };
      };

      # QML/Quickshell version kept only as a manual legacy fallback.
      qml-runtimePath = lib.makeBinPath [
        pkgs.bash
        pkgs.coreutils
        pkgs.imagemagick
      ];

      qml-picker = pkgs.stdenv.mkDerivation {
        pname = "wallpaper-picker-qml";
        version = "1.0.0";

        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./shell.qml
            ./Config.qml
            ./WallpaperCard.qml
            ./Carousel.qml
            ./FilterBar.qml
            ./scripts
          ];
        };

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

          makeWrapper ${pkgs.quickshell}/bin/qs "$out/bin/wallpaper-picker-qml" \
            --add-flags "-p $out/share/wallpaper-picker/shell.qml" \
            --prefix PATH : ${qml-runtimePath}

          runHook postInstall
        '';

        meta = {
          description = "Legacy Quickshell/QML wallpaper picker";
          license = lib.licenses.mit;
          platforms = [ system ];
        };
      };
    in
    {
      packages.${system} = {
        default = wallpaper-picker;
        wallpaper-picker = wallpaper-picker;
        qml-picker = qml-picker;
      };

      apps.${system}.default = {
        type = "app";
        program = "${wallpaper-picker}/bin/wallpaper-picker";
      };

      checks.${system}.wallpaper-picker = wallpaper-picker;

      devShells.${system}.default = pkgs.mkShell {
        packages = [
          pkgs.cargo
          pkgs.clippy
          pkgs.dejavu_fonts
          pkgs.fontconfig
          pkgs.pkg-config
          pkgs.rustc
          pkgs.rustfmt
          pkgs.libxkbcommon
        ];
      };
    };
}
