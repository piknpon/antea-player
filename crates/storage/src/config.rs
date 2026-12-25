//! `TomlConfigStore`: `config.toml` con valores por defecto y validación.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use antea_core::config::{canonical_key, Config};
use antea_core::ports::ConfigStore;
use tokio::sync::watch;

use crate::{AppPaths, Error, Result};

/// Configuración leída de un archivo TOML y publicada en un `watch`.
#[derive(Debug)]
pub struct TomlConfigStore {
    path: PathBuf,
    tx: watch::Sender<Config>,
}

impl TomlConfigStore {
    /// Carga `paths.config_file`; si no existe usa `Config::default()`.
    pub fn load(paths: &AppPaths) -> Result<Self> {
        Self::load_file(&paths.config_file)
    }

    /// Carga un archivo concreto; si no existe usa `Config::default()`.
    pub fn load_file(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let config = read_config(&path)?;
        Ok(Self {
            path,
            tx: watch::Sender::new(config),
        })
    }

    /// Ruta del archivo.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Vuelve a leer el archivo. Publica la nueva configuración solo si
    /// cambió (`Ok(true)`). Si es inválida devuelve el error y **conserva** la
    /// anterior.
    pub fn reload(&self) -> Result<bool> {
        Ok(self.publish(self.read()?))
    }

    /// Lee y valida el archivo sin publicar nada.
    pub fn read(&self) -> Result<Config> {
        read_config(&self.path)
    }

    /// Publica `config` si difiere de la vigente; devuelve si cambió.
    pub fn publish(&self, config: Config) -> bool {
        self.tx.send_if_modified(|current| {
            if *current == config {
                false
            } else {
                *current = config;
                true
            }
        })
    }
}

impl ConfigStore for TomlConfigStore {
    fn current(&self) -> Config {
        self.tx.borrow().clone()
    }

    fn watch(&self) -> watch::Receiver<Config> {
        self.tx.subscribe()
    }
}

fn read_config(path: &Path) -> Result<Config> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_config(&text, path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            tracing::debug!(path = %path.display(), "sin config.toml; valores por defecto");
            Ok(Config::default())
        }
        Err(source) => Err(Error::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Interpreta y valida el contenido de un `config.toml`. Los errores de
/// sintaxis incluyen línea y columna.
pub fn parse_config(text: &str, path: &Path) -> Result<Config> {
    let parse_error = |message: String| Error::Parse {
        path: path.to_path_buf(),
        message,
    };
    let mut config: Config = toml::from_str(text).map_err(|err| {
        let message = match err.span() {
            Some(span) => {
                let (line, column) = line_col(text, span.start);
                format!("línea {line}, columna {column}: {}", err.message())
            }
            None => err.message().to_owned(),
        };
        parse_error(message)
    })?;
    config.keybindings = canonical_keybindings(&config).map_err(parse_error)?;
    if config.cache.preview_max_bytes == 0 {
        return Err(parse_error("cache.preview_max_bytes debe ser > 0".into()));
    }
    if config.resume.save_interval_secs == 0 {
        return Err(parse_error("resume.save_interval_secs debe ser > 0".into()));
    }
    config
        .validate()
        .map_err(|err| parse_error(err.to_string()))?;
    Ok(config)
}

/// Atajos con teclas válidas, normalizadas y sin duplicados (p. ej. `a` y
/// `A` son la misma tecla).
fn canonical_keybindings(
    config: &Config,
) -> std::result::Result<BTreeMap<String, antea_core::config::Action>, String> {
    let mut out = BTreeMap::new();
    for (key, action) in &config.keybindings {
        let canonical = canonical_key(key)
            .ok_or_else(|| format!("atajo no válido en [keybindings]: {key:?}"))?;
        if out.insert(canonical.clone(), *action).is_some() {
            return Err(format!(
                "atajo duplicado en [keybindings]: {key:?} (equivale a {canonical:?})"
            ));
        }
    }
    Ok(out)
}

fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

#[cfg(test)]
mod tests {
    use antea_core::config::Action;

    use super::*;

    const EXAMPLE: &str = include_str!("../../../docs/config.example.toml");

    #[test]
    fn missing_file_is_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlConfigStore::load(&AppPaths::under(dir.path())).unwrap();
        assert_eq!(store.current(), Config::default());
    }

    #[test]
    fn valid_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "active_profile = \"hq\"\n[profiles.hq]\nscale = \"ewa_lanczos\"\n\
             [keybindings]\n\"ctrl+o\" = \"quit\"\n[resume]\nenabled = false\n",
        )
        .unwrap();
        let config = TomlConfigStore::load_file(&path).unwrap().current();
        assert_eq!(config.effective_mpv_options()["scale"], "ewa_lanczos");
        assert_eq!(config.keybindings.get("Ctrl+O"), Some(&Action::Quit));
        assert!(!config.resume.enabled);
    }

    #[test]
    fn syntax_error_reports_line_and_column() {
        let err = parse_config(
            "[resume]\nenabled = true\nmax_ratio = = 3\n",
            Path::new("c.toml"),
        )
        .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("línea 3"), "{text}");
        assert!(text.contains("c.toml"), "{text}");
    }

    #[test]
    fn semantic_errors() {
        let cases = [
            ("active_profile = \"nope\"", "nope"),
            ("[keybindings]\n\"Hyper+x\" = \"quit\"", "Hyper+x"),
            (
                "[keybindings]\n\"a\" = \"quit\"\n\"A\" = \"play-pause\"",
                "duplicado",
            ),
            ("[cache]\npreview_max_bytes = 0", "preview_max_bytes"),
            ("[resume]\nmax_ratio = 1.5", "max_ratio"),
            ("[keybindings]\n\"x\" = \"volar\"", "línea"),
        ];
        for (text, needle) in cases {
            let err = parse_config(text, Path::new("c.toml"))
                .unwrap_err()
                .to_string();
            assert!(err.contains(needle), "{text:?} → {err}");
        }
    }

    #[test]
    fn reload_keeps_previous_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[resume]\nsave_interval_secs = 7\n").unwrap();
        let store = TomlConfigStore::load_file(&path).unwrap();
        let mut rx = store.watch();
        assert!(!store.reload().unwrap(), "sin cambios no publica");
        assert!(!rx.has_changed().unwrap());

        std::fs::write(&path, "[resume\nroto").unwrap();
        assert!(store.reload().is_err());
        assert_eq!(store.current().resume.save_interval_secs, 7);
        assert!(!rx.has_changed().unwrap());

        std::fs::write(&path, "[resume]\nsave_interval_secs = 9\n").unwrap();
        assert!(store.reload().unwrap());
        assert_eq!(rx.borrow_and_update().resume.save_interval_secs, 9);
    }

    #[test]
    fn example_config_parses() {
        let config = parse_config(EXAMPLE, Path::new("config.example.toml")).unwrap();
        let defaults = Config::default();
        assert_eq!(config.resume, defaults.resume);
        assert_eq!(config.cache, defaults.cache);
        assert_eq!(config.ytdl, defaults.ytdl);
        assert_eq!(
            config.keybindings,
            canonical_keybindings(&defaults).unwrap()
        );
        assert!(config.profiles.contains_key("calidad"));
    }
}
