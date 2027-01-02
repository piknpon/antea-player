//! Compila el módulo QML `org.antea.player`, los puentes cxx/cxx-qt y el C++
//! mínimo de la superficie de video y del inhibidor de inactividad.

use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QResource, QResources, QmlFile, QmlModule};
use qt_build_utils::QResourceFile;

/// Iconos SVG (DESIGN.md §6), en `qrc:/qt/qml/org/antea/player/qml/icons/`.
const ICONS: &[&str] = &[
    "captions",
    "film",
    "folder",
    "help-circle",
    "library",
    "link",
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
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let module = QmlModule::new("org.antea.player")
        .qml_file(QmlFile::from("qml/Theme.qml").singleton(true))
        .qml_files([
            "qml/main.qml",
            "qml/Osd.qml",
            "qml/PlaylistDrawer.qml",
            "qml/TrackPanel.qml",
            "qml/HelpPanel.qml",
            "qml/UrlPanel.qml",
            "qml/FilePicker.qml",
            "qml/Label.qml",
            "qml/Icon.qml",
            "qml/OsdButton.qml",
            "qml/OsdSlider.qml",
            "qml/ListRow.qml",
            "qml/OptionChip.qml",
            "qml/LineInput.qml",
        ]);
    let icons: Vec<String> = ICONS
        .iter()
        .map(|name| format!("qml/icons/{name}.svg"))
        .collect();

    let mut builder = CxxQtBuilder::new_qml_module(module)
        .qrc_resources(icons)
        .qt_module("Gui")
        .qt_module("Quick")
        .qt_module("OpenGL")
        .qt_module("DBus")
        .include_dir("cpp")
        .files([
            "src/bridge/controller.rs",
            "src/bridge/graphics.rs",
            "src/bridge/keymap.rs",
            "src/bridge/library.rs",
            "src/bridge/palette.rs",
            "src/bridge/playlist.rs",
            "src/bridge/tracks.rs",
            "src/bridge/video.rs",
        ])
        .cpp_files([
            "cpp/graphics.cpp",
            "cpp/videoitem.h",
            "cpp/videoitem.cpp",
            "cpp/idleinhibit.h",
            "cpp/idleinhibit.cpp",
        ]);

    // Traducción al inglés (el español es el idioma fuente de los `qsTr`).
    match translations(&out_dir) {
        Ok(qm) => {
            builder = builder.qrc_resources(QResources::new().resource(
                QResource::new().file(QResourceFile::new(qm).alias("i18n/antea-player_en.qm")),
            ));
        }
        Err(reason) => {
            println!("cargo::warning=interfaz solo en español: {reason}");
        }
    }

    // Inhibidor de inactividad por Wayland (idle-inhibit-unstable-v1). Si falta
    // algo (wayland-client, wayland-protocols, wayland-scanner o las cabeceras
    // QPA de Qt), se compila solo el respaldo por D-Bus.
    let config_dir = out_dir.join("antea-config");
    std::fs::create_dir_all(&config_dir).expect("crear antea-config");
    let wayland = match wayland_idle_inhibit(&out_dir) {
        Ok(wayland) => Some(wayland),
        Err(reason) => {
            println!("cargo::warning=inhibidor de inactividad sin Wayland (solo D-Bus): {reason}");
            None
        }
    };
    let mut config = String::from("// Generado por build.rs.\n#pragma once\n");
    if let Some(wayland) = wayland {
        config.push_str("#define ANTEA_IDLE_INHIBIT_WAYLAND 1\n");
        for dir in wayland.include_dirs {
            builder = builder.include_dir(dir);
        }
        builder = builder.cpp_file(wayland.source);
    }
    std::fs::write(config_dir.join("antea_config.h"), config).expect("antea_config.h");
    builder.include_dir(&config_dir).build();
}

/// Rutas de cabeceras y fuente C++ (envoltorio del protocolo) del inhibidor de Wayland.
struct WaylandSupport {
    include_dirs: Vec<PathBuf>,
    source: PathBuf,
}

fn wayland_idle_inhibit(out_dir: &Path) -> Result<WaylandSupport, String> {
    let client = pkg_config::Config::new()
        .probe("wayland-client")
        .map_err(|e| format!("wayland-client: {e}"))?;
    let protocols = pkg_config::get_variable("wayland-protocols", "pkgdatadir")
        .map_err(|e| format!("wayland-protocols: {e}"))?;
    let scanner = pkg_config::get_variable("wayland-scanner", "wayland_scanner")
        .unwrap_or_else(|_| "wayland-scanner".to_owned());
    let xml = Path::new(&protocols).join("unstable/idle-inhibit/idle-inhibit-unstable-v1.xml");
    if !xml.is_file() {
        return Err(format!("no existe {}", xml.display()));
    }
    println!("cargo::rerun-if-changed={}", xml.display());

    let gen_dir = out_dir.join("wayland");
    std::fs::create_dir_all(&gen_dir).map_err(|e| e.to_string())?;
    let header = gen_dir.join("idle-inhibit-unstable-v1-client-protocol.h");
    let code = gen_dir.join("idle-inhibit-unstable-v1-protocol.c");
    for (mode, output) in [("client-header", &header), ("private-code", &code)] {
        let status = Command::new(&scanner)
            .arg(mode)
            .arg(&xml)
            .arg(output)
            .status()
            .map_err(|e| format!("{scanner}: {e}"))?;
        if !status.success() {
            return Err(format!("{scanner} {mode} falló ({status})"));
        }
    }
    // El código del protocolo es C; se compila dentro del objetivo C++ de cxx-qt
    // (así se enlaza en orden) con enlazado C, como declara la cabecera.
    let wrapper = gen_dir.join("idle_inhibit_protocol.cpp");
    std::fs::write(
        &wrapper,
        format!(
            "// Generado por build.rs.\n#include <stdint.h>\n#include <stdlib.h>\n#include <wayland-util.h>\n// Declara las interfaces `extern \"C\"` (si no, `const` tendría enlace interno en C++).\n#include \"idle-inhibit-unstable-v1-client-protocol.h\"\nextern \"C\" {{\n#include \"{}\"\n}}\n",
            code.display()
        ),
    )
    .map_err(|e| e.to_string())?;

    // `QPlatformNativeInterface` (para el `wl_surface` de la ventana) solo está
    // en las cabeceras QPA, que van en un directorio con la versión de Qt.
    let qpa = qt_private_include("QtGui")?;
    let mut include_dirs = vec![gen_dir, qpa];
    include_dirs.extend(client.include_paths);
    Ok(WaylandSupport {
        include_dirs,
        source: wrapper,
    })
}

/// Compila `i18n/antea-player_en.ts` con `lrelease` y devuelve el `.qm`.
fn translations(out_dir: &Path) -> Result<PathBuf, String> {
    let ts = Path::new("i18n/antea-player_en.ts");
    println!("cargo::rerun-if-changed={}", ts.display());
    let lrelease = qmake_query("QT_INSTALL_BINS")
        .map(|bins| Path::new(&bins).join("lrelease"))
        .ok()
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("lrelease"));
    let qm = out_dir.join("antea-player_en.qm");
    let status = Command::new(&lrelease)
        .arg("-silent")
        .arg(ts)
        .arg("-qm")
        .arg(&qm)
        .status()
        .map_err(|e| format!("{}: {e}", lrelease.display()))?;
    if status.success() {
        Ok(qm)
    } else {
        Err(format!("lrelease falló ({status})"))
    }
}

/// `qmake -query VAR` (con `$QMAKE` o `qmake6`).
fn qmake_query(var: &str) -> Result<String, String> {
    let qmake = std::env::var("QMAKE").unwrap_or_else(|_| "qmake6".to_owned());
    let output = Command::new(&qmake)
        .args(["-query", var])
        .output()
        .map_err(|e| format!("{qmake}: {e}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `<QT_INSTALL_HEADERS>/<módulo>/<QT_VERSION>`, donde están `<módulo>/qpa/…`.
fn qt_private_include(module: &str) -> Result<PathBuf, String> {
    let headers = qmake_query("QT_INSTALL_HEADERS")?;
    let version = qmake_query("QT_VERSION")?;
    let dir = Path::new(&headers).join(module).join(&version);
    if dir
        .join(module)
        .join("qpa/qplatformnativeinterface.h")
        .is_file()
    {
        Ok(dir)
    } else {
        Err(format!("sin cabeceras QPA en {}", dir.display()))
    }
}
