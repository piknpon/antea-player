//! `antea-player`: interfaz QML de antea-player (Qt 6 + cxx-qt).

mod bridge;
mod logging;
mod runtime;
mod video;

use std::process::ExitCode;
use std::sync::Arc;

use antea_core::config::Config;
use antea_core::model::PlayerCommand;
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::{EngineMode, MpvEngine};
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

    // TEMPORAL (T05-02): motor mínimo para ver video; el composition root
    // completo llega con PlayerController (T05-04).
    let engine = match MpvEngine::new(&Config::default(), EngineMode::Gui) {
        Ok(engine) => Arc::new(engine),
        Err(err) => {
            eprintln!("antea-player: no se pudo iniciar mpv: {err}");
            return ExitCode::FAILURE;
        }
    };
    video::set_engine(Arc::clone(&engine));
    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "av://lavfi:testsrc2=size=1280x720:rate=30".to_owned());
    {
        let engine = Arc::clone(&engine);
        let mut ready = video::render_ready();
        runtime.handle().spawn(async move {
            // vo=libmpv necesita el contexto de render antes del primer Load.
            if ready.wait_for(|ready| *ready).await.is_ok() {
                if let Err(err) = engine.send(PlayerCommand::Load(source.into())) {
                    tracing::error!(%err, "no se pudo cargar el archivo");
                }
            }
        });
    }

    // mpv dibuja con OpenGL: el scene graph debe usar el mismo backend.
    bridge::graphics::force_opengl();

    let mut app = QGuiApplication::new();
    let mut qml = QQmlApplicationEngine::new();
    if let Some(qml) = qml.as_mut() {
        qml.load(&QUrl::from(MAIN_QML));
    }
    tracing::debug!("bucle de eventos de Qt en el hilo principal");
    let code = app.as_mut().map_or(1, |app| app.exec());

    // Orden: primero la escena (libera el contexto de render), luego mpv.
    drop(qml);
    drop(app);
    drop(engine);
    runtime.shutdown();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
