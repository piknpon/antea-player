//! API gráfica de Qt Quick y display nativo (shim C++ en `cpp/graphics.cpp`).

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
    }
}

/// Fuerza OpenGL en el scene graph. Debe llamarse antes de crear la app.
pub fn force_opengl() {
    ffi::force_opengl_graphics_api();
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
