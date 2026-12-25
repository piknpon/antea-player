//! `antea-cli probe <FILE>`: duración, pistas, decodificador por hardware y
//! límites de memoria efectivos.
//!
//! Sin `--headless` mpv abre su ventana unos instantes: `hwdec` solo se
//! activa con una salida de video real (con `vo=null` informará `no`).

use std::path::Path;
use std::time::Duration;

use antea_core::model::{PlayerCommand, PlayerEvent, TrackKind};
use antea_core::ports::PlaybackEngine;
use antea_storage::canonical_media_path;

use super::inspect::{self, format_duration};
use crate::app::App;
use crate::exit::CliResult;

/// Reproducción antes de leer `hwdec-current` (el decodificador se decide
/// con los primeros frames).
const WARMUP: Duration = Duration::from_millis(1_500);

pub async fn run(app: App, file: &Path) -> CliResult<()> {
    let path = canonical_media_path(file).await;
    let mut events = app.engine.take_events()?;
    let result = probe(&app, &mut events, &path).await;
    let _ = app.engine.send(PlayerCommand::Stop);
    app.shutdown().await;
    print!("{}", result?);
    Ok(())
}

async fn probe(
    app: &App,
    events: &mut tokio::sync::mpsc::Receiver<PlayerEvent>,
    path: &Path,
) -> CliResult<String> {
    let loaded = inspect::load(&app.engine, events, path, false).await?;
    let mut hwdec_event = None;
    let warmup = tokio::time::sleep(WARMUP);
    tokio::pin!(warmup);
    loop {
        tokio::select! {
            () = &mut warmup => break,
            event = events.recv() => match event {
                Some(PlayerEvent::HwdecChanged(h)) => hwdec_event = Some(h),
                Some(PlayerEvent::EndOfFile { .. }) | None => break,
                _ => {}
            },
        }
    }
    let hwdec = match inspect::property(&app.engine, "hwdec-current").await {
        Some(current) => current,
        None => hwdec_event.flatten().unwrap_or_else(|| "no".into()),
    };
    let requested = inspect::property(&app.engine, "hwdec")
        .await
        .unwrap_or_default();
    let vo = inspect::property(&app.engine, "current-vo")
        .await
        .unwrap_or_else(|| "-".into());
    let max_bytes = inspect::property(&app.engine, "demuxer-max-bytes").await;
    let max_back = inspect::property(&app.engine, "demuxer-max-back-bytes").await;
    let cache = inspect::property(&app.engine, "cache").await;
    let ytdlp = match app.resolver.version().await {
        Ok(version) => version,
        Err(err) => format!("no disponible ({err})"),
    };

    let count = |kind| loaded.tracks.iter().filter(|t| t.kind == kind).count();
    let video_codec = loaded
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.selected)
        .and_then(|t| t.codec.clone())
        .unwrap_or_else(|| "-".into());
    let mib = |v: Option<String>| {
        v.and_then(|s| s.parse::<u64>().ok())
            .map_or_else(|| "-".into(), |b| format!("{} MiB", b / (1024 * 1024)))
    };
    Ok(format!(
        "archivo:                {}\n\
         duración:               {}\n\
         pistas:                 {} video, {} audio, {} subtítulos\n\
         códec de video:         {video_codec}\n\
         salida de video:        {vo}\n\
         hwdec (pedido):         {requested}\n\
         hwdec (activo):         {hwdec}\n\
         demuxer-max-bytes:      {}\n\
         demuxer-max-back-bytes: {}\n\
         cache:                  {}\n\
         yt-dlp:                 {ytdlp}\n",
        path.display(),
        loaded
            .duration
            .map_or_else(|| "desconocida".into(), format_duration),
        count(TrackKind::Video),
        count(TrackKind::Audio),
        count(TrackKind::Sub),
        mib(max_bytes),
        mib(max_back),
        cache.unwrap_or_else(|| "-".into()),
    ))
}
