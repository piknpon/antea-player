//! Dobles de prueba de los puertos (feature `test-util`).
//!
//! Permiten probar los casos de uso sin `libmpv` ni disco.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::{mpsc, watch, Notify};
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::m3u::M3u;
use crate::model::{MediaItem, PlayerCommand, PlayerEvent, SessionPrefs};
use crate::ports::{
    BoxFuture, ConfigStore, MediaLibraryStore, MediaResolver, PlaybackEngine, PlaylistStore,
    PlaylistSummary, Resolved, StoredPlaylist, DEFAULT_EVENT_CAPACITY,
};
use crate::resume::{ResumeKey, ResumePoint};
use crate::sync::lock;
use crate::{Error, Result};

// ---------------------------------------------------------------------------

/// Motor falso: registra los comandos y permite inyectar eventos.
pub struct FakeEngine {
    commands: Mutex<Vec<PlayerCommand>>,
    changed: Notify,
    busy: AtomicBool,
    closed: AtomicBool,
    events_tx: mpsc::Sender<PlayerEvent>,
    events_rx: Mutex<Option<mpsc::Receiver<PlayerEvent>>>,
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeEngine {
    /// Motor con un canal de eventos de [`DEFAULT_EVENT_CAPACITY`].
    pub fn new() -> Self {
        Self::with_event_capacity(DEFAULT_EVENT_CAPACITY)
    }

    /// Motor con un canal de eventos de la capacidad indicada.
    pub fn with_event_capacity(capacity: usize) -> Self {
        let (tx, rx) = mpsc::channel(capacity);
        Self {
            commands: Mutex::new(Vec::new()),
            changed: Notify::new(),
            busy: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            events_tx: tx,
            events_rx: Mutex::new(Some(rx)),
        }
    }

    /// Copia de los comandos recibidos, en orden.
    pub fn commands(&self) -> Vec<PlayerCommand> {
        lock(&self.commands).clone()
    }

    /// Extrae y vacía los comandos recibidos.
    pub fn take_commands(&self) -> Vec<PlayerCommand> {
        std::mem::take(&mut *lock(&self.commands))
    }

    /// Simula la cola de comandos llena (`send` → `EngineBusy`).
    pub fn set_busy(&self, busy: bool) {
        self.busy.store(busy, Ordering::SeqCst);
    }

    /// Simula un motor cerrado (`send` → `EngineClosed`).
    pub fn set_closed(&self, closed: bool) {
        self.closed.store(closed, Ordering::SeqCst);
    }

    /// Emisor de eventos, para inyectarlos desde otra tarea.
    pub fn event_sender(&self) -> mpsc::Sender<PlayerEvent> {
        self.events_tx.clone()
    }

    /// Inyecta un evento (espera si el canal está lleno).
    pub async fn emit(&self, event: PlayerEvent) {
        // El receptor puede haberse descartado en tests que no lo usan.
        let _ = self.events_tx.send(event).await;
    }

    /// Espera hasta que los comandos registrados cumplan `pred` y los devuelve.
    pub async fn wait_until(&self, pred: impl Fn(&[PlayerCommand]) -> bool) -> Vec<PlayerCommand> {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let commands = lock(&self.commands);
                if pred(&commands) {
                    return commands.clone();
                }
            }
            notified.await;
        }
    }

    /// Espera a que haya al menos `n` comandos registrados.
    pub async fn wait_for_commands(&self, n: usize) -> Vec<PlayerCommand> {
        self.wait_until(|c| c.len() >= n).await
    }
}

impl PlaybackEngine for FakeEngine {
    fn send(&self, cmd: PlayerCommand) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::EngineClosed);
        }
        if self.busy.load(Ordering::SeqCst) {
            return Err(Error::EngineBusy);
        }
        lock(&self.commands).push(cmd.normalized());
        self.changed.notify_waiters();
        Ok(())
    }

    fn take_events(&self) -> Result<mpsc::Receiver<PlayerEvent>> {
        lock(&self.events_rx)
            .take()
            .ok_or(Error::EventsAlreadyTaken)
    }
}

// ---------------------------------------------------------------------------

/// Operación registrada por [`InMemoryLibrary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryOp {
    /// `scan_folder(dir)`.
    Scan(PathBuf),
    /// `load_resume(key)`.
    LoadResume(ResumeKey),
    /// `save_resume(point)`.
    SaveResume(ResumePoint),
    /// `clear_resume(key)`.
    ClearResume(ResumeKey),
    /// `save_session(prefs)`.
    SaveSession(SessionPrefs),
}

/// Biblioteca en memoria con lotes de tamaño y retardo configurables.
pub struct InMemoryLibrary {
    folders: HashMap<PathBuf, Vec<MediaItem>>,
    batch_size: usize,
    batch_delay: Option<Duration>,
    resume_delay: Option<Duration>,
    resume: Mutex<HashMap<ResumeKey, ResumePoint>>,
    session: Mutex<Option<SessionPrefs>>,
    ops: Mutex<Vec<LibraryOp>>,
}

impl Default for InMemoryLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryLibrary {
    /// Biblioteca vacía, lotes de 16 sin retardo.
    pub fn new() -> Self {
        Self {
            folders: HashMap::new(),
            batch_size: 16,
            batch_delay: None,
            resume_delay: None,
            resume: Mutex::new(HashMap::new()),
            session: Mutex::new(None),
            ops: Mutex::new(Vec::new()),
        }
    }

    /// Define una carpeta con archivos `dir/<name>`, en el orden dado.
    pub fn with_folder(mut self, dir: impl Into<PathBuf>, names: &[&str]) -> Self {
        let dir = dir.into();
        let items = names
            .iter()
            .map(|n| MediaItem::from_path(dir.join(n)))
            .collect();
        self.folders.insert(dir, items);
        self
    }

    /// Tamaño de cada lote (mínimo 1).
    pub fn with_batch_size(mut self, size: usize) -> Self {
        self.batch_size = size.max(1);
        self
    }

    /// Retardo antes de cada lote (simula un disco lento).
    pub fn with_batch_delay(mut self, delay: Duration) -> Self {
        self.batch_delay = Some(delay);
        self
    }

    /// Retardo de `load_resume`.
    pub fn with_resume_delay(mut self, delay: Duration) -> Self {
        self.resume_delay = Some(delay);
        self
    }

    /// Punto de reproducción ya guardado.
    pub fn with_resume(self, point: ResumePoint) -> Self {
        lock(&self.resume).insert(point.key.clone(), point);
        self
    }

    /// Operaciones recibidas, en orden.
    pub fn ops(&self) -> Vec<LibraryOp> {
        lock(&self.ops).clone()
    }

    /// Número de llamadas a `save_resume`.
    pub fn save_count(&self) -> usize {
        self.count(|op| matches!(op, LibraryOp::SaveResume(_)))
    }

    /// Número de llamadas a `clear_resume`.
    pub fn clear_count(&self) -> usize {
        self.count(|op| matches!(op, LibraryOp::ClearResume(_)))
    }

    /// Punto guardado actualmente para una ruta.
    pub fn resume_for(&self, path: &Path) -> Option<ResumePoint> {
        lock(&self.resume).get(&ResumeKey::from_path(path)).cloned()
    }

    /// Preferencias de sesión guardadas de antemano.
    pub fn with_session(self, prefs: SessionPrefs) -> Self {
        *lock(&self.session) = Some(prefs);
        self
    }

    /// Preferencias de sesión guardadas (la última).
    pub fn session(&self) -> Option<SessionPrefs> {
        *lock(&self.session)
    }

    fn count(&self, pred: impl Fn(&LibraryOp) -> bool) -> usize {
        lock(&self.ops).iter().filter(|op| pred(op)).count()
    }

    fn record(&self, op: LibraryOp) {
        lock(&self.ops).push(op);
    }
}

async fn sleep_or_cancel(delay: Option<Duration>, cancel: &CancellationToken) -> bool {
    match delay {
        Some(d) => tokio::select! {
            biased;
            () = cancel.cancelled() => false,
            () = tokio::time::sleep(d) => true,
        },
        None => !cancel.is_cancelled(),
    }
}

impl MediaLibraryStore for InMemoryLibrary {
    fn scan_folder(
        &self,
        dir: PathBuf,
        cancel: CancellationToken,
        tx: mpsc::Sender<Vec<MediaItem>>,
    ) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.record(LibraryOp::Scan(dir.clone()));
            let items = self
                .folders
                .get(&dir)
                .ok_or_else(|| Error::NotFound(dir.display().to_string()))?;
            for chunk in items.chunks(self.batch_size) {
                if !sleep_or_cancel(self.batch_delay, &cancel).await {
                    return Ok(());
                }
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(()),
                    sent = tx.send(chunk.to_vec()) => if sent.is_err() { return Ok(()) },
                }
            }
            Ok(())
        })
    }

    fn load_resume(&self, key: ResumeKey) -> BoxFuture<'_, Result<Option<ResumePoint>>> {
        Box::pin(async move {
            self.record(LibraryOp::LoadResume(key.clone()));
            if let Some(d) = self.resume_delay {
                tokio::time::sleep(d).await;
            }
            Ok(lock(&self.resume).get(&key).cloned())
        })
    }

    fn save_resume(&self, point: ResumePoint) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.record(LibraryOp::SaveResume(point.clone()));
            lock(&self.resume).insert(point.key.clone(), point);
            Ok(())
        })
    }

    fn clear_resume(&self, key: ResumeKey) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.record(LibraryOp::ClearResume(key.clone()));
            lock(&self.resume).remove(&key);
            Ok(())
        })
    }

    fn load_session(&self) -> BoxFuture<'_, Result<Option<SessionPrefs>>> {
        Box::pin(async move { Ok(*lock(&self.session)) })
    }

    fn save_session(&self, prefs: SessionPrefs) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.record(LibraryOp::SaveSession(prefs));
            *lock(&self.session) = Some(prefs);
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------

/// Configuración fija con un `watch::Sender` expuesto para simular recargas.
pub struct StaticConfig {
    tx: watch::Sender<Config>,
}

impl Default for StaticConfig {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

impl StaticConfig {
    /// Configuración inicial.
    pub fn new(config: Config) -> Self {
        Self {
            tx: watch::Sender::new(config),
        }
    }

    /// Emisor, para simular recargas con `send`/`send_modify`.
    pub fn sender(&self) -> &watch::Sender<Config> {
        &self.tx
    }

    /// Publica una nueva configuración (simula una recarga).
    pub fn set(&self, config: Config) {
        self.tx.send_replace(config);
    }
}

impl ConfigStore for StaticConfig {
    fn current(&self) -> Config {
        self.tx.borrow().clone()
    }

    fn watch(&self) -> watch::Receiver<Config> {
        self.tx.subscribe()
    }
}

// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------

/// Resolvedor falso: respuestas programadas por URL, con retardo opcional.
/// Sin respuesta programada devuelve [`Error::Resolve`].
#[derive(Default)]
pub struct FakeResolver {
    responses: Mutex<HashMap<String, Result<Resolved>>>,
    delay: Option<Duration>,
    calls: Mutex<Vec<String>>,
}

impl FakeResolver {
    /// Resolvedor sin respuestas.
    pub fn new() -> Self {
        Self::default()
    }

    /// Programa la respuesta de `url`.
    pub fn with(self, url: &str, response: Result<Resolved>) -> Self {
        lock(&self.responses).insert(url.to_owned(), response);
        self
    }

    /// Retarda cada respuesta (con el reloj de tokio: admite `pause`).
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// URLs pedidas, en orden.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }
}

impl MediaResolver for FakeResolver {
    fn resolve(&self, url: String, cancel: CancellationToken) -> BoxFuture<'_, Result<Resolved>> {
        Box::pin(async move {
            lock(&self.calls).push(url.clone());
            if let Some(delay) = self.delay {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Err(Error::Cancelled),
                    () = tokio::time::sleep(delay) => {}
                }
            }
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            lock(&self.responses)
                .get(&url)
                .cloned()
                .unwrap_or_else(|| Err(Error::Resolve(format!("sin respuesta para {url}"))))
        })
    }
}

// ---------------------------------------------------------------------------

/// Biblioteca de playlists en memoria. Las de la biblioteca viven bajo
/// `/biblioteca/<nombre>.m3u8`; los archivos sueltos se indexan por ruta.
#[derive(Default)]
pub struct InMemoryPlaylists {
    lists: Mutex<BTreeMap<String, Vec<MediaItem>>>,
    files: Mutex<HashMap<PathBuf, M3u>>,
}

impl InMemoryPlaylists {
    /// Directorio ficticio de la biblioteca.
    pub const DIR: &'static str = "/biblioteca";

    /// Biblioteca vacía.
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade una playlist a la biblioteca.
    pub fn with_playlist(self, name: &str, items: Vec<MediaItem>) -> Self {
        lock(&self.lists).insert(name.to_owned(), items);
        self
    }

    /// Añade un archivo suelto.
    pub fn with_file(self, path: impl Into<PathBuf>, content: M3u) -> Self {
        lock(&self.files).insert(path.into(), content);
        self
    }

    /// Entradas de una playlist de la biblioteca.
    pub fn playlist(&self, name: &str) -> Option<Vec<MediaItem>> {
        lock(&self.lists).get(name).cloned()
    }

    /// Contenido de un archivo suelto.
    pub fn file(&self, path: &Path) -> Option<M3u> {
        lock(&self.files).get(path).cloned()
    }

    fn summary(name: &str) -> PlaylistSummary {
        PlaylistSummary {
            name: name.to_owned(),
            path: Path::new(Self::DIR).join(format!("{name}.m3u8")),
        }
    }

    fn check_name(name: &str) -> Result<()> {
        if name.trim().is_empty() || name.contains('/') {
            return Err(Error::InvalidInput(format!(
                "nombre de playlist no válido: {name:?}"
            )));
        }
        Ok(())
    }
}

impl PlaylistStore for InMemoryPlaylists {
    fn list(&self) -> BoxFuture<'_, Result<Vec<PlaylistSummary>>> {
        Box::pin(async move { Ok(lock(&self.lists).keys().map(|n| Self::summary(n)).collect()) })
    }

    fn load(&self, name: String) -> BoxFuture<'_, Result<StoredPlaylist>> {
        Box::pin(async move {
            let items = lock(&self.lists)
                .get(&name)
                .cloned()
                .ok_or_else(|| Error::NotFound(format!("playlist {name}")))?;
            Ok(StoredPlaylist {
                summary: Self::summary(&name),
                items,
            })
        })
    }

    fn save(&self, name: String, items: Vec<MediaItem>) -> BoxFuture<'_, Result<PlaylistSummary>> {
        Box::pin(async move {
            Self::check_name(&name)?;
            lock(&self.lists).insert(name.clone(), items);
            Ok(Self::summary(&name))
        })
    }

    fn rename(&self, from: String, to: String) -> BoxFuture<'_, Result<PlaylistSummary>> {
        Box::pin(async move {
            Self::check_name(&to)?;
            let mut lists = lock(&self.lists);
            if lists.contains_key(&to) {
                return Err(Error::InvalidInput(format!("ya existe la playlist {to}")));
            }
            let items = lists
                .remove(&from)
                .ok_or_else(|| Error::NotFound(format!("playlist {from}")))?;
            lists.insert(to.clone(), items);
            Ok(Self::summary(&to))
        })
    }

    fn delete(&self, name: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            lock(&self.lists)
                .remove(&name)
                .map(drop)
                .ok_or_else(|| Error::NotFound(format!("playlist {name}")))
        })
    }

    fn load_file(&self, path: PathBuf) -> BoxFuture<'_, Result<M3u>> {
        Box::pin(async move {
            lock(&self.files)
                .get(&path)
                .cloned()
                .ok_or_else(|| Error::NotFound(path.display().to_string()))
        })
    }

    fn save_file(&self, path: PathBuf, items: Vec<MediaItem>) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            lock(&self.files).insert(path, M3u::Playlist(items));
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn ports_are_object_safe() {
        let _engine: Arc<dyn PlaybackEngine> = Arc::new(FakeEngine::new());
        let _library: Arc<dyn MediaLibraryStore> = Arc::new(InMemoryLibrary::new());
        let _config: Arc<dyn ConfigStore> = Arc::new(StaticConfig::default());
        let _resolver: Arc<dyn MediaResolver> = Arc::new(FakeResolver::new());
        let _playlists: Arc<dyn PlaylistStore> = Arc::new(InMemoryPlaylists::new());
    }

    #[tokio::test]
    async fn no_resolver_is_unavailable() {
        let resolver: Arc<dyn MediaResolver> = Arc::new(crate::ports::NoResolver);
        let res = resolver
            .resolve("https://youtu.be/x".into(), CancellationToken::new())
            .await;
        assert_eq!(res, Err(Error::ResolverUnavailable));
    }

    #[tokio::test(start_paused = true)]
    async fn fake_resolver_answers_records_and_cancels() {
        let video = Resolved::Single(MediaItem::remote(
            "https://youtu.be/x",
            Some("X".into()),
            None,
        ));
        let resolver = FakeResolver::new()
            .with("https://youtu.be/x", Ok(video.clone()))
            .with_delay(Duration::from_secs(1));
        let ok = resolver.resolve("https://youtu.be/x".into(), CancellationToken::new());
        assert_eq!(ok.await, Ok(video));
        assert!(matches!(
            resolver
                .resolve("https://otra".into(), CancellationToken::new())
                .await,
            Err(Error::Resolve(_))
        ));

        let cancel = CancellationToken::new();
        let pending = resolver.resolve("https://youtu.be/x".into(), cancel.clone());
        cancel.cancel();
        assert_eq!(pending.await, Err(Error::Cancelled));
        assert_eq!(
            resolver.calls(),
            ["https://youtu.be/x", "https://otra", "https://youtu.be/x"]
        );
    }

    #[tokio::test]
    async fn in_memory_playlists_roundtrip() {
        let store = InMemoryPlaylists::new().with_file("/v/hls.m3u8", M3u::HlsStream);
        let items = vec![MediaItem::from_path("/v/a.mkv")];
        let saved = store.save("serie".into(), items.clone()).await.unwrap();
        assert_eq!(saved.path, PathBuf::from("/biblioteca/serie.m3u8"));
        assert_eq!(store.load("serie".into()).await.unwrap().items, items);
        assert!(matches!(
            store.save("a/b".into(), Vec::new()).await,
            Err(Error::InvalidInput(_))
        ));
        store.rename("serie".into(), "otra".into()).await.unwrap();
        assert_eq!(
            store.list().await.unwrap(),
            [InMemoryPlaylists::summary("otra")]
        );
        store.delete("otra".into()).await.unwrap();
        assert!(matches!(
            store.load("otra".into()).await,
            Err(Error::NotFound(_))
        ));

        assert_eq!(
            store.load_file("/v/hls.m3u8".into()).await,
            Ok(M3u::HlsStream)
        );
        store
            .save_file("/v/x.m3u8".into(), items.clone())
            .await
            .unwrap();
        assert_eq!(
            store.file(Path::new("/v/x.m3u8")),
            Some(M3u::Playlist(items))
        );
    }

    #[tokio::test]
    async fn fake_engine_records_commands_and_relays_events() {
        let engine = FakeEngine::new();
        let mut rx = engine.take_events().unwrap();
        assert_eq!(engine.take_events().unwrap_err(), Error::EventsAlreadyTaken);

        engine.send(PlayerCommand::Load("/v/a.mkv".into())).unwrap();
        assert_eq!(
            engine.commands(),
            vec![PlayerCommand::Load("/v/a.mkv".into())]
        );

        let loaded = PlayerEvent::FileLoaded {
            path: "/v/a.mkv".into(),
            duration: Some(Duration::from_secs(60)),
        };
        engine.emit(loaded.clone()).await;
        assert_eq!(rx.recv().await, Some(loaded));
    }

    #[test]
    fn fake_engine_simulates_full_queue_and_close() {
        let engine = FakeEngine::new();
        engine.set_busy(true);
        assert_eq!(engine.send(PlayerCommand::Play), Err(Error::EngineBusy));
        engine.set_busy(false);
        engine.set_closed(true);
        assert_eq!(engine.send(PlayerCommand::Play), Err(Error::EngineClosed));
        assert!(engine.commands().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn in_memory_library_stops_after_cancel() {
        let names: Vec<String> = (0..10).map(|i| format!("{i}.mkv")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let library = Arc::new(
            InMemoryLibrary::new()
                .with_folder("/v", &names)
                .with_batch_size(2)
                .with_batch_delay(Duration::from_millis(100)),
        );
        let cancel = CancellationToken::new();
        let (tx, mut rx) = mpsc::channel(1);
        let scan = tokio::spawn({
            let library = library.clone();
            let cancel = cancel.clone();
            async move { library.scan_folder("/v".into(), cancel, tx).await }
        });

        assert_eq!(rx.recv().await.map(|b| b.len()), Some(2));
        assert_eq!(rx.recv().await.map(|b| b.len()), Some(2));
        cancel.cancel();
        assert_eq!(rx.recv().await, None, "no llegan lotes tras cancelar");
        assert_eq!(scan.await.unwrap(), Ok(()));
    }

    #[tokio::test]
    async fn in_memory_library_resume_roundtrip() {
        let library = InMemoryLibrary::new();
        let key = ResumeKey::new("/v/a.mkv");
        assert_eq!(library.load_resume(key.clone()).await, Ok(None));
        let point = ResumePoint::new(key.clone(), Duration::from_secs(42), None);
        library.save_resume(point.clone()).await.unwrap();
        assert_eq!(library.load_resume(key.clone()).await, Ok(Some(point)));
        library.clear_resume(key.clone()).await.unwrap();
        assert_eq!(library.load_resume(key).await, Ok(None));
        assert_eq!((library.save_count(), library.clear_count()), (1, 1));
    }

    #[tokio::test]
    async fn missing_folder_is_not_found() {
        let library = InMemoryLibrary::new();
        let (tx, _rx) = mpsc::channel(1);
        let res = library
            .scan_folder("/nope".into(), CancellationToken::new(), tx)
            .await;
        assert!(matches!(res, Err(Error::NotFound(_))));
    }

    #[test]
    fn static_config_publishes_reloads() {
        let config = StaticConfig::default();
        let mut rx = config.watch();
        let mut next = Config::default();
        next.resume.enabled = false;
        config.set(next.clone());
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow_and_update(), next);
        assert_eq!(config.current(), next);
    }
}
