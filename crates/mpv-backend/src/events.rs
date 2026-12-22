//! Hilo dedicado de eventos de libmpv (§3.1).
//!
//! `mpv_wait_event` es bloqueante: corre en un `std::thread` propio
//! (`mpv-events`), **nunca** dentro de una tarea de `tokio`.

use std::ffi::{c_char, c_int, CStr, OsString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use antea_core::model::{EndReason, PlayerEvent, MAX_VOLUME};
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use crate::commands::Dispatcher;
use crate::handle::{error_string, MpvHandle};
use crate::node;
use crate::sys;
use crate::Result;

/// Propiedades observadas (`reply_userdata` → propiedad).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
enum Observed {
    TimePos = 1,
    Duration,
    Pause,
    Volume,
    TrackList,
    HwdecCurrent,
    EofReached,
    Mute,
}

impl Observed {
    const ALL: [Self; 8] = [
        Self::TimePos,
        Self::Duration,
        Self::Pause,
        Self::Volume,
        Self::TrackList,
        Self::HwdecCurrent,
        Self::EofReached,
        Self::Mute,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::TimePos => "time-pos",
            Self::Duration => "duration",
            Self::Pause => "pause",
            Self::Volume => "volume",
            Self::TrackList => "track-list",
            Self::HwdecCurrent => "hwdec-current",
            Self::EofReached => "eof-reached",
            Self::Mute => "mute",
        }
    }

    fn format(self) -> sys::mpv_format {
        match self {
            Self::TimePos | Self::Duration | Self::Volume => sys::MPV_FORMAT_DOUBLE,
            Self::Pause | Self::EofReached | Self::Mute => sys::MPV_FORMAT_FLAG,
            Self::TrackList => sys::MPV_FORMAT_NODE,
            Self::HwdecCurrent => sys::MPV_FORMAT_STRING,
        }
    }

    fn from_id(id: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|o| *o as u64 == id)
    }
}

/// Hilo de eventos en marcha; al soltarse lo detiene y espera a que termine.
pub(crate) struct EventThread {
    handle: Arc<MpvHandle>,
    shutdown: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl EventThread {
    /// Observa las propiedades y lanza el hilo `mpv-events`.
    pub(crate) fn spawn(
        handle: Arc<MpvHandle>,
        dispatcher: Arc<Dispatcher>,
        tx: mpsc::Sender<PlayerEvent>,
    ) -> Result<Self> {
        for observed in Observed::ALL {
            handle.observe_property(observed as u64, observed.name(), observed.format())?;
        }
        handle.request_log_messages("warn")?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let pump = Pump {
            handle: Arc::clone(&handle),
            dispatcher,
            tx,
            shutdown: Arc::clone(&shutdown),
            last_duration: None,
        };
        let join = std::thread::Builder::new()
            .name("mpv-events".into())
            .spawn(move || pump.run())
            .map_err(|err| crate::Error::Mpv {
                context: "std::thread::spawn(mpv-events)".into(),
                code: 0,
                message: err.to_string(),
            })?;
        Ok(Self {
            handle,
            shutdown,
            join: Some(join),
        })
    }

    /// Pide el apagado, despierta a `mpv_wait_event` y espera al hilo.
    pub(crate) fn stop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.handle.wakeup();
        if let Some(join) = self.join.take() {
            if join.join().is_err() {
                tracing::error!("el hilo mpv-events terminó con pánico");
            }
        }
    }
}

impl Drop for EventThread {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Pump {
    handle: Arc<MpvHandle>,
    dispatcher: Arc<Dispatcher>,
    tx: mpsc::Sender<PlayerEvent>,
    shutdown: Arc<AtomicBool>,
    /// Última duración emitida (las fuentes tipo directo la cambian en cada frame).
    last_duration: Option<Duration>,
}

/// Cambio mínimo de duración para emitir un nuevo `Duration`.
const DURATION_STEP: Duration = Duration::from_millis(500);

impl Pump {
    fn run(mut self) {
        tracing::debug!("hilo mpv-events iniciado");
        while !self.shutdown.load(Ordering::SeqCst) {
            // SAFETY: el handle vive mientras exista `self.handle` (Arc) y este
            // es el único hilo que llama a `mpv_wait_event` sobre él. El
            // evento devuelto es válido hasta la siguiente llamada, y
            // `translate` copia todo lo que necesita antes de volver.
            let event = unsafe { &*sys::mpv_wait_event(self.handle.as_ptr(), -1.0) };
            if event.event_id == sys::MPV_EVENT_SHUTDOWN {
                break;
            }
            for out in self.translate(event) {
                if self.is_new(&out) {
                    self.emit(out);
                }
            }
        }
        // `Shutdown` es siempre el último evento.
        let _ = self.tx.try_send(PlayerEvent::Shutdown);
        tracing::debug!("hilo mpv-events terminado");
    }

    fn translate(&self, event: &sys::mpv_event) -> Vec<PlayerEvent> {
        match event.event_id {
            sys::MPV_EVENT_FILE_LOADED => vec![self.file_loaded()],
            sys::MPV_EVENT_END_FILE => {
                // SAFETY: para `MPV_EVENT_END_FILE`, `data` apunta a un
                // `mpv_event_end_file` válido durante este evento.
                let end = unsafe { &*event.data.cast::<sys::mpv_event_end_file>() };
                end_file(end)
            }
            sys::MPV_EVENT_PROPERTY_CHANGE => {
                // SAFETY: para `MPV_EVENT_PROPERTY_CHANGE`, `data` apunta a un
                // `mpv_event_property` válido durante este evento.
                let prop = unsafe { &*event.data.cast::<sys::mpv_event_property>() };
                property_change(event.reply_userdata, prop)
                    .into_iter()
                    .collect()
            }
            sys::MPV_EVENT_COMMAND_REPLY | sys::MPV_EVENT_SET_PROPERTY_REPLY => {
                let label = self.dispatcher.complete(event.reply_userdata);
                if event.error < 0 {
                    let label = label.unwrap_or_else(|| "orden".into());
                    vec![PlayerEvent::Error(format!(
                        "{label}: {}",
                        error_string(event.error)
                    ))]
                } else {
                    Vec::new()
                }
            }
            sys::MPV_EVENT_LOG_MESSAGE => {
                // SAFETY: para `MPV_EVENT_LOG_MESSAGE`, `data` apunta a un
                // `mpv_event_log_message` cuyas cadenas son válidas durante este evento.
                let log = unsafe { &*event.data.cast::<sys::mpv_event_log_message>() };
                forward_log(log);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Filtra `Duration` casi iguales y recuerda la duración del archivo.
    fn is_new(&mut self, event: &PlayerEvent) -> bool {
        match event {
            PlayerEvent::FileLoaded { duration, .. } => {
                self.last_duration = *duration;
                true
            }
            PlayerEvent::Duration(d) => {
                let changed = self
                    .last_duration
                    .is_none_or(|last| last.abs_diff(*d) >= DURATION_STEP);
                if changed {
                    self.last_duration = Some(*d);
                }
                changed
            }
            _ => true,
        }
    }

    fn file_loaded(&self) -> PlayerEvent {
        // Llamadas síncronas permitidas: estamos en el hilo de eventos, no en
        // el de UI ni en un worker de tokio.
        let path = self
            .handle
            .get_property_bytes("path")
            .map(bytes_to_path)
            .unwrap_or_default();
        let duration = self
            .handle
            .get_property_f64("duration")
            .and_then(length_to_duration);
        PlayerEvent::FileLoaded { path, duration }
    }

    /// `Position` se descarta si el canal está lleno; los eventos discretos
    /// esperan (sin bloquear el apagado) hasta que haya hueco.
    fn emit(&self, event: PlayerEvent) {
        if !event.is_discrete() {
            let _ = self.tx.try_send(event);
            return;
        }
        let mut event = event;
        let mut backoff = Duration::from_millis(1);
        loop {
            match self.tx.try_send(event) {
                Ok(()) | Err(TrySendError::Closed(_)) => return,
                Err(TrySendError::Full(back)) => {
                    if self.shutdown.load(Ordering::SeqCst) {
                        return;
                    }
                    event = back;
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_millis(20));
                }
            }
        }
    }
}

fn end_file(end: &sys::mpv_event_end_file) -> Vec<PlayerEvent> {
    let reason = match end.reason {
        sys::MPV_END_FILE_REASON_EOF => EndReason::Eof,
        sys::MPV_END_FILE_REASON_STOP => EndReason::Stop,
        sys::MPV_END_FILE_REASON_QUIT => EndReason::Quit,
        sys::MPV_END_FILE_REASON_REDIRECT => EndReason::Redirect,
        _ => EndReason::Error,
    };
    let mut out = Vec::with_capacity(2);
    if reason == EndReason::Error {
        out.push(PlayerEvent::Error(error_string(end.error)));
    }
    out.push(PlayerEvent::EndOfFile { reason });
    out
}

fn property_change(id: u64, prop: &sys::mpv_event_property) -> Option<PlayerEvent> {
    let observed = Observed::from_id(id)?;
    let available = prop.format != sys::MPV_FORMAT_NONE && !prop.data.is_null();
    match observed {
        Observed::TimePos if available => {
            // SAFETY: formato DOUBLE solicitado y `data` no nulo → `*const f64`.
            secs_to_duration(unsafe { *prop.data.cast::<f64>() }).map(PlayerEvent::Position)
        }
        Observed::Duration if available => {
            // SAFETY: formato DOUBLE solicitado y `data` no nulo → `*const f64`.
            length_to_duration(unsafe { *prop.data.cast::<f64>() }).map(PlayerEvent::Duration)
        }
        Observed::Volume if available => {
            // SAFETY: formato DOUBLE solicitado y `data` no nulo → `*const f64`.
            let volume = unsafe { *prop.data.cast::<f64>() };
            Some(PlayerEvent::Volume(
                volume.round().clamp(0.0, f64::from(MAX_VOLUME)) as u8,
            ))
        }
        Observed::Pause if available => {
            // SAFETY: formato FLAG solicitado y `data` no nulo → `*const c_int`.
            let flag = unsafe { *prop.data.cast::<c_int>() };
            Some(PlayerEvent::Paused(flag != 0))
        }
        Observed::Mute if available => {
            // SAFETY: formato FLAG solicitado y `data` no nulo → `*const c_int`.
            let flag = unsafe { *prop.data.cast::<c_int>() };
            Some(PlayerEvent::Muted(flag != 0))
        }
        Observed::HwdecCurrent => {
            let value = if available {
                // SAFETY: formato STRING solicitado y `data` no nulo →
                // `*const *const c_char` con una cadena válida o NULL.
                let ptr = unsafe { *prop.data.cast::<*const c_char>() };
                (!ptr.is_null()).then(|| {
                    // SAFETY: `ptr` no es NULL y es una cadena C válida durante el evento.
                    let text = unsafe { CStr::from_ptr(ptr) };
                    text.to_string_lossy().into_owned()
                })
            } else {
                None
            };
            Some(PlayerEvent::HwdecChanged(
                value.filter(|v| !v.is_empty() && v != "no"),
            ))
        }
        Observed::TrackList => {
            let tracks = if available {
                // SAFETY: formato NODE solicitado y `data` no nulo → `*const mpv_node`
                // válido durante el evento; `from_raw` lo copia antes de volver.
                let tree = unsafe { node::Node::from_raw(&*prop.data.cast::<sys::mpv_node>()) };
                node::tracks_from_node(&tree)
            } else {
                Vec::new()
            };
            Some(PlayerEvent::TracksChanged(tracks))
        }
        Observed::EofReached => {
            tracing::trace!(available, "eof-reached cambió");
            None
        }
        _ => None,
    }
}

fn forward_log(log: &sys::mpv_event_log_message) {
    let text = |p: *const c_char| {
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: cadena C válida durante el evento (o NULL, descartado).
            unsafe { CStr::from_ptr(p) }
                .to_string_lossy()
                .trim_end()
                .to_owned()
        }
    };
    let prefix = text(log.prefix);
    let message = text(log.text);
    match log.log_level {
        sys::MPV_LOG_LEVEL_FATAL | sys::MPV_LOG_LEVEL_ERROR if is_benign_probe(&message) => {
            tracing::debug!(target: "mpv", "[{prefix}] {message}")
        }
        sys::MPV_LOG_LEVEL_FATAL | sys::MPV_LOG_LEVEL_ERROR => {
            tracing::error!(target: "mpv", "[{prefix}] {message}")
        }
        sys::MPV_LOG_LEVEL_WARN => tracing::warn!(target: "mpv", "[{prefix}] {message}"),
        sys::MPV_LOG_LEVEL_INFO => tracing::info!(target: "mpv", "[{prefix}] {message}"),
        _ => tracing::debug!(target: "mpv", "[{prefix}] {message}"),
    }
}

/// Mensajes de "error" de mpv/ffmpeg que solo indican que se sondeó un
/// decodificador por hardware ausente (p. ej. CUDA en una GPU AMD con
/// `hwdec=auto-safe`). No son fallos: se registran como `debug`.
fn is_benign_probe(message: &str) -> bool {
    const PROBES: &[&str] = &[
        "Cannot load libcuda",
        "Could not dynamically load CUDA",
        "Cannot load libnvcuvid",
    ];
    PROBES.iter().any(|probe| message.contains(probe))
}

fn secs_to_duration(secs: f64) -> Option<Duration> {
    (secs.is_finite() && secs >= 0.0).then(|| Duration::from_secs_f64(secs))
}

/// Una duración de 0 (p. ej. fuentes `lavfi` o directos) significa "desconocida".
fn length_to_duration(secs: f64) -> Option<Duration> {
    secs_to_duration(secs).filter(|d| !d.is_zero())
}

#[cfg(unix)]
fn bytes_to_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(OsString::from_vec(bytes))
}

#[cfg(not(unix))]
fn bytes_to_path(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use antea_core::model::PlayerCommand;

    use super::*;
    use crate::commands::translate;

    fn headless() -> Arc<MpvHandle> {
        let handle = MpvHandle::new().unwrap();
        for (k, v) in [("vo", "null"), ("ao", "null"), ("idle", "yes")] {
            handle.set_option_string(k, v).unwrap();
        }
        handle.initialize().unwrap();
        Arc::new(handle)
    }

    fn start() -> (EventThread, Arc<Dispatcher>, mpsc::Receiver<PlayerEvent>) {
        let handle = headless();
        let dispatcher = Arc::new(Dispatcher::new(Arc::clone(&handle), 64));
        let (tx, rx) = mpsc::channel(256);
        let thread = EventThread::spawn(handle, Arc::clone(&dispatcher), tx).unwrap();
        (thread, dispatcher, rx)
    }

    async fn collect_until(
        rx: &mut mpsc::Receiver<PlayerEvent>,
        stop: impl Fn(&PlayerEvent) -> bool,
    ) -> Vec<PlayerEvent> {
        let mut events = Vec::new();
        let result = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = rx.recv().await {
                let done = stop(&event);
                events.push(event);
                if done {
                    break;
                }
            }
        })
        .await;
        assert!(result.is_ok(), "timeout; eventos: {events:?}");
        events
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn plays_lavfi_to_the_end() {
        let (_thread, dispatcher, mut rx) = start();
        let load = PlayerCommand::Load("av://lavfi:testsrc=duration=2".into());
        dispatcher.dispatch(&translate(&load), "Load").unwrap();
        let events = collect_until(&mut rx, |e| {
            matches!(
                e,
                PlayerEvent::EndOfFile {
                    reason: EndReason::Eof
                }
            )
        })
        .await;

        let loaded = events.iter().find_map(|e| match e {
            PlayerEvent::FileLoaded { path, duration } => Some((path.clone(), *duration)),
            _ => None,
        });
        let (path, duration) = loaded.expect("FileLoaded");
        assert_eq!(path, PathBuf::from("av://lavfi:testsrc=duration=2"));
        // `lavfi` se comporta como un directo: al cargar, la duración puede ser
        // desconocida (0) o lo generado hasta ese instante (≤ 2 s), y luego crece
        // con `Duration`. Solo no puede pasarse de la real.
        assert!(
            duration.is_none_or(|d| d.as_secs_f64() <= 2.5),
            "duración inesperada: {duration:?}"
        );
        let positions = events
            .iter()
            .filter(|e| matches!(e, PlayerEvent::Position(_)))
            .count();
        assert!(positions >= 3, "solo {positions} posiciones");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn command_errors_become_error_events() {
        let (_thread, dispatcher, mut rx) = start();
        // Sin archivo cargado, `seek` falla de forma asíncrona (en la respuesta).
        let seek = PlayerCommand::Seek(antea_core::model::SeekTarget::Absolute(
            Duration::from_secs(5),
        ));
        dispatcher.dispatch(&translate(&seek), "Seek").unwrap();
        let events = collect_until(&mut rx, |e| matches!(e, PlayerEvent::Error(_))).await;
        let Some(PlayerEvent::Error(msg)) = events.last() else {
            unreachable!()
        };
        assert!(msg.starts_with("Seek:"), "{msg}");
        assert_eq!(dispatcher.in_flight(), 0);
    }

    #[test]
    fn hwdec_probes_are_not_errors() {
        assert!(is_benign_probe("CUDA: Cannot load libcuda.so.1"));
        assert!(is_benign_probe("CUDA: Could not dynamically load CUDA"));
        assert!(!is_benign_probe("Failed to recognize file format."));
        assert!(!is_benign_probe(
            "Error opening/initializing the selected video_out"
        ));
    }

    #[test]
    fn dropping_stops_the_thread_quickly() {
        let (thread, _dispatcher, mut rx) = start();
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        drop(thread);
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_millis(200), "tardó {elapsed:?}");
        let mut last = None;
        while let Ok(event) = rx.try_recv() {
            last = Some(event);
        }
        assert_eq!(last, Some(PlayerEvent::Shutdown));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn lavfi_sine_reports_an_audio_track() {
        let (_thread, dispatcher, mut rx) = start();
        let load = PlayerCommand::Load("av://lavfi:sine=duration=1".into());
        dispatcher.dispatch(&translate(&load), "Load").unwrap();
        // La primera `track-list` llega antes de que mpv seleccione la pista.
        let selected_audio = |e: &PlayerEvent| match e {
            PlayerEvent::TracksChanged(tracks) => tracks
                .iter()
                .any(|t| t.kind == antea_core::model::TrackKind::Audio && t.selected),
            _ => false,
        };
        let events = collect_until(&mut rx, selected_audio).await;
        let Some(PlayerEvent::TracksChanged(tracks)) = events.last() else {
            unreachable!()
        };
        assert_eq!(tracks[0].codec.as_deref(), Some("pcm_s16le"));
    }
}
