//! Composition root de la GUI: MpvEngine (modo Gui) + stores + PlayerService.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use antea_core::config::Config;
use antea_core::model::TrackInfo;
use antea_core::ports::{ConfigStore, MediaLibraryStore, PlaybackEngine};
use antea_core::reload::spawn_hot_reload;
use antea_core::service::{PlayerService, Ports, ServiceStreams};
use antea_mpv_backend::{EngineMode, MpvEngine};
use antea_storage::watch::DEBOUNCE;
use antea_storage::{
    AppPaths, FsMediaLibrary, FsPlaylistStore, FsWatcher, Palette, PaletteWatcher, TomlConfigStore,
};
use antea_ytdl::YtDlpResolver;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::intent::{self, UiIntent, INTENT_CAPACITY};
use crate::video;

/// Argumentos de `antea-player [--config PATH] [--no-resume] [ARCHIVO | PLAYLIST | URL]...`.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub config: Option<PathBuf>,
    pub no_resume: bool,
    /// Con varios, la lista son solo ellos.
    pub files: Vec<PathBuf>,
    /// Texto que imprimir y salir con éxito (`--help`, `--version`).
    pub info: Option<String>,
}

impl Args {
    /// Los nombres de archivo no siempre son UTF-8; las opciones, sí.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str().unwrap_or_default() {
                // Lo que sigue son archivos, aunque empiecen por `-`.
                "--" => {
                    out.files.extend(args.map(PathBuf::from));
                    return Ok(out);
                }
                "--no-resume" => out.no_resume = true,
                "--config" => {
                    out.config = Some(args.next().ok_or("--config requiere una ruta")?.into());
                }
                "-h" | "--help" => {
                    out.info = Some(USAGE.into());
                    return Ok(out);
                }
                "-V" | "--version" => {
                    out.info = Some(format!("antea-player {}", env!("CARGO_PKG_VERSION")));
                    return Ok(out);
                }
                flag if flag.starts_with("--") => {
                    return Err(format!("opción desconocida: {flag}\n{USAGE}"));
                }
                _ => out.files.push(arg.into()),
            }
        }
        Ok(out)
    }
}

pub const USAGE: &str =
    "uso: antea-player [--config RUTA] [--no-resume] [--version] [ARCHIVO | PLAYLIST.m3u8 | URL]...";

/// `--no-resume` aplicado sobre la config del archivo.
struct GuiConfig {
    store: Arc<TomlConfigStore>,
    no_resume: bool,
}

impl ConfigStore for GuiConfig {
    fn current(&self) -> Config {
        let mut config = self.store.current();
        if self.no_resume {
            config.resume.enabled = false;
        }
        config
    }

    fn watch(&self) -> watch::Receiver<Config> {
        self.store.watch()
    }
}

/// Lo que los objetos QML necesitan del núcleo.
pub struct GuiContext {
    pub intents: mpsc::Sender<UiIntent>,
    pub service: PlayerService,
    pub config: Arc<TomlConfigStore>,
    pub runtime: Handle,
    pub cancel: CancellationToken,
    /// Pistas actuales (las publica el puente de eventos; las leen los `TrackListModel`).
    pub tracks: watch::Sender<Vec<TrackInfo>>,
    /// Directorio de cachés desechables (miniaturas).
    pub cache_dir: PathBuf,
    /// Tope en bytes de la caché de miniaturas.
    pub preview_max_bytes: usize,
    /// Paleta de antea-colors (la lee `PaletteSource`).
    pub palette: watch::Receiver<Palette>,
    streams: Mutex<Option<ServiceStreams>>,
}

impl GuiContext {
    /// Flujos del servicio (los toma una sola vez el `PlayerController`).
    pub fn take_streams(&self) -> Option<ServiceStreams> {
        self.streams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

static CONTEXT: OnceLock<GuiContext> = OnceLock::new();

/// Contexto global de la GUI (existe antes de cargar el QML).
pub fn context() -> Option<&'static GuiContext> {
    CONTEXT.get()
}

/// Componentes en marcha (los conserva `main` hasta salir).
pub struct GuiApp {
    /// Mantiene vivo el motor hasta el final de `main`.
    _engine: Arc<MpvEngine>,
    _watcher: Option<Arc<FsWatcher>>,
    _palette: Option<PaletteWatcher>,
}

impl GuiApp {
    /// Ensambla el núcleo y publica el [`GuiContext`]. Llamar una vez, desde
    /// el hilo principal antes de crear la app de Qt.
    pub fn build(args: &Args, runtime: Handle) -> Result<Self, String> {
        let _enter = runtime.enter();
        let mut paths = AppPaths::from_env().map_err(|e| e.to_string())?;
        if let Some(path) = &args.config {
            paths = if path.is_dir() {
                paths.with_config_dir(path)
            } else {
                paths.with_config_file(path)
            };
        }
        let store = Arc::new(TomlConfigStore::load(&paths).map_err(|e| e.to_string())?);
        let config = Arc::new(GuiConfig {
            store: Arc::clone(&store),
            no_resume: args.no_resume,
        });
        let engine = Arc::new(
            MpvEngine::new(&config.current(), EngineMode::Gui).map_err(|e| e.to_string())?,
        );
        video::set_engine(Arc::clone(&engine));
        let library: Arc<dyn MediaLibraryStore> = Arc::new(FsMediaLibrary::new(&paths));
        let resolver = Arc::new(YtDlpResolver::new(&config.current().ytdl));
        let service = PlayerService::new(
            Ports {
                engine: engine.clone(),
                library,
                config,
                resolver,
                playlists: Arc::new(FsPlaylistStore::new(&paths.playlists_dir)),
            },
            runtime.clone(),
        );
        let streams = service.start().map_err(|e| e.to_string())?;

        let cancel = CancellationToken::new();
        let watcher = match FsWatcher::spawn(Arc::clone(&store), DEBOUNCE, cancel.child_token()) {
            Ok((watcher, subtitles)) => {
                let engine: Arc<dyn PlaybackEngine> = engine.clone();
                spawn_hot_reload(engine, store.watch(), subtitles, cancel.child_token());
                Some(Arc::new(watcher))
            }
            Err(err) => {
                tracing::warn!(%err, "sin recarga en caliente de la configuración");
                None
            }
        };

        let (palette_watcher, palette) =
            match PaletteWatcher::spawn(paths.palette_file.clone(), DEBOUNCE, cancel.child_token())
            {
                Ok((watcher, palette)) => (Some(watcher), palette),
                Err(err) => {
                    tracing::warn!(%err, "sin paleta de Antea; colores por defecto");
                    (None, watch::channel(Palette::new()).1)
                }
            };

        let (intents, rx) = mpsc::channel(INTENT_CAPACITY);
        runtime.spawn(intent::run(
            service.clone(),
            rx,
            watcher.clone(),
            cancel.child_token(),
        ));

        // vo=libmpv necesita el contexto de render antes del primer `Load`.
        if !args.files.is_empty() {
            let files = args.files.clone();
            let tx = intents.clone();
            let mut ready = video::render_ready();
            runtime.spawn(async move {
                if ready.wait_for(|ready| *ready).await.is_ok() {
                    intent::try_send(&tx, UiIntent::Open(files));
                }
            });
        }

        let preview_max_bytes =
            usize::try_from(store.current().cache.preview_max_bytes).unwrap_or(usize::MAX);
        let context = GuiContext {
            intents,
            service,
            config: store,
            runtime,
            cancel,
            streams: Mutex::new(Some(streams)),
            tracks: watch::Sender::new(Vec::new()),
            cache_dir: paths.cache_dir.clone(),
            preview_max_bytes,
            palette,
        };
        if CONTEXT.set(context).is_err() {
            return Err("la GUI ya estaba inicializada".into());
        }
        Ok(Self {
            _engine: engine,
            _watcher: watcher,
            _palette: palette_watcher,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt;

    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn arguments() {
        let v = parse(&["--version"]).unwrap();
        assert_eq!(
            v.info.as_deref(),
            Some(concat!("antea-player ", env!("CARGO_PKG_VERSION")))
        );
        assert!(parse(&["--help"])
            .unwrap()
            .info
            .unwrap()
            .starts_with("uso:"));
        let a = parse(&["--no-resume", "video.mkv"]).unwrap();
        assert!(a.no_resume);
        assert_eq!(a.files, [PathBuf::from("video.mkv")]);
        let a = parse(&["--config", "/c.toml"]).unwrap();
        assert_eq!(a.config, Some(PathBuf::from("/c.toml")));
        assert!(parse(&["--volar"]).is_err());
        assert!(parse(&["--config"]).is_err());
    }

    #[test]
    fn several_files_keep_their_order() {
        let a = parse(&["b.mkv", "--no-resume", "a.mkv", "--", "--c.mkv"]).unwrap();
        assert!(a.no_resume);
        assert_eq!(a.files, ["b.mkv", "a.mkv", "--c.mkv"].map(PathBuf::from));
        let odd = OsString::from_vec(b"/v/\xff.mkv".to_vec());
        let a = Args::parse([odd.clone()]).unwrap();
        assert_eq!(a.files, [PathBuf::from(odd)], "no hace falta que sea UTF-8");
    }
}
