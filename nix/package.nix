# Paquete de antea-player (GUI `antea-player` + CLI `antea-cli`) para nixpkgs.
# Lo usa flake.nix: `nix build`, `nix run`, `nix profile install`.
{
  lib,
  rustPlatform,
  pkg-config,
  qt6,
  mpv-unwrapped,
  libGL,
  wayland,
  wayland-protocols,
  wayland-scanner,
  yt-dlp,
}:

let
  workspace = (lib.importTOML ../Cargo.toml).workspace.package;
  # cxx-qt localiza los módulos de Qt con `qmake`; en nix cada módulo vive en su
  # propio prefijo, así que se fusionan en un entorno (igual que en shell.nix).
  qtEnv = qt6.env "antea-qt-${qt6.qtbase.version}" (
    with qt6;
    [
      qtdeclarative
      qtsvg
      qtwayland
      qttools
    ]
  );
in
rustPlatform.buildRustPackage {
  pname = "antea-player";
  inherit (workspace) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../docs/config.example.toml # la incluye un test de antea-storage
      ../packaging
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "-p"
    "antea-cli"
    "-p"
    "antea-ui-qml"
  ];
  # Los tests necesitan libmpv con salida real y una sesión gráfica; se
  # ejecutan en el entorno de desarrollo (check.sh).
  doCheck = false;

  nativeBuildInputs = [
    pkg-config
    rustPlatform.bindgenHook # libclang para los bindings de libmpv
    qt6.wrapQtAppsHook # QT_PLUGIN_PATH / QML_IMPORT_PATH en el binario
    qtEnv # qmake, lrelease
    wayland-scanner # protocolo idle-inhibit
  ];

  buildInputs = [
    mpv-unwrapped
    qt6.qtbase
    qt6.qtdeclarative
    qt6.qtsvg
    qt6.qtwayland
    libGL
    wayland
    wayland-protocols
  ];

  # El setup hook de qtbase exporta su propio QMAKE (sin los demás módulos):
  # se reemplaza justo antes de compilar.
  preBuild = ''
    export QMAKE=${qtEnv}/bin/qmake
  '';
  # `_FORTIFY_SOURCE` con -O0 en los build scripts de C++ avisa en cada archivo.
  hardeningDisable = [ "fortify" ];

  # yt-dlp en el PATH de los dos binarios (videos en línea): wrapQtAppsHook
  # envuelve todos los ejecutables de bin/ con estos argumentos.
  qtWrapperArgs = [
    "--prefix PATH : ${lib.makeBinPath [ yt-dlp ]}"
  ];

  postInstall = ''
    install -Dm644 packaging/antea-player.desktop -t $out/share/applications
    install -Dm644 packaging/antea-player.svg -t $out/share/icons/hicolor/scalable/apps
  '';

  meta = {
    description = "Reproductor de video nativo y pequeño (libmpv + Qt Quick, zero-copy)";
    license = with lib.licenses; [
      mit
      asl20
    ];
    mainProgram = "antea-player";
    platforms = lib.platforms.linux;
  };
}
