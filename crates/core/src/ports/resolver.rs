use tokio_util::sync::CancellationToken;

use super::BoxFuture;
use crate::model::MediaItem;
use crate::{Error, Result};

/// Resultado de resolver una URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Un único medio (título y duración, si se conocen).
    Single(MediaItem),
    /// Una playlist remota (p. ej. de YouTube), ya expandida.
    Playlist {
        /// Título de la playlist.
        title: Option<String>,
        /// Entradas, en orden; cada una se reproduce sin volver a resolverla.
        items: Vec<MediaItem>,
        /// Índice de `items` por el que empezar (p. ej. `v=` en
        /// `watch?v=…&list=…`); 0 si la URL no indica ninguno.
        start: usize,
    },
}

/// Obtiene los metadatos de una URL y expande las playlists remotas
/// (lo implementa `antea-ytdl` con yt-dlp).
pub trait MediaResolver: Send + Sync {
    /// Resuelve `url`. Devuelve [`Error::ResolverUnavailable`] si no hay
    /// herramienta para hacerlo, [`Error::Resolve`] si la URL no se pudo
    /// resolver y [`Error::Cancelled`] si se canceló `cancel`.
    fn resolve(&self, url: String, cancel: CancellationToken) -> BoxFuture<'_, Result<Resolved>>;
}

/// Resolvedor nulo: siempre devuelve [`Error::ResolverUnavailable`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NoResolver;

impl MediaResolver for NoResolver {
    fn resolve(&self, _url: String, _cancel: CancellationToken) -> BoxFuture<'_, Result<Resolved>> {
        Box::pin(async { Err(Error::ResolverUnavailable) })
    }
}
