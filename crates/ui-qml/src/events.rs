//! Puente de eventos del núcleo → propiedades del `PlayerController` (§3).
//!
//! Corre en tokio. Lee el `watch<PlaybackState>` (posición ya coalescida a
//! ~100 ms) y los eventos discretos, calcula qué cambió ([`UiSync`]) y solo
//! entonces encola la actualización en el hilo de Qt con `CxxQtThread::queue`.

use std::time::{Duration, Instant};

use antea_core::model::{is_remote, PlayerEvent, TrackInfo};
use antea_core::service::{FailureKind, PlaybackFailure, ServiceStreams};
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use tokio_util::sync::CancellationToken;

use crate::app::context;
use crate::bridge::controller::qobject::PlayerController;
use crate::ui_state::{UiDiff, UiState, UiSync};

pub async fn run(
    mut streams: ServiceStreams,
    thread: CxxQtThread<PlayerController>,
    cancel: CancellationToken,
) {
    // Avisos de resume aplicado (para el aviso "Reanudado en …" del OSD).
    let (mut resumed, mut resumed_open) = match context() {
        Some(ctx) => (ctx.service.subscribe_resumed(), true),
        None => (tokio::sync::watch::channel(None).1, false),
    };
    resumed.borrow_and_update();
    // Archivos que no se pudieron reproducir (toast de error en la ventana).
    let (mut failures, mut failures_open) = match context() {
        Some(ctx) => (ctx.service.subscribe_failures(), true),
        None => (tokio::sync::watch::channel(None).1, false),
    };
    failures.borrow_and_update();
    // URL en resolución con yt-dlp («Resolviendo…» en la ventana).
    let (mut resolving, mut resolving_open) = match context() {
        Some(ctx) => (ctx.service.subscribe_resolving(), true),
        None => (tokio::sync::watch::channel(None).1, false),
    };
    resolving.borrow_and_update();
    let mut sync = UiSync::default();
    let mut stats = UpdateStats::default();
    let push = |diff: UiDiff, stats: &mut UpdateStats| {
        if diff.is_empty() {
            return true;
        }
        stats.record(&diff);
        if let Some(paused) = diff.paused {
            tracing::debug!(target: "ui", paused, "cambio de pausa detectado");
        }
        // Falla si el QObject ya se destruyó (ventana cerrada).
        thread
            .queue(move |controller| controller.apply(diff))
            .is_ok()
    };

    let initial = UiState::from_playback(&streams.state.borrow_and_update());
    if !push(sync.diff(&initial, Instant::now()), &mut stats) {
        return;
    }
    loop {
        let deadline = sync.pending_deadline();
        let wake_at = deadline.map_or_else(
            || tokio::time::Instant::now() + Duration::from_secs(3_600),
            tokio::time::Instant::from_std,
        );
        let alive = tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            changed = streams.state.changed() => {
                if changed.is_err() {
                    break;
                }
                let state = streams.state.borrow_and_update().clone();
                publish_tracks(&state.tracks);
                let next = UiState::from_playback(&state);
                push(sync.diff(&next, Instant::now()), &mut stats)
            }
            changed = resumed.changed(), if resumed_open => {
                if changed.is_err() {
                    resumed_open = false;
                    true
                } else {
                    let notice = resumed.borrow_and_update().clone();
                    match notice {
                        Some(notice) => {
                            let position = notice.position.as_secs_f64();
                            thread
                                .queue(move |controller| controller.resumed(position))
                                .is_ok()
                        }
                        None => true,
                    }
                }
            }
            changed = failures.changed(), if failures_open => {
                if changed.is_err() {
                    failures_open = false;
                    true
                } else {
                    let failure = failures.borrow_and_update().clone();
                    match failure {
                        Some(failure) => {
                            let (file, message, kind) = failure_args(&failure);
                            thread
                                .queue(move |controller| {
                                    controller.playback_failed(
                                        QString::from(file.as_str()),
                                        QString::from(message.as_str()),
                                        kind,
                                    );
                                })
                                .is_ok()
                        }
                        None => true,
                    }
                }
            }
            changed = resolving.changed(), if resolving_open => {
                if changed.is_err() {
                    resolving_open = false;
                    true
                } else {
                    let url = resolving.borrow_and_update().clone();
                    thread
                        .queue(move |controller| controller.set_resolving_url(url.as_deref()))
                        .is_ok()
                }
            }
            event = streams.events.recv() => match event {
                Some(PlayerEvent::Error(message)) => {
                    // Los fallos de carga llegan como `PlaybackFailure`; el resto
                    // (órdenes sueltas, p. ej. un seek sin archivo) solo se traza.
                    tracing::debug!(%message, "error del motor");
                    true
                }
                Some(_) => true,
                None => break,
            },
            () = tokio::time::sleep_until(wake_at), if deadline.is_some() => {
                push(sync.flush(Instant::now()), &mut stats)
            }
        };
        if !alive {
            break;
        }
    }
    tracing::debug!("puente de eventos de la UI terminado");
}

/// Actualizaciones de `position` por segundo (traza `ui=trace`).
struct UpdateStats {
    window_start: Instant,
    positions: u32,
    others: u32,
}

impl Default for UpdateStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            positions: 0,
            others: 0,
        }
    }
}

impl UpdateStats {
    fn record(&mut self, diff: &UiDiff) {
        self.positions += u32::from(diff.position.is_some());
        self.others += u32::from(
            UiDiff {
                position: None,
                ..diff.clone()
            } != UiDiff::default(),
        );
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            tracing::trace!(
                target: "ui",
                position_por_segundo = self.positions,
                discretas = self.others,
                segundos = elapsed.as_secs_f32(),
                "actualizaciones de propiedades"
            );
            *self = Self::default();
        }
    }
}

/// Publica la lista de pistas para los `TrackListModel` (solo si cambió).
fn publish_tracks(tracks: &[TrackInfo]) {
    if let Some(ctx) = context() {
        ctx.tracks.send_if_modified(|current| {
            if current.as_slice() == tracks {
                false
            } else {
                *current = tracks.to_vec();
                true
            }
        });
    }
}

/// Argumentos de `playbackFailed`: qué mostrar (nombre de archivo o URL
/// completa), el motivo y el tipo (ver la señal en `controller.rs`).
fn failure_args(failure: &PlaybackFailure) -> (String, String, i32) {
    let file = if is_remote(&failure.path) {
        failure.path.display().to_string()
    } else {
        failure.path.file_name().map_or_else(
            || failure.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    let kind = match failure.kind {
        FailureKind::Playback => 0,
        FailureKind::Resolve => 1,
        FailureKind::ResolverMissing => 2,
        FailureKind::Playlist => 3,
    };
    (file, failure.message.clone(), kind)
}
