//! `PlayerController`: QObject expuesto a QML (cxx-qt).
//!
//! Las propiedades son de solo lectura para QML (reflejan el estado del
//! núcleo); los cambios entran por los invocables, que nunca bloquean el
//! hilo de Qt: solo encolan un
//! [`UiIntent`](crate::intent::UiIntent) con `try_send`.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(f64, position, READ, NOTIFY)]
        #[qproperty(f64, duration, READ, NOTIFY)]
        #[qproperty(bool, paused, READ, NOTIFY)]
        #[qproperty(i32, volume, READ, NOTIFY)]
        #[qproperty(bool, muted, READ, NOTIFY)]
        #[qproperty(QString, title, READ, NOTIFY)]
        #[qproperty(QString, hwdec, READ, NOTIFY)]
        #[qproperty(i32, status, READ, NOTIFY)]
        /// URL que se está resolviendo con yt-dlp (vacía si ninguna).
        #[qproperty(QString, resolving, READ, NOTIFY)]
        type PlayerController = super::PlayerControllerRust;

        /// Abre archivos, playlists o URLs (ruta local, `file://` o `http(s)://`), una por línea.
        /// Con varias, la lista son solo ellas.
        #[qinvokable]
        fn open(self: &PlayerController, urls: &QString);
        /// Abre lo escrito en el diálogo «Abrir URL» (sin esquema se supone `https://`).
        #[qinvokable]
        fn open_url(self: &PlayerController, text: &QString);
        #[qinvokable]
        fn play_pause(self: &PlayerController);
        /// Salta a `seconds` desde el inicio.
        #[qinvokable]
        fn seek(self: &PlayerController, seconds: f64);
        #[qinvokable]
        fn seek_relative(self: &PlayerController, delta: f64);
        #[qinvokable]
        fn set_volume(self: &PlayerController, volume: i32);
        /// Alterna el silencio.
        #[qinvokable]
        fn toggle_mute(self: &PlayerController);
        #[qinvokable]
        fn next(self: &PlayerController);
        #[qinvokable]
        fn prev(self: &PlayerController);
        /// Carpeta de lo que se está viendo; vacía si no hay nada o es una URL.
        #[qinvokable]
        fn folder(self: &PlayerController) -> QUrl;
        /// Carga un subtítulo externo y lo selecciona.
        #[qinvokable]
        fn load_subtitle(self: &PlayerController, url: &QString);
        /// Siguiente pista de `kind` (0 video, 1 audio, 2 subtítulos).
        #[qinvokable]
        fn cycle_track(self: &PlayerController, kind: i32);
        /// `kind`: 0 video, 1 audio, 2 subtítulos; `id < 0` desactiva.
        #[qinvokable]
        fn select_track(self: &PlayerController, kind: i32, id: i32);
        /// Guarda el resume (≤ 500 ms, en tokio) y emite `shutdownFinished`.
        #[qinvokable]
        fn request_shutdown(self: &PlayerController);

        /// Se aplicó un punto de reproducción guardado (segundos).
        #[qsignal]
        fn resumed(self: Pin<&mut PlayerController>, position: f64);
        /// No se pudo reproducir `file` (nombre del archivo o URL); `message` es
        /// el motivo (puede estar vacío). `kind`: 0 reproducción, 1 URL no
        /// resoluble, 2 falta yt-dlp, 3 playlist ilegible o vacía.
        #[qsignal]
        fn playback_failed(
            self: Pin<&mut PlayerController>,
            file: QString,
            message: QString,
            kind: i32,
        );
        /// El guardado final terminó: la ventana ya puede cerrarse.
        #[qsignal]
        fn shutdown_finished(self: Pin<&mut PlayerController>);
    }

    impl cxx_qt::Threading for PlayerController {}
    impl cxx_qt::Initialize for PlayerController {}
}

use std::path::PathBuf;
use std::pin::Pin;

use antea_core::model::TrackKind;
use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::{QString, QUrl};

use crate::app::context;

/// Tope del guardado final al cerrar la ventana.
const SHUTDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
use crate::dialogs;
use crate::events;
use crate::intent::{self, UiIntent};
use crate::ui_state::UiDiff;

/// Estado Rust del `PlayerController`.
pub struct PlayerControllerRust {
    position: f64,
    duration: f64,
    paused: bool,
    volume: i32,
    muted: bool,
    title: QString,
    hwdec: QString,
    status: i32,
    resolving: QString,
}

impl Default for PlayerControllerRust {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            volume: 100,
            muted: false,
            title: QString::default(),
            hwdec: QString::default(),
            status: 0,
            resolving: QString::default(),
        }
    }
}

impl Initialize for qobject::PlayerController {
    fn initialize(self: Pin<&mut Self>) {
        let Some(ctx) = context() else {
            tracing::warn!("PlayerController sin núcleo: no recibirá estado");
            return;
        };
        match ctx.take_streams() {
            Some(streams) => {
                let thread = self.qt_thread();
                ctx.runtime
                    .spawn(events::run(streams, thread, ctx.cancel.child_token()));
                tracing::debug!("PlayerController conectado al núcleo");
            }
            None => tracing::warn!("solo un PlayerController recibe el estado del núcleo"),
        }
    }
}

impl qobject::PlayerController {
    /// Aplica los cambios (hilo de Qt) y emite la señal de cada propiedad.
    pub(crate) fn apply(mut self: Pin<&mut Self>, diff: UiDiff) {
        macro_rules! set {
            ($field:ident, $signal:ident) => {
                if let Some(value) = diff.$field {
                    self.as_mut().rust_mut().$field = value.into();
                    self.as_mut().$signal();
                }
            };
        }
        set!(position, position_changed);
        set!(duration, duration_changed);
        if let Some(paused) = diff.paused {
            tracing::debug!(target: "ui", paused, "pausa aplicada en QML");
        }
        set!(paused, paused_changed);
        set!(volume, volume_changed);
        set!(muted, muted_changed);
        set!(status, status_changed);
        if let Some(title) = diff.title.as_deref() {
            self.as_mut().rust_mut().title = QString::from(title);
            self.as_mut().title_changed();
        }
        if let Some(hwdec) = diff.hwdec.as_deref() {
            self.as_mut().rust_mut().hwdec = QString::from(hwdec);
            self.as_mut().hwdec_changed();
        }
    }

    /// URL en resolución (`None` al terminar), desde el puente de eventos.
    pub(crate) fn set_resolving_url(mut self: Pin<&mut Self>, url: Option<&str>) {
        self.as_mut().rust_mut().resolving = QString::from(url.unwrap_or_default());
        self.as_mut().resolving_changed();
    }
}

impl qobject::PlayerController {
    fn send(&self, intent: UiIntent) {
        match context() {
            Some(ctx) => {
                intent::try_send(&ctx.intents, intent);
            }
            None => tracing::warn!("PlayerController sin núcleo; se ignora la orden"),
        }
    }

    pub fn open(&self, urls: &QString) {
        let paths = local_paths(urls);
        if !paths.is_empty() {
            self.send(UiIntent::Open(paths));
        }
    }

    pub fn open_url(&self, text: &QString) {
        match web_url(&String::from(text)) {
            Some(url) => self.send(UiIntent::Open(vec![PathBuf::from(url)])),
            None => tracing::debug!("URL vacía; no se abre nada"),
        }
    }

    pub fn play_pause(&self) {
        self.send(UiIntent::PlayPause);
    }

    pub fn seek(&self, seconds: f64) {
        record_seek();
        self.send(UiIntent::Seek(seconds));
    }

    pub fn seek_relative(&self, delta: f64) {
        self.send(UiIntent::SeekRelative(delta));
    }

    pub fn set_volume(&self, volume: i32) {
        self.send(UiIntent::SetVolume(volume));
    }

    pub fn toggle_mute(&self) {
        self.send(UiIntent::ToggleMute);
    }

    pub fn next(&self) {
        self.send(UiIntent::Next);
    }

    pub fn prev(&self) {
        self.send(UiIntent::Prev);
    }

    pub fn folder(&self) -> QUrl {
        let Some(ctx) = context() else {
            return QUrl::default();
        };
        ctx.service
            .with_playlist(|list| {
                let folder = dialogs::folder_of(&list.current()?.path)?;
                Some(QUrl::from_local_file(&QString::from(folder)))
            })
            .unwrap_or_default()
    }

    pub fn load_subtitle(&self, url: &QString) {
        self.send(UiIntent::LoadExternalSub(local_path(url)));
    }

    pub fn request_shutdown(&self) {
        let thread = self.qt_thread();
        let finish = move || {
            let _ = thread.queue(|controller| controller.shutdown_finished());
        };
        let Some(ctx) = context() else {
            finish();
            return;
        };
        let service = ctx.service.clone();
        ctx.runtime.spawn(async move {
            // Cierre asíncrono: el hilo de Qt sigue respondiendo mientras tanto.
            if tokio::time::timeout(SHUTDOWN_TIMEOUT, service.shutdown())
                .await
                .is_err()
            {
                tracing::warn!("el guardado final del resume superó {SHUTDOWN_TIMEOUT:?}");
            }
            finish();
        });
    }

    pub fn cycle_track(&self, kind: i32) {
        if let Some(kind) = track_kind(kind) {
            self.send(UiIntent::CycleTrack(kind));
        }
    }

    pub fn select_track(&self, kind: i32, id: i32) {
        let Some(kind) = track_kind(kind) else { return };
        let id = (id >= 0).then_some(i64::from(id));
        self.send(UiIntent::SelectTrack { kind, id });
    }
}

/// Texto del diálogo «Abrir URL» → URL: sin espacios alrededor y, si no
/// trae esquema (`youtube.com/watch?v=…`), con `https://`.
pub(crate) fn web_url(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        None
    } else if text.contains("://") {
        Some(text.to_owned())
    } else {
        Some(format!("https://{text}"))
    }
}

/// `file:///a%20b.mkv` → `/a b.mkv`; rutas y otras URL se dejan tal cual.
pub(crate) fn local_path(url: &QString) -> PathBuf {
    let text = String::from(url);
    if text.starts_with("file:") {
        if let Some(local) = QUrl::from(url).to_local_file() {
            return PathBuf::from(String::from(&local));
        }
    }
    PathBuf::from(text)
}

/// Una ruta o URL por línea (en una URL, los saltos de línea van codificados).
pub(crate) fn local_paths(urls: &QString) -> Vec<PathBuf> {
    String::from(urls)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| local_path(&QString::from(line)))
        .collect()
}

thread_local! {
    /// (inicio de la ventana, seeks en ella): solo se toca desde el hilo de Qt.
    static SEEK_RATE: std::cell::Cell<(std::time::Instant, u32)> =
        std::cell::Cell::new((std::time::Instant::now(), 0));
}

/// Traza `ui=debug` con los `seek` por segundo (p. ej. al arrastrar la barra).
fn record_seek() {
    SEEK_RATE.with(|rate| {
        let (start, count) = rate.get();
        let elapsed = start.elapsed();
        if elapsed >= std::time::Duration::from_secs(1) {
            tracing::debug!(target: "ui", seeks = count, segundos = elapsed.as_secs_f32(), "seeks por segundo");
            rate.set((std::time::Instant::now(), 1));
        } else {
            rate.set((start, count + 1));
        }
    });
}

fn track_kind(code: i32) -> Option<TrackKind> {
    match code {
        0 => Some(TrackKind::Video),
        1 => Some(TrackKind::Audio),
        2 => Some(TrackKind::Sub),
        other => {
            tracing::warn!(kind = other, "tipo de pista desconocido");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_urls_get_a_scheme() {
        assert_eq!(
            web_url("  https://youtu.be/x \n").as_deref(),
            Some("https://youtu.be/x")
        );
        assert_eq!(
            web_url("youtube.com/watch?v=x").as_deref(),
            Some("https://youtube.com/watch?v=x")
        );
        assert_eq!(web_url("rtsp://cam/1").as_deref(), Some("rtsp://cam/1"));
        assert_eq!(web_url("   "), None);
    }
}
