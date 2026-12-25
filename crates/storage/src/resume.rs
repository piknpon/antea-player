//! Persistencia de puntos de reproducción en `resume.toml`.
//!
//! **Decisión:** un único archivo TOML con todas las entradas (tope de
//! [`MAX_ENTRIES`], unos ~100 KiB): se lee perezosamente en el primer acceso y
//! se reescribe entero de forma atómica (temporal en el mismo directorio +
//! `rename`), así una caída nunca deja un archivo a medias. El *debounce* de
//! escrituras vive en `antea-core`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use antea_core::model::is_remote;
use antea_core::resume::{ResumeKey, ResumePoint};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::paths::ensure_parent_dir;
use crate::{Error, Result};

/// Número máximo de puntos guardados; se expulsan los más antiguos.
pub const MAX_ENTRIES: usize = 1_000;

#[derive(Debug, Default, Serialize, Deserialize)]
struct ResumeFile {
    #[serde(default, rename = "entry")]
    entries: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    key: String,
    position_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
    /// Milisegundos desde la época Unix.
    updated_at: u64,
}

/// Almacén de puntos de reproducción en disco.
#[derive(Debug)]
pub struct ResumeStore {
    path: PathBuf,
    max_entries: usize,
    points: Mutex<Option<HashMap<ResumeKey, ResumePoint>>>,
}

impl ResumeStore {
    /// Almacén sobre `path` (no se lee hasta el primer uso).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_entries: MAX_ENTRIES,
            points: Mutex::new(None),
        }
    }

    /// Ruta de `resume.toml`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Cambia el tope de entradas (mínimo 1).
    pub fn with_max_entries(mut self, max: usize) -> Self {
        self.max_entries = max.max(1);
        self
    }

    /// Punto guardado para `key`.
    pub async fn load(&self, key: &ResumeKey) -> Result<Option<ResumePoint>> {
        let mut guard = self.points.lock().await;
        Ok(self.loaded(&mut guard).await.get(key).cloned())
    }

    /// Guarda (o reemplaza) un punto y reescribe el archivo.
    pub async fn save(&self, point: ResumePoint) -> Result<()> {
        let mut guard = self.points.lock().await;
        let points = self.loaded(&mut guard).await;
        points.insert(point.key.clone(), point);
        evict_oldest(points, self.max_entries);
        write_atomic(&self.path, &serialize(points)?).await
    }

    /// Borra el punto de `key` (si existía, reescribe el archivo).
    pub async fn clear(&self, key: &ResumeKey) -> Result<()> {
        let mut guard = self.points.lock().await;
        let points = self.loaded(&mut guard).await;
        if points.remove(key).is_some() {
            write_atomic(&self.path, &serialize(points)?).await?;
        }
        Ok(())
    }

    async fn loaded<'a>(
        &self,
        guard: &'a mut Option<HashMap<ResumeKey, ResumePoint>>,
    ) -> &'a mut HashMap<ResumeKey, ResumePoint> {
        if guard.is_none() {
            *guard = Some(self.read().await);
        }
        guard.get_or_insert_with(HashMap::new)
    }

    /// Lee el archivo; ausente → vacío; corrupto → `warn!`, se aparta como
    /// `.corrupt` y se empieza vacío.
    async fn read(&self) -> HashMap<ResumeKey, ResumePoint> {
        let text = match tokio::fs::read_to_string(&self.path).await {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return HashMap::new(),
            Err(err) => {
                tracing::warn!(path = %self.path.display(), %err, "no se pudo leer resume; se empieza vacío");
                return HashMap::new();
            }
        };
        match toml::from_str::<ResumeFile>(&text) {
            Ok(file) => file
                .entries
                .into_iter()
                .map(|e| {
                    let key = ResumeKey::new(e.key);
                    let point = ResumePoint {
                        key: key.clone(),
                        position: Duration::from_millis(e.position_ms),
                        duration: e.duration_ms.map(Duration::from_millis),
                        updated_at: UNIX_EPOCH + Duration::from_millis(e.updated_at),
                    };
                    (key, point)
                })
                .collect(),
            Err(err) => {
                let backup = self.path.with_extension("toml.corrupt");
                tracing::warn!(
                    path = %self.path.display(),
                    backup = %backup.display(),
                    err = %err.message(),
                    "resume.toml corrupto; se aparta y se empieza vacío"
                );
                let _ = tokio::fs::rename(&self.path, &backup).await;
                HashMap::new()
            }
        }
    }
}

fn evict_oldest(points: &mut HashMap<ResumeKey, ResumePoint>, max: usize) {
    if points.len() <= max {
        return;
    }
    let mut by_age: Vec<(SystemTime, ResumeKey)> = points
        .values()
        .map(|p| (p.updated_at, p.key.clone()))
        .collect();
    by_age.sort();
    for (_, key) in by_age.into_iter().take(points.len() - max) {
        points.remove(&key);
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn serialize(points: &HashMap<ResumeKey, ResumePoint>) -> Result<String> {
    let mut entries: Vec<Entry> = points
        .values()
        .map(|p| Entry {
            key: p.key.as_str().to_owned(),
            position_ms: millis(p.position),
            duration_ms: p.duration.map(millis),
            updated_at: millis(p.updated_at.duration_since(UNIX_EPOCH).unwrap_or_default()),
        })
        .collect();
    // Más reciente primero: archivo estable y legible.
    entries.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.key.cmp(&b.key))
    });
    toml::to_string(&ResumeFile { entries }).map_err(|err| Error::Parse {
        path: PathBuf::from("resume.toml"),
        message: err.to_string(),
    })
}

/// Escribe `contents` en `path` de forma atómica: temporal en el mismo
/// directorio, `fsync` y `rename`.
pub(crate) async fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    ensure_parent_dir(path).await?;
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let mut file = tokio::fs::File::create(&tmp).await.map_err(io)?;
    file.write_all(contents.as_bytes()).await.map_err(io)?;
    file.sync_all().await.map_err(io)?;
    drop(file);
    if let Err(err) = tokio::fs::rename(&tmp, path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(io(err));
    }
    Ok(())
}

/// Ruta canónica para derivar la `ResumeKey` (`tokio::fs::canonicalize`).
/// Las URL (ver [`is_remote`]) y las `file://` (las abre mpv) se devuelven tal
/// cual; si la ruta no existe se devuelve absoluta sin resolver enlaces.
pub async fn canonical_media_path(path: &Path) -> PathBuf {
    let file_url = path
        .to_str()
        .and_then(|s| s.get(..7))
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"));
    if is_remote(path) || file_url {
        return path.to_path_buf();
    }
    match tokio::fs::canonicalize(path).await {
        Ok(canonical) => canonical,
        Err(_) => std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(key: &str, pos: u64, age_ms: u64) -> ResumePoint {
        ResumePoint {
            key: ResumeKey::new(key),
            position: Duration::from_secs(pos),
            duration: Some(Duration::from_secs(600)),
            updated_at: UNIX_EPOCH + Duration::from_millis(1_700_000_000_000 + age_ms),
        }
    }

    #[tokio::test]
    async fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/resume.toml");
        {
            let store = ResumeStore::new(&path);
            store.save(point("/v/a.mkv", 42, 0)).await.unwrap();
            store.save(point("/v/b.mkv", 7, 1)).await.unwrap();
            store.clear(&ResumeKey::new("/v/b.mkv")).await.unwrap();
        }
        let store = ResumeStore::new(&path); // "nuevo proceso"
        let loaded = store
            .load(&ResumeKey::new("/v/a.mkv"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded, point("/v/a.mkv", 42, 0));
        assert_eq!(store.load(&ResumeKey::new("/v/b.mkv")).await.unwrap(), None);
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["resume.toml"], "sin temporales");
    }

    #[tokio::test]
    async fn corrupt_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resume.toml");
        std::fs::write(&path, "esto [no es = toml").unwrap();
        let store = ResumeStore::new(&path);
        assert_eq!(store.load(&ResumeKey::new("/v/a.mkv")).await.unwrap(), None);
        assert!(path.with_extension("toml.corrupt").exists());
        store.save(point("/v/a.mkv", 10, 0)).await.unwrap();
        let fresh = ResumeStore::new(&path);
        assert!(fresh
            .load(&ResumeKey::new("/v/a.mkv"))
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn max_entries_evicts_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resume.toml");
        let store = ResumeStore::new(&path).with_max_entries(3);
        for i in 0..5u64 {
            store
                .save(point(&format!("/v/{i}.mkv"), 10 + i, i))
                .await
                .unwrap();
        }
        let fresh = ResumeStore::new(&path);
        for i in 0..5u64 {
            let found = fresh
                .load(&ResumeKey::new(format!("/v/{i}.mkv")))
                .await
                .unwrap();
            assert_eq!(found.is_some(), i >= 2, "entrada {i}");
        }
    }

    #[tokio::test]
    async fn canonicalization() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mkv");
        std::fs::write(&file, b"").unwrap();
        let link = dir.path().join("enlace.mkv");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let canonical_file = std::fs::canonicalize(&file).unwrap();
        assert_eq!(canonical_media_path(&link).await, canonical_file);
        let dotted = dir.path().join(".").join("a.mkv");
        assert_eq!(canonical_media_path(&dotted).await, canonical_file);
        let url = Path::new("av://lavfi:testsrc");
        assert_eq!(canonical_media_path(url).await, url);
        let web = Path::new("https://youtu.be/x");
        assert_eq!(canonical_media_path(web).await, web);
        let file_url = Path::new("file:///no/existe.mkv");
        assert_eq!(canonical_media_path(file_url).await, file_url);
    }
}
