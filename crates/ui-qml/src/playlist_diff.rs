//! Cambios de filas de la playlist para el `PlaylistModel` (función pura).
//!
//! Los lotes del escaneo se fusionan en orden (`extend_sorted`), así que la
//! lista nueva contiene a la vieja como subsecuencia: basta insertar los
//! tramos nuevos (`beginInsertRows`) en vez de reiniciar el modelo.

use std::path::PathBuf;

/// Cómo pasar de las filas viejas a las nuevas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowsChange {
    /// Nada que hacer.
    None,
    /// Insertar tramos `(primera_fila, cantidad)` en orden ascendente: cada
    /// índice ya cuenta las inserciones anteriores.
    Insert(Vec<(usize, usize)>),
    /// La lista cambió de otra forma (otra carpeta): reiniciar el modelo.
    Reset,
}

/// Compara las rutas viejas y nuevas.
pub fn rows_change(old: &[PathBuf], new: &[PathBuf]) -> RowsChange {
    if old == new {
        return RowsChange::None;
    }
    if old.len() >= new.len() {
        return RowsChange::Reset;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut o = 0;
    for (n, path) in new.iter().enumerate() {
        if o < old.len() && old[o] == *path {
            o += 1;
            continue;
        }
        match ranges.last_mut() {
            Some((start, count)) if *start + *count == n => *count += 1,
            _ => ranges.push((n, 1)),
        }
    }
    if o == old.len() {
        RowsChange::Insert(ranges)
    } else {
        RowsChange::Reset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn insertions_around_existing_rows() {
        let old = paths(&["c"]);
        let new = paths(&["a", "b", "c", "d"]);
        assert_eq!(
            rows_change(&old, &new),
            RowsChange::Insert(vec![(0, 2), (3, 1)])
        );
        let old = paths(&["a", "c", "e"]);
        let new = paths(&["a", "b", "c", "d", "e", "f"]);
        assert_eq!(
            rows_change(&old, &new),
            RowsChange::Insert(vec![(1, 1), (3, 1), (5, 1)])
        );
    }

    #[test]
    fn replacement_and_identity() {
        assert_eq!(
            rows_change(&paths(&["a"]), &paths(&["a"])),
            RowsChange::None
        );
        assert_eq!(
            rows_change(&paths(&["a", "b"]), &paths(&["x"])),
            RowsChange::Reset
        );
        assert_eq!(
            rows_change(&paths(&["z"]), &paths(&["a", "b"])),
            RowsChange::Reset
        );
        assert_eq!(
            rows_change(&[], &paths(&["a", "b"])),
            RowsChange::Insert(vec![(0, 2)])
        );
    }
}
