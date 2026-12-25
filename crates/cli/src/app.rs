//! Composition root: ensambla core + mpv-backend + storage sin GUI.

use std::path::PathBuf;
use std::sync::Arc;

use antea_core::config::Config;
use antea_core::ports::{ConfigStore, MediaLibraryStore, PlaybackEngine};
use antea_core::reload::spawn_hot_reload;
use antea_core::service::{PlayerService, Ports};
use antea_mpv_backend::{EngineMode, MpvEngine};
use antea_storage::watch::DEBOUNCE;
use antea_storage::{AppPaths, FsMediaLibrary, FsPlaylistStore, FsWatcher, TomlConfigStore};
use antea_ytdl::YtDlpResolver;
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

/// Rutas y configuración, comunes a todos los subcomandos.
fn load_config(globals: &Globals) -> CliResult<(AppPaths, Arc<TomlConfigStore>)> {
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
    Ok((paths, store))
}

/// Lo que necesitan los subcomandos que no reproducen (`playlist`,
/// `resolve`): sin motor de mpv.
pub struct Library {
    pub playlists: FsPlaylistStore,
    pub resolver: YtDlpResolver,
}

impl Library {
    pub fn build(globals: &Globals) -> CliResult<Self> {
        let (paths, store) = load_config(globals)?;
        Ok(Self {
            playlists: FsPlaylistStore::new(&paths.playlists_dir),
            resolver: YtDlpResolver::new(&store.current().ytdl),
        })
    }
}

/// Componentes en marcha.
pub struct App {
    pub engine: Arc<MpvEngine>,
    pub service: PlayerService,
    pub resolver: Arc<YtDlpResolver>,
    _watcher: Option<FsWatcher>,
    cancel: CancellationToken,
}

impl App {
    /// Ensambla todo; debe llamarse dentro del runtime de `tokio`.
    pub fn build(globals: &Globals) -> CliResult<Self> {
        let (paths, store) = load_config(globals)?;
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
        let resolver = Arc::new(YtDlpResolver::new(&config.current().ytdl));
        let service = PlayerService::new(
            Ports {
                engine: engine.clone(),
                library,
                config: config.clone(),
                resolver: resolver.clone(),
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
            resolver,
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
