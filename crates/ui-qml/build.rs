//! Compila el módulo QML `org.antea.player`, los puentes cxx/cxx-qt y el C++
//! mínimo de la superficie de video.

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

/// Iconos SVG (DESIGN.md §6), en `qrc:/qt/qml/org/antea/player/qml/icons/`.
const ICONS: &[&str] = &[
    "captions",
    "film",
    "folder",
    "list-video",
    "maximize",
    "minimize",
    "pause",
    "play",
    "rotate-ccw",
    "skip-back",
    "skip-forward",
    "volume-1",
    "volume-2",
    "volume-x",
];

fn main() {
    let module = QmlModule::new("org.antea.player")
        .qml_file(QmlFile::from("qml/Theme.qml").singleton(true))
        .qml_files([
            "qml/main.qml",
            "qml/Osd.qml",
            "qml/PlaylistDrawer.qml",
            "qml/TrackPanel.qml",
            "qml/Label.qml",
            "qml/Icon.qml",
            "qml/OsdButton.qml",
            "qml/OsdSlider.qml",
            "qml/ListRow.qml",
        ]);
    let icons: Vec<String> = ICONS
        .iter()
        .map(|name| format!("qml/icons/{name}.svg"))
        .collect();
    CxxQtBuilder::new_qml_module(module)
        .qrc_resources(icons)
        .qt_module("Gui")
        .qt_module("Quick")
        .qt_module("OpenGL")
        .include_dir("cpp")
        .files([
            "src/bridge/controller.rs",
            "src/bridge/graphics.rs",
            "src/bridge/keymap.rs",
            "src/bridge/palette.rs",
            "src/bridge/playlist.rs",
            "src/bridge/tracks.rs",
            "src/bridge/video.rs",
        ])
        .cpp_files(["cpp/graphics.cpp", "cpp/videoitem.h", "cpp/videoitem.cpp"])
        .build();
}
