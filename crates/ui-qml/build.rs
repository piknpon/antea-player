//! Compila el módulo QML `org.antea.player`, los puentes cxx/cxx-qt y el shim C++.

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("org.antea.player").qml_files(["qml/main.qml"]))
        .qt_module("Gui")
        .qt_module("Quick")
        .qt_module("OpenGL")
        .include_dir("cpp")
        .files(["src/bridge/graphics.rs"])
        .cpp_file("cpp/graphics.cpp")
        .build();
}
