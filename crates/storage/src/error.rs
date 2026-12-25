//! Errores del adaptador de almacenamiento.

use std::path::PathBuf;

/// Error del adaptador de almacenamiento.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Fallo de E/S sobre una ruta concreta.
    #[error("E/S en {path}: {source}")]
    Io {
        /// Ruta afectada.
        path: PathBuf,
        /// Error original.
        #[source]
        source: std::io::Error,
    },
    /// El contenido de un archivo no se pudo interpretar.
    #[error("formato no válido en {path}: {message}")]
    Parse {
        /// Ruta afectada.
        path: PathBuf,
        /// Descripción del problema.
        message: String,
    },
    /// No se pudo resolver un directorio XDG.
    #[error("no se pudo determinar el directorio {0}")]
    NoDir(&'static str),
    /// Nombre de playlist no válido.
    #[error("nombre de playlist no válido ({name:?}): {reason}")]
    InvalidName {
        /// Nombre recibido.
        name: String,
        /// Motivo.
        reason: &'static str,
    },
    /// El destino ya existe (p. ej. al renombrar una playlist).
    #[error("ya existe {0}")]
    AlreadyExists(PathBuf),
    /// Archivo de playlist no aceptado (HLS, demasiado grande…).
    #[error("playlist {path}: {message}")]
    Playlist {
        /// Ruta afectada.
        path: PathBuf,
        /// Descripción del problema.
        message: String,
    },
}

/// Resultado con el [`Error`] del adaptador.
pub type Result<T> = std::result::Result<T, Error>;

impl From<Error> for antea_core::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Io { ref source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                antea_core::Error::NotFound(err.to_string())
            }
            Error::Io { .. } | Error::NoDir(_) => antea_core::Error::Io(err.to_string()),
            Error::Parse { .. } => antea_core::Error::Config(err.to_string()),
            Error::InvalidName { .. } | Error::AlreadyExists(_) => {
                antea_core::Error::InvalidInput(err.to_string())
            }
            Error::Playlist { .. } => antea_core::Error::Playlist(err.to_string()),
        }
    }
}
