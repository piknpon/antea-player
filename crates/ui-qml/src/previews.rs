//! Miniaturas de la playlist, perezosas y con tope estricto (§3, §4).
//!
//! Solo se generan para las filas visibles (las pide el delegate de QML).
//! Una **segunda instancia headless de mpv** con `vo=image` escribe cada
//! miniatura en `cache_dir/previews` (nunca en RAM); en memoria solo se
//! guardan rutas en un [`ByteLruCache`] cuyo peso es el tamaño del archivo
//! y cuyo tope es `Config.cache.preview_max_bytes`. Expulsar una entrada
//! borra su archivo.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use antea_core::cache::{ByteLruCache, Weighted};
use antea_core::config::Config;
use antea_core::model::{PlayerCommand, PlayerEvent};
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::{EngineMode, MpvEngine};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Capacidad de la cola de peticiones (si se llena, se descartan: al volver
/// a mostrarse la fila se pedirá de nuevo).
pub const REQUEST_CAPACITY: usize = 64;
/// Tiempo máximo para generar una miniatura.
const GENERATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Miniatura en disco.
#[derive(Debug)]
pub struct PreviewFile {
    pub path: PathBuf,
    bytes: usize,
}

impl Weighted for PreviewFile {
    fn weight(&self) -> usize {
        self.bytes
    }
}

/// Miniatura lista: video → archivo de imagen.
pub type Ready = (PathBuf, PathBuf);

/// Atiende peticiones hasta que se cierre `rx` o `cancel`; avisa con
/// `on_ready` (desde tokio) de cada miniatura generada.
pub async fn run(
    mut rx: mpsc::Receiver<PathBuf>,
    cache_dir: PathBuf,
    capacity_bytes: usize,
    on_ready: impl Fn(Ready) -> bool + Send,
    cancel: CancellationToken,
) {
    let dir = cache_dir.join("previews");
    // Las miniaturas de otras sesiones no cuentan en el tope: se descartan.
    let _ = tokio::fs::remove_dir_all(&dir).await;
    if let Err(err) = tokio::fs::create_dir_all(&dir).await {
        tracing::warn!(dir = %dir.display(), %err, "sin miniaturas: no se pudo crear la caché");
        return;
    }
    let mut cache: ByteLruCache<PathBuf, PreviewFile> = ByteLruCache::new(capacity_bytes);
    let mut generator: Option<Generator> = None;
    let mut seq = 0u64;
    loop {
        let video = tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            video = rx.recv() => match video {
                Some(video) => video,
                None => break,
            },
        };
        if let Some(file) = cache.get(&video) {
            if !on_ready((video.clone(), file.path.clone())) {
                break;
            }
            continue;
        }
        let generator = match &mut generator {
            Some(g) => g,
            None => match Generator::new() {
                Ok(g) => generator.insert(g),
                Err(err) => {
                    tracing::warn!(%err, "sin miniaturas: no se pudo iniciar mpv");
                    break;
                }
            },
        };
        seq += 1;
        let Some(file) = generator.generate(&video, &dir, seq).await else {
            continue;
        };
        // Expulsar (y borrar) lo menos usado hasta que quepa.
        while cache.used_bytes() + file.bytes > cache.capacity_bytes() {
            match cache.pop_lru() {
                Some((_, old)) => {
                    let _ = tokio::fs::remove_file(&old.path).await;
                }
                None => break,
            }
        }
        let image = file.path.clone();
        match cache.insert(video.clone(), file) {
            Ok(()) => {
                tracing::debug!(
                    target: "ui",
                    used_bytes = cache.used_bytes(),
                    capacity_bytes = cache.capacity_bytes(),
                    entries = cache.len(),
                    "caché de miniaturas"
                );
                if !on_ready((video, image)) {
                    break;
                }
            }
            Err(too_large) => {
                let _ = tokio::fs::remove_file(&too_large.value.path).await;
            }
        }
    }
}

/// Instancia de mpv dedicada a extraer un frame por archivo.
struct Generator {
    engine: MpvEngine,
    events: mpsc::Receiver<PlayerEvent>,
}

impl Generator {
    fn new() -> antea_core::Result<Self> {
        let config = Config {
            mpv_options: [
                ("vo", "image"),
                ("vo-image-format", "jpg"),
                ("vo-image-jpeg-quality", "75"),
                // 8 bits: el codificador JPEG no admite fuentes de 10 bits (HEVC/AV1 HDR).
                ("vf", "scale=320:-2,format=yuv420p"),
                ("hwdec", "no"),
                ("aid", "no"),
                ("sid", "no"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
            ..Config::default()
        };
        let engine = MpvEngine::new(&config, EngineMode::Headless)?;
        let events = engine.take_events()?;
        Ok(Self { engine, events })
    }

    /// Extrae el frame al 10 % de `video` como `<dir>/<seq>.jpg`.
    async fn generate(&mut self, video: &Path, dir: &Path, seq: u64) -> Option<PreviewFile> {
        let out_dir = dir.join(format!("tmp-{seq}"));
        tokio::fs::create_dir_all(&out_dir).await.ok()?;
        let options = BTreeMap::from([
            ("start".to_owned(), "10%".to_owned()),
            ("frames".to_owned(), "1".to_owned()),
            (
                "vo-image-outdir".to_owned(),
                out_dir.to_string_lossy().into_owned(),
            ),
        ]);
        let sent = self
            .engine
            .send(PlayerCommand::ApplyOptions(options))
            .and_then(|()| self.engine.send(PlayerCommand::Load(video.to_path_buf())));
        let finished = sent.is_ok()
            && tokio::time::timeout(GENERATE_TIMEOUT, async {
                while let Some(event) = self.events.recv().await {
                    if matches!(event, PlayerEvent::EndOfFile { .. }) {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false);
        let result = if finished {
            move_first_image(&out_dir, &dir.join(format!("{seq}.jpg"))).await
        } else {
            tracing::debug!(video = %video.display(), "no se pudo generar la miniatura");
            let _ = self.engine.send(PlayerCommand::Stop);
            None
        };
        let _ = tokio::fs::remove_dir_all(&out_dir).await;
        result
    }
}

async fn move_first_image(out_dir: &Path, target: &Path) -> Option<PreviewFile> {
    let mut entries = tokio::fs::read_dir(out_dir).await.ok()?;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "jpg") {
            tokio::fs::rename(&path, target).await.ok()?;
            let bytes = tokio::fs::metadata(target).await.ok()?.len();
            return Some(PreviewFile {
                path: target.to_path_buf(),
                bytes: usize::try_from(bytes).unwrap_or(usize::MAX),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Genera miniaturas reales de fuentes `lavfi` y comprueba el tope.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn generates_previews_within_the_byte_cap() {
        let cache = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel(REQUEST_CAPACITY);
        let ready: Arc<Mutex<Vec<Ready>>> = Arc::default();
        let sink = Arc::clone(&ready);
        // Tope de ~2 miniaturas: la tercera expulsa a la primera.
        let capacity = 10_000; // cada miniatura de testsrc2 ocupa ~4,2 KB
        let task = tokio::spawn(run(
            rx,
            cache.path().to_path_buf(),
            capacity,
            move |r| {
                sink.lock().unwrap().push(r);
                true
            },
            CancellationToken::new(),
        ));
        for rate in [24, 25, 30] {
            let src = format!("av://lavfi:testsrc2=s=640x360:d=2:r={rate}");
            tx.send(PathBuf::from(src)).await.unwrap();
        }
        drop(tx);
        task.await.unwrap();

        let ready = ready.lock().unwrap();
        assert_eq!(ready.len(), 3, "{ready:?}");
        let dir = cache.path().join("previews");
        let on_disk: u64 = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(on_disk as usize <= capacity, "{on_disk} bytes en disco");
        assert!(!ready[0].1.exists(), "la primera se expulsó y se borró");
        assert!(ready[2].1.exists());
    }
}
