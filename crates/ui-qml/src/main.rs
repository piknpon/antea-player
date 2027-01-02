//! `antea-player`: interfaz QML de antea-player (Qt 6 + cxx-qt).

mod app;
mod bridge;
mod dialogs;
mod events;
mod intent;
mod logging;
mod playlist_diff;
mod previews;
mod runtime;
mod ui_state;
mod video;

use std::process::ExitCode;
use std::time::Duration;

use antea_core::ports::ConfigStore;
use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

const MAIN_QML: &str = "qrc:/qt/qml/org/antea/player/qml/main.qml";

fn main() -> ExitCode {
    // En X11, Qt usa GLX por defecto y mpv solo comparte los frames de VA-API
    // con OpenGL sobre EGL: sin esto cae a `vaapi-copy` (GPU → CPU → GPU). Se
    // fija antes de crear ningún hilo, porque cambiar el entorno no es seguro con
    // otros hilos leyéndolo. Wayland ya usa EGL; el usuario puede sobrescribirlo.
    if std::env::var_os("QT_XCB_GL_INTEGRATION").is_none() {
        std::env::set_var("QT_XCB_GL_INTEGRATION", "xcb_egl");
    }
    // También antes de crear hilos. Pisa el tema que tenga la sesión (`qt6ct`…):
    // aquí solo decidiría los diálogos, porque la interfaz tiene el suyo.
    if let Some(theme) = dialogs::platform_theme() {
        std::env::set_var("QT_QPA_PLATFORMTHEME", theme);
    }
    logging::init();
    tracing::debug!(
        version = env!("CARGO_PKG_VERSION"),
        "arrancando antea-player"
    );
    let args = match app::Args::parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    if let Some(info) = &args.info {
        println!("{info}");
        return ExitCode::SUCCESS;
    }

    let runtime = match runtime::AppRuntime::new() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("antea-player: no se pudo crear el runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    let gui = match app::GuiApp::build(&args, runtime.handle()) {
        Ok(gui) => gui,
        Err(err) => {
            eprintln!("antea-player: {err}");
            return ExitCode::FAILURE;
        }
    };

    // mpv dibuja con OpenGL: el scene graph debe usar el mismo backend.
    bridge::graphics::force_opengl();

    // Con qué nombre se presenta Qt al portal (el del `.desktop`).
    QGuiApplication::set_desktop_file_name(&QString::from("antea-player"));
    let mut app = QGuiApplication::new();
    let language =
        app::context().map_or_else(Default::default, |ctx| ctx.config.current().language);
    let translated = bridge::graphics::install_translator(language);
    tracing::debug!(translated, "traducción de la interfaz");
    let mut qml = QQmlApplicationEngine::new();
    if let Some(qml) = qml.as_mut() {
        qml.load(&QUrl::from(MAIN_QML));
    }
    tracing::debug!("bucle de eventos de Qt en el hilo principal");
    let code = app.as_mut().map_or(1, |app| app.exec());

    // Orden: primero la escena (libera el contexto de render), luego el núcleo.
    drop(qml);
    drop(app);
    if let Some(ctx) = app::context() {
        // El bucle de Qt ya terminó: esperar aquí no congela la interfaz.
        let flushed = runtime.handle().block_on(async {
            tokio::time::timeout(Duration::from_millis(500), ctx.service.shutdown()).await
        });
        if flushed.is_err() {
            tracing::warn!("el guardado final del resume superó 500 ms");
        }
        ctx.cancel.cancel();
    }
    drop(gui);
    runtime.shutdown();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
