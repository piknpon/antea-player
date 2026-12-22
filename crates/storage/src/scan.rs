//! Escaneo perezoso de carpetas de video (§3 Lazy Loading).
//!
//! Solo se listan nombres: sin metadatos ni miniaturas. Los resultados se
//! envían por lotes ordenados y la playlist los fusiona con `extend_sorted`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use antea_core::model::MediaItem;
use antea_core::natural::natural_path_cmp;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

/// Extensiones de video reconocidas por defecto.
pub const DEFAULT_EXTENSIONS: &[&str] = &[
    "3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "ogv", "ts",
    "vob", "webm", "wmv",
];
/// Ítems por lote.
pub const BATCH_SIZE: usize = 64;

/// Lista los videos de una carpeta (no recursivo, sin ocultos).
#[derive(Debug, Clone)]
pub struct FolderScanner {
    extensions: HashSet<String>,
    batch_size: usize,
}

impl Default for FolderScanner {
    fn default() -> Self {
        Self::new()
    }
}

impl FolderScanner {
    /// Escáner con [`DEFAULT_EXTENSIONS`] y lotes de [`BATCH_SIZE`].
    pub fn new() -> Self {
        Self::with_extensions(DEFAULT_EXTENSIONS.iter().copied())
    }

    /// Escáner con otra lista de extensiones (sin punto, sin distinguir mayúsculas).
    pub fn with_extensions<S: AsRef<str>>(extensions: impl IntoIterator<Item = S>) -> Self {
        Self {
            extensions: extensions
                .into_iter()
                .map(|e| e.as_ref().trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            batch_size: BATCH_SIZE,
        }
    }

    /// Cambia el tamaño de lote (mínimo 1).
    pub fn with_batch_size(mut self, size: usize) -> Self {
        self.batch_size = size.max(1);
        self
    }

    /// `true` si el nombre parece un video visible.
    pub fn is_media(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        !name.starts_with('.')
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| self.extensions.contains(&e.to_ascii_lowercase()))
    }

    /// Envía los videos de `dir` en lotes ordenados naturalmente. Comprueba
    /// `cancel` entre entradas y lotes; termina sin error al cancelarse o si
    /// el receptor se cierra.
    pub async fn scan(
        &self,
        dir: &Path,
        cancel: &CancellationToken,
        tx: &mpsc::Sender<Vec<MediaItem>>,
    ) -> Result<()> {
        let io = |source| Error::Io {
            path: dir.to_path_buf(),
            source,
        };
        let mut entries = tokio::fs::read_dir(dir).await.map_err(io)?;
        let mut batch = Vec::with_capacity(self.batch_size);
        loop {
            let entry = tokio::select! {
                biased;
                () = cancel.cancelled() => return Ok(()),
                entry = entries.next_entry() => entry.map_err(io)?,
            };
            let Some(entry) = entry else { break };
            let path = entry.path();
            if !self.is_media(&path) || !is_file(&entry, &path).await {
                continue;
            }
            batch.push(MediaItem::from_path(path));
            if batch.len() >= self.batch_size && !send(&mut batch, cancel, tx).await {
                return Ok(());
            }
        }
        if !batch.is_empty() {
            send(&mut batch, cancel, tx).await;
        }
        Ok(())
    }
}

/// Archivo regular (siguiendo enlaces simbólicos).
async fn is_file(entry: &tokio::fs::DirEntry, path: &PathBuf) -> bool {
    match entry.file_type().await {
        Ok(t) if t.is_file() => true,
        Ok(t) if t.is_symlink() => tokio::fs::metadata(path).await.is_ok_and(|m| m.is_file()),
        _ => false,
    }
}

/// Ordena y envía el lote; `false` si hay que dejar de escanear.
async fn send(
    batch: &mut Vec<MediaItem>,
    cancel: &CancellationToken,
    tx: &mpsc::Sender<Vec<MediaItem>>,
) -> bool {
    let capacity = batch.capacity();
    let mut ready = std::mem::replace(batch, Vec::with_capacity(capacity));
    ready.sort_by(|a, b| natural_path_cmp(&a.path, &b.path));
    tokio::select! {
        biased;
        () = cancel.cancelled() => false,
        sent = tx.send(ready) => sent.is_ok() && !cancel.is_cancelled(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn make_folder(videos: usize) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..videos {
            std::fs::write(dir.path().join(format!("episodio {i}.mkv")), b"").unwrap();
        }
        for name in ["notas.txt", ".oculto.mkv", "portada.jpg", "SUBS.srt"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        std::fs::create_dir(dir.path().join("carpeta.mkv")).unwrap();
        std::fs::write(dir.path().join("MAYUS.MP4"), b"").unwrap();
        dir
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn five_hundred_files_first_batch_fast() {
        let dir = make_folder(499); // + MAYUS.MP4 = 500 videos
        let scanner = FolderScanner::new();
        let (tx, mut rx) = mpsc::channel(4);
        let cancel = CancellationToken::new();
        let path = dir.path().to_path_buf();
        let started = Instant::now();
        let task = tokio::spawn(async move { scanner.scan(&path, &cancel, &tx).await });

        let first = rx.recv().await.unwrap();
        let first_after = started.elapsed();
        assert_eq!(first.len(), BATCH_SIZE);
        assert!(
            first_after < Duration::from_millis(50),
            "primer lote en {first_after:?}"
        );
        assert!(first
            .windows(2)
            .all(|w| natural_path_cmp(&w[0].path, &w[1].path).is_lt()));

        let mut total = first.len();
        while let Some(batch) = rx.recv().await {
            total += batch.len();
        }
        task.await.unwrap().unwrap();
        assert_eq!(total, 500);
    }

    #[tokio::test]
    async fn cancel_after_first_batch_stops_sending() {
        let dir = make_folder(300);
        let scanner = FolderScanner::new();
        let (tx, mut rx) = mpsc::channel(1);
        let cancel = CancellationToken::new();
        let path = dir.path().to_path_buf();
        let task = tokio::spawn({
            let cancel = cancel.clone();
            async move { scanner.scan(&path, &cancel, &tx).await }
        });
        assert!(rx.recv().await.is_some());
        cancel.cancel();
        task.await.unwrap().unwrap();
        // Como mucho un lote que ya estaba en el canal antes de cancelar.
        let mut after = 0;
        while rx.recv().await.is_some() {
            after += 1;
        }
        assert!(after <= 1, "{after} lotes tras cancelar");
    }

    #[test]
    fn media_filter() {
        let scanner = FolderScanner::with_extensions([".MKV", "mp4"]);
        assert!(scanner.is_media(Path::new("/v/a.mkv")));
        assert!(scanner.is_media(Path::new("/v/b.Mp4")));
        assert!(!scanner.is_media(Path::new("/v/.c.mkv")));
        assert!(!scanner.is_media(Path::new("/v/d.webm")));
        assert!(!scanner.is_media(Path::new("/v/mkv")));
    }

    #[tokio::test]
    async fn missing_folder_is_io_error() {
        let (tx, _rx) = mpsc::channel(1);
        let err = FolderScanner::new()
            .scan(Path::new("/no/existe"), &CancellationToken::new(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Io { .. }));
        assert!(matches!(
            antea_core::Error::from(err),
            antea_core::Error::NotFound(_)
        ));
    }
}
