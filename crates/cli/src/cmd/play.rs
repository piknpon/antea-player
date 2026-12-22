//! `antea-cli play <FILE>`: reproduce con playlist perezosa de la carpeta y resume.

use std::path::Path;
use std::time::Duration;

use antea_core::model::{EndReason, PlayerEvent};
use antea_storage::canonical_media_path;
use tokio::sync::mpsc;

use crate::app::App;
use crate::exit::{CliError, CliResult, Code};

/// Fin del archivo actual, visto en el stream de eventos.
#[derive(Debug, Default)]
struct Ending {
    reason: Option<EndReason>,
    error: Option<String>,
}

impl Ending {
    fn observe(&mut self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FileLoaded { .. } => *self = Self::default(),
            PlayerEvent::Error(message) => {
                tracing::warn!(%message, "error de reproducción");
                self.error = Some(message.clone());
            }
            PlayerEvent::EndOfFile { reason } => self.reason = Some(*reason),
            _ => {}
        }
    }
}

pub async fn run(app: App, file: &Path) -> CliResult<()> {
    let path = canonical_media_path(file).await;
    let mut streams = app.service.start()?;
    let mut playlist = app.service.subscribe_playlist();
    app.service.open(&path)?;
    tracing::info!(path = %path.display(), "reproduciendo");

    let mut ending = Ending::default();
    let outcome = loop {
        tokio::select! {
            biased;
            _ = tokio::signal::ctrl_c() => {
                break Err(CliError::new(Code::Interrupted, "interrumpido"));
            }
            Some(event) = streams.events.recv() => ending.observe(&event),
            changed = playlist.changed() => {
                if changed.is_err() || playlist.borrow_and_update().finished {
                    break Ok(());
                }
            }
        }
    };
    if outcome.is_ok() {
        // El servicio marca el final antes de reenviar el último `EndOfFile`.
        drain_until_end(&mut streams.events, &mut ending).await;
    }
    app.shutdown().await;
    match (outcome, ending.reason) {
        (Ok(()), Some(EndReason::Error)) => Err(CliError::new(
            Code::Failure,
            format!(
                "no se pudo reproducir {}: {}",
                path.display(),
                ending.error.unwrap_or_else(|| "error desconocido".into())
            ),
        )),
        (outcome, _) => outcome,
    }
}

async fn drain_until_end(events: &mut mpsc::Receiver<PlayerEvent>, ending: &mut Ending) {
    while ending.reason.is_none() {
        match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
            Ok(Some(event)) => ending.observe(&event),
            _ => break,
        }
    }
}
