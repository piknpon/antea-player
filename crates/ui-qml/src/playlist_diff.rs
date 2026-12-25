//! Cambios de filas de la playlist para el `PlaylistModel` (función pura).
//!
//! Los lotes del escaneo se fusionan en orden (`extend_sorted`), así que la
//! lista nueva contiene a la vieja como subsecuencia: basta insertar los
//! tramos nuevos (`beginInsertRows`) en vez de reiniciar el modelo. Al editar
//! una lista se quita o se mueve una sola fila: también se aplica tal cual
//! (`beginRemoveRows`, `beginMoveRows`) para conservar los delegados
//! (miniaturas, scroll).

use std::path::PathBuf;

/// Cómo pasar de las filas viejas a las nuevas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowsChange {
    /// Nada que hacer.
    None,
    /// Insertar tramos `(primera_fila, cantidad)` en orden ascendente: cada
    /// índice ya cuenta las inserciones anteriores.
    Insert(Vec<(usize, usize)>),
    /// Quitar la fila.
    Remove(usize),
    /// Mover la fila `from` a la posición `to` (índices de la lista nueva).
    Move { from: usize, to: usize },
    /// La lista cambió de otra forma (otra carpeta): reiniciar el modelo.
    Reset,
}

/// Compara las rutas viejas y nuevas.
pub fn rows_change(old: &[PathBuf], new: &[PathBuf]) -> RowsChange {
    if old == new {
        return RowsChange::None;
    }
    if old.len() == new.len() + 1 {
        return single_removal(old, new);
    }
    if old.len() == new.len() {
        return single_move(old, new);
    }
    if old.len() > new.len() {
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

/// `new` es `old` sin una fila.
fn single_removal(old: &[PathBuf], new: &[PathBuf]) -> RowsChange {
    let idx = old
        .iter()
        .zip(new)
        .position(|(o, n)| o != n)
        .unwrap_or(new.len());
    if old[idx + 1..] == new[idx..] {
        RowsChange::Remove(idx)
    } else {
        RowsChange::Reset
    }
}

/// `new` es `old` con una fila movida.
fn single_move(old: &[PathBuf], new: &[PathBuf]) -> RowsChange {
    let Some(first) = old.iter().zip(new).position(|(o, n)| o != n) else {
        return RowsChange::None;
    };
    let last = old
        .iter()
        .zip(new)
        .rposition(|(o, n)| o != n)
        .unwrap_or(first);
    if old[first] == new[last] && old[first + 1..=last] == new[first..last] {
        RowsChange::Move {
            from: first,
            to: last,
        }
    } else if old[last] == new[first] && old[first..last] == new[first + 1..=last] {
        RowsChange::Move {
            from: last,
            to: first,
        }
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
    fn single_removals_and_moves() {
        let old = paths(&["a", "b", "c", "d"]);
        assert_eq!(
            rows_change(&old, &paths(&["a", "c", "d"])),
            RowsChange::Remove(1)
        );
        assert_eq!(
            rows_change(&old, &paths(&["b", "c", "d"])),
            RowsChange::Remove(0)
        );
        assert_eq!(
            rows_change(&old, &paths(&["a", "b", "c"])),
            RowsChange::Remove(3)
        );
        assert_eq!(
            rows_change(&old, &paths(&["b", "c", "a", "d"])),
            RowsChange::Move { from: 0, to: 2 }
        );
        assert_eq!(
            rows_change(&old, &paths(&["d", "a", "b", "c"])),
            RowsChange::Move { from: 3, to: 0 }
        );
        assert_eq!(
            rows_change(&old, &paths(&["b", "a", "c", "d"])),
            RowsChange::Move { from: 0, to: 1 }
        );
        // Dos cambios a la vez: reiniciar.
        assert_eq!(
            rows_change(&old, &paths(&["b", "a", "d", "c"])),
            RowsChange::Reset
        );
        assert_eq!(
            rows_change(&old, &paths(&["x", "y", "z"])),
            RowsChange::Reset
        );
        assert_eq!(
            rows_change(&old, &paths(&["a", "x", "c", "d"])),
            RowsChange::Reset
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
