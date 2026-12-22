//! Paleta del escritorio Antea: lee y vigila el `current.json` de antea-colors.
//!
//! El archivo tiene un objeto `"colors"` con roles (`bg`, `surface`,
//! `surface_high`, `fg`, `fg_muted`, `primary`, …) → `#rrggbb`. Solo se
//! conservan los valores con forma de color; si el archivo falta o no es
//! válido la paleta queda vacía y la UI usa sus valores por defecto. Se vigila
//! el directorio con `notify` (antea-colors reemplaza el archivo con `rename`)
//! y se publica en un `watch` solo cuando la paleta cambia.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

/// Rol → color (`#rrggbb` o `#rrggbbaa`).
pub type Palette = BTreeMap<String, String>;

/// Capacidad del puente `notify` → `tokio` (basta con saber que hubo cambios).
const RAW_CAPACITY: usize = 8;

#[derive(Deserialize)]
struct PaletteFile {
    #[serde(default)]
    colors: BTreeMap<String, serde_json::Value>,
}

/// Interpreta un `current.json`: roles cuyo valor es un color hexadecimal.
pub fn parse_palette(text: &str) -> std::result::Result<Palette, String> {
    let file: PaletteFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(file
        .colors
        .into_iter()
        .filter_map(|(role, value)| match value {
            serde_json::Value::String(color) if is_hex_color(&color) => Some((role, color)),
            _ => None,
        })
        .collect())
}

fn is_hex_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Lee la paleta; vacía si el archivo falta o no es válido.
pub async fn load_palette(path: &Path) -> Palette {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => parse_palette(&text).unwrap_or_else(|message| {
            tracing::warn!(path = %path.display(), %message, "paleta no válida; se usan los colores por defecto");
            Palette::new()
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Palette::new(),
        Err(err) => {
            tracing::warn!(path = %path.display(), %err, "no se pudo leer la paleta");
            Palette::new()
        }
    }
}

/// Vigilante de la paleta. Al soltarse deja de vigilar y detiene su tarea.
pub struct PaletteWatcher {
    _watcher: Option<RecommendedWatcher>,
    cancel: CancellationToken,
}

impl PaletteWatcher {
    /// Lee la paleta, la publica y la vuelve a leer `debounce` después de cada
    /// cambio del archivo. Si su directorio no existe solo se lee una vez.
    /// Requiere un runtime de tokio en el hilo actual.
    pub fn spawn(
        path: PathBuf,
        debounce: Duration,
        cancel: CancellationToken,
    ) -> Result<(Self, watch::Receiver<Palette>)> {
        let (tx, rx) = watch::channel(Palette::new());
        let (raw_tx, mut raw_rx) = mpsc::channel::<()>(RAW_CAPACITY);
        let watcher = match path.parent().filter(|dir| dir.is_dir()) {
            Some(dir) => {
                let file = path.clone();
                let mut watcher =
                    notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                        if let Ok(event) = res {
                            if event.paths.iter().any(|p| p == &file) {
                                // Lleno = ya hay una relectura pendiente.
                                let _ = raw_tx.try_send(());
                            }
                        }
                    })
                    .map_err(watch_error)?;
                watcher
                    .watch(dir, RecursiveMode::NonRecursive)
                    .map_err(watch_error)?;
                Some(watcher)
            }
            None => {
                tracing::debug!(path = %path.display(), "sin directorio de antea-colors; paleta por defecto");
                None
            }
        };
        let task_cancel = cancel.clone();
        tokio::spawn(async move {
            publish(&tx, load_palette(&path).await);
            loop {
                tokio::select! {
                    () = task_cancel.cancelled() => break,
                    event = raw_rx.recv() => {
                        if event.is_none() {
                            break;
                        }
                        tokio::time::sleep(debounce).await;
                        while raw_rx.try_recv().is_ok() {}
                        publish(&tx, load_palette(&path).await);
                    }
                }
            }
        });
        Ok((
            Self {
                _watcher: watcher,
                cancel,
            },
            rx,
        ))
    }
}

impl Drop for PaletteWatcher {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn publish(tx: &watch::Sender<Palette>, palette: Palette) {
    tx.send_if_modified(|current| {
        if *current == palette {
            false
        } else {
            tracing::info!(roles = palette.len(), "paleta de Antea cargada");
            *current = palette;
            true
        }
    });
}

fn watch_error(err: notify::Error) -> Error {
    Error::Io {
        path: PathBuf::new(),
        source: std::io::Error::other(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_hex_colors() {
        let text = r##"{
            "mode": "dark",
            "colors": {
                "bg": "#0d0d0d",
                "primary": "#7AA2F7",
                "veil": "#00000080",
                "fg": "white",
                "outline": "#12345",
                "count": 3
            }
        }"##;
        let palette = parse_palette(text).unwrap();
        assert_eq!(
            palette.keys().map(String::as_str).collect::<Vec<_>>(),
            ["bg", "primary", "veil"]
        );
        assert!(parse_palette("{}").unwrap().is_empty());
        assert!(parse_palette("no es json").is_err());
    }

    #[tokio::test]
    async fn missing_or_invalid_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_palette(&dir.path().join("nada.json")).await.is_empty());
        let bad = dir.path().join("current.json");
        std::fs::write(&bad, "{").unwrap();
        assert!(load_palette(&bad).await.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reloads_when_the_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("current.json");
        std::fs::write(&path, r##"{"colors":{"bg":"#000000"}}"##).unwrap();
        let cancel = CancellationToken::new();
        let (_watcher, mut rx) =
            PaletteWatcher::spawn(path.clone(), Duration::from_millis(50), cancel.clone()).unwrap();
        let wait = |rx: &mut watch::Receiver<Palette>, color: &'static str| {
            let mut rx = rx.clone();
            async move {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    rx.wait_for(|p| p.get("bg").map(String::as_str) == Some(color)),
                )
                .await
                .expect("la paleta no cambió")
                .unwrap();
            }
        };
        wait(&mut rx, "#000000").await;
        // Como antea-colors: escribir aparte y renombrar.
        let tmp = dir.path().join("current.json.tmp");
        std::fs::write(&tmp, r##"{"colors":{"bg":"#101010"}}"##).unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        wait(&mut rx, "#101010").await;
        rx.borrow_and_update();
        cancel.cancel();
    }

    #[tokio::test]
    async fn no_directory_reads_once() {
        let dir = tempfile::tempdir().unwrap();
        let (_watcher, rx) = PaletteWatcher::spawn(
            dir.path().join("no/existe/current.json"),
            Duration::from_millis(10),
            CancellationToken::new(),
        )
        .unwrap();
        tokio::task::yield_now().await;
        assert!(rx.borrow().is_empty());
    }
}
