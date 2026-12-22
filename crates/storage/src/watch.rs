//! Recarga en caliente: vigila `config.toml` y subtítulos externos (§3).
//!
//! `notify` entrega eventos en su propio hilo; se pasan a `tokio` por un canal
//! acotado y se agrupan con *debounce* por ruta. Cada recarga de la config
//! cancela la anterior (`CancellationToken`), y solo se publica si el archivo
//! es válido y cambió; libmpv nunca se reinicia.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use antea_core::reload::SubtitleChanged;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::{Error, Result, TomlConfigStore};

/// Espera tras el último evento de una ruta antes de recargar.
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// Capacidad del puente `notify` → `tokio`.
const RAW_CAPACITY: usize = 256;
/// Capacidad del canal de subtítulos modificados.
const SUBTITLE_CAPACITY: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    Config,
    Subtitle(PathBuf),
}

/// Vigilante de archivos. Al soltarse deja de vigilar y detiene su tarea.
pub struct FsWatcher {
    watcher: Mutex<RecommendedWatcher>,
    watched_dirs: Mutex<HashSet<PathBuf>>,
    subtitles: Arc<Mutex<HashSet<PathBuf>>>,
    cancel: CancellationToken,
}

impl FsWatcher {
    /// Empieza a vigilar el directorio de `config` (si existe) y lanza la tarea
    /// de *debounce* en el runtime actual. Devuelve el canal de subtítulos
    /// modificados (para `antea_core::reload::spawn_hot_reload`).
    pub fn spawn(
        config: Arc<TomlConfigStore>,
        debounce: Duration,
        cancel: CancellationToken,
    ) -> Result<(Self, mpsc::Receiver<SubtitleChanged>)> {
        let (raw_tx, raw_rx) = mpsc::channel::<PathBuf>(RAW_CAPACITY);
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            match res {
                // Hilo de notify: nunca bloquear; si el canal está lleno ya hay
                // eventos pendientes que dispararán la recarga.
                Ok(event) => {
                    for path in event.paths {
                        let _ = raw_tx.try_send(path);
                    }
                }
                Err(err) => tracing::warn!(%err, "error del vigilante de archivos"),
            }
        })
        .map_err(watch_error)?;
        let this = Self {
            watcher: Mutex::new(watcher),
            watched_dirs: Mutex::new(HashSet::new()),
            subtitles: Arc::new(Mutex::new(HashSet::new())),
            cancel: cancel.clone(),
        };
        let config_dir = config.path().parent().map(Path::to_path_buf);
        match &config_dir {
            Some(dir) if dir.is_dir() => this.watch_dir(dir)?,
            _ => tracing::debug!(
                path = %config.path().display(),
                "el directorio de configuración no existe; sin recarga en caliente"
            ),
        }
        let (subs_tx, subs_rx) = mpsc::channel(SUBTITLE_CAPACITY);
        let task = Debouncer {
            config,
            subtitles: Arc::clone(&this.subtitles),
            debounce,
            subs_tx,
            reload: None,
        };
        tokio::spawn(task.run(raw_rx, cancel));
        Ok((this, subs_rx))
    }

    /// Vigila un subtítulo externo (se observa su directorio, porque los
    /// editores suelen reemplazar el archivo con `rename`).
    pub fn watch_subtitle(&self, path: &Path) -> Result<()> {
        let dir = path.parent().ok_or(Error::NoDir("subtítulo"))?;
        self.watch_dir(dir)?;
        lock(&self.subtitles).insert(path.to_path_buf());
        Ok(())
    }

    /// Deja de vigilar un subtítulo.
    pub fn unwatch_subtitle(&self, path: &Path) {
        lock(&self.subtitles).remove(path);
    }

    fn watch_dir(&self, dir: &Path) -> Result<()> {
        if lock(&self.watched_dirs).contains(dir) {
            return Ok(());
        }
        lock(&self.watcher)
            .watch(dir, RecursiveMode::NonRecursive)
            .map_err(watch_error)?;
        lock(&self.watched_dirs).insert(dir.to_path_buf());
        Ok(())
    }
}

impl Drop for FsWatcher {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct Debouncer {
    config: Arc<TomlConfigStore>,
    subtitles: Arc<Mutex<HashSet<PathBuf>>>,
    debounce: Duration,
    subs_tx: mpsc::Sender<SubtitleChanged>,
    /// Recarga de config en curso (se cancela si llega otra).
    reload: Option<CancellationToken>,
}

impl Debouncer {
    async fn run(mut self, mut raw: mpsc::Receiver<PathBuf>, cancel: CancellationToken) {
        let mut deadlines: HashMap<Target, Instant> = HashMap::new();
        loop {
            let next = deadlines.values().min().copied();
            let wake_at = next.unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                path = raw.recv() => match path {
                    Some(path) => {
                        if let Some(target) = self.classify(&path) {
                            deadlines.insert(target, Instant::now() + self.debounce);
                        }
                    }
                    None => break,
                },
                () = tokio::time::sleep_until(wake_at), if next.is_some() => {
                    let now = Instant::now();
                    let due: Vec<Target> = deadlines
                        .iter()
                        .filter(|(_, at)| **at <= now)
                        .map(|(t, _)| t.clone())
                        .collect();
                    for target in due {
                        deadlines.remove(&target);
                        self.fire(target, &cancel);
                    }
                }
            }
        }
        if let Some(token) = self.reload.take() {
            token.cancel();
        }
    }

    fn classify(&self, path: &Path) -> Option<Target> {
        if path == self.config.path() {
            Some(Target::Config)
        } else if lock(&self.subtitles).contains(path) {
            Some(Target::Subtitle(path.to_path_buf()))
        } else {
            None
        }
    }

    fn fire(&mut self, target: Target, cancel: &CancellationToken) {
        match target {
            Target::Config => {
                if let Some(previous) = self.reload.take() {
                    previous.cancel();
                }
                let token = cancel.child_token();
                self.reload = Some(token.clone());
                let config = Arc::clone(&self.config);
                tokio::spawn(async move {
                    let reader = Arc::clone(&config);
                    let read = tokio::task::spawn_blocking(move || reader.read()).await;
                    if token.is_cancelled() {
                        return;
                    }
                    match read {
                        Ok(Ok(next)) => {
                            if config.publish(next) {
                                tracing::info!(path = %config.path().display(), "configuración recargada");
                            }
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(%err, "config.toml inválido; se conserva la configuración anterior");
                        }
                        Err(err) => tracing::warn!(%err, "falló la lectura de config.toml"),
                    }
                });
            }
            Target::Subtitle(path) => {
                if self.subs_tx.try_send(SubtitleChanged(path)).is_err() {
                    tracing::debug!("cola de subtítulos llena; se descarta el aviso");
                }
            }
        }
    }
}

fn watch_error(err: notify::Error) -> Error {
    Error::Io {
        path: err.paths.first().cloned().unwrap_or_default(),
        source: std::io::Error::other(err.to_string()),
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use antea_core::ports::ConfigStore;

    use super::*;

    fn store_in(dir: &Path, interval: u64) -> Arc<TomlConfigStore> {
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            format!("[resume]\nsave_interval_secs = {interval}\n"),
        )
        .unwrap();
        Arc::new(TomlConfigStore::load_file(&path).unwrap())
    }

    /// Cuenta las publicaciones del `watch` en segundo plano.
    fn count_changes(store: &TomlConfigStore) -> Arc<AtomicUsize> {
        let count = Arc::new(AtomicUsize::new(0));
        let mut rx = store.watch();
        let c = Arc::clone(&count);
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                c.fetch_add(1, Ordering::SeqCst);
            }
        });
        count
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ten_quick_writes_reload_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), 1);
        let changes = count_changes(&store);
        let (_watcher, _subs) =
            FsWatcher::spawn(Arc::clone(&store), DEBOUNCE, CancellationToken::new()).unwrap();
        for i in 2..=11 {
            std::fs::write(
                store.path(),
                format!("[resume]\nsave_interval_secs = {i}\n"),
            )
            .unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert_eq!(changes.load(Ordering::SeqCst), 1);
        assert_eq!(store.current().resume.save_interval_secs, 11);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalid_reload_keeps_valid_config() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), 7);
        let changes = count_changes(&store);
        let (_watcher, _subs) =
            FsWatcher::spawn(Arc::clone(&store), DEBOUNCE, CancellationToken::new()).unwrap();
        std::fs::write(store.path(), "[resume\nroto = ").unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(changes.load(Ordering::SeqCst), 0);
        assert_eq!(store.current().resume.save_interval_secs, 7);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn subtitle_changes_are_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), 5);
        let subs_dir = dir.path().join("videos");
        std::fs::create_dir(&subs_dir).unwrap();
        let srt = subs_dir.join("peli.es.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nhola\n").unwrap();
        let (watcher, mut subs) =
            FsWatcher::spawn(Arc::clone(&store), DEBOUNCE, CancellationToken::new()).unwrap();
        watcher.watch_subtitle(&srt).unwrap();
        // Otros archivos del mismo directorio no cuentan.
        std::fs::write(subs_dir.join("otro.srt"), "x").unwrap();
        for _ in 0..3 {
            std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nadiós\n").unwrap();
        }
        let got = tokio::time::timeout(Duration::from_secs(3), subs.recv())
            .await
            .unwrap();
        assert_eq!(got, Some(SubtitleChanged(srt.clone())));
        let more = tokio::time::timeout(Duration::from_millis(600), subs.recv()).await;
        assert!(more.is_err(), "solo un aviso tras el debounce");
    }
}
