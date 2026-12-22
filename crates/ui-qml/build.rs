//! Compila el módulo QML `org.antea.player`, los puentes cxx/cxx-qt y el C++
//! mínimo de la superficie de video.

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("org.antea.player").qml_files([
        "qml/main.qml",
        "qml/Osd.qml",
        "qml/PlaylistDrawer.qml",
        "qml/TrackMenu.qml",
    ]))
    .qt_module("Gui")
    .qt_module("Quick")
    .qt_module("OpenGL")
    .include_dir("cpp")
    .files([
        "src/bridge/controller.rs",
        "src/bridge/graphics.rs",
        "src/bridge/keymap.rs",
        "src/bridge/playlist.rs",
        "src/bridge/tracks.rs",
        "src/bridge/video.rs",
    ])
    .cpp_files(["cpp/graphics.cpp", "cpp/videoitem.h", "cpp/videoitem.cpp"])
    .build();
}
