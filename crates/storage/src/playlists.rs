//! `FsPlaylistStore`: playlists `.m3u8` en disco.
//!
//! La biblioteca del usuario es un directorio plano (`$XDG_DATA_HOME/antea-player/playlists`)
//! con un `<nombre>.m3u8` por playlist; además se puede leer y escribir cualquier
//! `.m3u` / `.m3u8` por su ruta (abrir con, importar, exportar). El formato lo
//! interpreta `antea_core::m3u`.

use std::path::{Path, PathBuf};

use antea_core::m3u::{self, M3u};
use antea_core::model::MediaItem;
use antea_core::natural::natural_cmp;
use antea_core::ports::{BoxFuture, PlaylistStore, PlaylistSummary, StoredPlaylist};

use crate::resume::write_atomic;
use crate::{Error, Result};

/// Extensión de las playlists de la biblioteca.
pub const EXTENSION: &str = "m3u8";
/// Tamaño máximo de un archivo de playlist que se acepta leer.
pub const MAX_PLAYLIST_BYTES: u64 = 8 * 1024 * 1024;
/// Longitud máxima (en caracteres) del nombre de una playlist.
pub const MAX_NAME_LEN: usize = 120;

/// Playlists en un directorio (la biblioteca) y en archivos sueltos.
#[derive(Debug, Clone)]
pub struct FsPlaylistStore {
    dir: PathBuf,
}

impl FsPlaylistStore {
    /// Biblioteca en `dir` (se crea al guardar la primera playlist).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Directorio de la biblioteca.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Archivo de la playlist `name` (valida el nombre; ver [`check_name`]).
    pub fn path_of(&self, name: &str) -> Result<PathBuf> {
        let name = check_name(name)?;
        Ok(self.dir.join(format!("{name}.{EXTENSION}")))
    }

    /// Playlists de la biblioteca en orden natural. Un directorio que aún no
    /// existe es una biblioteca vacía.
    pub async fn list(&self) -> Result<Vec<PlaylistSummary>> {
        let io = |source| Error::Io {
            path: self.dir.clone(),
            source,
        };
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(io(err)),
        };
        let mut out = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(io)? {
            let path = entry.path();
            let is_playlist = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_playlist && check_name(name).is_ok() && path.is_file() {
                out.push(PlaylistSummary {
                    name: name.to_owned(),
                    path,
                });
            }
        }
        out.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(out)
    }

    /// Lee la playlist `name` de la biblioteca.
    pub async fn load(&self, name: &str) -> Result<StoredPlaylist> {
        let path = self.path_of(name)?;
        match self.load_file(&path).await? {
            M3u::Playlist(items) => Ok(StoredPlaylist {
                summary: PlaylistSummary {
                    name: check_name(name)?.to_owned(),
                    path,
                },
                items,
            }),
            M3u::HlsStream => Err(Error::Playlist {
                path,
                message: "es un stream HLS, no una lista".into(),
            }),
        }
    }

    /// Crea o reemplaza la playlist `name`.
    pub async fn save(&self, name: &str, items: &[MediaItem]) -> Result<PlaylistSummary> {
        let path = self.path_of(name)?;
        self.save_file(&path, items).await?;
        Ok(PlaylistSummary {
            name: check_name(name)?.to_owned(),
            path,
        })
    }

    /// Renombra `from` a `to`; falla si `from` no existe o `to` ya existe.
    pub async fn rename(&self, from: &str, to: &str) -> Result<PlaylistSummary> {
        let source = self.path_of(from)?;
        let target = self.path_of(to)?;
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        tokio::fs::metadata(&source).await.map_err(io(&source))?;
        if source != target && tokio::fs::try_exists(&target).await.map_err(io(&target))? {
            return Err(Error::AlreadyExists(target));
        }
        tokio::fs::rename(&source, &target)
            .await
            .map_err(io(&source))?;
        Ok(PlaylistSummary {
            name: check_name(to)?.to_owned(),
            path: target,
        })
    }

    /// Borra la playlist `name`.
    pub async fn delete(&self, name: &str) -> Result<()> {
        let path = self.path_of(name)?;
        tokio::fs::remove_file(&path)
            .await
            .map_err(|source| Error::Io { path, source })
    }

    /// Lee cualquier `.m3u` / `.m3u8` (como mucho [`MAX_PLAYLIST_BYTES`]).
    /// Se acepta texto que no sea UTF-8 válido (los `.m3u` antiguos suelen
    /// ser latin-1): los bytes erróneos se sustituyen.
    pub async fn load_file(&self, path: &Path) -> Result<M3u> {
        let io = |source| Error::Io {
            path: path.to_path_buf(),
            source,
        };
        let len = tokio::fs::metadata(path).await.map_err(io)?.len();
        if len > MAX_PLAYLIST_BYTES {
            return Err(Error::Playlist {
                path: path.to_path_buf(),
                message: format!("demasiado grande ({len} bytes; máximo {MAX_PLAYLIST_BYTES})"),
            });
        }
        let bytes = tokio::fs::read(path).await.map_err(io)?;
        let text = String::from_utf8_lossy(&bytes);
        let base = path.parent().unwrap_or(Path::new("."));
        Ok(m3u::parse(&text, base))
    }

    /// Escribe `items` en `path` como `.m3u8`, de forma atómica.
    pub async fn save_file(&self, path: &Path, items: &[MediaItem]) -> Result<()> {
        let base = path.parent().unwrap_or(Path::new("."));
        write_atomic(path, &m3u::write(items, base)).await
    }
}

/// Valida el nombre de una playlist y lo devuelve sin espacios alrededor: no
/// vacío, como mucho [`MAX_NAME_LEN`] caracteres, sin `/`, sin caracteres de
/// control y sin `.` inicial (no puede ser oculto ni salir del directorio).
pub fn check_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    let reason = if trimmed.is_empty() {
        Some("está vacío")
    } else if trimmed.chars().count() > MAX_NAME_LEN {
        Some("es demasiado largo")
    } else if trimmed.contains('/') {
        Some("no puede contener «/»")
    } else if trimmed.chars().any(char::is_control) {
        Some("contiene caracteres de control")
    } else if trimmed.starts_with('.') {
        Some("no puede empezar por «.»")
    } else {
        None
    };
    match reason {
        Some(reason) => Err(Error::InvalidName {
            name: name.to_owned(),
            reason,
        }),
        None => Ok(trimmed),
    }
}

impl PlaylistStore for FsPlaylistStore {
    fn list(&self) -> BoxFuture<'_, antea_core::Result<Vec<PlaylistSummary>>> {
        Box::pin(async move { Ok(FsPlaylistStore::list(self).await?) })
    }

    fn load(&self, name: String) -> BoxFuture<'_, antea_core::Result<StoredPlaylist>> {
        Box::pin(async move { Ok(FsPlaylistStore::load(self, &name).await?) })
    }

    fn save(
        &self,
        name: String,
        items: Vec<MediaItem>,
    ) -> BoxFuture<'_, antea_core::Result<PlaylistSummary>> {
        Box::pin(async move { Ok(FsPlaylistStore::save(self, &name, &items).await?) })
    }

    fn rename(
        &self,
        from: String,
        to: String,
    ) -> BoxFuture<'_, antea_core::Result<PlaylistSummary>> {
        Box::pin(async move { Ok(FsPlaylistStore::rename(self, &from, &to).await?) })
    }

    fn delete(&self, name: String) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(FsPlaylistStore::delete(self, &name).await?) })
    }

    fn load_file(&self, path: PathBuf) -> BoxFuture<'_, antea_core::Result<M3u>> {
        Box::pin(async move { Ok(FsPlaylistStore::load_file(self, &path).await?) })
    }

    fn save_file(
        &self,
        path: PathBuf,
        items: Vec<MediaItem>,
    ) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(FsPlaylistStore::save_file(self, &path, &items).await?) })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    fn store() -> (tempfile::TempDir, FsPlaylistStore) {
        let root = tempfile::tempdir().unwrap();
        let store = FsPlaylistStore::new(root.path().join("playlists"));
        (root, store)
    }

    fn sample() -> Vec<MediaItem> {
        vec![
            MediaItem::from_path("/v/a.mkv"),
            MediaItem::remote(
                "https://youtu.be/x",
                Some("Charla".into()),
                Some(Duration::from_secs(61)),
            ),
        ]
    }

    #[tokio::test]
    async fn save_list_load_rename_delete() {
        let (_root, store) = store();
        assert!(store.list().await.unwrap().is_empty(), "sin directorio aún");

        let saved = store.save("  Serie 10 ", &sample()).await.unwrap();
        assert_eq!(saved.name, "Serie 10");
        assert_eq!(saved.path, store.dir().join("Serie 10.m3u8"));
        store.save("Serie 9", &[]).await.unwrap();
        std::fs::write(store.dir().join("notas.txt"), "x").unwrap();
        std::fs::write(store.dir().join(".oculta.m3u8"), "x").unwrap();

        let names: Vec<_> = store
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["Serie 9", "Serie 10"]);

        let loaded = store.load("Serie 10").await.unwrap();
        assert_eq!(loaded.items, sample());
        assert_eq!(loaded.summary, saved);

        let renamed = store.rename("Serie 10", "Favoritos").await.unwrap();
        assert_eq!(renamed.path, store.dir().join("Favoritos.m3u8"));
        assert!(matches!(
            store.rename("Favoritos", "Serie 9").await,
            Err(Error::AlreadyExists(_))
        ));
        assert!(matches!(
            antea_core::Error::from(store.load("Serie 10").await.unwrap_err()),
            antea_core::Error::NotFound(_)
        ));

        store.delete("Favoritos").await.unwrap();
        assert!(matches!(
            antea_core::Error::from(store.delete("Favoritos").await.unwrap_err()),
            antea_core::Error::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn invalid_names_are_rejected() {
        let (_root, store) = store();
        let long = "x".repeat(MAX_NAME_LEN + 1);
        for bad in [
            "",
            "   ",
            "a/b",
            "../fuera",
            ".oculta",
            "a\nb",
            long.as_str(),
        ] {
            let err = store.save(bad, &[]).await.unwrap_err();
            assert!(matches!(err, Error::InvalidName { .. }), "{bad:?}");
            assert!(matches!(
                antea_core::Error::from(err),
                antea_core::Error::InvalidInput(_)
            ));
        }
        assert!(check_name(&"ñ".repeat(MAX_NAME_LEN)).is_ok());
        assert!(!store.dir().exists(), "nada se escribió");
    }

    #[tokio::test]
    async fn files_anywhere_with_relative_paths() {
        let root = tempfile::tempdir().unwrap();
        let store = FsPlaylistStore::new(root.path().join("biblioteca"));
        let file = root.path().join("videos/lista.m3u8");
        let items = vec![
            MediaItem::from_path(root.path().join("videos/a.mkv")),
            MediaItem::from_path("/otros/b.mkv"),
        ];
        store.save_file(&file, &items).await.unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "#EXTM3U\na.mkv\n/otros/b.mkv\n");
        assert_eq!(store.load_file(&file).await.unwrap(), M3u::Playlist(items));
    }

    #[tokio::test]
    async fn hls_latin1_and_size_limit() {
        let (root, store) = store();
        let hls = root.path().join("stream.m3u8");
        std::fs::write(&hls, "#EXTM3U\n#EXT-X-VERSION:3\nseg0.ts\n").unwrap();
        assert_eq!(store.load_file(&hls).await.unwrap(), M3u::HlsStream);

        std::fs::create_dir_all(store.dir()).unwrap();
        std::fs::copy(&hls, store.dir().join("directo.m3u8")).unwrap();
        let err = store.load("directo").await.unwrap_err();
        assert!(matches!(
            antea_core::Error::from(err),
            antea_core::Error::Playlist(_)
        ));

        let latin1 = root.path().join("vieja.m3u");
        std::fs::write(&latin1, b"#EXTINF:10,Canci\xf3n\n/v/a.mkv\n").unwrap();
        let M3u::Playlist(items) = store.load_file(&latin1).await.unwrap() else {
            panic!("no es una playlist");
        };
        assert_eq!(items[0].title.as_deref(), Some("Canci\u{fffd}n"));

        let big = root.path().join("enorme.m3u8");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MAX_PLAYLIST_BYTES + 1).unwrap();
        assert!(matches!(
            store.load_file(&big).await,
            Err(Error::Playlist { .. })
        ));
    }

    #[tokio::test]
    async fn implements_the_port() {
        let (_root, store) = store();
        let port: Arc<dyn PlaylistStore> = Arc::new(store);
        port.save("x".into(), sample()).await.unwrap();
        assert_eq!(port.load("x".into()).await.unwrap().items, sample());
        assert_eq!(port.list().await.unwrap().len(), 1);
    }
}
