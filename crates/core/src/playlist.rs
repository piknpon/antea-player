//! Playlist ligera con arranque instantáneo y relleno perezoso.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::PathBuf;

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

/// Lista de reproducción ordenada naturalmente y sin rutas duplicadas.
///
/// Admite reproducir un ítem antes de conocer el resto de la carpeta
/// ([`Playlist::with_current`]) y completarse después con lotes
/// ([`Playlist::extend_sorted`]) sin cambiar el ítem actual.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Playlist {
    items: Vec<MediaItem>,
    paths: HashSet<PathBuf>,
    current: Option<usize>,
    repeat: RepeatMode,
}

impl Playlist {
    /// Playlist vacía.
    pub fn new() -> Self {
        Self::default()
    }

    /// Playlist de un único ítem, ya seleccionado (arranque instantáneo).
    pub fn with_current(item: MediaItem) -> Self {
        let mut p = Self::new();
        p.paths.insert(item.path.clone());
        p.items.push(item);
        p.current = Some(0);
        p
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
    /// Devuelve cuántos ítems se añadieron.
    pub fn extend_sorted(&mut self, batch: impl IntoIterator<Item = MediaItem>) -> usize {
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
}
