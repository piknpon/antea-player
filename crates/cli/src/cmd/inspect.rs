//! Utilidades compartidas por `tracks` y `probe`: cargar y esperar eventos.

use std::path::Path;
use std::time::Duration;

use antea_core::model::{PlayerCommand, PlayerEvent, TrackInfo};
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::MpvEngine;
use tokio::sync::mpsc;
use tokio::time::{timeout_at, Instant};

use crate::exit::{CliError, CliResult, Code};

/// Tiempo máximo para que el archivo cargue y anuncie sus pistas.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(5);
/// Sin nuevas `track-list` durante este tiempo tras cargar, las pistas son definitivas.
const TRACKS_SETTLE: Duration = Duration::from_millis(300);

/// Lo observado al cargar un archivo.
#[derive(Debug, Default)]
pub struct Loaded {
    pub duration: Option<Duration>,
    pub tracks: Vec<TrackInfo>,
}

/// Envía `Load` (en pausa si `paused`) y espera a `FileLoaded` y a que la
/// lista de pistas se estabilice.
pub async fn load(
    engine: &MpvEngine,
    events: &mut mpsc::Receiver<PlayerEvent>,
    path: &Path,
    paused: bool,
) -> CliResult<Loaded> {
    if paused {
        engine.send(PlayerCommand::Pause)?;
    }
    engine.send(PlayerCommand::Load(path.to_path_buf()))?;
    let deadline = Instant::now() + LOAD_TIMEOUT;
    let mut loaded = Loaded::default();
    let mut file_loaded = false;
    let mut last_error = None;
    loop {
        let wait_until = if file_loaded {
            (Instant::now() + TRACKS_SETTLE).min(deadline)
        } else {
            deadline
        };
        match timeout_at(wait_until, events.recv()).await {
            Ok(Some(event)) => match event {
                PlayerEvent::FileLoaded { duration, .. } => {
                    file_loaded = true;
                    loaded.duration = duration;
                }
                PlayerEvent::Duration(d) => loaded.duration = Some(d),
                PlayerEvent::TracksChanged(tracks) if !tracks.is_empty() => loaded.tracks = tracks,
                PlayerEvent::Error(message) => last_error = Some(message),
                PlayerEvent::EndOfFile { .. } if !file_loaded => {
                    return Err(CliError::new(
                        Code::Failure,
                        format!(
                            "no se pudo abrir {}: {}",
                            path.display(),
                            last_error.unwrap_or_else(|| "error desconocido".into())
                        ),
                    ));
                }
                _ => {}
            },
            Ok(None) => return Err(CliError::new(Code::Engine, "mpv se cerró inesperadamente")),
            Err(_) if file_loaded => return Ok(loaded),
            Err(_) => {
                return Err(CliError::new(
                    Code::Timeout,
                    format!("{} no cargó en {LOAD_TIMEOUT:?}", path.display()),
                ));
            }
        }
    }
}

/// Lee una propiedad de mpv fuera de los workers de tokio (es bloqueante).
pub async fn property(engine: &std::sync::Arc<MpvEngine>, name: &'static str) -> Option<String> {
    let engine = std::sync::Arc::clone(engine);
    tokio::task::spawn_blocking(move || engine.property(name))
        .await
        .ok()
        .flatten()
}

/// Duración legible (`1:02:03.4`).
pub fn format_duration(d: Duration) -> String {
    let total = d.as_secs();
    let tenths = d.subsec_millis() / 100;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{tenths}")
    } else {
        format!("{m}:{s:02}.{tenths}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(format_duration(Duration::from_millis(65_400)), "1:05.4");
        assert_eq!(format_duration(Duration::from_secs(3_723)), "1:02:03.0");
    }
}
