//! Orden natural de cadenas: `ep2` < `ep10`, sin distinguir mayúsculas.

use std::cmp::Ordering;
use std::path::Path;

/// Compara dos cadenas en orden natural.
///
/// Las secuencias de dígitos ASCII se comparan por su valor numérico (sin
/// límite de tamaño) y las letras sin distinguir mayúsculas. Los empates se
/// resuelven distinguiendo mayúsculas y, por último, byte a byte, de modo que
/// el orden es total y estable (`Equal` solo si `a == b`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    cmp_with(a, b, true)
        .then_with(|| cmp_with(a, b, false))
        .then_with(|| a.cmp(b))
}

/// Orden natural de rutas: primero por nombre de archivo, luego por ruta completa.
pub fn natural_path_cmp(a: &Path, b: &Path) -> Ordering {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    match (name(a), name(b)) {
        (Some(na), Some(nb)) => natural_cmp(&na, &nb),
        (na, nb) => na.is_some().cmp(&nb.is_some()),
    }
    .then_with(|| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()))
    .then_with(|| a.cmp(b))
}

fn cmp_with(a: &str, b: &str, fold_case: bool) -> Ordering {
    let (mut i, mut j) = (0, 0);
    loop {
        match (a[i..].chars().next(), b[j..].chars().next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let end_a = i + digit_run_len(&a[i..]);
                let end_b = j + digit_run_len(&b[j..]);
                match cmp_numbers(&a[i..end_a], &b[j..end_b]) {
                    Ordering::Equal => (i, j) = (end_a, end_b),
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                let ord = if fold_case {
                    fold(x).cmp(&fold(y))
                } else {
                    x.cmp(&y)
                };
                if ord != Ordering::Equal {
                    return ord;
                }
                i += x.len_utf8();
                j += y.len_utf8();
            }
        }
    }
}

fn digit_run_len(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

/// Compara dos secuencias de dígitos por valor (las de distinta longitud sin
/// ceros a la izquierda ya están ordenadas por longitud).
fn cmp_numbers(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut v: Vec<&str>) -> Vec<&str> {
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }

    #[test]
    fn numbers_by_value() {
        assert_eq!(natural_cmp("ep2", "ep10"), Ordering::Less);
        assert_eq!(natural_cmp("ep10", "ep2"), Ordering::Greater);
        assert_eq!(
            natural_cmp("a99999999999999999999999", "a100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn mixed_names_and_case() {
        let got = sorted(vec![
            "Episode 10.mkv",
            "episode 2.mkv",
            "Episode 1.mkv",
            "bonus.mkv",
            "EPISODE 02 extra.mkv",
            "Ápice.mkv",
            "a.mkv",
            "B.mkv",
        ]);
        assert_eq!(
            got,
            vec![
                "a.mkv",
                "B.mkv",
                "bonus.mkv",
                "Episode 1.mkv",
                "EPISODE 02 extra.mkv",
                "episode 2.mkv",
                "Episode 10.mkv",
                "Ápice.mkv",
            ]
        );
    }

    #[test]
    fn total_order_on_ties() {
        assert_eq!(natural_cmp("A1", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
    }

    #[test]
    fn paths_by_file_name() {
        assert_eq!(
            natural_path_cmp(Path::new("/z/ep2.mkv"), Path::new("/a/ep10.mkv")),
            Ordering::Less
        );
    }
}
