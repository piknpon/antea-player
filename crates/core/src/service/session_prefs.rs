//! Preferencias de sesión (volumen y silencio): se restauran al arrancar y se
//! guardan con *debounce* cuando cambian, más un último guardado al apagar.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::model::{PlaybackState, PlayerCommand, SessionPrefs};
use crate::ports::{MediaLibraryStore, PlaybackEngine};

/// Espera tras el último cambio antes de guardar.
pub(crate) const SESSION_DEBOUNCE: Duration = Duration::from_secs(1);
/// Tope para que el motor refleje las preferencias restauradas. Hasta
/// entonces el estado aún trae los valores por defecto y no se guarda.
const RESTORE_GRACE: Duration = Duration::from_secs(2);

pub(crate) struct SessionHandle {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl SessionHandle {
    /// Guarda lo pendiente, detiene la tarea y espera a que termine.
    pub(crate) async fn shutdown(self) {
        self.cancel.cancel();
        let _ = self.task.await;
    }
}

/// Lanza la tarea en el runtime actual.
pub(crate) fn spawn(
    library: Arc<dyn MediaLibraryStore>,
    engine: Arc<dyn PlaybackEngine>,
    mut state: watch::Receiver<PlaybackState>,
    cancel: CancellationToken,
) -> SessionHandle {
    let token = cancel.clone();
    let task = tokio::spawn(async move {
        let loaded = match library.load_session().await {
            Ok(prefs) => prefs,
            Err(err) => {
                tracing::warn!(%err, "no se pudieron leer las preferencias de sesión");
                None
            }
        };
        let mut saved = match loaded {
            Some(prefs) => {
                restore(engine.as_ref(), prefs);
                prefs
            }
            None => SessionPrefs::from_state(&state.borrow()),
        };
        // Hasta que el estado refleje lo restaurado no se toma como cambio.
        let mut synced_by = loaded.map(|_| Instant::now() + RESTORE_GRACE);
        let mut deadline: Option<Instant> = None;
        state.borrow_and_update();
        loop {
            let wake = deadline.or(synced_by);
            tokio::select! {
                biased;
                () = token.cancelled() => break,
                changed = state.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let current = SessionPrefs::from_state(&state.borrow_and_update());
                    if synced_by.is_some() {
                        if current == saved {
                            synced_by = None;
                        }
                    } else if current != saved {
                        deadline.get_or_insert_with(|| Instant::now() + SESSION_DEBOUNCE);
                    }
                }
                () = sleep_until_opt(wake) => {
                    if synced_by.is_some_and(|at| Instant::now() >= at) {
                        synced_by = None;
                    }
                    if deadline.is_some_and(|at| Instant::now() >= at) {
                        deadline = None;
                        let current = SessionPrefs::from_state(&state.borrow());
                        if current != saved && save(library.as_ref(), current).await {
                            saved = current;
                        }
                    }
                }
            }
        }
        // Apagado: guarda el último cambio aunque no haya vencido el debounce.
        if synced_by.is_none() {
            let current = SessionPrefs::from_state(&state.borrow());
            if current != saved {
                save(library.as_ref(), current).await;
            }
        }
    });
    SessionHandle { cancel, task }
}

fn restore(engine: &dyn PlaybackEngine, prefs: SessionPrefs) {
    tracing::debug!(
        volume = prefs.volume,
        muted = prefs.muted,
        "preferencias de sesión restauradas"
    );
    for cmd in [
        PlayerCommand::SetVolume(prefs.volume),
        PlayerCommand::SetMute(prefs.muted),
    ] {
        if let Err(err) = engine.send(cmd) {
            tracing::warn!(%err, "no se pudieron restaurar las preferencias de sesión");
        }
    }
}

async fn save(library: &dyn MediaLibraryStore, prefs: SessionPrefs) -> bool {
    match library.save_session(prefs).await {
        Ok(()) => {
            tracing::debug!(
                volume = prefs.volume,
                muted = prefs.muted,
                "preferencias de sesión guardadas"
            );
            true
        }
        Err(err) => {
            tracing::warn!(%err, "no se pudieron guardar las preferencias de sesión");
            false
        }
    }
}

async fn sleep_until_opt(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
