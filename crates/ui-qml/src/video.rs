//! Render de video: `VideoRenderer` dibuja con `RenderHandle` en el FBO del
//! `MpvVideoItem`, en el hilo de render de Qt (zero-copy, §1).

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use antea_mpv_backend::{MpvEngine, RenderHandle};
use tokio::sync::watch;

static ENGINE: OnceLock<Arc<MpvEngine>> = OnceLock::new();
static RENDER_READY: OnceLock<watch::Sender<bool>> = OnceLock::new();

fn ready_sender() -> &'static watch::Sender<bool> {
    RENDER_READY.get_or_init(|| watch::Sender::new(false))
}

/// Registra el motor (modo `Gui`) del que dibujan los `MpvVideoItem`.
/// Debe hacerse antes de cargar el QML.
pub fn set_engine(engine: Arc<MpvEngine>) {
    if ENGINE.set(engine).is_err() {
        tracing::warn!("el motor de video ya estaba registrado");
    }
}

/// Pasa a `true` cuando existe el contexto de render de mpv. Con `vo=libmpv`,
/// mpv no puede iniciar el video de un archivo cargado antes: los `Load`
/// deben esperar a esta señal.
pub fn render_ready() -> watch::Receiver<bool> {
    ready_sender().subscribe()
}

/// Estado de render de un `MpvVideoItem`.
pub struct VideoRenderer {
    handle: Option<RenderHandle>,
    failed: bool,
    /// Frames dibujados (diagnóstico).
    frames: u64,
}

impl VideoRenderer {
    pub fn new() -> Self {
        Self {
            handle: None,
            failed: false,
            frames: 0,
        }
    }

    /// Se llama desde `QQuickFramebufferObject::Renderer::render` (hilo de
    /// render, contexto GL actual).
    pub fn render(&mut self, fbo: u32, width: i32, height: i32) {
        if self.handle.is_none() && !self.failed {
            self.handle = self.create_handle();
            self.failed = self.handle.is_none();
        }
        let Some(handle) = &self.handle else { return };
        let Ok(fbo) = i32::try_from(fbo) else {
            tracing::warn!(fbo, "identificador de FBO fuera de rango");
            return;
        };
        match handle.render(fbo, width, height, false) {
            Ok(()) => {
                self.frames += 1;
                if self.frames == 1 {
                    tracing::info!(width, height, "primer frame de mpv dibujado en el FBO");
                }
                tracing::trace!(target: "ui", frames = self.frames, "render");
            }
            Err(err) => tracing::warn!(%err, "mpv no pudo dibujar el frame"),
        }
    }

    fn create_handle(&self) -> Option<RenderHandle> {
        let Some(engine) = ENGINE.get() else {
            tracing::warn!("MpvVideoItem sin motor registrado: no se dibujará video");
            return None;
        };
        let get_proc_address = Box::new(|name: &std::ffi::CStr| {
            let address = name
                .to_str()
                .map_or(0, crate::bridge::video::gl_proc_address);
            std::ptr::with_exposed_provenance_mut::<c_void>(address)
        });
        match engine.create_render_handle(get_proc_address) {
            Ok(handle) => {
                tracing::debug!("contexto de render de mpv creado en el hilo de render");
                ready_sender().send_replace(true);
                Some(handle)
            }
            Err(err) => {
                tracing::error!(%err, "no se pudo crear el contexto de render de mpv");
                None
            }
        }
    }
}

impl Drop for VideoRenderer {
    fn drop(&mut self) {
        // Se suelta en el hilo de render (lo destruye Qt junto al renderer).
        if self.handle.take().is_some() {
            tracing::debug!("contexto de render de mpv liberado");
        }
    }
}
