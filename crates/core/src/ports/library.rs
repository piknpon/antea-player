use std::path::PathBuf;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::BoxFuture;
use crate::model::{MediaItem, SessionPrefs};
use crate::resume::{ResumeKey, ResumePoint};
use crate::Result;

/// Capacidad recomendada del canal de lotes de [`MediaLibraryStore::scan_folder`].
pub const SCAN_BATCH_CAPACITY: usize = 4;

/// Lectura perezosa de carpetas y persistencia ligera de *resume* y de las
/// preferencias de sesión.
///
/// Todos los métodos son asíncronos y se ejecutan en el runtime de `tokio`.
pub trait MediaLibraryStore: Send + Sync {
    /// Escanea `dir` (no recursivo) y envía los medios encontrados por lotes
    /// a `tx`, en cualquier orden. Termina con `Ok(())` al completar, al
    /// cancelarse `cancel` o si el receptor se cierra; tras la cancelación no
    /// envía más lotes.
    fn scan_folder(
        &self,
        dir: PathBuf,
        cancel: CancellationToken,
        tx: mpsc::Sender<Vec<MediaItem>>,
    ) -> BoxFuture<'_, Result<()>>;

    /// Punto de reproducción guardado para `key`, si existe.
    fn load_resume(&self, key: ResumeKey) -> BoxFuture<'_, Result<Option<ResumePoint>>>;

    /// Guarda (o reemplaza) un punto de reproducción.
    fn save_resume(&self, point: ResumePoint) -> BoxFuture<'_, Result<()>>;

    /// Borra el punto de reproducción de `key` (no es error si no existe).
    fn clear_resume(&self, key: ResumeKey) -> BoxFuture<'_, Result<()>>;

    /// Preferencias de la sesión anterior (volumen, silencio); `None` si no hay.
    fn load_session(&self) -> BoxFuture<'_, Result<Option<SessionPrefs>>>;

    /// Guarda las preferencias de sesión (reemplaza las anteriores).
    fn save_session(&self, prefs: SessionPrefs) -> BoxFuture<'_, Result<()>>;
}
