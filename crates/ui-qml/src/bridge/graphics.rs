//! API gráfica de Qt Quick y display nativo (shim C++ en `cpp/graphics.cpp`).

use antea_core::config::Language;
use antea_mpv_backend::NativeDisplay;

#[cxx::bridge(namespace = "antea")]
mod ffi {
    unsafe extern "C++" {
        include!("graphics.h");

        /// `QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL)`.
        fn force_opengl_graphics_api();
        /// `wl_display*` de la aplicación como dirección (0 si no es Wayland).
        fn wayland_display() -> usize;
        /// `Display*` de Xlib de la aplicación como dirección (0 si no es X11).
        fn x11_display() -> usize;
        /// 0 según el sistema, 1 español (idioma fuente), 2 inglés.
        fn install_translator(language: i32) -> bool;
    }
}

/// Fuerza OpenGL en el scene graph. Debe llamarse antes de crear la app.
pub fn force_opengl() {
    ffi::force_opengl_graphics_api();
}

/// Instala la traducción de la interfaz: `ANTEA_LANG` (si es válida), si no
/// `language` de config.toml, y en `auto` el idioma del sistema. Llamar tras
/// crear la `QGuiApplication` y antes de cargar el QML.
pub fn install_translator(configured: Language) -> bool {
    let language = std::env::var("ANTEA_LANG")
        .ok()
        .and_then(|value| Language::parse(&value))
        .unwrap_or(configured);
    ffi::install_translator(match language {
        Language::Auto => 0,
        Language::Es => 1,
        Language::En => 2,
    })
}

/// Display nativo de la aplicación para la interop de hwdec de mpv (frames
/// de VA-API compartidos con OpenGL sin pasar por la CPU). Requiere la
/// `QGuiApplication` ya creada.
pub fn native_display() -> NativeDisplay {
    let wayland = ffi::wayland_display();
    if wayland != 0 {
        // SAFETY: la dirección es el `wl_display*` de la plataforma Wayland de
        // Qt, que vive tanto como la `QGuiApplication`; el contexto de render
        // de mpv se libera antes (lo destruye el scene graph al cerrar).
        return unsafe { NativeDisplay::wayland(std::ptr::with_exposed_provenance_mut(wayland)) };
    }
    let x11 = ffi::x11_display();
    // SAFETY: igual que arriba, con el `Display*` de Xlib de la plataforma xcb
    // de Qt (0 → `NativeDisplay` vacío).
    unsafe { NativeDisplay::x11(std::ptr::with_exposed_provenance_mut(x11)) }
}
