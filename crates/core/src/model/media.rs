use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Un archivo o una URL reproducible.
///
/// Las URL viajan también como `PathBuf` (mpv las acepta en `loadfile`); se
/// distinguen con [`is_remote`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaItem {
    /// Ruta del archivo (absoluta y canónica cuando la provee un adaptador) o URL.
    pub path: PathBuf,
    /// Título legible; por defecto, el nombre de archivo sin extensión (las
    /// URL no tienen título hasta que alguien lo resuelve).
    pub title: Option<String>,
    /// Duración, si ya se conoce.
    pub duration: Option<Duration>,
}

impl MediaItem {
    /// Crea un ítem a partir de su ruta, derivando el título del nombre de
    /// archivo. De una URL no se deriva título.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let title = (!is_remote(&path))
            .then(|| title_from_path(&path))
            .flatten();
        Self {
            path,
            title,
            duration: None,
        }
    }

    /// Ítem remoto con los metadatos que ya se conozcan (p. ej. de yt-dlp).
    pub fn remote(
        url: impl Into<String>,
        title: Option<String>,
        duration: Option<Duration>,
    ) -> Self {
        let title = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        Self {
            path: PathBuf::from(url.into()),
            title,
            duration,
        }
    }

    /// `true` si es una URL y no un archivo local (ver [`is_remote`]).
    pub fn is_remote(&self) -> bool {
        is_remote(&self.path)
    }

    /// Título para mostrar: `title` o, en su defecto, la ruta completa.
    pub fn display_title(&self) -> Cow<'_, str> {
        match &self.title {
            Some(title) => Cow::Borrowed(title),
            None => self.path.to_string_lossy(),
        }
    }
}

impl From<PathBuf> for MediaItem {
    fn from(path: PathBuf) -> Self {
        Self::from_path(path)
    }
}

/// `true` si `path` es una URL (`esquema://…`: `https://`, `av://`, `ytdl://`…)
/// y no un archivo local. `file://` cuenta como local: los adaptadores lo
/// convierten en ruta.
///
/// El esquema sigue la RFC 3986: una letra y después letras, dígitos, `+`,
/// `-` o `.`. Una ruta como `/videos/a:b.mkv` no es una URL.
pub fn is_remote(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    let Some((scheme, _)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid && !scheme.eq_ignore_ascii_case("file")
}

fn title_from_path(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let stem = stem.trim();
    (!stem.is_empty()).then(|| stem.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_is_file_stem() {
        let item = MediaItem::from_path("/videos/Serie/Episodio 02.mkv");
        assert_eq!(item.title.as_deref(), Some("Episodio 02"));
        assert_eq!(item.path, PathBuf::from("/videos/Serie/Episodio 02.mkv"));
        assert_eq!(item.duration, None);
    }

    #[test]
    fn title_keeps_inner_dots() {
        let item = MediaItem::from_path("movie.2024.1080p.mp4");
        assert_eq!(item.title.as_deref(), Some("movie.2024.1080p"));
    }

    #[test]
    fn no_file_name_means_no_title() {
        let item = MediaItem::from_path("/");
        assert_eq!(item.title, None);
        assert_eq!(item.display_title(), "/");
    }

    #[test]
    fn detects_remote_urls() {
        for url in [
            "https://www.youtube.com/watch?v=abc",
            "http://example.com/a.mp4",
            "av://lavfi:testsrc",
            "ytdl://abc",
            "HTTPS://EXAMPLE.COM/x",
            "rtsp+tcp://cam.local/stream",
        ] {
            assert!(is_remote(Path::new(url)), "{url}");
        }
        for local in [
            "/videos/a.mkv",
            "a:b.mkv",
            "/videos/a:b.mkv",
            "file:///videos/a.mkv",
            "FILE:///videos/a.mkv",
            "/videos/http://x.mkv",
            "://sin-esquema",
            "1http://x",
            "",
        ] {
            assert!(!is_remote(Path::new(local)), "{local}");
        }
    }

    #[test]
    fn urls_get_no_derived_title() {
        let item = MediaItem::from_path("https://youtu.be/x?t=1");
        assert!(item.is_remote());
        assert_eq!(item.title, None);
        assert_eq!(item.display_title(), "https://youtu.be/x?t=1");
        assert!(!MediaItem::from_path("/v/a.mkv").is_remote());
    }

    #[test]
    fn remote_keeps_metadata() {
        let item = MediaItem::remote(
            "https://youtu.be/x",
            Some("  Charla  ".into()),
            Some(Duration::from_secs(90)),
        );
        assert_eq!(item.path, PathBuf::from("https://youtu.be/x"));
        assert_eq!(item.title.as_deref(), Some("Charla"));
        assert_eq!(item.duration, Some(Duration::from_secs(90)));
        assert_eq!(
            MediaItem::remote("https://youtu.be/x", Some(" ".into()), None).title,
            None
        );
    }
}
