//! Selección de la API gráfica de Qt Quick (shim C++ en `cpp/graphics.cpp`).

#[cxx::bridge(namespace = "antea")]
mod ffi {
    unsafe extern "C++" {
        include!("graphics.h");

        /// `QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL)`.
        fn force_opengl_graphics_api();
    }
}

/// Fuerza OpenGL en el scene graph. Debe llamarse antes de crear la app.
pub fn force_opengl() {
    ffi::force_opengl_graphics_api();
}
