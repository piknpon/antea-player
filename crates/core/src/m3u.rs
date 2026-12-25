//! Playlists `.m3u` / `.m3u8`: lectura y escritura puras (sin E/S).
//!
//! **Decisión sobre `.m3u8`:** la extensión se usa tanto para playlists de
//! usuario como para manifiestos de streaming HLS. Si el texto contiene
//! etiquetas `#EXT-X-…` es HLS ([`M3u::HlsStream`]) y se reproduce tal cual
//! con mpv; si no, es una lista de archivos y URLs.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::model::{is_remote, MediaItem};

/// Contenido de un archivo `.m3u` / `.m3u8`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum M3u {
    /// Lista de medios, en el orden del archivo.
    Playlist(Vec<MediaItem>),
    /// Manifiesto HLS: no es una lista, se reproduce el propio archivo.
    HlsStream,
}

/// Interpreta `text`. Las rutas relativas se resuelven contra `base_dir` (el
/// directorio del archivo), las `file://` se decodifican y las URL se dejan
/// tal cual. `#EXTINF:<segundos>,<título>` da título y duración a la entrada
/// siguiente; el resto de comentarios y etiquetas se ignora.
pub fn parse(text: &str, base_dir: &Path) -> M3u {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut items = Vec::new();
    let mut info: Option<(Option<Duration>, Option<String>)> = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with("#EXT-X-") {
            return M3u::HlsStream;
        }
        if let Some(extinf) = line.strip_prefix("#EXTINF:") {
            info = Some(parse_extinf(extinf));
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (duration, title) = info.take().unwrap_or_default();
        let entry = Path::new(line);
        let mut item = if is_remote(entry) {
            MediaItem::remote(line, None, None)
        } else if let Some(path) = file_url_path(line) {
            MediaItem::from_path(path)
        } else {
            MediaItem::from_path(normalize(&base_dir.join(entry)))
        };
        if title.is_some() {
            item.title = title;
        }
        item.duration = duration;
        items.push(item);
    }
    M3u::Playlist(items)
}

/// Escribe `items` como `.m3u8` (UTF-8, `#EXTM3U`). Las rutas bajo
/// `playlist_dir` se guardan relativas (la playlist se puede mover junto con
/// sus videos) y el resto absolutas; las URL, tal cual. Lleva `#EXTINF` cada
/// entrada con duración o con un título distinto del que se deriva de su
/// ruta. Las rutas con saltos de línea no caben en el formato y se omiten.
pub fn write(items: &[MediaItem], playlist_dir: &Path) -> String {
    let mut out = String::from("#EXTM3U\n");
    for item in items {
        let entry = entry_text(&item.path, playlist_dir);
        if entry.is_empty() || entry.contains(['\n', '\r']) {
            continue;
        }
        let derived = MediaItem::from_path(item.path.clone()).title;
        if item.duration.is_some() || item.title != derived {
            let secs = item
                .duration
                .map_or_else(|| "-1".to_owned(), |d| d.as_secs().to_string());
            let title = item
                .title
                .as_deref()
                .unwrap_or_default()
                .replace(['\n', '\r'], " ");
            out.push_str(&format!("#EXTINF:{secs},{title}\n"));
        }
        out.push_str(&entry);
        out.push('\n');
    }
    out
}

/// `"<duración> [atributos…],<título>"` → (duración, título).
fn parse_extinf(extinf: &str) -> (Option<Duration>, Option<String>) {
    let (head, title) = extinf.split_once(',').unwrap_or((extinf, ""));
    let duration = head
        .split_whitespace()
        .next()
        .and_then(|secs| secs.parse::<f64>().ok())
        .filter(|secs| secs.is_finite() && *secs > 0.0)
        .map(Duration::from_secs_f64);
    let title = title.trim();
    (duration, (!title.is_empty()).then(|| title.to_owned()))
}

/// `file:///a%20b.mkv` (o `file://localhost/…`) → `/a b.mkv`.
fn file_url_path(line: &str) -> Option<PathBuf> {
    let rest = line
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file://"))
        .map(|_| &line[7..])?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(percent_decode(rest))))
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// Quita `.` y resuelve `..` sin tocar el disco.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn entry_text(path: &Path, playlist_dir: &Path) -> String {
    if is_remote(path) {
        return path.to_string_lossy().into_owned();
    }
    match path.strip_prefix(playlist_dir) {
        Ok(relative) if !relative.as_os_str().is_empty() => {
            let relative = relative.to_string_lossy();
            // Una relativa que empieza por `#` se leería como comentario.
            if relative.starts_with('#') {
                format!("./{relative}")
            } else {
                relative.into_owned()
            }
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(m3u: M3u) -> Vec<MediaItem> {
        match m3u {
            M3u::Playlist(items) => items,
            M3u::HlsStream => panic!("no es una playlist"),
        }
    }

    fn paths(items: &[MediaItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn plain_list_with_relative_absolute_and_urls() {
        let text = "a.mkv\n/otros/b.mp4\n../hermana/c.webm\n./sub/./d.mkv\nhttps://youtu.be/x\n";
        let items = items(parse(text, Path::new("/v/listas")));
        assert_eq!(
            paths(&items),
            [
                "/v/listas/a.mkv",
                "/otros/b.mp4",
                "/v/hermana/c.webm",
                "/v/listas/sub/d.mkv",
                "https://youtu.be/x",
            ]
        );
        assert_eq!(items[0].title.as_deref(), Some("a"));
        assert_eq!(items[4].title, None);
    }

    #[test]
    fn extinf_gives_title_and_duration_to_the_next_entry() {
        let text = "#EXTM3U\n#EXTINF:125,Episodio 1, el comienzo\n/v/1.mkv\n\
                    #EXTINF:-1 tvg-id=\"x\",Directo\nhttps://example.com/live\n\
                    #EXTINF:abc\n/v/3.mkv\n/v/4.mkv\n";
        let items = items(parse(text, Path::new("/")));
        assert_eq!(items[0].title.as_deref(), Some("Episodio 1, el comienzo"));
        assert_eq!(items[0].duration, Some(Duration::from_secs(125)));
        assert_eq!(items[1].title.as_deref(), Some("Directo"));
        assert_eq!(items[1].duration, None);
        // `#EXTINF` sin coma ni duración válida: se queda el título derivado.
        assert_eq!(items[2].title.as_deref(), Some("3"));
        assert_eq!(items[2].duration, None);
        // El `#EXTINF` no pasa a la entrada siguiente.
        assert_eq!(items[3].title.as_deref(), Some("4"));
    }

    #[test]
    fn tolerates_bom_crlf_blank_lines_and_comments() {
        let text = "\u{feff}#EXTM3U\r\n\r\n# comentario\r\n  /v/a.mkv  \r\n#EXTGRP:x\r\n/v/b.mkv";
        assert_eq!(
            paths(&items(parse(text, Path::new("/")))),
            ["/v/a.mkv", "/v/b.mkv"]
        );
        assert_eq!(parse("", Path::new("/")), M3u::Playlist(Vec::new()));
    }

    #[test]
    fn file_urls_are_decoded() {
        let text = "file:///v/a%20b%C3%B1.mkv\nFILE://localhost/v/c.mkv\nfile:///v/100%.mkv\n";
        assert_eq!(
            paths(&items(parse(text, Path::new("/otra")))),
            ["/v/a bñ.mkv", "/v/c.mkv", "/v/100%.mkv"]
        );
    }

    #[test]
    fn hls_manifests_are_streams() {
        let text = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n\
                    #EXTINF:9.97,\nsegmento0.ts\n";
        assert_eq!(parse(text, Path::new("/")), M3u::HlsStream);
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1280000\nbajo.m3u8\n";
        assert_eq!(parse(master, Path::new("/")), M3u::HlsStream);
    }

    #[test]
    fn write_uses_relative_paths_under_the_playlist_dir() {
        let list = [
            MediaItem::from_path("/v/listas/a.mkv"),
            MediaItem::from_path("/v/listas/sub/b.mkv"),
            MediaItem {
                title: Some("Otro título".into()),
                ..MediaItem::from_path("/otros/c.mkv")
            },
            MediaItem::from_path("/v/listas/#1.mkv"),
            MediaItem::remote(
                "https://youtu.be/x",
                Some("Charla".into()),
                Some(Duration::from_secs(61)),
            ),
            MediaItem::remote("https://youtu.be/y", None, None),
        ];
        let text = write(&list, Path::new("/v/listas"));
        assert_eq!(
            text,
            "#EXTM3U\n\
             a.mkv\n\
             sub/b.mkv\n\
             #EXTINF:-1,Otro título\n/otros/c.mkv\n\
             ./#1.mkv\n\
             #EXTINF:61,Charla\nhttps://youtu.be/x\n\
             https://youtu.be/y\n"
        );
    }

    #[test]
    fn write_then_parse_roundtrips() {
        let dir = Path::new("/v/listas");
        let list = vec![
            MediaItem::from_path("/v/listas/a.mkv"),
            MediaItem {
                title: Some("Título\ncon salto".into()),
                duration: Some(Duration::from_secs(90)),
                ..MediaItem::from_path("/otros/b c.mkv")
            },
            MediaItem::from_path("/v/listas/#1.mkv"),
            MediaItem::remote("https://youtu.be/x?t=1", Some("Charla".into()), None),
            MediaItem::remote("https://youtu.be/y", None, None),
        ];
        let parsed = items(parse(&write(&list, dir), dir));
        let mut expected = list.clone();
        expected[1].title = Some("Título con salto".into());
        assert_eq!(parsed, expected);
    }

    #[test]
    fn write_skips_paths_with_line_breaks() {
        let list = [
            MediaItem::from_path("/v/a\nb.mkv"),
            MediaItem::from_path("/v/c.mkv"),
        ];
        let text = write(&list, Path::new("/v"));
        assert_eq!(text, "#EXTM3U\nc.mkv\n");
    }
}
