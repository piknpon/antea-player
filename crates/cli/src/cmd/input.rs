//! Órdenes de teclado de `play` (una por línea en stdin).

/// Orden interpretada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    PlayPause,
    /// Salto relativo en segundos.
    Seek(f64),
    Next,
    Prev,
    CycleAudio,
    CycleSub,
    Volume(i32),
    ToggleMute,
    Quit,
    Help,
}

/// Paso de `+`/`-` en segundos.
pub const SEEK_STEP: f64 = 10.0;

pub const HELP: &str = "órdenes: p pausa · +/- ±10 s · n/b siguiente/anterior · \
a/s pista audio/sub · v <0-100> volumen · m silencio · q salir";

/// Interpreta una línea; `Ok(None)` para líneas vacías.
pub fn parse(line: &str) -> Result<Option<Input>, String> {
    let line = line.trim();
    let (cmd, arg) = match line.split_once(char::is_whitespace) {
        Some((cmd, arg)) => (cmd, arg.trim()),
        None => (line, ""),
    };
    let input = match (cmd, arg) {
        ("", _) => return Ok(None),
        ("p", "") => Input::PlayPause,
        ("+", "") => Input::Seek(SEEK_STEP),
        ("-", "") => Input::Seek(-SEEK_STEP),
        ("n", "") => Input::Next,
        ("b", "") => Input::Prev,
        ("a", "") => Input::CycleAudio,
        ("s", "") => Input::CycleSub,
        ("m", "") => Input::ToggleMute,
        ("q", "") => Input::Quit,
        ("h" | "?", "") => Input::Help,
        ("v", value) => match value.parse::<i32>() {
            Ok(v) if (0..=100).contains(&v) => Input::Volume(v),
            _ => return Err(format!("volumen no válido: {value:?} (0-100)")),
        },
        _ => return Err(format!("orden desconocida: {line:?} ({HELP})")),
    };
    Ok(Some(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_command() {
        let ok = [
            ("p", Input::PlayPause),
            ("+", Input::Seek(10.0)),
            (" - ", Input::Seek(-10.0)),
            ("n", Input::Next),
            ("b", Input::Prev),
            ("a", Input::CycleAudio),
            ("s", Input::CycleSub),
            ("v 30", Input::Volume(30)),
            ("v   0", Input::Volume(0)),
            ("m", Input::ToggleMute),
            ("q", Input::Quit),
            ("?", Input::Help),
        ];
        for (line, expected) in ok {
            assert_eq!(parse(line), Ok(Some(expected)), "{line:?}");
        }
        assert_eq!(parse("   "), Ok(None));
        for bad in ["v", "v 101", "v -1", "v x", "pp", "p 3", "x"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
