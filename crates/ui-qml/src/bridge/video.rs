//! Puente entre `MpvVideoItem` (C++, hilo de render de Qt) y `VideoRenderer`.

#[cxx::bridge(namespace = "antea")]
mod ffi {
    extern "Rust" {
        /// Estado de render de mpv de un `MpvVideoItem` (vive en el hilo de render).
        type VideoRenderer;

        /// Renderer nuevo, sin contexto de mpv (se crea en el primer `render`).
        fn video_renderer_new(notifier: UniquePtr<UpdateNotifier>) -> Box<VideoRenderer>;

        /// Dibuja el frame actual de mpv en el FBO `fbo` de `width`×`height`.
        fn render(self: &mut VideoRenderer, fbo: u32, width: i32, height: i32);
    }

    unsafe extern "C++" {
        include!("videobridge.h");

        /// `QOpenGLContext::currentContext()->getProcAddress(name)` como entero.
        fn gl_proc_address(name: &str) -> usize;

        /// Encola `QQuickItem::update()` en el hilo de GUI (seguro desde cualquier hilo).
        type UpdateNotifier;
        fn notify(self: &UpdateNotifier);
    }
}

pub use ffi::UpdateNotifier;

// SAFETY: `UpdateNotifier` solo contiene un `QPointer` que se copia (contador
// atómico) y nunca se desreferencia fuera del hilo de GUI; `notify` únicamente
// encola un evento con `QMetaObject::invokeMethod(…, Qt::QueuedConnection)`,
// que Qt documenta como seguro desde cualquier hilo.
unsafe impl Send for UpdateNotifier {}
// SAFETY: `notify(&self)` no modifica estado compartido (ver `Send`).
unsafe impl Sync for UpdateNotifier {}

use crate::video::VideoRenderer;

fn video_renderer_new(notifier: cxx::UniquePtr<UpdateNotifier>) -> Box<VideoRenderer> {
    Box::new(VideoRenderer::new(notifier))
}

/// Resuelve una función de OpenGL en el contexto actual (hilo de render).
pub fn gl_proc_address(name: &str) -> usize {
    ffi::gl_proc_address(name)
}
