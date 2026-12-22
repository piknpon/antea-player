//! Tarea que guarda el punto de reproducción con *debounce* (§3).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::model::{PlaybackState, Status};
use crate::ports::MediaLibraryStore;
use crate::resume::{ResumeKey, ResumePoint, ResumePolicy, SaveDecision};

/// Control de la tarea de guardado.
pub(crate) struct SaverHandle {
    flush_tx: mpsc::Sender<oneshot::Sender<()>>,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl SaverHandle {
    /// Guarda ya la última posición pendiente y espera a que termine.
    pub(crate) async fn flush(&self) {
        let (ack_tx, ack_rx) = oneshot::channel();
        if self.flush_tx.send(ack_tx).await.is_ok() {
            let _ = ack_rx.await;
        }
    }

    /// Hace *flush*, detiene la tarea y espera a que termine.
    pub(crate) async fn shutdown(self) {
        self.flush().await;
        self.cancel.cancel();
        let _ = self.task.await;
    }
}

/// Lanza la tarea en el runtime actual.
///
/// Mientras se reproduce guarda como mucho una vez cada `interval` (la
/// primera posición nueva arma el temporizador; al vencer se guarda la más
/// reciente). Guarda de inmediato al cambiar de archivo, al pausar, al
/// terminar (borra el punto si la política lo indica) y en `flush`.
pub(crate) fn spawn(
    state: watch::Receiver<PlaybackState>,
    library: Arc<dyn MediaLibraryStore>,
    policy: ResumePolicy,
    interval: Duration,
    cancel: CancellationToken,
) -> SaverHandle {
    let (flush_tx, flush_rx) = mpsc::channel(1);
    let saver = Saver {
        library,
        policy,
        tracked: Tracked::default(),
    };
    let task = tokio::spawn(saver.run(state, flush_rx, interval, cancel.clone()));
    SaverHandle {
        flush_tx,
        cancel,
        task,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Written {
    Saved(Duration),
    Cleared,
}

#[derive(Debug, Default)]
struct Tracked {
    path: Option<PathBuf>,
    position: Duration,
    duration: Option<Duration>,
    dirty: bool,
    written: Option<Written>,
}

struct Saver {
    library: Arc<dyn MediaLibraryStore>,
    policy: ResumePolicy,
    tracked: Tracked,
}

impl Saver {
    async fn run(
        mut self,
        mut state: watch::Receiver<PlaybackState>,
        mut flush_rx: mpsc::Receiver<oneshot::Sender<()>>,
        interval: Duration,
        cancel: CancellationToken,
    ) {
        let mut deadline: Option<Instant> = None;
        loop {
            let wake_at = deadline.unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                request = flush_rx.recv() => {
                    self.flush().await;
                    deadline = None;
                    match request {
                        Some(ack) => { let _ = ack.send(()); }
                        None => break,
                    }
                }
                changed = state.changed() => {
                    if changed.is_err() {
                        // El productor de estado terminó (motor cerrado).
                        self.flush().await;
                        break;
                    }
                    let (path, status, position, duration) = {
                        let s = state.borrow_and_update();
                        (s.path.clone(), s.status, s.position, s.duration)
                    };
                    if path != self.tracked.path {
                        self.flush().await;
                        self.tracked = Tracked { path, ..Tracked::default() };
                        deadline = None;
                    }
                    if position != self.tracked.position || duration != self.tracked.duration {
                        self.tracked.position = position;
                        self.tracked.duration = duration;
                        self.tracked.dirty = true;
                    }
                    match status {
                        Status::Playing | Status::Loading => {
                            if self.tracked.dirty && deadline.is_none() {
                                deadline = Some(Instant::now() + interval);
                            }
                        }
                        Status::Paused | Status::Ended | Status::Idle => {
                            self.flush().await;
                            deadline = None;
                        }
                    }
                }
                () = tokio::time::sleep_until(wake_at), if deadline.is_some() => {
                    self.flush().await;
                    deadline = None;
                }
            }
        }
    }

    async fn flush(&mut self) {
        let t = &mut self.tracked;
        if !t.dirty {
            return;
        }
        t.dirty = false;
        let Some(path) = &t.path else { return };
        let key = ResumeKey::from_path(path);
        let result = match self.policy.should_save(t.position, t.duration) {
            SaveDecision::Skip => return,
            SaveDecision::Save if t.written == Some(Written::Saved(t.position)) => return,
            SaveDecision::Clear if t.written == Some(Written::Cleared) => return,
            SaveDecision::Save => {
                t.written = Some(Written::Saved(t.position));
                let point = ResumePoint::new(key, t.position, t.duration);
                self.library.save_resume(point).await
            }
            SaveDecision::Clear => {
                t.written = Some(Written::Cleared);
                self.library.clear_resume(key).await
            }
        };
        if let Err(err) = result {
            tracing::warn!(path = %path.display(), %err, "no se pudo guardar el punto de reproducción");
            // Reintentar en el próximo guardado.
            self.tracked.written = None;
            self.tracked.dirty = true;
        }
    }
}
