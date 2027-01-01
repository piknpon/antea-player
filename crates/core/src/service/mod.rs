//! Casos de uso: abrir con arranque instantáneo, navegación y *resume*;
//! abrir URLs y playlists `.m3u8`, biblioteca de playlists y edición
//! (`sources`, `editing`).

mod editing;
mod resume_saver;
mod session_prefs;
mod sources;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::coalesce::spawn_coalesced;
use crate::model::{
    is_remote, EndReason, MediaItem, PlaybackState, PlayerCommand, PlayerEvent, SeekTarget,
};
use crate::playlist::{Playlist, PlaylistOrigin, RepeatMode};
use crate::ports::{
    ConfigStore, MediaLibraryStore, MediaResolver, PlaybackEngine, PlaylistStore,
    SCAN_BATCH_CAPACITY,
};
use crate::resume::{ResumeKey, ResumePoint, ResumePolicy};
use crate::sync::lock;
use crate::Result;

use resume_saver::SaverHandle;
use session_prefs::SessionHandle;

/// Capacidad del canal de eventos que [`PlayerService::start`] entrega a la UI.
pub const UI_EVENT_CAPACITY: usize = 64;

/// Adaptadores que necesita el servicio.
#[derive(Clone)]
pub struct Ports {
    /// Motor de reproducción.
    pub engine: Arc<dyn PlaybackEngine>,
    /// Biblioteca (escaneo y *resume*).
    pub library: Arc<dyn MediaLibraryStore>,
    /// Configuración.
    pub config: Arc<dyn ConfigStore>,
    /// Resolvedor de URLs (yt-dlp).
    pub resolver: Arc<dyn MediaResolver>,
    /// Playlists `.m3u8` (biblioteca y archivos sueltos).
    pub playlists: Arc<dyn PlaylistStore>,
}

/// Resumen barato de la playlist para la UI; `version` cambia con cada
/// modificación (la UI pide los ítems y el origen con
/// [`PlayerService::with_playlist`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaylistSnapshot {
    /// Contador de modificaciones.
    pub version: u64,
    /// Número de ítems.
    pub len: usize,
    /// Índice del ítem actual.
    pub current: Option<usize>,
    /// Modo de repetición.
    pub repeat: RepeatMode,
    /// La playlist terminó: el último archivo acabó y no hay siguiente
    /// (se reinicia con cualquier carga nueva).
    pub finished: bool,
}

/// Se aplicó un punto de reproducción guardado (para avisar en la UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeApplied {
    /// Archivo reanudado.
    pub path: PathBuf,
    /// Posición a la que se saltó.
    pub position: Duration,
}

/// Por qué falló la apertura o la reproducción.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FailureKind {
    /// El motor no pudo reproducir el archivo o la URL.
    #[default]
    Playback,
    /// No se pudo resolver la URL (no soportada, privada, sin red…).
    Resolve,
    /// La URL no se pudo reproducir y no hay resolvedor (falta yt-dlp).
    ResolverMissing,
    /// La playlist no se pudo leer o está vacía.
    Playlist,
}

/// No se pudo reproducir un archivo (para avisar en la UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackFailure {
    /// Archivo, URL o playlist que falló.
    pub path: PathBuf,
    /// Motivo (del motor, del resolvedor o de la playlist); vacío si no lo hay.
    pub message: String,
    /// Tipo de fallo.
    pub kind: FailureKind,
}

/// Flujos que produce [`PlayerService::start`].
pub struct ServiceStreams {
    /// Estado de reproducción (posición coalescida a ~100 ms).
    pub state: watch::Receiver<PlaybackState>,
    /// Eventos discretos, para notificaciones. Si el consumidor no da abasto
    /// se descartan (el estado autoritativo es `state`).
    pub events: mpsc::Receiver<PlayerEvent>,
}

/// Orquestador de reproducción: playlist, arranque instantáneo y *resume*.
///
/// Es barato de clonar (`Arc` interno). Sus métodos síncronos no hacen E/S ni
/// bloquean: pueden llamarse desde el hilo de UI. Las tareas en segundo plano
/// se lanzan en el runtime indicado en [`PlayerService::new`].
#[derive(Clone)]
pub struct PlayerService {
    inner: Arc<Inner>,
}

struct Inner {
    ports: Ports,
    rt: Handle,
    cancel: CancellationToken,
    session: Mutex<Session>,
    playlist_tx: watch::Sender<PlaylistSnapshot>,
    resumed_tx: watch::Sender<Option<ResumeApplied>>,
    failure_tx: watch::Sender<Option<PlaybackFailure>>,
    /// URL que se está resolviendo (ver [`PlayerService::subscribe_resolving`]).
    resolving_tx: watch::Sender<Option<String>>,
    saver: Mutex<Option<SaverHandle>>,
    prefs: Mutex<Option<SessionHandle>>,
}

#[derive(Default)]
struct Session {
    playlist: Playlist,
    version: u64,
    /// Aumenta con cada `Load` enviado.
    generation: u64,
    /// Escaneo de la carpeta del último `open`.
    scan: Option<CancellationToken>,
    /// Apertura asíncrona en curso (resolver una URL, leer una playlist); un
    /// `open` posterior la cancela.
    pending: Option<CancellationToken>,
    /// Aumenta cada vez que se reemplaza la playlist: las tareas que la
    /// completan (metadatos de URLs añadidas) se descartan si cambió.
    list_id: u64,
    /// URL cargada sin resolver porque no había resolvedor: si falla, el
    /// aviso lo explica ([`FailureKind::ResolverMissing`]).
    unresolved: Option<PathBuf>,
    pending_resume: Option<PendingResume>,
    /// Ver [`PlaylistSnapshot::finished`].
    finished: bool,
    /// Último `PlayerEvent::Error` del archivo en curso (llega justo antes de
    /// `EndOfFile { reason: Error }`).
    last_error: Option<String>,
}

impl Session {
    fn snapshot(&self) -> PlaylistSnapshot {
        PlaylistSnapshot {
            version: self.version,
            len: self.playlist.len(),
            current: self.playlist.current_index(),
            repeat: self.playlist.repeat(),
            finished: self.finished,
        }
    }
}

/// Qué hace [`PlayerService::open`] con una ruta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenKind {
    /// Cargar ya (archivo o URL que no necesita resolverse).
    Media,
    /// Resolver la URL y luego cargar.
    Url,
    /// Leer la playlist y cargar su primera entrada.
    PlaylistFile,
}

/// *Resume* del archivo en carga: se aplica cuando se conocen a la vez el
/// punto guardado y `FileLoaded`, en cualquier orden.
struct PendingResume {
    generation: u64,
    path: PathBuf,
    policy: ResumePolicy,
    lookup: Option<Option<ResumePoint>>,
    loaded: Option<Option<Duration>>,
}

impl PlayerService {
    /// Crea el servicio. `rt` es el runtime donde corren las tareas de fondo.
    pub fn new(ports: Ports, rt: Handle) -> Self {
        Self {
            inner: Arc::new(Inner {
                ports,
                rt,
                cancel: CancellationToken::new(),
                session: Mutex::new(Session::default()),
                playlist_tx: watch::Sender::new(PlaylistSnapshot::default()),
                resumed_tx: watch::Sender::new(None),
                failure_tx: watch::Sender::new(None),
                resolving_tx: watch::Sender::new(None),
                saver: Mutex::new(None),
                prefs: Mutex::new(None),
            }),
        }
    }

    /// Toma los eventos del motor y lanza la coalescencia, el bucle que
    /// reacciona a los eventos (resume tras `FileLoaded`, avance de playlist al
    /// terminar) y el guardado de *resume*. Llamar una sola vez.
    pub fn start(&self) -> Result<ServiceStreams> {
        let raw = self.inner.ports.engine.take_events()?;
        let _rt = self.inner.rt.enter();
        let (state, mut discrete) = spawn_coalesced(raw);

        let resume = self.inner.ports.config.current().resume;
        if resume.enabled {
            let saver = resume_saver::spawn(
                state.clone(),
                self.inner.ports.library.clone(),
                resume.policy(),
                resume.save_interval(),
                self.inner.cancel.child_token(),
            );
            *lock(&self.inner.saver) = Some(saver);
        }

        // Volumen y silencio: se restauran ahora y se guardan al cambiar.
        let prefs = session_prefs::spawn(
            self.inner.ports.library.clone(),
            self.inner.ports.engine.clone(),
            state.clone(),
            self.inner.cancel.child_token(),
        );
        *lock(&self.inner.prefs) = Some(prefs);

        let (ui_tx, ui_rx) = mpsc::channel(UI_EVENT_CAPACITY);
        let service = self.clone();
        let cancel = self.inner.cancel.clone();
        self.inner.rt.spawn(async move {
            loop {
                let event = tokio::select! {
                    biased;
                    () = cancel.cancelled() => break,
                    event = discrete.recv() => match event {
                        Some(event) => event,
                        None => break,
                    },
                };
                service.handle_event(&event);
                if let Err(mpsc::error::TrySendError::Full(event)) = ui_tx.try_send(event) {
                    tracing::debug!(?event, "la UI no consume eventos; se descarta");
                }
            }
        });
        Ok(ServiceStreams {
            state,
            events: ui_rx,
        })
    }

    /// Abre un archivo, una URL o una playlist (cancela cualquier apertura
    /// asíncrona anterior que siga en curso):
    ///
    /// - **Archivo** (y URL que no necesita resolverse, p. ej. `av://`):
    ///   arranque instantáneo, ver más abajo.
    /// - **URL `http(s)`** con `[ytdl] enabled`: se resuelve en segundo plano
    ///   (título, duración, playlist remota) y se carga al terminar; ver
    ///   [`subscribe_resolving`](Self::subscribe_resolving). Sin resolvedor se
    ///   carga tal cual.
    /// - **`.m3u` / `.m3u8`**: se lee en segundo plano y se carga la primera
    ///   entrada; un manifiesto HLS se reproduce como un único stream.
    ///
    /// Los fallos de las aperturas asíncronas se publican en
    /// [`subscribe_failures`](Self::subscribe_failures); la playlist anterior
    /// sigue intacta.
    ///
    /// Arranque instantáneo de un archivo:
    ///
    /// 1. Playlist de un solo ítem y `Load` al motor **antes** de cualquier E/S.
    /// 2. Consulta el *resume* en paralelo; el `Seek` se envía tras `FileLoaded`.
    /// 3. Escanea la carpeta en segundo plano y añade los lotes a la playlist.
    /// 4. Cancela el escaneo de un `open` anterior.
    ///
    /// `path` debe ser absoluta y canónica (la resuelve el adaptador).
    pub fn open(&self, path: impl Into<PathBuf>) -> Result<()> {
        let path = path.into();
        match self.inner.classify(&path) {
            OpenKind::Media => self.open_media(path),
            OpenKind::Url => {
                self.inner.spawn_open(sources::OpenTarget::Url(path));
                Ok(())
            }
            OpenKind::PlaylistFile => {
                self.inner.spawn_open(sources::OpenTarget::File(path));
                Ok(())
            }
        }
    }

    /// Abre varios archivos, URLs o playlists a la vez, en el orden dado: la
    /// lista son **solo** ellos ([`PlaylistOrigin::Selection`]), sin el resto de
    /// sus carpetas, y empieza por el primero. Con una sola ruta es
    /// [`open`](Self::open); sin ninguna no hace nada.
    ///
    /// Arranca al instante como un archivo, salvo que haya alguna playlist:
    /// entonces se leen antes, para sustituirlas por sus entradas.
    ///
    /// Las rutas deben ser absolutas y canónicas (las resuelve el adaptador).
    pub fn open_all(&self, mut paths: Vec<PathBuf>) -> Result<()> {
        if paths.len() < 2 {
            return paths.pop().map_or(Ok(()), |path| self.open(path));
        }
        let is_list = |path: &PathBuf| self.inner.classify(path) == OpenKind::PlaylistFile;
        if paths.iter().any(is_list) {
            self.inner.spawn_open(sources::OpenTarget::Selection(paths));
            return Ok(());
        }
        let items = paths.into_iter().map(MediaItem::from_path);
        let playlist = Playlist::from_items(PlaylistOrigin::Selection, items, Some(0));
        let mut session = lock(&self.inner.session);
        self.inner.replace_list(&mut session, playlist)?;
        self.inner.cancel_pending(&mut session);
        self.inner.publish_selection(session);
        Ok(())
    }

    fn open_media(&self, path: PathBuf) -> Result<()> {
        let mut session = lock(&self.inner.session);
        self.inner.load_locked(&mut session, &path)?;
        self.inner.cancel_pending(&mut session);
        session.unresolved = None;

        let repeat = session.playlist.repeat();
        session.playlist = Playlist::with_current(MediaItem::from_path(path.clone()));
        session.playlist.set_repeat(repeat);
        session.list_id += 1;
        let scan = self.inner.restart_scan(&mut session);
        self.inner.publish(session);
        // Las URL (`av://`, `http://`…) no tienen carpeta que escanear; una
        // `file://` sin convertir tampoco es una ruta absoluta.
        let local = !is_remote(&path) && path.is_absolute();
        if let Some(dir) = path.parent().filter(|d| local && !d.as_os_str().is_empty()) {
            self.inner.spawn_scan(dir.to_path_buf(), scan);
        }
        Ok(())
    }

    /// Pasa al siguiente ítem (ver [`Playlist::next`]); `None` si no hay.
    pub fn next(&self) -> Result<Option<MediaItem>> {
        self.inner.navigate(|p| p.next().cloned())
    }

    /// Vuelve al ítem anterior (ver [`Playlist::prev`]); `None` si no hay.
    pub fn prev(&self) -> Result<Option<MediaItem>> {
        self.inner.navigate(|p| p.prev().cloned())
    }

    /// Salta al ítem `idx`; `None` si está fuera de rango.
    pub fn jump(&self, idx: usize) -> Result<Option<MediaItem>> {
        self.inner.navigate(|p| p.jump(idx).cloned())
    }

    /// Carga lo que toque al terminar el archivo según el modo de repetición.
    pub fn on_end_of_file(&self) -> Result<Option<MediaItem>> {
        self.inner.navigate(|p| p.on_end_of_file().cloned())
    }

    /// Cambia el modo de repetición.
    pub fn set_repeat(&self, repeat: RepeatMode) {
        let mut session = lock(&self.inner.session);
        session.playlist.set_repeat(repeat);
        session.version += 1;
        let snapshot = session.snapshot();
        drop(session);
        self.inner.playlist_tx.send_replace(snapshot);
    }

    /// Envía un comando directo al motor (play/pause, volumen, pistas…).
    pub fn send(&self, cmd: PlayerCommand) -> Result<()> {
        self.inner.ports.engine.send(cmd)
    }

    /// Avisos de *resume* aplicado (el último; `None` hasta el primero).
    pub fn subscribe_resumed(&self) -> watch::Receiver<Option<ResumeApplied>> {
        self.inner.resumed_tx.subscribe()
    }

    /// Avisos de archivos que no se pudieron reproducir (el último; `None`
    /// hasta el primero). Cada fallo notifica aunque se repita el mismo.
    pub fn subscribe_failures(&self) -> watch::Receiver<Option<PlaybackFailure>> {
        self.inner.failure_tx.subscribe()
    }

    /// URL que se está resolviendo antes de cargarla (`None` si ninguna), para
    /// mostrar «Resolviendo…» en la UI.
    pub fn subscribe_resolving(&self) -> watch::Receiver<Option<String>> {
        self.inner.resolving_tx.subscribe()
    }

    /// Suscripción al resumen de la playlist.
    pub fn subscribe_playlist(&self) -> watch::Receiver<PlaylistSnapshot> {
        self.inner.playlist_tx.subscribe()
    }

    /// Acceso de solo lectura a la playlist (sección crítica breve: no hacer
    /// E/S ni esperar dentro de `f`).
    pub fn with_playlist<R>(&self, f: impl FnOnce(&Playlist) -> R) -> R {
        f(&lock(&self.inner.session).playlist)
    }

    /// Reacciona a un evento discreto del motor. [`start`](Self::start) lo
    /// llama automáticamente; es público para composiciones a medida.
    pub fn handle_event(&self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FileLoaded { path, duration } => self.inner.file_loaded(path, *duration),
            PlayerEvent::Error(message) => {
                lock(&self.inner.session).last_error = Some(message.clone());
            }
            PlayerEvent::EndOfFile { reason } => {
                self.inner.file_ended();
                if *reason == EndReason::Error {
                    self.inner.report_failure();
                }
                let advanced = match reason {
                    EndReason::Eof => Some(self.on_end_of_file()),
                    // Archivo ilegible: se salta (sin repetirlo aunque sea
                    // `RepeatMode::One`); si es el único, la playlist termina.
                    EndReason::Error if self.with_playlist(Playlist::len) > 1 => Some(self.next()),
                    EndReason::Error => Some(Ok(None)),
                    _ => None,
                };
                match advanced {
                    Some(Ok(None)) => self.inner.mark_finished(),
                    Some(Err(err)) => tracing::warn!(%err, "no se pudo cargar el siguiente ítem"),
                    Some(Ok(Some(_))) | None => {}
                }
            }
            _ => {}
        }
    }

    /// Guarda la última posición (aunque no haya vencido el *debounce*) y
    /// cancela todas las tareas en segundo plano.
    pub async fn shutdown(&self) {
        let saver = lock(&self.inner.saver).take();
        if let Some(saver) = saver {
            saver.shutdown().await;
        }
        let prefs = lock(&self.inner.prefs).take();
        if let Some(prefs) = prefs {
            prefs.shutdown().await;
        }
        self.inner.cancel.cancel();
    }
}

impl Inner {
    /// Envía `Load` y prepara el *resume* del archivo. Se llama con la sesión
    /// bloqueada para que un `FileLoaded` inmediato encuentre el pendiente.
    fn load_locked(self: &Arc<Self>, session: &mut Session, path: &Path) -> Result<()> {
        self.ports
            .engine
            .send(PlayerCommand::Load(path.to_path_buf()))?;
        session.finished = false;
        session.generation += 1;
        let resume = self.ports.config.current().resume;
        session.pending_resume = resume.enabled.then(|| PendingResume {
            generation: session.generation,
            path: path.to_path_buf(),
            policy: resume.policy(),
            lookup: None,
            loaded: None,
        });
        if resume.enabled {
            self.spawn_resume_lookup(session.generation, path);
        }
        Ok(())
    }

    fn navigate(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Playlist) -> Option<MediaItem>,
    ) -> Result<Option<MediaItem>> {
        let mut session = lock(&self.session);
        let before = session.playlist.current_index();
        let Some(item) = f(&mut session.playlist) else {
            return Ok(None);
        };
        if let Err(err) = self.load_locked(&mut session, &item.path) {
            session.playlist.restore_current(before);
            return Err(err);
        }
        session.version += 1;
        let snapshot = session.snapshot();
        drop(session);
        self.playlist_tx.send_replace(snapshot);
        Ok(Some(item))
    }

    fn spawn_resume_lookup(self: &Arc<Self>, generation: u64, path: &Path) {
        let inner = Arc::clone(self);
        let key = ResumeKey::from_path(path);
        self.rt.spawn(async move {
            let lookup = tokio::select! {
                biased;
                () = inner.cancel.cancelled() => return,
                lookup = inner.ports.library.load_resume(key) => lookup,
            };
            let point = lookup.unwrap_or_else(|err| {
                tracing::warn!(%err, "no se pudo leer el punto de reproducción");
                None
            });
            let mut session = lock(&inner.session);
            if let Some(pending) = session
                .pending_resume
                .as_mut()
                .filter(|p| p.generation == generation)
            {
                pending.lookup = Some(point);
                inner.try_apply_resume(&mut session);
            }
        });
    }

    fn file_loaded(&self, path: &Path, duration: Option<Duration>) {
        let mut session = lock(&self.session);
        session.last_error = None;
        if let Some(pending) = session
            .pending_resume
            .as_mut()
            .filter(|p| p.path == path && p.loaded.is_none())
        {
            pending.loaded = Some(duration);
            self.try_apply_resume(&mut session);
        }
    }

    /// El archivo ya cargado terminó: un *resume* aún pendiente (lectura lenta)
    /// ya no tiene sentido. Si el pendiente es de un `Load` posterior (aún sin
    /// `FileLoaded`), se conserva.
    fn mark_finished(&self) {
        let mut session = lock(&self.session);
        session.finished = true;
        session.version += 1;
        let snapshot = session.snapshot();
        drop(session);
        self.playlist_tx.send_replace(snapshot);
    }

    fn file_ended(&self) {
        let mut session = lock(&self.session);
        if session
            .pending_resume
            .as_ref()
            .is_some_and(|p| p.loaded.is_some())
        {
            session.pending_resume = None;
        }
    }

    /// Publica el fallo del ítem actual con el último error del motor. Si era
    /// una URL que se cargó sin resolver por falta de resolvedor, lo dice.
    fn report_failure(&self) {
        let mut session = lock(&self.session);
        let message = session.last_error.take().unwrap_or_default();
        let Some(path) = session.playlist.current().map(|item| item.path.clone()) else {
            return;
        };
        let kind = if session.unresolved.as_ref() == Some(&path) {
            FailureKind::ResolverMissing
        } else {
            FailureKind::Playback
        };
        drop(session);
        tracing::warn!(path = %path.display(), %message, "no se pudo reproducir el archivo");
        self.fail(path, message, kind);
    }

    fn fail(&self, path: PathBuf, message: String, kind: FailureKind) {
        self.failure_tx.send_replace(Some(PlaybackFailure {
            path,
            message,
            kind,
        }));
    }

    /// Sube la versión de la playlist y publica su resumen (libera el candado).
    fn publish(&self, mut session: MutexGuard<'_, Session>) {
        session.version += 1;
        let snapshot = session.snapshot();
        drop(session);
        self.playlist_tx.send_replace(snapshot);
    }

    /// Cancela el escaneo anterior y devuelve el token del nuevo.
    fn restart_scan(&self, session: &mut Session) -> CancellationToken {
        if let Some(previous) = session.scan.take() {
            previous.cancel();
        }
        let scan = self.cancel.child_token();
        session.scan = Some(scan.clone());
        scan
    }

    /// Cancela la apertura asíncrona en curso, si la hay.
    fn cancel_pending(&self, session: &mut Session) {
        if let Some(pending) = session.pending.take() {
            pending.cancel();
            self.resolving_tx.send_replace(None);
        }
    }

    /// Qué hace `open` con `path`.
    fn classify(&self, path: &Path) -> OpenKind {
        if is_remote(path) {
            let web = path.to_str().is_some_and(|s| {
                let lower = s.get(..8).unwrap_or(s).to_ascii_lowercase();
                lower.starts_with("http://") || lower.starts_with("https://")
            });
            return if web && self.ports.config.current().ytdl.enabled {
                OpenKind::Url
            } else {
                OpenKind::Media
            };
        }
        let playlist = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
        if playlist {
            OpenKind::PlaylistFile
        } else {
            OpenKind::Media
        }
    }

    fn try_apply_resume(&self, session: &mut Session) {
        let ready = session
            .pending_resume
            .as_ref()
            .is_some_and(|p| p.lookup.is_some() && p.loaded.is_some());
        if !ready {
            return;
        }
        let Some(PendingResume {
            policy,
            path,
            lookup: Some(point),
            loaded: Some(duration),
            ..
        }) = session.pending_resume.take()
        else {
            return;
        };
        if let Some(position) = point.and_then(|p| policy.should_apply(&p, duration)) {
            tracing::info!(position = ?position, "reanudando en el punto guardado");
            let seek = PlayerCommand::Seek(SeekTarget::Absolute(position));
            match self.ports.engine.send(seek) {
                Ok(()) => {
                    self.resumed_tx
                        .send_replace(Some(ResumeApplied { path, position }));
                }
                Err(err) => tracing::warn!(%err, "no se pudo aplicar el punto de reproducción"),
            }
        }
    }

    fn spawn_scan(self: &Arc<Self>, dir: PathBuf, token: CancellationToken) {
        let inner = Arc::clone(self);
        self.rt.spawn(async move {
            let (tx, mut rx) = mpsc::channel(SCAN_BATCH_CAPACITY);
            let library = Arc::clone(&inner.ports.library);
            let scan = library.scan_folder(dir.clone(), token.clone(), tx);
            let consume = async {
                while let Some(batch) = rx.recv().await {
                    inner.accept_batch(&token, batch);
                }
            };
            let (result, ()) = tokio::join!(scan, consume);
            match result {
                Err(err) if !token.is_cancelled() => {
                    tracing::warn!(dir = %dir.display(), %err, "falló el escaneo de la carpeta");
                }
                Ok(()) if !token.is_cancelled() => {
                    let items = inner.session_len();
                    tracing::info!(dir = %dir.display(), items, "carpeta escaneada");
                }
                _ => {}
            }
        });
    }

    fn session_len(&self) -> usize {
        lock(&self.session).playlist.len()
    }

    fn accept_batch(&self, token: &CancellationToken, batch: Vec<MediaItem>) {
        let mut session = lock(&self.session);
        // Comprobado bajo el candado: `open` cancela el token con él tomado,
        // así que ningún lote de una carpeta anterior entra tras un nuevo `open`.
        if token.is_cancelled() {
            return;
        }
        if session.playlist.extend_sorted(batch) == 0 {
            return;
        }
        session.version += 1;
        let snapshot = session.snapshot();
        drop(session);
        self.playlist_tx.send_replace(snapshot);
    }
}

#[cfg(test)]
mod tests;
