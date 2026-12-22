# Entorno de desarrollo de antea-player (NixOS / nix):  nix-shell
#
# Aporta libmpv (cabeceras + .pc), libclang para bindgen, Qt 6 para cxx-qt y
# las herramientas de los scripts. En otras distros, ver README.md.
{ pkgs ? import <nixpkgs> { } }:

pkgs.mkShell {
  nativeBuildInputs = with pkgs; [
    pkg-config
    rustPlatform.bindgenHook # LIBCLANG_PATH y BINDGEN_EXTRA_CLANG_ARGS
    qt6.wrapQtAppsHook
    makeWrapper
    hyperfine
  ];

  buildInputs = with pkgs; [
    mpv-unwrapped.dev
    mpv-unwrapped
    qt6.qtbase
    qt6.qtdeclarative
    libGL
    SDL2 # ejemplo gl_window de antea-mpv-backend (feature example-gl)
  ];

  shellHook = ''
    # cxx-qt localiza Qt mediante qmake.
    export QMAKE="${pkgs.qt6.qtbase}/bin/qmake"
    # Plugins y módulos QML de Qt para `cargo run -p antea-ui-qml`.
    export QT_PLUGIN_PATH="${pkgs.qt6.qtbase}/${pkgs.qt6.qtbase.qtPluginPrefix}:${pkgs.qt6.qtdeclarative}/${pkgs.qt6.qtbase.qtPluginPrefix}:${pkgs.qt6.qtwayland}/${pkgs.qt6.qtbase.qtPluginPrefix}"
    export QML_IMPORT_PATH="${pkgs.qt6.qtdeclarative}/${pkgs.qt6.qtbase.qtQmlPrefix}"
    export QML2_IMPORT_PATH="$QML_IMPORT_PATH"
  '';
}
