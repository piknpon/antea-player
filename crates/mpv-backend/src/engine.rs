//! `MpvEngine`: implementación de `PlaybackEngine` sobre libmpv.

use std::sync::{Arc, Mutex, PoisonError};

use antea_core::config::Config;
use antea_core::model::{PlayerCommand, PlayerEvent};
use antea_core::ports::{PlaybackEngine, DEFAULT_COMMAND_CAPACITY, DEFAULT_EVENT_CAPACITY};
use tokio::sync::mpsc;

use crate::commands::{translate, Dispatcher};
use crate::events::EventThread;
use crate::handle::MpvHandle;
use crate::render::{GetProcAddress, NativeDisplay, RenderHandle};
use crate::settings::{EngineMode, MpvSettings};

/// Motor de reproducción basado en libmpv.
///
/// - [`PlaybackEngine::send`] no bloquea: traduce la orden y la encola con la
///   API asíncrona de mpv (`EngineBusy` si hay demasiadas en vuelo).
/// - Los eventos salen de un hilo dedicado (`mpv-events`) por un canal
///   acotado que se toma una vez con [`PlaybackEngine::take_events`].
/// - Al soltarse detiene el hilo de eventos (emite `Shutdown`) y destruye mpv
///   en cuanto no queda ningún contexto de render vivo.
pub struct MpvEngine {
    // Orden de destrucción: primero el hilo de eventos, después el resto.
    events: EventThread,
    events_rx: Mutex<Option<mpsc::Receiver<PlayerEvent>>>,
    dispatcher: Arc<Dispatcher>,
    settings: MpvSettings,
    handle: Arc<MpvHandle>,
}

impl MpvEngine {
    /// Crea e inicializa mpv con las opciones base del `mode` y las de
    /// `config` (perfil activo incluido).
    pub fn new(config: &Config, mode: EngineMode) -> antea_core::Result<Self> {
        let settings = MpvSettings::new(config, mode);
        let handle = MpvHandle::new()?;
        settings.apply(&handle)?;
        handle.initialize()?;
        let handle = Arc::new(handle);
        let dispatcher = Arc::new(Dispatcher::new(
            Arc::clone(&handle),
            DEFAULT_COMMAND_CAPACITY,
        ));
        let (tx, rx) = mpsc::channel(DEFAULT_EVENT_CAPACITY);
        let events = EventThread::spawn(Arc::clone(&handle), Arc::clone(&dispatcher), tx)?;
        tracing::debug!(?mode, options = ?settings.options(), "mpv inicializado");
        Ok(Self {
            events,
            events_rx: Mutex::new(Some(rx)),
            dispatcher,
            settings,
            handle,
        })
    }

    /// Modo de salida de video.
    pub fn mode(&self) -> EngineMode {
        self.settings.mode()
    }

    /// Lee una propiedad de mpv como texto (p. ej. `hwdec-current`).
    ///
    /// **Bloqueante:** espera al núcleo de mpv. Pensado para herramientas de
    /// inspección (CLI); nunca debe llamarse desde el hilo de UI.
    pub fn property(&self, name: &str) -> Option<String> {
        self.handle.get_property_string(name)
    }

    /// Crea el contexto de render OpenGL para dibujar los frames directamente
    /// en un FBO de la UI (zero-copy). Solo en [`EngineMode::Gui`]; debe
    /// llamarse en el hilo de render con el contexto GL actual (ver
    /// [`RenderHandle`]).
    pub fn create_render_handle(
        &self,
        get_proc_address: GetProcAddress,
        display: NativeDisplay,
    ) -> antea_core::Result<RenderHandle> {
        if self.mode() != EngineMode::Gui {
            return Err(antea_core::Error::InvalidInput(format!(
                "el render embebido requiere EngineMode::Gui (modo actual: {:?})",
                self.mode()
            )));
        }
        Ok(RenderHandle::new(
            Arc::clone(&self.handle),
            get_proc_address,
            display,
        )?)
    }

    /// Detiene el hilo de eventos de forma explícita (también ocurre al soltar).
    pub fn shutdown(&mut self) {
        self.events.stop();
    }
}

impl PlaybackEngine for MpvEngine {
    fn send(&self, cmd: PlayerCommand) -> antea_core::Result<()> {
        let cmd = match cmd.normalized() {
            PlayerCommand::ApplyOptions(options) => PlayerCommand::ApplyOptions(
                self.settings
                    .runtime_options(&options)
                    .into_iter()
                    .collect(),
            ),
            other => other,
        };
        let label = label(&cmd);
        tracing::trace!(%label, "orden a mpv");
        self.dispatcher
            .dispatch(&translate(&cmd), &label)
            .map_err(Into::into)
    }

    fn take_events(&self) -> antea_core::Result<mpsc::Receiver<PlayerEvent>> {
        self.events_rx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or(antea_core::Error::EventsAlreadyTaken)
    }
}

/// Descripción corta de una orden para los mensajes de error.
fn label(cmd: &PlayerCommand) -> String {
    let mut text = format!("{cmd:?}");
    if text.len() > 120 {
        let cut = (0..=117)
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        text.truncate(cut);
        text.push('…');
    }
    text
}
