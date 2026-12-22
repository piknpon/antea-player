//! Dobles de prueba de los puertos (feature `test-util`).
//!
//! Permiten probar los casos de uso sin `libmpv` ni disco.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::{mpsc, watch, Notify};
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::model::{MediaItem, PlayerCommand, PlayerEvent, SessionPrefs};
use crate::ports::{
    BoxFuture, ConfigStore, MediaLibraryStore, PlaybackEngine, DEFAULT_EVENT_CAPACITY,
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn ports_are_object_safe() {
        let _engine: Arc<dyn PlaybackEngine> = Arc::new(FakeEngine::new());
        let _library: Arc<dyn MediaLibraryStore> = Arc::new(InMemoryLibrary::new());
        let _config: Arc<dyn ConfigStore> = Arc::new(StaticConfig::default());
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
