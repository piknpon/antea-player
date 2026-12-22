//! `antea-player`: interfaz QML de antea-player (Qt 6 + cxx-qt).

mod bridge;
mod logging;
mod runtime;

use std::process::ExitCode;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QUrl};

const MAIN_QML: &str = "qrc:/qt/qml/org/antea/player/qml/main.qml";

fn main() -> ExitCode {
    logging::init();
    tracing::debug!(
        version = env!("CARGO_PKG_VERSION"),
        "arrancando antea-player"
    );

    let runtime = match runtime::AppRuntime::new() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("antea-player: no se pudo crear el runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    runtime.handle().spawn(async {
        tracing::debug!("runtime de tokio en marcha");
    });

    // mpv dibuja con OpenGL: el scene graph debe usar el mismo backend.
    bridge::graphics::force_opengl();

    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(MAIN_QML));
    }
    tracing::debug!("bucle de eventos de Qt en el hilo principal");
    let code = app.as_mut().map_or(1, |app| app.exec());

    drop(engine);
    runtime.shutdown();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
