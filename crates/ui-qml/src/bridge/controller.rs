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
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(f64, position, READ, NOTIFY)]
        #[qproperty(f64, duration, READ, NOTIFY)]
        #[qproperty(bool, paused, READ, NOTIFY)]
        #[qproperty(i32, volume, READ, NOTIFY)]
        #[qproperty(QString, title, READ, NOTIFY)]
        #[qproperty(QString, hwdec, READ, NOTIFY)]
        #[qproperty(i32, status, READ, NOTIFY)]
        type PlayerController = super::PlayerControllerRust;

        /// Abre un archivo (ruta local o URL `file://`).
        #[qinvokable]
        fn open(self: &PlayerController, url: &QString);
        #[qinvokable]
        fn play_pause(self: &PlayerController);
        /// Salta a `seconds` desde el inicio.
        #[qinvokable]
        fn seek(self: &PlayerController, seconds: f64);
        #[qinvokable]
        fn seek_relative(self: &PlayerController, delta: f64);
        #[qinvokable]
        fn set_volume(self: &PlayerController, volume: i32);
        #[qinvokable]
        fn next(self: &PlayerController);
        #[qinvokable]
        fn prev(self: &PlayerController);
        /// `kind`: 0 video, 1 audio, 2 subtítulos; `id < 0` desactiva.
        #[qinvokable]
        fn select_track(self: &PlayerController, kind: i32, id: i32);
    }

    impl cxx_qt::Threading for PlayerController {}
    impl cxx_qt::Initialize for PlayerController {}
}

use std::path::PathBuf;
use std::pin::Pin;

use antea_core::model::TrackKind;
use cxx_qt::Initialize;
use cxx_qt_lib::{QString, QUrl};

use crate::app::context;
use crate::intent::{self, UiIntent};

/// Estado Rust del `PlayerController`.
pub struct PlayerControllerRust {
    position: f64,
    duration: f64,
    paused: bool,
    volume: i32,
    title: QString,
    hwdec: QString,
    status: i32,
}

impl Default for PlayerControllerRust {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            volume: 100,
            title: QString::default(),
            hwdec: QString::default(),
            status: 0,
        }
    }
}

impl Initialize for qobject::PlayerController {
    fn initialize(self: Pin<&mut Self>) {
        // El puente de eventos → propiedades llega con T05-05.
        tracing::debug!("PlayerController creado");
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

    pub fn open(&self, url: &QString) {
        self.send(UiIntent::Open(local_path(url)));
    }

    pub fn play_pause(&self) {
        self.send(UiIntent::PlayPause);
    }

    pub fn seek(&self, seconds: f64) {
        self.send(UiIntent::Seek(seconds));
    }

    pub fn seek_relative(&self, delta: f64) {
        self.send(UiIntent::SeekRelative(delta));
    }

    pub fn set_volume(&self, volume: i32) {
        self.send(UiIntent::SetVolume(volume));
    }

    pub fn next(&self) {
        self.send(UiIntent::Next);
    }

    pub fn prev(&self) {
        self.send(UiIntent::Prev);
    }

    pub fn select_track(&self, kind: i32, id: i32) {
        let kind = match kind {
            0 => TrackKind::Video,
            1 => TrackKind::Audio,
            2 => TrackKind::Sub,
            other => {
                tracing::warn!(kind = other, "tipo de pista desconocido");
                return;
            }
        };
        let id = (id >= 0).then_some(i64::from(id));
        self.send(UiIntent::SelectTrack { kind, id });
    }
}

/// `file:///a%20b.mkv` → `/a b.mkv`; rutas y otras URL se dejan tal cual.
fn local_path(url: &QString) -> PathBuf {
    let text = String::from(url);
    if text.starts_with("file:") {
        if let Some(local) = QUrl::from(url).to_local_file() {
            return PathBuf::from(String::from(&local));
        }
    }
    PathBuf::from(text)
}
