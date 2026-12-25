# Entorno de desarrollo de antea-player (NixOS / nix):  nix-shell
#
# Aporta libmpv (cabeceras + .pc), libclang para bindgen, Qt 6 para cxx-qt y
# las herramientas de los scripts. En otras distros, ver README.md.
{ pkgs ? import <nixpkgs> { } }:

let
  # Nix instala cada módulo de Qt en su propio prefijo; cxx-qt busca los
  # módulos a través de `qmake`, así que se fusionan en un único entorno.
  qtEnv = pkgs.qt6.env "antea-qt-${pkgs.qt6.qtbase.version}" (with pkgs.qt6; [
    qtdeclarative
    qtsvg # iconos SVG de la interfaz (plugin imageformats/qsvg)
    qtwayland
    qttools # lupdate/lrelease (traducciones de la interfaz)
  ]);
in
pkgs.mkShell {
  # `_FORTIFY_SOURCE` exige `-O`: sin esto, cada archivo C++ en debug emite avisos.
  hardeningDisable = [ "fortify" ];

  nativeBuildInputs = with pkgs; [
    pkg-config
    rustPlatform.bindgenHook # LIBCLANG_PATH y BINDGEN_EXTRA_CLANG_ARGS
    makeWrapper
    hyperfine
    desktop-file-utils # update-desktop-database en scripts/install.sh
    wayland-scanner # genera el protocolo idle-inhibit (inhibir el salvapantallas)
    yt-dlp # videos en línea (pruebas manuales de URLs)
    # qt-build-utils enlaza con ld.gold (rustc avisa de que está obsoleto). Con
    # lld sin envolver se pierde el rpath de Qt y la versión envuelta no enlaza.
  ];

  buildInputs = with pkgs; [
    mpv-unwrapped.dev
    mpv-unwrapped
    qtEnv
    libGL
    wayland # wayland-client (inhibidor de inactividad)
    wayland-protocols
    SDL2 # ejemplo gl_window de antea-mpv-backend (feature example-gl)
  ];

  shellHook = ''
    # cxx-qt localiza Qt mediante qmake.
    export QMAKE="${qtEnv}/bin/qmake"
    # Plugins y módulos QML de Qt para `cargo run -p antea-ui-qml`.
    export QT_PLUGIN_PATH="${qtEnv}/${pkgs.qt6.qtbase.qtPluginPrefix}"
    export QML_IMPORT_PATH="${qtEnv}/${pkgs.qt6.qtbase.qtQmlPrefix}"
    export QML2_IMPORT_PATH="$QML_IMPORT_PATH"
  '';
}
