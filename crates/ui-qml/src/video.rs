//! Render de video: `VideoRenderer` dibuja con `RenderHandle` en el FBO del
//! `MpvVideoItem`, en el hilo de render de Qt (zero-copy, §1).

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use antea_mpv_backend::{MpvEngine, RenderHandle};
use tokio::sync::watch;

use crate::bridge::video::UpdateNotifier;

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
    /// Se entrega al callback de actualización al crear el contexto.
    notifier: Option<cxx::UniquePtr<UpdateNotifier>>,
    failed: bool,
    stats: RenderStats,
}

impl VideoRenderer {
    pub fn new(notifier: cxx::UniquePtr<UpdateNotifier>) -> Self {
        Self {
            handle: None,
            notifier: (!notifier.is_null()).then_some(notifier),
            failed: false,
            stats: RenderStats::new(),
        }
    }

    /// Se llama desde `QQuickFramebufferObject::Renderer::render` (hilo de
    /// render, contexto GL actual): Qt solo lo invoca tras un `update()`
    /// (frame nuevo de mpv) o un cambio de tamaño.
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
        // Con control avanzado hay que consultar el estado tras cada aviso.
        // Si no hay frame nuevo (p. ej. redimensionado) se redibuja el último.
        let new_frame = handle.update_flags();
        match handle.render(fbo, width, height, false) {
            Ok(()) => {
                handle.report_swap();
                self.stats.rendered(new_frame, width, height);
            }
            Err(err) => tracing::warn!(%err, "mpv no pudo dibujar el frame"),
        }
    }

    fn create_handle(&mut self) -> Option<RenderHandle> {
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
        // Sin display nativo, mpv no puede compartir los frames de VA-API con
        // OpenGL y recurre a `vaapi-copy` (GPU → CPU → GPU).
        let native = crate::bridge::graphics::native_display();
        tracing::debug!(
            sistema = native.kind(),
            "display nativo para la interop de hwdec"
        );
        match engine.create_render_handle(get_proc_address, native) {
            Ok(mut handle) => {
                if let Some(notifier) = self.notifier.take() {
                    // Hilo de mpv: solo encola `update()` en el hilo de GUI.
                    handle.set_update_callback(Box::new(move || notifier.notify()));
                }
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
        // Se suelta en el hilo de render (lo destruye Qt junto al renderer):
        // libera el contexto antes que el motor.
        if self.handle.take().is_some() {
            tracing::debug!("contexto de render de mpv liberado");
        }
    }
}

/// Renders por segundo (traza `ui=debug`) para verificar que en pausa no se
/// redibuja.
struct RenderStats {
    total: u64,
    window_start: Instant,
    in_window: u32,
    new_frames: u32,
    video_frames: u64,
}

impl RenderStats {
    fn new() -> Self {
        Self {
            total: 0,
            window_start: Instant::now(),
            in_window: 0,
            new_frames: 0,
            video_frames: 0,
        }
    }

    fn rendered(&mut self, new_frame: bool, width: i32, height: i32) {
        self.total += 1;
        self.in_window += 1;
        self.new_frames += u32::from(new_frame);
        if self.total == 1 {
            tracing::info!(width, height, "primer frame de mpv dibujado en el FBO");
        }
        if new_frame {
            self.video_frames += 1;
            if self.video_frames == 1 {
                // Marca para scripts/bench-startup.sh (tiempo hasta el primer frame).
                tracing::info!(width, height, "primer frame de video presentado");
            }
        }
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            tracing::debug!(
                target: "ui",
                renders = self.in_window,
                frames_nuevos = self.new_frames,
                segundos = elapsed.as_secs_f32(),
                "renders por segundo"
            );
            self.window_start = Instant::now();
            self.in_window = 0;
            self.new_frames = 0;
        }
    }
}
