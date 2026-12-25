//! `antea-cli resolve [--json] <URL>`: lo que yt-dlp sabe de una URL (título,
//! duración y, si es una playlist, sus entradas), sin reproducirla.

use antea_core::model::MediaItem;
use antea_core::ports::Resolved;
use tokio_util::sync::CancellationToken;

use super::inspect::format_duration;
use crate::app::Library;
use crate::exit::{CliError, CliResult, Code};

pub async fn run(library: Library, url: &str, json: bool) -> CliResult<()> {
    let resolved = resolve(&library, url).await?;
    if json {
        println!("{}", to_json(&resolved));
    } else {
        print!("{}", to_text(&resolved));
    }
    Ok(())
}

/// Resuelve con yt-dlp y traduce los errores a mensajes de la CLI (con la
/// pista de instalación si falta yt-dlp).
pub async fn resolve(library: &Library, url: &str) -> CliResult<Resolved> {
    library
        .resolver
        .resolve_url(url, &CancellationToken::new())
        .await
        .map_err(|err| resolve_error(antea_core::Error::from(err)))
}

/// Error de resolución con una pista útil si falta yt-dlp.
pub fn resolve_error(err: antea_core::Error) -> CliError {
    match err {
        antea_core::Error::ResolverUnavailable => CliError::new(
            Code::Failure,
            format!("{err}. Instálalo (p. ej. `pip install yt-dlp` o el paquete de tu distribución) o indica su ruta en [ytdl] path"),
        ),
        other => other.into(),
    }
}

fn to_text(resolved: &Resolved) -> String {
    match resolved {
        Resolved::Single(item) => format!(
            "título:   {}\nduración: {}\nurl:      {}\n",
            item.display_title(),
            duration(item),
            item.path.display()
        ),
        Resolved::Playlist {
            title,
            items,
            start,
        } => {
            let mut out = format!(
                "playlist: {} ({} entradas)\n",
                title.as_deref().unwrap_or("sin título"),
                items.len()
            );
            for (idx, item) in items.iter().enumerate() {
                let mark = if idx == *start { '>' } else { ' ' };
                out.push_str(&format!(
                    "{mark}{:>4}. {} [{}] {}\n",
                    idx + 1,
                    item.display_title(),
                    duration(item),
                    item.path.display()
                ));
            }
            out
        }
    }
}

fn to_json(resolved: &Resolved) -> serde_json::Value {
    let entry = |item: &MediaItem| {
        serde_json::json!({
            "url": item.path.to_string_lossy(),
            "title": item.title,
            "duration": item.duration.map(|d| d.as_secs_f64()),
        })
    };
    match resolved {
        Resolved::Single(item) => {
            let mut value = entry(item);
            value["type"] = "video".into();
            value
        }
        Resolved::Playlist {
            title,
            items,
            start,
        } => serde_json::json!({
            "type": "playlist",
            "title": title,
            "start": start,
            "entries": items.iter().map(entry).collect::<Vec<_>>(),
        }),
    }
}

pub fn duration(item: &MediaItem) -> String {
    item.duration
        .map_or_else(|| "--:--".to_owned(), format_duration)
}
