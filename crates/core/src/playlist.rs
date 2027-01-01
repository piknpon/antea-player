//! Playlist ligera con arranque instantáneo y relleno perezoso.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::MediaItem;
use crate::natural::natural_path_cmp;

/// Modo de repetición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    /// Sin repetición: al final se detiene.
    #[default]
    Off,
    /// Repetir el ítem actual al terminar.
    One,
    /// Repetir la lista completa (también al navegar manualmente).
    All,
}

/// De dónde sale la playlist y, por tanto, quién decide su orden.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PlaylistOrigin {
    /// La carpeta del archivo abierto: orden natural, se rellena con
    /// [`Playlist::extend_sorted`] y no se edita.
    #[default]
    Folder,
    /// Archivos abiertos a la vez (varios argumentos, arrastre o diálogo):
    /// conserva el orden recibido, no se completa con sus carpetas y admite
    /// edición.
    Selection,
    /// Lista del usuario (guardada, importada o editada): conserva el orden
    /// recibido y admite edición.
    Manual {
        /// Nombre en la biblioteca de playlists, si se guardó en ella.
        name: Option<String>,
        /// Archivo `.m3u8` del que se leyó o en el que se guardó.
        file: Option<PathBuf>,
    },
    /// Resuelta de una URL (un video o una playlist remota): conserva el orden
    /// recibido y admite edición.
    Remote {
        /// URL abierta.
        url: String,
        /// Título de la playlist remota, si lo tiene.
        title: Option<String>,
    },
}

impl PlaylistOrigin {
    /// Lista manual sin nombre ni archivo.
    pub fn manual() -> Self {
        Self::Manual {
            name: None,
            file: None,
        }
    }

    /// `true` salvo para [`PlaylistOrigin::Folder`]: el orden lo decide quien
    /// la creó y admite edición.
    pub fn is_editable(&self) -> bool {
        !matches!(self, Self::Folder)
    }
}

/// Lista de reproducción sin rutas duplicadas.
///
/// Con origen [`PlaylistOrigin::Folder`] está ordenada naturalmente: admite
/// reproducir un ítem antes de conocer el resto de la carpeta
/// ([`Playlist::with_current`]) y completarse después con lotes
/// ([`Playlist::extend_sorted`]) sin cambiar el ítem actual.
///
/// Con cualquier otro origen conserva el orden recibido y se edita con
/// [`push`](Playlist::push),
/// [`insert`](Playlist::insert), [`remove`](Playlist::remove) y
/// [`move_item`](Playlist::move_item). Todas mantienen el ítem actual (salvo al
/// quitarlo: ver `remove`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Playlist {
    items: Vec<MediaItem>,
    paths: HashSet<PathBuf>,
    current: Option<usize>,
    repeat: RepeatMode,
    origin: PlaylistOrigin,
    /// Editada desde que se abrió o se guardó (ver [`Playlist::is_modified`]).
    modified: bool,
}

impl Playlist {
    /// Playlist de carpeta vacía.
    pub fn new() -> Self {
        Self::default()
    }

    /// Playlist de carpeta de un único ítem, ya seleccionado (arranque instantáneo).
    pub fn with_current(item: MediaItem) -> Self {
        let mut p = Self::new();
        p.paths.insert(item.path.clone());
        p.items.push(item);
        p.current = Some(0);
        p
    }

    /// Playlist con el orden dado, descartando rutas repetidas (se queda la
    /// primera aparición). `start` es un índice de `items` (antes de quitar
    /// repetidos); fuera de rango o `None` deja la lista sin ítem actual.
    pub fn from_items(
        origin: PlaylistOrigin,
        items: impl IntoIterator<Item = MediaItem>,
        start: Option<usize>,
    ) -> Self {
        let mut p = Self {
            origin,
            ..Self::default()
        };
        for (idx, item) in items.into_iter().enumerate() {
            let pos = match p.position(&item.path) {
                Some(pos) => pos,
                None => {
                    p.paths.insert(item.path.clone());
                    p.items.push(item);
                    p.items.len() - 1
                }
            };
            if start == Some(idx) {
                p.current = Some(pos);
            }
        }
        p
    }

    /// Origen de la playlist.
    pub fn origin(&self) -> &PlaylistOrigin {
        &self.origin
    }

    /// Cambia el origen sin tocar los ítems (p. ej. al guardar como lista
    /// del usuario la playlist de una carpeta).
    pub fn set_origin(&mut self, origin: PlaylistOrigin) {
        self.origin = origin;
    }

    /// `true` si se añadió, quitó o movió algo desde que se creó o desde
    /// [`mark_saved`](Self::mark_saved). Completar metadatos no cuenta.
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    /// La lista quedó guardada tal cual está.
    pub fn mark_saved(&mut self) {
        self.modified = false;
    }

    /// `true` si admite edición (ver [`PlaylistOrigin::is_editable`]).
    pub fn is_editable(&self) -> bool {
        self.origin.is_editable()
    }

    /// Índice del ítem con `path`.
    pub fn position(&self, path: &Path) -> Option<usize> {
        if !self.paths.contains(path) {
            return None;
        }
        self.items.iter().position(|item| item.path == path)
    }

    /// Añade al final. `false` si no es editable o la ruta ya está.
    pub fn push(&mut self, item: MediaItem) -> bool {
        let len = self.items.len();
        self.insert(len, item)
    }

    /// Inserta en `idx` (`idx == len` añade al final). `false` si no es
    /// editable, `idx > len` o la ruta ya está.
    pub fn insert(&mut self, idx: usize, item: MediaItem) -> bool {
        if !self.is_editable() || idx > self.items.len() || self.paths.contains(&item.path) {
            return false;
        }
        self.paths.insert(item.path.clone());
        self.items.insert(idx, item);
        self.modified = true;
        if let Some(cur) = self.current.as_mut().filter(|cur| **cur >= idx) {
            *cur += 1;
        }
        true
    }

    /// Quita el ítem `idx` y lo devuelve; `None` si no es editable o está
    /// fuera de rango. Si era el actual, pasa a serlo el siguiente (o el
    /// anterior si era el último; ninguno si la lista queda vacía).
    pub fn remove(&mut self, idx: usize) -> Option<MediaItem> {
        if !self.is_editable() || idx >= self.items.len() {
            return None;
        }
        let item = self.items.remove(idx);
        self.paths.remove(&item.path);
        self.modified = true;
        let len = self.items.len();
        self.current = match self.current {
            Some(cur) if cur > idx => Some(cur - 1),
            Some(cur) if cur == idx && len == 0 => None,
            Some(cur) if cur == idx => Some(idx.min(len - 1)),
            other => other,
        };
        Some(item)
    }

    /// Mueve el ítem `from` a la posición `to`; el ítem actual sigue siéndolo.
    /// `false` si no es editable o algún índice está fuera de rango.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        let len = self.items.len();
        if !self.is_editable() || from >= len || to >= len {
            return false;
        }
        if from == to {
            return true;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.modified = true;
        self.current = self.current.map(|cur| match cur {
            cur if cur == from => to,
            cur if from < cur && cur <= to => cur - 1,
            cur if to <= cur && cur < from => cur + 1,
            cur => cur,
        });
        true
    }

    /// Completa los metadatos del ítem con `path` (cualquier origen): solo
    /// cambia los campos que llegan con valor. `true` si cambió algo.
    pub fn update_meta(
        &mut self,
        path: &Path,
        title: Option<String>,
        duration: Option<Duration>,
    ) -> bool {
        let Some(item) = self.position(path).and_then(|idx| self.items.get_mut(idx)) else {
            return false;
        };
        let mut changed = false;
        if let Some(title) = title.filter(|t| item.title.as_ref() != Some(t)) {
            item.title = Some(title);
            changed = true;
        }
        if let Some(duration) = duration.filter(|d| item.duration != Some(*d)) {
            item.duration = Some(duration);
            changed = true;
        }
        changed
    }

    /// Ítems en orden.
    pub fn items(&self) -> &[MediaItem] {
        &self.items
    }

    /// Ítem en `idx`.
    pub fn get(&self, idx: usize) -> Option<&MediaItem> {
        self.items.get(idx)
    }

    /// Número de ítems.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` si no hay ítems.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Índice del ítem actual.
    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    /// Ítem actual.
    pub fn current(&self) -> Option<&MediaItem> {
        self.current.and_then(|i| self.items.get(i))
    }

    /// Modo de repetición.
    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    /// Cambia el modo de repetición.
    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    /// Inserta un lote manteniendo el orden natural, descartando rutas ya
    /// presentes y **sin cambiar** el ítem actual (solo se recalcula su índice).
    /// Devuelve cuántos ítems se añadieron. Solo para playlists de carpeta:
    /// en una editable no hace nada (devuelve 0).
    pub fn extend_sorted(&mut self, batch: impl IntoIterator<Item = MediaItem>) -> usize {
        if self.origin.is_editable() {
            return 0;
        }
        let mut batch: Vec<MediaItem> = batch
            .into_iter()
            .filter(|item| !self.paths.contains(&item.path))
            .collect();
        if batch.is_empty() {
            return 0;
        }
        batch.sort_by(compare_items);
        batch.dedup_by(|a, b| a.path == b.path);
        let added = batch.len();
        self.paths
            .extend(batch.iter().map(|item| item.path.clone()));

        let old = std::mem::take(&mut self.items);
        let old_current = self.current;
        let mut merged = Vec::with_capacity(old.len() + batch.len());
        let mut old = old.into_iter().enumerate().peekable();
        let mut new = batch.into_iter().peekable();
        loop {
            let take_old = match (old.peek(), new.peek()) {
                (Some((_, a)), Some(b)) => compare_items(a, b) != Ordering::Greater,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if take_old {
                let (idx, item) = old.next().expect("peek garantiza un elemento");
                if Some(idx) == old_current {
                    self.current = Some(merged.len());
                }
                merged.push(item);
            } else {
                merged.push(new.next().expect("peek garantiza un elemento"));
            }
        }
        self.items = merged;
        added
    }

    /// Avanza al siguiente ítem. Con [`RepeatMode::All`] vuelve al inicio;
    /// en otro caso se detiene en el último (devuelve `None` sin moverse).
    /// Sin ítem actual, empieza por el primero.
    // Navegación de playlist (nombre fijado por el spec), no un `Iterator`:
    // no consume ítems y puede dar la vuelta con `RepeatMode::All`.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&MediaItem> {
        let len = self.items.len();
        let target = match self.current {
            _ if len == 0 => None,
            None => Some(0),
            Some(cur) if cur + 1 < len => Some(cur + 1),
            Some(_) if self.repeat == RepeatMode::All => Some(0),
            Some(_) => None,
        };
        self.move_to(target)
    }

    /// Retrocede al ítem anterior. Con [`RepeatMode::All`] salta al final;
    /// en otro caso se detiene en el primero. Sin ítem actual, va al último.
    pub fn prev(&mut self) -> Option<&MediaItem> {
        let len = self.items.len();
        let target = match self.current {
            _ if len == 0 => None,
            None => Some(len - 1),
            Some(cur) if cur > 0 => Some(cur - 1),
            Some(_) if self.repeat == RepeatMode::All => Some(len - 1),
            Some(_) => None,
        };
        self.move_to(target)
    }

    /// Salta a `idx`; si está fuera de rango no hace nada y devuelve `None`.
    pub fn jump(&mut self, idx: usize) -> Option<&MediaItem> {
        self.move_to((idx < self.items.len()).then_some(idx))
    }

    /// Ítem a reproducir al terminar el actual según [`RepeatMode`]:
    /// `One` repite el actual, `All` avanza con vuelta al inicio y `Off`
    /// avanza o devuelve `None` al final.
    pub fn on_end_of_file(&mut self) -> Option<&MediaItem> {
        match self.repeat {
            RepeatMode::One => self.current(),
            RepeatMode::All | RepeatMode::Off => self.next(),
        }
    }

    /// Restaura un índice actual previo (para deshacer una navegación fallida).
    pub(crate) fn restore_current(&mut self, current: Option<usize>) {
        self.current = current.filter(|&i| i < self.items.len());
    }

    fn move_to(&mut self, target: Option<usize>) -> Option<&MediaItem> {
        let idx = target?;
        self.current = Some(idx);
        self.items.get(idx)
    }
}

fn compare_items(a: &MediaItem, b: &MediaItem) -> Ordering {
    natural_path_cmp(&a.path, &b.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> MediaItem {
        MediaItem::from_path(format!("/v/{name}"))
    }

    fn names(p: &Playlist) -> Vec<String> {
        p.items()
            .iter()
            .map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn current_name(p: &Playlist) -> Option<String> {
        p.current()
            .map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned())
    }

    #[test]
    fn with_current_is_single_selected_item() {
        let p = Playlist::with_current(item("ep5.mkv"));
        assert_eq!(p.len(), 1);
        assert_eq!(p.current_index(), Some(0));
        assert_eq!(current_name(&p).as_deref(), Some("ep5.mkv"));
    }

    #[test]
    fn batches_before_and_after_keep_current() {
        let mut p = Playlist::with_current(item("ep5.mkv"));
        assert_eq!(p.extend_sorted([item("ep9.mkv"), item("ep7.mkv")]), 2);
        assert_eq!(p.current_index(), Some(0));
        assert_eq!(
            p.extend_sorted([item("ep1.mkv"), item("ep10.mkv"), item("ep3.mkv")]),
            3
        );
        assert_eq!(
            names(&p),
            ["ep1.mkv", "ep3.mkv", "ep5.mkv", "ep7.mkv", "ep9.mkv", "ep10.mkv"]
        );
        assert_eq!(p.current_index(), Some(2));
        assert_eq!(current_name(&p).as_deref(), Some("ep5.mkv"));
    }

    #[test]
    fn duplicates_are_ignored_including_current() {
        let mut p = Playlist::with_current(item("b.mkv"));
        let added = p.extend_sorted([item("a.mkv"), item("b.mkv"), item("a.mkv"), item("c.mkv")]);
        assert_eq!(added, 2);
        assert_eq!(names(&p), ["a.mkv", "b.mkv", "c.mkv"]);
        assert_eq!(p.current_index(), Some(1));
        assert_eq!(p.extend_sorted([item("c.mkv")]), 0);
    }

    #[test]
    fn natural_order_with_mixed_case() {
        let mut p = Playlist::new();
        p.extend_sorted([item("EP10.mkv"), item("ep2.mkv"), item("Ep1.mkv")]);
        assert_eq!(names(&p), ["Ep1.mkv", "ep2.mkv", "EP10.mkv"]);
        assert_eq!(p.current_index(), None);
    }

    fn three(repeat: RepeatMode) -> Playlist {
        let mut p = Playlist::with_current(item("2.mkv"));
        p.extend_sorted([item("1.mkv"), item("3.mkv")]);
        p.set_repeat(repeat);
        p
    }

    #[test]
    fn next_prev_at_edges_repeat_off_and_one() {
        for repeat in [RepeatMode::Off, RepeatMode::One] {
            let mut p = three(repeat);
            assert_eq!(p.next().map(|i| i.path.clone()), Some("/v/3.mkv".into()));
            assert!(p.next().is_none(), "{repeat:?}: no avanza tras el último");
            assert_eq!(p.current_index(), Some(2));
            p.jump(0);
            assert!(
                p.prev().is_none(),
                "{repeat:?}: no retrocede antes del primero"
            );
            assert_eq!(p.current_index(), Some(0));
        }
    }

    #[test]
    fn next_prev_wrap_with_repeat_all() {
        let mut p = three(RepeatMode::All);
        p.jump(2);
        assert_eq!(
            current_name(&{
                p.next();
                p.clone()
            })
            .as_deref(),
            Some("1.mkv")
        );
        assert_eq!(p.current_index(), Some(0));
        p.prev();
        assert_eq!(p.current_index(), Some(2));
    }

    #[test]
    fn end_of_file_per_repeat_mode() {
        let mut off = three(RepeatMode::Off);
        off.jump(2);
        assert!(off.on_end_of_file().is_none());
        assert_eq!(off.current_index(), Some(2));

        let mut one = three(RepeatMode::One);
        one.jump(2);
        assert_eq!(
            one.on_end_of_file().map(|i| i.path.clone()),
            Some("/v/3.mkv".into())
        );
        assert_eq!(one.current_index(), Some(2));

        let mut all = three(RepeatMode::All);
        all.jump(2);
        assert_eq!(
            all.on_end_of_file().map(|i| i.path.clone()),
            Some("/v/1.mkv".into())
        );

        let mut mid = three(RepeatMode::Off);
        assert_eq!(
            mid.on_end_of_file().map(|i| i.path.clone()),
            Some("/v/3.mkv".into())
        );
    }

    #[test]
    fn empty_and_out_of_range() {
        let mut p = Playlist::new();
        assert!(p.next().is_none());
        assert!(p.prev().is_none());
        assert!(p.on_end_of_file().is_none());
        let mut p = three(RepeatMode::Off);
        assert!(p.jump(3).is_none());
        assert_eq!(p.current_index(), Some(1));
    }

    #[test]
    fn next_without_current_starts_at_first() {
        let mut p = Playlist::new();
        p.extend_sorted([item("b.mkv"), item("a.mkv")]);
        assert_eq!(p.next().map(|i| i.path.clone()), Some("/v/a.mkv".into()));
        let mut p = Playlist::new();
        p.extend_sorted([item("b.mkv"), item("a.mkv")]);
        assert_eq!(p.prev().map(|i| i.path.clone()), Some("/v/b.mkv".into()));
    }

    /// Lista manual `a b c d` con el actual en `cur`.
    fn manual(cur: Option<usize>) -> Playlist {
        Playlist::from_items(
            PlaylistOrigin::manual(),
            ["a", "b", "c", "d"].map(|n| item(&format!("{n}.mkv"))),
            cur,
        )
    }

    #[test]
    fn from_items_keeps_order_and_drops_duplicates() {
        let p = Playlist::from_items(
            PlaylistOrigin::manual(),
            [item("z.mkv"), item("a.mkv"), item("z.mkv"), item("m.mkv")],
            Some(2),
        );
        assert_eq!(names(&p), ["z.mkv", "a.mkv", "m.mkv"]);
        // `start` apuntaba al repetido: el actual es su primera aparición.
        assert_eq!(p.current_index(), Some(0));
        assert!(p.is_editable());

        let p = Playlist::from_items(PlaylistOrigin::manual(), [item("a.mkv")], Some(5));
        assert_eq!(p.current_index(), None);
        let p = Playlist::from_items(PlaylistOrigin::manual(), [], Some(0));
        assert!(p.is_empty());
        assert_eq!(p.current_index(), None);
    }

    #[test]
    fn folder_playlists_are_not_editable() {
        let mut p = three(RepeatMode::Off);
        assert!(!p.is_editable());
        assert!(!p.push(item("4.mkv")));
        assert!(!p.insert(0, item("0.mkv")));
        assert!(p.remove(0).is_none());
        assert!(!p.move_item(0, 2));
        assert_eq!(names(&p), ["1.mkv", "2.mkv", "3.mkv"]);
    }

    #[test]
    fn manual_playlists_ignore_scan_batches() {
        let mut p = manual(Some(0));
        assert_eq!(p.extend_sorted([item("0.mkv")]), 0);
        assert_eq!(names(&p), ["a.mkv", "b.mkv", "c.mkv", "d.mkv"]);
    }

    #[test]
    fn set_origin_turns_a_folder_into_an_editable_list() {
        let mut p = three(RepeatMode::Off);
        p.set_origin(PlaylistOrigin::Manual {
            name: Some("serie".into()),
            file: None,
        });
        assert!(p.push(item("0.mkv")));
        assert_eq!(names(&p), ["1.mkv", "2.mkv", "3.mkv", "0.mkv"]);
        assert_eq!(current_name(&p).as_deref(), Some("2.mkv"));
    }

    #[test]
    fn insert_shifts_current_and_rejects_bad_input() {
        let mut p = manual(Some(1));
        assert!(p.insert(0, item("x.mkv")));
        assert_eq!(p.current_index(), Some(2));
        assert!(p.insert(2, item("y.mkv")), "en la posición del actual");
        assert_eq!(p.current_index(), Some(3));
        assert!(p.insert(p.len(), item("z.mkv")));
        assert_eq!(p.current_index(), Some(3));
        assert_eq!(current_name(&p).as_deref(), Some("b.mkv"));
        assert!(!p.insert(p.len() + 1, item("w.mkv")), "fuera de rango");
        assert!(!p.push(item("a.mkv")), "repetido");
        assert_eq!(
            names(&p),
            ["x.mkv", "a.mkv", "y.mkv", "b.mkv", "c.mkv", "d.mkv", "z.mkv"]
        );

        let mut empty = Playlist::from_items(PlaylistOrigin::manual(), [], None);
        assert!(empty.push(item("a.mkv")));
        assert_eq!(empty.current_index(), None);
    }

    #[test]
    fn remove_before_after_and_out_of_range() {
        let mut p = manual(Some(2));
        assert_eq!(p.remove(0).map(|i| i.path), Some("/v/a.mkv".into()));
        assert_eq!(current_name(&p).as_deref(), Some("c.mkv"));
        assert_eq!(p.current_index(), Some(1));
        assert!(p.remove(2).is_some(), "después del actual");
        assert_eq!(p.current_index(), Some(1));
        assert!(p.remove(5).is_none());
        assert_eq!(names(&p), ["b.mkv", "c.mkv"]);
        // La ruta quitada se puede volver a añadir.
        assert!(p.push(item("a.mkv")));
    }

    #[test]
    fn removing_the_current_selects_next_previous_or_none() {
        let mut p = manual(Some(1));
        p.remove(1);
        assert_eq!(current_name(&p).as_deref(), Some("c.mkv"), "el siguiente");

        let mut p = manual(Some(3));
        p.remove(3);
        assert_eq!(current_name(&p).as_deref(), Some("c.mkv"), "era el último");

        let mut p = Playlist::from_items(PlaylistOrigin::manual(), [item("a.mkv")], Some(0));
        p.remove(0);
        assert_eq!(p.current_index(), None);
        assert!(p.is_empty());

        let mut p = manual(None);
        p.remove(0);
        assert_eq!(p.current_index(), None);
    }

    #[test]
    fn move_item_keeps_the_current() {
        // (from, to, actual antes, orden esperado, actual después)
        let cases = [
            (1, 1, 1, ["a", "b", "c", "d"], 1),
            (1, 3, 1, ["a", "c", "d", "b"], 3), // se mueve el actual
            (3, 0, 3, ["d", "a", "b", "c"], 0),
            (0, 3, 2, ["b", "c", "d", "a"], 1), // de antes a después del actual
            (3, 0, 1, ["d", "a", "b", "c"], 2), // de después a antes del actual
            (2, 3, 1, ["a", "b", "d", "c"], 1), // no lo cruza
            (0, 1, 1, ["b", "a", "c", "d"], 0), // cae justo en el actual
        ];
        for (from, to, cur, order, after) in cases {
            let mut p = manual(Some(cur));
            assert!(p.move_item(from, to), "{from}->{to}");
            let expected: Vec<String> = order.iter().map(|n| format!("{n}.mkv")).collect();
            assert_eq!(names(&p), expected, "{from}->{to}");
            assert_eq!(
                p.current_index(),
                Some(after),
                "{from}->{to} con actual {cur}"
            );
            assert_eq!(
                current_name(&p),
                manual(Some(cur))
                    .current()
                    .map(|i| { i.path.file_name().unwrap().to_string_lossy().into_owned() }),
                "el ítem actual no cambia"
            );
        }
        let mut p = manual(Some(0));
        assert!(!p.move_item(4, 0));
        assert!(!p.move_item(0, 4));
    }

    #[test]
    fn navigation_follows_the_manual_order() {
        let mut p = Playlist::from_items(
            PlaylistOrigin::manual(),
            [item("z.mkv"), item("a.mkv"), item("m.mkv")],
            Some(0),
        );
        assert_eq!(current_name(&p.clone()).as_deref(), Some("z.mkv"));
        assert_eq!(p.next().map(|i| i.path.clone()), Some("/v/a.mkv".into()));
        assert_eq!(p.next().map(|i| i.path.clone()), Some("/v/m.mkv".into()));
        assert!(p.next().is_none());
        p.set_repeat(RepeatMode::All);
        assert_eq!(p.next().map(|i| i.path.clone()), Some("/v/z.mkv".into()));
    }

    #[test]
    fn edits_mark_the_list_as_modified() {
        let mut p = manual(Some(0));
        assert!(!p.is_modified());
        assert!(p.update_meta(Path::new("/v/a.mkv"), Some("A".into()), None));
        assert!(!p.is_modified(), "completar metadatos no cuenta");
        assert!(!p.move_item(9, 0));
        assert!(!p.is_modified(), "una edición rechazada no cuenta");
        assert!(p.move_item(0, 1));
        assert!(p.is_modified());
        p.mark_saved();
        assert!(!p.is_modified());
        p.remove(0);
        assert!(p.is_modified());
        p.mark_saved();
        p.push(item("z.mkv"));
        assert!(p.is_modified());
        let mut folder = three(RepeatMode::Off);
        folder.extend_sorted([item("9.mkv")]);
        assert!(!folder.is_modified(), "el escaneo no cuenta");
    }

    #[test]
    fn update_meta_only_sets_given_fields() {
        let mut p = Playlist::from_items(
            PlaylistOrigin::manual(),
            [MediaItem::from_path("https://youtu.be/x")],
            Some(0),
        );
        let url = Path::new("https://youtu.be/x");
        assert!(p.update_meta(url, Some("Charla".into()), None));
        assert!(p.update_meta(url, None, Some(Duration::from_secs(60))));
        assert!(!p.update_meta(url, Some("Charla".into()), Some(Duration::from_secs(60))));
        assert!(!p.update_meta(Path::new("/no/esta.mkv"), Some("x".into()), None));
        let item = p.current().unwrap();
        assert_eq!(item.title.as_deref(), Some("Charla"));
        assert_eq!(item.duration, Some(Duration::from_secs(60)));
        // También en una playlist de carpeta.
        let mut folder = three(RepeatMode::Off);
        assert!(folder.update_meta(Path::new("/v/1.mkv"), Some("Uno".into()), None));
    }
}
