//! Preferencias de sesión (volumen, silencio) en `<state_dir>/session.toml`.
//!
//! Un archivo pequeño, escrito de forma atómica como `resume.toml`. Si falta o
//! no es válido se ignora: se vuelve a los valores por defecto.

use std::path::{Path, PathBuf};

use antea_core::model::{SessionPrefs, MAX_VOLUME};

use crate::paths::ensure_parent_dir;
use crate::resume::write_atomic;
use crate::{Error, Result};

/// Almacén de [`SessionPrefs`].
#[derive(Debug, Clone)]
pub struct SessionStore {
    path: PathBuf,
}

impl SessionStore {
    /// Almacén en `path` (no se crea hasta el primer guardado).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Ruta del archivo.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Preferencias guardadas; `None` si no hay archivo o no es válido.
    pub async fn load(&self) -> Result<Option<SessionPrefs>> {
        let text = match tokio::fs::read_to_string(&self.path).await {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(Error::Io {
                    path: self.path.clone(),
                    source,
                })
            }
        };
        match toml::from_str::<SessionPrefs>(&text) {
            Ok(mut prefs) => {
                prefs.volume = prefs.volume.min(MAX_VOLUME);
                Ok(Some(prefs))
            }
            Err(err) => {
                tracing::warn!(path = %self.path.display(), %err, "session.toml no válido; se ignora");
                Ok(None)
            }
        }
    }

    /// Guarda las preferencias (reemplaza el archivo de forma atómica).
    pub async fn save(&self, prefs: SessionPrefs) -> Result<()> {
        ensure_parent_dir(&self.path).await?;
        let text = toml::to_string(&prefs).map_err(|err| Error::Parse {
            path: self.path.clone(),
            message: err.to_string(),
        })?;
        write_atomic(&self.path, &text).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_tolerant_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("state/session.toml"));
        assert_eq!(store.load().await.unwrap(), None);

        let prefs = SessionPrefs {
            volume: 35,
            muted: true,
        };
        store.save(prefs).await.unwrap();
        assert_eq!(store.load().await.unwrap(), Some(prefs));
        let text = std::fs::read_to_string(store.path()).unwrap();
        assert!(text.contains("volume = 35"), "{text}");

        std::fs::write(store.path(), "volume = 250\n").unwrap();
        assert_eq!(
            store.load().await.unwrap(),
            Some(SessionPrefs {
                volume: MAX_VOLUME,
                muted: false,
            }),
            "volumen acotado y silencio por defecto"
        );
        std::fs::write(store.path(), "esto no es toml [").unwrap();
        assert_eq!(store.load().await.unwrap(), None);
    }
}
