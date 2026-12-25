//! Composition root: ensambla core + mpv-backend + storage sin GUI.

use std::path::PathBuf;
use std::sync::Arc;

use antea_core::config::Config;
use antea_core::ports::{ConfigStore, MediaLibraryStore, NoResolver, PlaybackEngine};
use antea_core::reload::spawn_hot_reload;
use antea_core::service::{PlayerService, Ports};
use antea_mpv_backend::{EngineMode, MpvEngine};
use antea_storage::watch::DEBOUNCE;
use antea_storage::{AppPaths, FsMediaLibrary, FsPlaylistStore, FsWatcher, TomlConfigStore};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::exit::{CliError, CliResult, Code};

/// Opciones globales de la línea de órdenes.
#[derive(Debug, Clone, Default)]
pub struct Globals {
    /// `--config`: archivo `config.toml` o directorio que lo contiene.
    pub config: Option<PathBuf>,
    /// `--no-resume`.
    pub no_resume: bool,
    /// `--headless`.
    pub headless: bool,
}

/// Aplica las opciones de la línea de órdenes sobre la config del archivo.
struct CliConfig {
    store: Arc<TomlConfigStore>,
    no_resume: bool,
}

impl ConfigStore for CliConfig {
    fn current(&self) -> Config {
        let mut config = self.store.current();
        if self.no_resume {
            config.resume.enabled = false;
        }
        config
    }

    /// Recargas del archivo (para la recarga en caliente de opciones de mpv).
    fn watch(&self) -> watch::Receiver<Config> {
        self.store.watch()
    }
}

/// Componentes en marcha.
pub struct App {
    pub engine: Arc<MpvEngine>,
    pub service: PlayerService,
    _watcher: Option<FsWatcher>,
    cancel: CancellationToken,
}

impl App {
    /// Ensambla todo; debe llamarse dentro del runtime de `tokio`.
    pub fn build(globals: &Globals) -> CliResult<Self> {
        let mut paths = AppPaths::from_env()?;
        if let Some(path) = &globals.config {
            paths = if path.is_dir() {
                paths.with_config_dir(path)
            } else {
                paths.with_config_file(path)
            };
        }
        tracing::debug!(?paths, "rutas de la aplicación");
        let store = Arc::new(TomlConfigStore::load(&paths)?);
        let config = Arc::new(CliConfig {
            store: Arc::clone(&store),
            no_resume: globals.no_resume,
        });
        let mode = if globals.headless {
            EngineMode::Headless
        } else {
            EngineMode::Window
        };
        let engine = Arc::new(
            MpvEngine::new(&config.current(), mode)
                .map_err(|e| CliError::new(Code::Engine, e.to_string()))?,
        );
        let library: Arc<dyn MediaLibraryStore> = Arc::new(FsMediaLibrary::new(&paths));
        let service = PlayerService::new(
            Ports {
                engine: engine.clone(),
                library,
                config: config.clone(),
                resolver: Arc::new(NoResolver),
                playlists: Arc::new(FsPlaylistStore::new(&paths.playlists_dir)),
            },
            tokio::runtime::Handle::current(),
        );

        let cancel = CancellationToken::new();
        let watcher = match FsWatcher::spawn(Arc::clone(&store), DEBOUNCE, cancel.child_token()) {
            Ok((watcher, subtitles)) => {
                let engine: Arc<dyn PlaybackEngine> = engine.clone();
                spawn_hot_reload(engine, store.watch(), subtitles, cancel.child_token());
                Some(watcher)
            }
            Err(err) => {
                tracing::warn!(%err, "sin recarga en caliente de la configuración");
                None
            }
        };
        Ok(Self {
            engine,
            service,
            _watcher: watcher,
            cancel,
        })
    }

    /// Guarda el *resume* pendiente y detiene las tareas en segundo plano.
    pub async fn shutdown(self) {
        self.service.shutdown().await;
        self.cancel.cancel();
    }
}
