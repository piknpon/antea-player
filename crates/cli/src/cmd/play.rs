//! `antea-cli play <FILE>...`: reproduce con playlist perezosa de la carpeta (o solo lo pedido) y
//! resume, controlado desde stdin (una orden por línea, ver [`input::HELP`]).

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;

use antea_core::model::{
    EndReason, PlaybackState, PlayerCommand, PlayerEvent, SeekTarget, Status, TrackKind,
};
use antea_core::service::{FailureKind, PlaybackFailure, PlayerService, PlaylistSnapshot};
use antea_storage::canonical_media_path;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

use super::input::{self, Input};
use super::inspect::format_duration;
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
            PlayerEvent::FileLoaded { path, duration } => {
                tracing::info!(path = %path.display(), ?duration, "archivo cargado");
                *self = Self::default();
            }
            PlayerEvent::Error(message) => {
                tracing::warn!(%message, "error de reproducción");
                self.error = Some(message.clone());
            }
            PlayerEvent::EndOfFile { reason } => self.reason = Some(*reason),
            _ => {}
        }
    }
}

pub async fn run(app: App, files: &[PathBuf]) -> CliResult<()> {
    let mut paths = Vec::with_capacity(files.len());
    for file in files {
        paths.push(canonical_media_path(file).await);
    }
    let mut streams = app.service.start()?;
    let mut playlist = app.service.subscribe_playlist();
    let mut failures = app.service.subscribe_failures();
    failures.borrow_and_update();
    let mut resolving = app.service.subscribe_resolving();
    tracing::info!(?paths, "reproduciendo");
    app.service.open_all(paths)?;

    let mut lines = spawn_stdin();
    let mut status = StatusLine::new();
    let mut ending = Ending::default();
    let (mut resolving_open, mut failures_open) = (true, true);
    let outcome = loop {
        tokio::select! {
            biased;
            _ = tokio::signal::ctrl_c() => {
                break Err(CliError::new(Code::Interrupted, "interrumpido"));
            }
            Some(event) = streams.events.recv() => ending.observe(&event),
            changed = resolving.changed(), if resolving_open => match changed {
                Ok(()) => {
                    if let Some(url) = resolving.borrow_and_update().as_deref() {
                        status.message(&format!("resolviendo {url}…"));
                    }
                }
                Err(_) => resolving_open = false,
            },
            changed = failures.changed(), if failures_open => match changed {
                Ok(()) => {
                    let failure = failures.borrow_and_update().clone();
                    // Los fallos al reproducir llegan también como fin de archivo
                    // (y se salta al siguiente); los de apertura no cargan nada.
                    if let Some(failure) = failure.filter(|f| f.kind != FailureKind::Playback) {
                        break Err(open_failure(&failure));
                    }
                }
                Err(_) => failures_open = false,
            },
            Some(line) = lines.recv() => match input::parse(&line) {
                Ok(Some(Input::Quit)) => break Ok(()),
                Ok(Some(cmd)) => {
                    let state = streams.state.borrow().clone();
                    if let Err(err) = apply(&app.service, cmd, &state) {
                        status.message(&err.to_string());
                    }
                }
                Ok(None) => {}
                Err(message) => status.message(&message),
            },
            changed = playlist.changed() => {
                if changed.is_err() || playlist.borrow_and_update().finished {
                    // El servicio marca el final antes de reenviar el último `EndOfFile`.
                    drain_until_end(&mut streams.events, &mut ending).await;
                    break Ok(());
                }
            }
            changed = streams.state.changed() => {
                if changed.is_ok() {
                    let state = streams.state.borrow_and_update().clone();
                    status.draw(&state, &playlist.borrow(), &app.service);
                }
            }
        }
    };
    status.clear();
    // Con varios, el último: los anteriores que fallaron se saltaron.
    let path = app
        .service
        .with_playlist(|p| p.current().map(|item| item.path.clone()))
        .unwrap_or_default();
    // Guarda el punto de reproducción pendiente (flush) y detiene las tareas.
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

/// Error de la CLI para un fallo de apertura (URL, playlist).
fn open_failure(failure: &PlaybackFailure) -> CliError {
    let what = failure.path.display();
    let message = match failure.kind {
        FailureKind::ResolverMissing => format!(
            "no se pudo reproducir {what}: {}. Para las URLs de sitios web hace falta yt-dlp \
             (instálalo o indica su ruta en [ytdl] path)",
            failure.message
        ),
        FailureKind::Resolve => format!("no se pudo resolver {what}: {}", failure.message),
        FailureKind::Playlist | FailureKind::Playback => {
            format!("no se pudo abrir {what}: {}", failure.message)
        }
    };
    CliError::new(Code::Failure, message)
}

fn apply(service: &PlayerService, cmd: Input, state: &PlaybackState) -> antea_core::Result<()> {
    let track = |kind| {
        state
            .next_track(kind)
            .map(|id| PlayerCommand::SelectTrack { kind, id })
    };
    let command = match cmd {
        Input::PlayPause => Some(PlayerCommand::PlayPause),
        Input::Seek(delta) => Some(PlayerCommand::Seek(SeekTarget::Relative(delta))),
        Input::Volume(v) => Some(PlayerCommand::set_volume(v)),
        Input::ToggleMute => Some(PlayerCommand::ToggleMute),
        Input::CycleAudio => track(TrackKind::Audio),
        Input::CycleSub => track(TrackKind::Sub),
        Input::Next => {
            service.next()?;
            None
        }
        Input::Prev => {
            service.prev()?;
            None
        }
        Input::Help => {
            eprintln!("\r\x1b[2K{}", input::HELP);
            None
        }
        Input::Quit => None,
    };
    match command {
        Some(command) => service.send(command),
        None => Ok(()),
    }
}

/// Lee stdin línea a línea en una tarea de tokio (canal acotado).
fn spawn_stdin() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send(line).await.is_err() {
                break;
            }
        }
    });
    rx
}

async fn drain_until_end(events: &mut mpsc::Receiver<PlayerEvent>, ending: &mut Ending) {
    while ending.reason.is_none() {
        match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
            Ok(Some(event)) => ending.observe(&event),
            _ => break,
        }
    }
}

/// Línea de estado en stderr (solo si es una terminal). La posición llega
/// coalescida a ~100 ms, así que se redibuja como mucho ~10 veces por segundo.
struct StatusLine {
    enabled: bool,
}

impl StatusLine {
    fn new() -> Self {
        let enabled = std::io::stderr().is_terminal();
        if enabled {
            eprintln!("{}", input::HELP);
        }
        Self { enabled }
    }

    fn draw(
        &mut self,
        state: &PlaybackState,
        playlist: &PlaylistSnapshot,
        service: &PlayerService,
    ) {
        if !self.enabled {
            return;
        }
        let icon = match state.status {
            Status::Playing => "▶",
            Status::Paused => "⏸",
            Status::Loading => "…",
            Status::Ended | Status::Idle => "■",
        };
        let total = state
            .duration
            .map_or_else(|| "--:--".into(), format_duration);
        let title = service.with_playlist(|p| {
            p.current()
                .map(|i| i.display_title().into_owned())
                .unwrap_or_default()
        });
        let index = playlist
            .current
            .map_or_else(String::new, |i| format!("[{}/{}] ", i + 1, playlist.len));
        let mut stderr = std::io::stderr().lock();
        let _ = write!(
            stderr,
            "\r\x1b[2K{icon} {} / {total}  vol {}  {index}{title}",
            format_duration(state.position),
            state.volume,
        );
        let _ = stderr.flush();
    }

    fn message(&mut self, text: &str) {
        if self.enabled {
            eprintln!("\r\x1b[2K{text}");
        } else {
            eprintln!("{text}");
        }
    }

    fn clear(&mut self) {
        if self.enabled {
            eprint!("\r\x1b[2K");
        }
    }
}
