//! `FsMediaLibrary`: implementación de `MediaLibraryStore` sobre disco.

use std::path::PathBuf;

use antea_core::model::{MediaItem, SessionPrefs};
use antea_core::ports::{BoxFuture, MediaLibraryStore};
use antea_core::resume::{ResumeKey, ResumePoint};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::resume::ResumeStore;
use crate::scan::FolderScanner;
use crate::session::SessionStore;
use crate::AppPaths;

/// Escaneo de carpetas ([`FolderScanner`]), puntos de reproducción
/// ([`ResumeStore`]) y preferencias de sesión ([`SessionStore`]).
#[derive(Debug)]
pub struct FsMediaLibrary {
    scanner: FolderScanner,
    resume: ResumeStore,
    session: SessionStore,
}

impl FsMediaLibrary {
    /// Biblioteca con las rutas de la aplicación.
    pub fn new(paths: &AppPaths) -> Self {
        Self::with_parts(FolderScanner::new(), ResumeStore::new(&paths.resume_file))
            .with_session(SessionStore::new(&paths.session_file))
    }

    /// Biblioteca a partir de sus piezas. Las preferencias de sesión van junto
    /// al archivo de *resume* (`session.toml`) salvo que se indique otra cosa
    /// con [`with_session`](Self::with_session).
    pub fn with_parts(scanner: FolderScanner, resume: ResumeStore) -> Self {
        let session = SessionStore::new(resume.path().with_file_name("session.toml"));
        Self {
            scanner,
            resume,
            session,
        }
    }

    /// Sustituye el almacén de preferencias de sesión.
    pub fn with_session(mut self, session: SessionStore) -> Self {
        self.session = session;
        self
    }
}

impl MediaLibraryStore for FsMediaLibrary {
    fn scan_folder(
        &self,
        dir: PathBuf,
        cancel: CancellationToken,
        tx: mpsc::Sender<Vec<MediaItem>>,
    ) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(self.scanner.scan(&dir, &cancel, &tx).await?) })
    }

    fn load_resume(
        &self,
        key: ResumeKey,
    ) -> BoxFuture<'_, antea_core::Result<Option<ResumePoint>>> {
        Box::pin(async move { Ok(self.resume.load(&key).await?) })
    }

    fn save_resume(&self, point: ResumePoint) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(self.resume.save(point).await?) })
    }

    fn clear_resume(&self, key: ResumeKey) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(self.resume.clear(&key).await?) })
    }

    fn load_session(&self) -> BoxFuture<'_, antea_core::Result<Option<SessionPrefs>>> {
        Box::pin(async move { Ok(self.session.load().await?) })
    }

    fn save_session(&self, prefs: SessionPrefs) -> BoxFuture<'_, antea_core::Result<()>> {
        Box::pin(async move { Ok(self.session.save(prefs).await?) })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn implements_the_port() {
        let root = tempfile::tempdir().unwrap();
        let videos = root.path().join("videos");
        std::fs::create_dir(&videos).unwrap();
        for name in ["b.mkv", "a.mp4", "c.txt"] {
            std::fs::write(videos.join(name), b"").unwrap();
        }
        let library: Arc<dyn MediaLibraryStore> =
            Arc::new(FsMediaLibrary::new(&AppPaths::under(root.path())));

        let (tx, mut rx) = mpsc::channel(4);
        library
            .scan_folder(videos.clone(), CancellationToken::new(), tx)
            .await
            .unwrap();
        let batch = rx.recv().await.unwrap();
        let names: Vec<_> = batch
            .iter()
            .map(|i| i.path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["a.mp4", "b.mkv"]);

        let key = ResumeKey::from_path(&videos.join("a.mp4"));
        let point = ResumePoint::new(key.clone(), Duration::from_secs(30), None);
        library.save_resume(point).await.unwrap();
        assert!(library.load_resume(key.clone()).await.unwrap().is_some());
        library.clear_resume(key.clone()).await.unwrap();
        assert!(library.load_resume(key).await.unwrap().is_none());
    }
}
