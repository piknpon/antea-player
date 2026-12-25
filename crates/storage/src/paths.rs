//! Rutas de la aplicación según XDG Base Directory.
//!
//! Resolver rutas **no** crea directorios: se crean perezosamente con
//! [`ensure_parent_dir`] la primera vez que se escribe un archivo.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Nombre del subdirectorio de la aplicación.
pub const APP_DIR: &str = "antea-player";
/// Variable que sustituye el directorio de configuración.
pub const CONFIG_DIR_ENV: &str = "ANTEA_CONFIG_DIR";
/// Paleta de antea-colors, relativa a `$XDG_CACHE_HOME`.
pub const PALETTE_FILE: &str = "antea/colors/current.json";

/// Ubicaciones de los archivos de antea-player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// `config.toml`.
    pub config_file: PathBuf,
    /// Directorio de estado (`$XDG_STATE_HOME/antea-player`).
    pub state_dir: PathBuf,
    /// Puntos de reproducción (`<state_dir>/resume.toml`).
    pub resume_file: PathBuf,
    /// Preferencias de sesión: volumen y silencio (`<state_dir>/session.toml`).
    pub session_file: PathBuf,
    /// Caché desechable (`$XDG_CACHE_HOME/antea-player`), p. ej. previews.
    pub cache_dir: PathBuf,
    /// Paleta del escritorio Antea (`$XDG_CACHE_HOME/antea/colors/current.json`,
    /// la escribe antea-colors). Puede no existir.
    pub palette_file: PathBuf,
    /// Datos del usuario (`$XDG_DATA_HOME/antea-player`).
    pub data_dir: PathBuf,
    /// Biblioteca de playlists `.m3u8` (`<data_dir>/playlists`).
    pub playlists_dir: PathBuf,
}

impl AppPaths {
    /// Rutas a partir de las variables de entorno del proceso.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    /// Rutas a partir de una función de consulta de variables (testeable).
    ///
    /// - `$ANTEA_CONFIG_DIR` → directorio de configuración.
    /// - `$XDG_CONFIG_HOME`, `$XDG_STATE_HOME`, `$XDG_CACHE_HOME`,
    ///   `$XDG_DATA_HOME` (solo si son absolutas, como exige la especificación XDG).
    /// - Si no, `~/.config`, `~/.local/state`, `~/.cache`, `~/.local/share`.
    pub fn from_lookup(get: impl Fn(&str) -> Option<OsString>) -> Result<Self> {
        let absolute = |name: &str| get(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let home = || absolute("HOME").ok_or(Error::NoDir("HOME"));
        let config_dir = match absolute(CONFIG_DIR_ENV) {
            Some(dir) => dir,
            None => absolute("XDG_CONFIG_HOME")
                .map_or_else(|| home().map(|h| h.join(".config")), Ok)?
                .join(APP_DIR),
        };
        let state_dir = absolute("XDG_STATE_HOME")
            .map_or_else(|| home().map(|h| h.join(".local/state")), Ok)?
            .join(APP_DIR);
        let cache_dir = absolute("XDG_CACHE_HOME")
            .map_or_else(|| home().map(|h| h.join(".cache")), Ok)?
            .join(APP_DIR);
        let data_dir = absolute("XDG_DATA_HOME")
            .map_or_else(|| home().map(|h| h.join(".local/share")), Ok)?
            .join(APP_DIR);
        Ok(Self::from_dirs(&config_dir, state_dir, cache_dir, data_dir))
    }

    /// Todo bajo una raíz (`<root>/config`, `<root>/state`, `<root>/cache`,
    /// `<root>/data`).
    pub fn under(root: &Path) -> Self {
        Self::from_dirs(
            &root.join("config"),
            root.join("state"),
            root.join("cache"),
            root.join("data"),
        )
    }

    /// Sustituye el directorio de configuración (p. ej. `--config <DIR>`).
    pub fn with_config_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config_file = dir.into().join("config.toml");
        self
    }

    /// Sustituye el archivo de configuración (p. ej. `--config <ARCHIVO>`).
    pub fn with_config_file(mut self, file: impl Into<PathBuf>) -> Self {
        self.config_file = file.into();
        self
    }

    /// Directorio que contiene `config.toml`.
    pub fn config_dir(&self) -> &Path {
        self.config_file.parent().unwrap_or(Path::new("."))
    }

    fn from_dirs(
        config_dir: &Path,
        state_dir: PathBuf,
        cache_dir: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            config_file: config_dir.join("config.toml"),
            resume_file: state_dir.join("resume.toml"),
            session_file: state_dir.join("session.toml"),
            palette_file: cache_dir
                .parent()
                .unwrap_or(Path::new("."))
                .join(PALETTE_FILE),
            state_dir,
            cache_dir,
            playlists_dir: data_dir.join("playlists"),
            data_dir,
        }
    }
}

/// Crea (si falta) el directorio padre de `path`.
pub async fn ensure_parent_dir(path: &Path) -> Result<()> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|source| Error::Io {
            path: parent.to_path_buf(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn fallbacks_under_home() {
        let paths = AppPaths::from_lookup(lookup(&[("HOME", "/home/u")])).unwrap();
        assert_eq!(
            paths.config_file,
            Path::new("/home/u/.config/antea-player/config.toml")
        );
        assert_eq!(
            paths.state_dir,
            Path::new("/home/u/.local/state/antea-player")
        );
        assert_eq!(
            paths.resume_file,
            Path::new("/home/u/.local/state/antea-player/resume.toml")
        );
        assert_eq!(paths.cache_dir, Path::new("/home/u/.cache/antea-player"));
        assert_eq!(
            paths.playlists_dir,
            Path::new("/home/u/.local/share/antea-player/playlists")
        );
    }

    #[test]
    fn xdg_variables_win() {
        let paths = AppPaths::from_lookup(lookup(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            ("XDG_STATE_HOME", "/xdg/state"),
            ("XDG_CACHE_HOME", "/xdg/cache"),
            ("XDG_DATA_HOME", "/xdg/data"),
        ]))
        .unwrap();
        assert_eq!(paths.data_dir, Path::new("/xdg/data/antea-player"));
        assert_eq!(
            paths.playlists_dir,
            Path::new("/xdg/data/antea-player/playlists")
        );
        assert_eq!(
            paths.config_file,
            Path::new("/xdg/config/antea-player/config.toml")
        );
        assert_eq!(paths.state_dir, Path::new("/xdg/state/antea-player"));
        assert_eq!(paths.cache_dir, Path::new("/xdg/cache/antea-player"));
        assert_eq!(
            paths.palette_file,
            Path::new("/xdg/cache/antea/colors/current.json")
        );
    }

    #[test]
    fn relative_xdg_values_are_ignored() {
        let paths = AppPaths::from_lookup(lookup(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "relative/config"),
        ]))
        .unwrap();
        assert_eq!(
            paths.config_file,
            Path::new("/home/u/.config/antea-player/config.toml")
        );
    }

    #[test]
    fn config_dir_override() {
        let paths = AppPaths::from_lookup(lookup(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            (CONFIG_DIR_ENV, "/tmp/antea-test"),
        ]))
        .unwrap();
        assert_eq!(paths.config_file, Path::new("/tmp/antea-test/config.toml"));
        assert_eq!(paths.config_dir(), Path::new("/tmp/antea-test"));
        let paths = paths.with_config_file("/etc/antea.toml");
        assert_eq!(paths.config_file, Path::new("/etc/antea.toml"));
    }

    #[test]
    fn missing_home_is_an_error_unless_everything_is_set() {
        assert!(matches!(
            AppPaths::from_lookup(lookup(&[])),
            Err(Error::NoDir("HOME"))
        ));
        assert!(AppPaths::from_lookup(lookup(&[
            (CONFIG_DIR_ENV, "/c"),
            ("XDG_STATE_HOME", "/s"),
            ("XDG_CACHE_HOME", "/k"),
            ("XDG_DATA_HOME", "/d"),
        ]))
        .is_ok());
    }

    #[test]
    fn real_environment_resolves() {
        // Con las variables reales del proceso (HOME siempre existe en CI y local).
        let paths = AppPaths::from_env().unwrap();
        assert!(paths.config_file.ends_with("config.toml"));
    }

    #[tokio::test]
    async fn resolving_creates_nothing_until_first_write() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::under(root.path());
        assert!(!paths.state_dir.exists());
        assert!(!paths.config_dir().exists());
        ensure_parent_dir(&paths.resume_file).await.unwrap();
        assert!(paths.state_dir.is_dir());
        assert!(!paths.cache_dir.exists());
        assert!(!paths.data_dir.exists());
    }
}
