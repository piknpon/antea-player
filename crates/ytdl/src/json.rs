//! Salida de `yt-dlp -J --flat-playlist` → [`Resolved`].
//!
//! Solo se leen los campos necesarios; el resto del JSON (formatos,
//! miniaturas…) se ignora.

use std::time::Duration;

use antea_core::model::MediaItem;
use antea_core::ports::Resolved;
use serde::Deserialize;

/// Lo que interesa de un video o una playlist.
#[derive(Debug, Deserialize)]
struct Info {
    #[serde(rename = "_type")]
    kind: Option<String>,
    id: Option<String>,
    title: Option<String>,
    duration: Option<f64>,
    webpage_url: Option<String>,
    url: Option<String>,
    #[serde(default)]
    entries: Vec<Option<Info>>,
}

/// Interpreta el JSON de yt-dlp. `requested` es la URL pedida: si es una
/// playlist con un video concreto (`watch?v=X&list=Y`, `youtu.be/X?list=Y`),
/// se empieza por esa entrada.
pub(crate) fn parse(json: &[u8], requested: &str) -> Result<Resolved, String> {
    let info: Info = serde_json::from_slice(json)
        .map_err(|err| format!("respuesta de yt-dlp no válida: {err}"))?;
    if info.kind.as_deref() != Some("playlist") {
        let url = web_url(&info).unwrap_or(requested).to_owned();
        return Ok(Resolved::Single(item(url, &info)));
    }
    let hint = video_id(requested);
    let mut start = 0;
    let mut items = Vec::new();
    for entry in info.entries.iter().flatten() {
        let Some(url) = web_url(entry) else {
            continue;
        };
        if hint.is_some() && entry.id.as_deref() == hint {
            start = items.len();
        }
        items.push(item(url.to_owned(), entry));
    }
    Ok(Resolved::Playlist {
        title: info.title.filter(|t| !t.trim().is_empty()),
        items,
        start,
    })
}

fn item(url: String, info: &Info) -> MediaItem {
    let duration = info
        .duration
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(Duration::from_secs_f64);
    MediaItem::remote(url, info.title.clone(), duration)
}

/// URL web reproducible: `webpage_url` o, en las entradas planas, `url`.
fn web_url(info: &Info) -> Option<&str> {
    [info.webpage_url.as_deref(), info.url.as_deref()]
        .into_iter()
        .flatten()
        .find(|u| is_web(u))
}

pub(crate) fn is_web(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Id del video que indica la URL: el parámetro `v` o, en `youtu.be/<id>`,
/// la ruta.
fn video_id(url: &str) -> Option<&str> {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let query = query.split('#').next().unwrap_or_default();
    if let Some(v) = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("v="))
        .filter(|v| !v.is_empty())
    {
        return Some(v);
    }
    let rest = base.split_once("://").map_or(base, |(_, rest)| rest);
    let (host, path) = rest.split_once('/')?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (host.eq_ignore_ascii_case("youtu.be"))
        .then(|| path.split('/').next().unwrap_or_default())
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const VIDEO: &str = r#"{
        "id": "abc", "title": "Charla", "duration": 61.5,
        "webpage_url": "https://www.youtube.com/watch?v=abc",
        "formats": [{"format_id": "18"}], "extractor": "youtube"
    }"#;

    const PLAYLIST: &str = r#"{
        "_type": "playlist", "id": "PL1", "title": "Mi lista",
        "webpage_url": "https://www.youtube.com/playlist?list=PL1",
        "entries": [
            {"_type": "url", "ie_key": "Youtube", "id": "a1", "title": "Uno",
             "url": "https://www.youtube.com/watch?v=a1", "duration": 10},
            {"_type": "url", "ie_key": "Youtube", "id": "b2", "title": "Dos",
             "url": "https://www.youtube.com/watch?v=b2", "duration": null},
            {"_type": "url", "id": "sin-url", "title": "Sin URL"},
            null,
            {"_type": "url", "id": "c3", "title": "Tres", "url": "https://www.youtube.com/watch?v=c3"}
        ]
    }"#;

    fn paths(items: &[MediaItem]) -> Vec<PathBuf> {
        items.iter().map(|i| i.path.clone()).collect()
    }

    #[test]
    fn single_video() {
        let Ok(Resolved::Single(item)) = parse(VIDEO.as_bytes(), "https://youtu.be/abc") else {
            panic!("no es un video");
        };
        assert_eq!(
            item.path,
            PathBuf::from("https://www.youtube.com/watch?v=abc")
        );
        assert_eq!(item.title.as_deref(), Some("Charla"));
        assert_eq!(item.duration, Some(Duration::from_millis(61_500)));
    }

    #[test]
    fn video_without_web_url_keeps_the_requested_one() {
        let json = br#"{"id": "x", "title": " ", "url": "rtmp://cdn/x"}"#;
        let Ok(Resolved::Single(item)) = parse(json, "https://example.com/v") else {
            panic!("no es un video");
        };
        assert_eq!(item.path, PathBuf::from("https://example.com/v"));
        assert_eq!(item.title, None);
        assert_eq!(item.duration, None);
    }

    #[test]
    fn flat_playlist_skips_entries_without_url() {
        let Ok(Resolved::Playlist {
            title,
            items,
            start,
        }) = parse(
            PLAYLIST.as_bytes(),
            "https://www.youtube.com/playlist?list=PL1",
        )
        else {
            panic!("no es una playlist");
        };
        assert_eq!(title.as_deref(), Some("Mi lista"));
        assert_eq!(start, 0);
        assert_eq!(
            paths(&items),
            [
                "https://www.youtube.com/watch?v=a1",
                "https://www.youtube.com/watch?v=b2",
                "https://www.youtube.com/watch?v=c3",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(items[0].duration, Some(Duration::from_secs(10)));
        assert_eq!(items[1].duration, None);
    }

    #[test]
    fn playlist_starts_at_the_requested_video() {
        for url in [
            "https://www.youtube.com/watch?v=c3&list=PL1",
            "https://www.youtube.com/watch?list=PL1&v=c3#t=10",
            "https://youtu.be/c3?list=PL1",
        ] {
            let Ok(Resolved::Playlist { start, .. }) = parse(PLAYLIST.as_bytes(), url) else {
                panic!("no es una playlist");
            };
            assert_eq!(start, 2, "{url}");
        }
        let Ok(Resolved::Playlist { start, .. }) = parse(
            PLAYLIST.as_bytes(),
            "https://www.youtube.com/watch?v=otro&list=PL1",
        ) else {
            panic!("no es una playlist");
        };
        assert_eq!(start, 0, "id que no está en la lista");
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse(b"no json", "https://x").is_err());
        assert!(parse(b"", "https://x").is_err());
    }

    #[test]
    fn video_ids() {
        assert_eq!(video_id("https://www.youtube.com/watch?v=abc"), Some("abc"));
        assert_eq!(video_id("https://youtu.be/abc"), Some("abc"));
        assert_eq!(video_id("https://www.youtube.com/playlist?list=PL"), None);
        assert_eq!(video_id("https://youtu.be/"), None);
        assert_eq!(video_id("https://example.com/watch?vv=1"), None);
    }
}
