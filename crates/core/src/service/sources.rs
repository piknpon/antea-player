//! Aperturas asíncronas (URL con el resolvedor, `.m3u8`, biblioteca) y
//! operaciones sobre la biblioteca de playlists.
//!
//! Una apertura asíncrona no toca la playlist ni el motor hasta tener algo
//! que cargar: si falla, lo anterior sigue reproduciéndose y el fallo se
//! publica en `failure_tx`. Un `open` posterior la cancela.

use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

use tokio_util::sync::CancellationToken;

use super::{FailureKind, Inner, OpenKind, PlayerService, Session};
use crate::m3u::M3u;
use crate::model::MediaItem;
use crate::playlist::{Playlist, PlaylistOrigin};
use crate::ports::{PlaylistSummary, Resolved};
use crate::sync::lock;
use crate::{Error, Result};

/// Qué abrir en segundo plano.
pub(super) enum OpenTarget {
    /// URL `http(s)` que hay que resolver.
    Url(PathBuf),
    /// Archivo `.m3u` / `.m3u8`.
    File(PathBuf),
    /// Playlist de la biblioteca, por nombre.
    Library(String),
    /// Varias rutas, alguna de ellas una playlist que hay que leer.
    Selection(Vec<PathBuf>),
}

/// Playlist lista para cargar su ítem actual.
struct Prepared {
    playlist: Playlist,
    /// Se carga una URL sin resolver (no había resolvedor).
    unresolved: bool,
}

/// Por qué no se pudo preparar la apertura.
struct OpenFailure {
    path: PathBuf,
    message: String,
    kind: FailureKind,
}

impl OpenFailure {
    fn new(path: PathBuf, message: impl Into<String>, kind: FailureKind) -> Self {
        Self {
            path,
            message: message.into(),
            kind,
        }
    }
}

impl PlayerService {
    /// Abre una playlist de la biblioteca (en segundo plano, como
    /// [`open`](Self::open) con un `.m3u8`).
    pub fn open_playlist(&self, name: impl Into<String>) {
        self.inner.spawn_open(OpenTarget::Library(name.into()));
    }

    /// Playlists de la biblioteca.
    pub async fn list_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        self.inner.ports.playlists.list().await
    }

    /// Guarda la playlist actual en la biblioteca con `name` (reemplaza la que
    /// tuviera ese nombre). Desde entonces es una lista del usuario: una de
    /// carpeta deja de completarse con el escaneo.
    pub async fn save_playlist(&self, name: &str) -> Result<PlaylistSummary> {
        let (list_id, items) = {
            let session = lock(&self.inner.session);
            (session.list_id, session.playlist.items().to_vec())
        };
        let summary = self
            .inner
            .ports
            .playlists
            .save(name.to_owned(), items.clone())
            .await?;
        let mut session = lock(&self.inner.session);
        if session.list_id == list_id {
            self.inner.make_editable(&mut session);
            session.playlist.set_origin(PlaylistOrigin::Manual {
                name: Some(summary.name.clone()),
                file: Some(summary.path.clone()),
            });
            // Solo si nadie la editó mientras se escribía el archivo.
            if session.playlist.items() == items.as_slice() {
                session.playlist.mark_saved();
            }
            self.inner.publish(session);
        }
        Ok(summary)
    }

    /// Escribe la playlist actual en `path` como `.m3u8` (exportar).
    pub async fn export_playlist(&self, path: PathBuf) -> Result<()> {
        let items = self.with_playlist(|p| p.items().to_vec());
        self.inner.ports.playlists.save_file(path, items).await
    }

    /// Renombra una playlist de la biblioteca (también la actual, si es esa).
    pub async fn rename_playlist(&self, from: &str, to: &str) -> Result<PlaylistSummary> {
        let summary = self
            .inner
            .ports
            .playlists
            .rename(from.to_owned(), to.to_owned())
            .await?;
        let mut session = lock(&self.inner.session);
        if is_library_list(session.playlist.origin(), from) {
            session.playlist.set_origin(PlaylistOrigin::Manual {
                name: Some(summary.name.clone()),
                file: Some(summary.path.clone()),
            });
            self.inner.publish(session);
        }
        Ok(summary)
    }

    /// Borra una playlist de la biblioteca. Si es la actual, sigue
    /// reproduciéndose como lista sin guardar.
    pub async fn delete_playlist(&self, name: &str) -> Result<()> {
        self.inner.ports.playlists.delete(name.to_owned()).await?;
        let mut session = lock(&self.inner.session);
        if is_library_list(session.playlist.origin(), name) {
            session.playlist.set_origin(PlaylistOrigin::manual());
            self.inner.publish(session);
        }
        Ok(())
    }
}

fn is_library_list(origin: &PlaylistOrigin, name: &str) -> bool {
    matches!(origin, PlaylistOrigin::Manual { name: Some(n), .. } if n == name)
}

impl Inner {
    /// Lanza una apertura asíncrona, cancelando la anterior.
    pub(super) fn spawn_open(self: &Arc<Self>, target: OpenTarget) {
        let token = self.cancel.child_token();
        {
            let mut session = lock(&self.session);
            self.cancel_pending(&mut session);
            session.pending = Some(token.clone());
            if let OpenTarget::Url(url) = &target {
                self.resolving_tx
                    .send_replace(Some(url.to_string_lossy().into_owned()));
            }
        }
        let inner = Arc::clone(self);
        self.rt.spawn(async move {
            let prepared = tokio::select! {
                biased;
                () = token.cancelled() => return,
                prepared = inner.prepare(target, token.clone()) => prepared,
            };
            inner.finish_open(&token, prepared);
        });
    }

    async fn prepare(
        &self,
        target: OpenTarget,
        token: CancellationToken,
    ) -> std::result::Result<Prepared, OpenFailure> {
        match target {
            OpenTarget::Url(path) => self.prepare_url(path, token).await,
            OpenTarget::File(path) => match self.ports.playlists.load_file(path.clone()).await {
                Ok(M3u::Playlist(items)) => {
                    let origin = PlaylistOrigin::Manual {
                        name: None,
                        file: Some(path.clone()),
                    };
                    list_of(origin, items, 0, &path)
                }
                // Un manifiesto HLS es un único stream: se reproduce tal cual.
                Ok(M3u::HlsStream) => Ok(Prepared {
                    playlist: Playlist::with_current(MediaItem::from_path(path)),
                    unresolved: false,
                }),
                Err(err) => Err(OpenFailure::new(
                    path,
                    err.to_string(),
                    FailureKind::Playlist,
                )),
            },
            OpenTarget::Selection(paths) => self.prepare_selection(paths).await,
            OpenTarget::Library(name) => match self.ports.playlists.load(name.clone()).await {
                Ok(stored) => {
                    let path = stored.summary.path.clone();
                    let origin = PlaylistOrigin::Manual {
                        name: Some(stored.summary.name),
                        file: Some(stored.summary.path),
                    };
                    list_of(origin, stored.items, 0, &path)
                }
                Err(err) => Err(OpenFailure::new(
                    name.into(),
                    err.to_string(),
                    FailureKind::Playlist,
                )),
            },
        }
    }

    /// Una selección con playlists dentro: cada una se sustituye por sus
    /// entradas. Una que no se puede leer se omite, como un archivo ilegible.
    async fn prepare_selection(
        &self,
        paths: Vec<PathBuf>,
    ) -> std::result::Result<Prepared, OpenFailure> {
        let first = paths.first().cloned().unwrap_or_default();
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            if self.classify(&path) != OpenKind::PlaylistFile {
                items.push(MediaItem::from_path(path));
                continue;
            }
            match self.ports.playlists.load_file(path.clone()).await {
                Ok(M3u::Playlist(entries)) => items.extend(entries),
                Ok(M3u::HlsStream) => items.push(MediaItem::from_path(path)),
                Err(err) => {
                    tracing::warn!(path = %path.display(), %err, "no se pudo leer la playlist");
                }
            }
        }
        list_of(PlaylistOrigin::Selection, items, 0, &first)
    }

    async fn prepare_url(
        &self,
        path: PathBuf,
        token: CancellationToken,
    ) -> std::result::Result<Prepared, OpenFailure> {
        let url = path.to_string_lossy().into_owned();
        let origin = |title| PlaylistOrigin::Remote {
            url: url.clone(),
            title,
        };
        match self.ports.resolver.resolve(url.clone(), token).await {
            Ok(Resolved::Single(item)) => Ok(Prepared {
                playlist: Playlist::from_items(origin(None), [item], Some(0)),
                unresolved: false,
            }),
            Ok(Resolved::Playlist {
                title,
                items,
                start,
            }) => list_of(origin(title), items, start, &path),
            Err(Error::ResolverUnavailable) => {
                // Sin yt-dlp mpv aún puede reproducir enlaces directos a un
                // archivo; si falla, el aviso explica que falta el resolvedor.
                tracing::info!(%url, "sin resolvedor de URLs; se carga tal cual");
                Ok(Prepared {
                    playlist: Playlist::from_items(
                        origin(None),
                        [MediaItem::from_path(path)],
                        Some(0),
                    ),
                    unresolved: true,
                })
            }
            Err(Error::Resolve(message)) => {
                Err(OpenFailure::new(path, message, FailureKind::Resolve))
            }
            Err(err) => Err(OpenFailure::new(
                path,
                err.to_string(),
                FailureKind::Resolve,
            )),
        }
    }

    /// Aplica el resultado de una apertura si nadie la canceló entretanto.
    fn finish_open(
        self: &Arc<Self>,
        token: &CancellationToken,
        prepared: std::result::Result<Prepared, OpenFailure>,
    ) {
        let mut session = lock(&self.session);
        // Comprobado bajo el candado: `open` cancela con él tomado.
        if token.is_cancelled() {
            return;
        }
        session.pending = None;
        self.resolving_tx.send_replace(None);
        let failure = match prepared {
            Ok(Prepared {
                playlist,
                unresolved,
            }) => {
                let Some(path) = playlist.current().map(|item| item.path.clone()) else {
                    return;
                };
                match self.replace_list(&mut session, playlist) {
                    Ok(()) => {
                        session.unresolved = unresolved.then_some(path);
                        self.publish_selection(session);
                        return;
                    }
                    Err(err) => OpenFailure::new(path, err.to_string(), FailureKind::Playback),
                }
            }
            Err(failure) => failure,
        };
        drop(session);
        tracing::warn!(
            path = %failure.path.display(),
            message = %failure.message,
            kind = ?failure.kind,
            "no se pudo abrir"
        );
        self.fail(failure.path, failure.message, failure.kind);
    }
}

impl Inner {
    /// Carga el ítem actual de `playlist` y la pone en lugar de la que había
    /// (que se conserva si el motor no admite la carga).
    pub(super) fn replace_list(
        self: &Arc<Self>,
        session: &mut Session,
        mut playlist: Playlist,
    ) -> Result<()> {
        if let Some(item) = playlist.current() {
            self.load_locked(session, &item.path)?;
        }
        playlist.set_repeat(session.playlist.repeat());
        if let Some(scan) = session.scan.take() {
            scan.cancel();
        }
        session.playlist = playlist;
        session.list_id += 1;
        session.unresolved = None;
        Ok(())
    }

    /// Publica la playlist recién puesta. Si es una selección, averigua el
    /// título y la duración de sus URLs.
    pub(super) fn publish_selection(self: &Arc<Self>, session: MutexGuard<'_, Session>) {
        let list_id = session.list_id;
        let mut urls = Vec::new();
        if *session.playlist.origin() == PlaylistOrigin::Selection {
            let paths = session.playlist.items().iter().map(|item| &item.path);
            urls.extend(
                paths
                    .filter(|path| self.classify(path) == OpenKind::Url)
                    .cloned(),
            );
        }
        self.publish(session);
        for url in urls {
            self.spawn_enrich(list_id, url, OpenKind::Url);
        }
    }
}

/// Playlist editable de `items` empezando en `start` (0 si se sale); una
/// lista vacía es un fallo.
fn list_of(
    origin: PlaylistOrigin,
    items: Vec<MediaItem>,
    start: usize,
    source: &std::path::Path,
) -> std::result::Result<Prepared, OpenFailure> {
    if items.is_empty() {
        return Err(OpenFailure::new(
            source.to_path_buf(),
            "la playlist está vacía",
            FailureKind::Playlist,
        ));
    }
    let start = if start < items.len() { start } else { 0 };
    Ok(Prepared {
        playlist: Playlist::from_items(origin, items, Some(start)),
        unresolved: false,
    })
}
