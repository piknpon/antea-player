//! Edición de la playlist actual: añadir, quitar y mover.
//!
//! Editar convierte una playlist de carpeta en una lista del usuario sin
//! guardar (y detiene su escaneo). Las URL y las playlists añadidas se
//! completan en segundo plano: una URL recibe su título y duración, y una
//! playlist remota o un `.m3u8` se sustituye por sus entradas.

use std::path::PathBuf;
use std::sync::Arc;

use super::{Inner, OpenKind, PlayerService, Session};
use crate::m3u::M3u;
use crate::model::{MediaItem, PlayerCommand};
use crate::playlist::PlaylistOrigin;
use crate::ports::Resolved;
use crate::sync::lock;
use crate::Result;

/// Lo que se averiguó de un ítem añadido.
enum Enrichment {
    /// Título y duración.
    Meta(MediaItem),
    /// Se sustituye por estas entradas.
    Expand(Vec<MediaItem>),
}

impl PlayerService {
    /// Añade archivos, URLs o playlists al final de la playlist actual (sin
    /// cargarlos). Las rutas locales deben ser absolutas y canónicas. Devuelve
    /// cuántas se añadieron (las repetidas se descartan).
    pub fn add_items(&self, paths: Vec<PathBuf>) -> usize {
        if paths.is_empty() {
            return 0;
        }
        let mut session = lock(&self.inner.session);
        self.inner.make_editable(&mut session);
        let list_id = session.list_id;
        let mut added = 0;
        let mut pending = Vec::new();
        for path in paths {
            let kind = self.inner.classify(&path);
            if session.playlist.push(MediaItem::from_path(path.clone())) {
                added += 1;
                if kind != OpenKind::Media {
                    pending.push((path, kind));
                }
            }
        }
        self.inner.publish(session);
        for (path, kind) in pending {
            self.inner.spawn_enrich(list_id, path, kind);
        }
        added
    }

    /// Quita el ítem `idx`. Si era el actual se carga el siguiente (o el
    /// anterior si era el último); si la lista queda vacía se detiene.
    pub fn remove_item(&self, idx: usize) -> Result<Option<MediaItem>> {
        let mut session = lock(&self.inner.session);
        if idx >= session.playlist.len() {
            return Ok(None);
        }
        self.inner.make_editable(&mut session);
        let was_current = session.playlist.current_index() == Some(idx);
        let Some(removed) = session.playlist.remove(idx) else {
            return Ok(None);
        };
        let mut result = Ok(Some(removed));
        if was_current {
            match session.playlist.current().map(|item| item.path.clone()) {
                Some(next) => {
                    if let Err(err) = self.inner.load_locked(&mut session, &next) {
                        result = Err(err);
                    }
                }
                None => {
                    if let Err(err) = self.inner.ports.engine.send(PlayerCommand::Stop) {
                        tracing::warn!(%err, "no se pudo detener tras vaciar la playlist");
                    }
                }
            }
        }
        self.inner.publish(session);
        result
    }

    /// Mueve el ítem `from` a la posición `to` (el actual sigue siéndolo).
    /// `false` si algún índice está fuera de rango.
    pub fn move_item(&self, from: usize, to: usize) -> bool {
        let mut session = lock(&self.inner.session);
        let len = session.playlist.len();
        if from >= len || to >= len {
            return false;
        }
        self.inner.make_editable(&mut session);
        let moved = session.playlist.move_item(from, to);
        self.inner.publish(session);
        moved
    }
}

impl Inner {
    /// Una playlist de carpeta pasa a ser una lista del usuario sin guardar
    /// (su escaneo se detiene).
    pub(super) fn make_editable(&self, session: &mut Session) {
        if session.playlist.is_editable() {
            return;
        }
        session.playlist.set_origin(PlaylistOrigin::manual());
        if let Some(scan) = session.scan.take() {
            scan.cancel();
        }
    }

    pub(super) fn spawn_enrich(self: &Arc<Self>, list_id: u64, path: PathBuf, kind: OpenKind) {
        let inner = Arc::clone(self);
        let cancel = self.cancel.child_token();
        self.rt.spawn(async move {
            let found = match kind {
                OpenKind::Url => {
                    let url = path.to_string_lossy().into_owned();
                    match inner.ports.resolver.resolve(url, cancel).await {
                        Ok(Resolved::Single(item)) => Enrichment::Meta(item),
                        Ok(Resolved::Playlist { items, .. }) => Enrichment::Expand(items),
                        Err(err) => {
                            tracing::debug!(path = %path.display(), %err, "URL añadida sin resolver");
                            return;
                        }
                    }
                }
                OpenKind::PlaylistFile => match inner.ports.playlists.load_file(path.clone()).await {
                    Ok(M3u::Playlist(items)) => Enrichment::Expand(items),
                    Ok(M3u::HlsStream) => return,
                    Err(err) => {
                        tracing::warn!(path = %path.display(), %err, "no se pudo leer la playlist añadida");
                        return;
                    }
                },
                OpenKind::Media => return,
            };
            inner.apply_enrichment(list_id, &path, found);
        });
    }

    fn apply_enrichment(&self, list_id: u64, path: &std::path::Path, found: Enrichment) {
        let mut session = lock(&self.session);
        if session.list_id != list_id {
            return;
        }
        let Some(pos) = session.playlist.position(path) else {
            return;
        };
        match found {
            Enrichment::Meta(item) => {
                if !session
                    .playlist
                    .update_meta(path, item.title, item.duration)
                {
                    return;
                }
            }
            Enrichment::Expand(items) => {
                // Si ya se está reproduciendo, se deja como está.
                if session.playlist.current_index() == Some(pos) {
                    return;
                }
                session.playlist.remove(pos);
                let mut at = pos;
                for item in items {
                    if session.playlist.insert(at, item) {
                        at += 1;
                    }
                }
            }
        }
        self.publish(session);
    }
}
