use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Un archivo reproducible.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaItem {
    /// Ruta del archivo (absoluta y canónica cuando la provee un adaptador).
    pub path: PathBuf,
    /// Título legible; por defecto, el nombre de archivo sin extensión.
    pub title: Option<String>,
    /// Duración, si ya se conoce.
    pub duration: Option<Duration>,
}

impl MediaItem {
    /// Crea un ítem a partir de su ruta, derivando el título del nombre de archivo.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let title = title_from_path(&path);
        Self {
            path,
            title,
            duration: None,
        }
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
}
