//! Órdenes de la UI hacia el núcleo, por un canal acotado (§3.3, §4).
//!
//! Los invocables de QML solo hacen `try_send` (nunca bloquean el hilo de
//! Qt); una tarea de tokio las ejecuta sobre `PlayerService`.

use std::path::PathBuf;
use std::sync::Arc;

use antea_core::model::{PlayerCommand, SeekTarget, TrackKind};
use antea_core::service::PlayerService;
use antea_storage::{canonical_media_path, FsWatcher};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Capacidad de la cola de órdenes de la UI.
pub const INTENT_CAPACITY: usize = 32;

/// Orden de la UI.
#[derive(Debug, Clone, PartialEq)]
pub enum UiIntent {
    /// Abre archivos, URLs o playlists; con varios, la lista son solo ellos.
    Open(Vec<PathBuf>),
    PlayPause,
    /// Posición absoluta en segundos.
    Seek(f64),
    /// Desplazamiento en segundos.
    SeekRelative(f64),
    SetVolume(i32),
    ToggleMute,
    Next,
    Prev,
    Jump(usize),
    SelectTrack {
        kind: TrackKind,
        id: Option<i64>,
    },
    LoadExternalSub(PathBuf),
    /// Pasa a la siguiente pista del tipo (los subtítulos pasan por "desactivados").
    CycleTrack(TrackKind),
    /// Añade archivos, URLs o playlists al final de la lista.
    AddItems(Vec<PathBuf>),
    /// Quita la fila.
    RemoveItem(usize),
    /// Mueve una fila a otra posición.
    MoveItem {
        from: usize,
        to: usize,
    },
}

/// Encola una orden sin bloquear; si la cola está llena la descarta con `warn!`.
pub fn try_send(tx: &mpsc::Sender<UiIntent>, intent: UiIntent) -> bool {
    match tx.try_send(intent) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(intent)) => {
            tracing::warn!(?intent, "cola de órdenes de la UI llena; se descarta");
            false
        }
        Err(mpsc::error::TrySendError::Closed(intent)) => {
            tracing::warn!(?intent, "el núcleo ya no acepta órdenes");
            false
        }
    }
}

/// Ejecuta las órdenes de la UI hasta que se cierre el canal o `cancel`.
pub async fn run(
    service: PlayerService,
    mut rx: mpsc::Receiver<UiIntent>,
    watcher: Option<Arc<FsWatcher>>,
    cancel: CancellationToken,
) {
    loop {
        let intent = tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            intent = rx.recv() => match intent {
                Some(intent) => intent,
                None => break,
            },
        };
        tracing::debug!(?intent, "orden de la UI");
        if let Err(err) = execute(&service, watcher.as_deref(), intent).await {
            tracing::warn!(%err, "no se pudo ejecutar la orden");
        }
    }
}

async fn execute(
    service: &PlayerService,
    watcher: Option<&FsWatcher>,
    intent: UiIntent,
) -> antea_core::Result<()> {
    let command = match intent {
        UiIntent::Open(paths) => return service.open_all(canonical(paths).await),
        UiIntent::Next => return service.next().map(drop),
        UiIntent::Prev => return service.prev().map(drop),
        UiIntent::Jump(idx) => return service.jump(idx).map(drop),
        UiIntent::AddItems(paths) => {
            let added = service.add_items(canonical(paths).await);
            tracing::debug!(added, "entradas añadidas a la lista");
            return Ok(());
        }
        UiIntent::RemoveItem(idx) => return service.remove_item(idx).map(drop),
        UiIntent::MoveItem { from, to } => {
            service.move_item(from, to);
            return Ok(());
        }
        UiIntent::PlayPause => PlayerCommand::PlayPause,
        UiIntent::Seek(secs) => PlayerCommand::Seek(SeekTarget::Absolute(
            std::time::Duration::from_secs_f64(secs.max(0.0)),
        )),
        UiIntent::SeekRelative(delta) => PlayerCommand::Seek(SeekTarget::Relative(delta)),
        UiIntent::SetVolume(v) => PlayerCommand::set_volume(v),
        UiIntent::ToggleMute => PlayerCommand::ToggleMute,
        UiIntent::SelectTrack { kind, id } => PlayerCommand::SelectTrack { kind, id },
        UiIntent::CycleTrack(kind) => {
            let state = antea_core::model::PlaybackState {
                tracks: crate::app::context()
                    .map(|ctx| ctx.tracks.borrow().clone())
                    .unwrap_or_default(),
                ..antea_core::model::PlaybackState::default()
            };
            match state.next_track(kind) {
                Some(id) => PlayerCommand::SelectTrack { kind, id },
                None => return Ok(()),
            }
        }
        UiIntent::LoadExternalSub(path) => {
            let path = canonical_media_path(&path).await;
            // Recarga en caliente si el archivo se edita mientras se reproduce.
            if let Some(watcher) = watcher {
                if let Err(err) = watcher.watch_subtitle(&path) {
                    tracing::warn!(%err, "no se vigilará el subtítulo");
                }
            }
            PlayerCommand::LoadExternalSub(path)
        }
    };
    service.send(command)
}

async fn canonical(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut canonical = Vec::with_capacity(paths.len());
    for path in paths {
        canonical.push(canonical_media_path(&path).await);
    }
    canonical
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_queue_returns_immediately() {
        let (tx, _rx) = mpsc::channel(1);
        assert!(try_send(&tx, UiIntent::PlayPause));
        let started = std::time::Instant::now();
        assert!(!try_send(&tx, UiIntent::PlayPause));
        assert!(started.elapsed() < std::time::Duration::from_millis(5));
    }
}
