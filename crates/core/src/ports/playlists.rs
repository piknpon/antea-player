use std::path::PathBuf;

use super::BoxFuture;
use crate::m3u::M3u;
use crate::model::MediaItem;
use crate::Result;

/// Una playlist de la biblioteca del usuario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    /// Nombre (sin extensión).
    pub name: String,
    /// Archivo `.m3u8`.
    pub path: PathBuf,
}

/// Playlist de la biblioteca con sus entradas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPlaylist {
    /// Nombre y archivo.
    pub summary: PlaylistSummary,
    /// Entradas, en orden.
    pub items: Vec<MediaItem>,
}

/// Playlists `.m3u8`: la biblioteca del usuario (por nombre) y archivos
/// sueltos (por ruta).
///
/// Los nombres los valida el adaptador: uno no válido devuelve
/// [`Error::InvalidInput`](crate::Error::InvalidInput); uno inexistente,
/// [`Error::NotFound`](crate::Error::NotFound).
pub trait PlaylistStore: Send + Sync {
    /// Playlists de la biblioteca, en orden natural por nombre.
    fn list(&self) -> BoxFuture<'_, Result<Vec<PlaylistSummary>>>;

    /// Lee una playlist de la biblioteca. Un manifiesto HLS no es una
    /// playlist: [`Error::Playlist`](crate::Error::Playlist).
    fn load(&self, name: String) -> BoxFuture<'_, Result<StoredPlaylist>>;

    /// Crea o reemplaza una playlist de la biblioteca.
    fn save(&self, name: String, items: Vec<MediaItem>) -> BoxFuture<'_, Result<PlaylistSummary>>;

    /// Renombra una playlist; falla si `to` ya existe.
    fn rename(&self, from: String, to: String) -> BoxFuture<'_, Result<PlaylistSummary>>;

    /// Borra una playlist de la biblioteca.
    fn delete(&self, name: String) -> BoxFuture<'_, Result<()>>;

    /// Lee cualquier `.m3u` / `.m3u8` del disco (también HLS).
    fn load_file(&self, path: PathBuf) -> BoxFuture<'_, Result<M3u>>;

    /// Escribe `items` en `path` como `.m3u8` (exportar).
    fn save_file(&self, path: PathBuf, items: Vec<MediaItem>) -> BoxFuture<'_, Result<()>>;
}
