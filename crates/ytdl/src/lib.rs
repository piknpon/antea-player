//! `antea-ytdl`: [`MediaResolver`] sobre yt-dlp.
//!
//! Lanza `yt-dlp -J --flat-playlist --no-warnings -- <url>` como proceso
//! externo (sin shell) y convierte su JSON en [`Resolved`]. La reproducción
//! de cada URL la hace después el `ytdl_hook` de mpv; aquí solo se obtienen
//! título, duración y, en una playlist, sus entradas.
//!
//! **Límites:** solo URLs `http(s)`; la URL va tras `--` (no puede pasar por
//! una opción); tiempo máximo configurable; salida estándar acotada a
//! [`MAX_STDOUT_BYTES`] y de error a [`MAX_STDERR_BYTES`] (se conserva el
//! final); el proceso muere si se cancela o vence el tiempo (`kill_on_drop`).

mod json;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use antea_core::config::YtdlSettings;
use antea_core::ports::{BoxFuture, MediaResolver, Resolved};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// Ejecutable por defecto (se busca en el `PATH`).
pub const DEFAULT_PROGRAM: &str = "yt-dlp";
/// Tope de la salida estándar (el JSON de una playlist grande ronda pocos MiB).
pub const MAX_STDOUT_BYTES: usize = 32 * 1024 * 1024;
/// Tope de la salida de error que se conserva (el final).
pub const MAX_STDERR_BYTES: usize = 64 * 1024;
/// Tiempo máximo de `yt-dlp --version`.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// Error del adaptador de yt-dlp.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No se encontró el ejecutable.
    #[error("no se encontró yt-dlp ({0})")]
    NotFound(PathBuf),
    /// No se pudo lanzar el proceso.
    #[error("no se pudo ejecutar yt-dlp: {0}")]
    Spawn(#[source] std::io::Error),
    /// Solo se resuelven URLs `http(s)`.
    #[error("URL no admitida: {0}")]
    Unsupported(String),
    /// Venció el tiempo máximo.
    #[error("yt-dlp no respondió en {0:?}")]
    Timeout(Duration),
    /// yt-dlp terminó con error (mensaje de su salida de error).
    #[error("{0}")]
    Failed(String),
    /// La salida superó [`MAX_STDOUT_BYTES`].
    #[error("la respuesta de yt-dlp supera {MAX_STDOUT_BYTES} bytes")]
    TooLarge,
    /// La salida no se pudo interpretar.
    #[error("{0}")]
    Invalid(String),
    /// Se canceló.
    #[error("cancelado")]
    Cancelled,
}

impl From<Error> for antea_core::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NotFound(_) => antea_core::Error::ResolverUnavailable,
            Error::Cancelled => antea_core::Error::Cancelled,
            other => antea_core::Error::Resolve(other.to_string()),
        }
    }
}

/// Resolvedor de URLs con yt-dlp.
#[derive(Debug, Clone)]
pub struct YtDlpResolver {
    program: PathBuf,
    timeout: Duration,
}

impl YtDlpResolver {
    /// Resolvedor con los ajustes de `[ytdl]` (ejecutable y tiempo máximo).
    pub fn new(settings: &YtdlSettings) -> Self {
        Self {
            program: settings
                .path
                .clone()
                .unwrap_or_else(|| PathBuf::from(DEFAULT_PROGRAM)),
            timeout: settings.timeout(),
        }
    }

    /// Ejecutable que se lanza.
    pub fn program(&self) -> &std::path::Path {
        &self.program
    }

    /// Resuelve `url` (ver la documentación del crate).
    pub async fn resolve_url(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<Resolved, Error> {
        if !json::is_web(url) {
            return Err(Error::Unsupported(url.to_owned()));
        }
        let args = ["-J", "--flat-playlist", "--no-warnings", "--", url];
        let run = self.run(&args);
        let output = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(Error::Cancelled),
            output = tokio::time::timeout(self.timeout, run) => {
                output.map_err(|_| Error::Timeout(self.timeout))??
            }
        };
        json::parse(&output, url).map_err(Error::Invalid)
    }

    /// Versión de yt-dlp (`yt-dlp --version`).
    pub async fn version(&self) -> Result<String, Error> {
        let output = tokio::time::timeout(VERSION_TIMEOUT, self.run(&["--version"]))
            .await
            .map_err(|_| Error::Timeout(VERSION_TIMEOUT))??;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    /// Ejecuta yt-dlp y devuelve su salida estándar si termina con éxito.
    /// Al soltar el futuro (cancelación, tiempo) el proceso muere.
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, Error> {
        let mut child = Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| match err.kind() {
                std::io::ErrorKind::NotFound => Error::NotFound(self.program.clone()),
                _ => Error::Spawn(err),
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or(Error::Invalid("sin salida".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(Error::Invalid("sin salida".into()))?;
        // Si la salida se pasa del tope, `try_join!` corta y `child` muere al soltarse.
        let (out, err) = tokio::try_join!(read_capped(stdout), read_tail(stderr))?;
        let status = child.wait().await.map_err(Error::Spawn)?;
        if status.success() {
            Ok(out)
        } else {
            let message = error_message(&err).unwrap_or_else(|| match status.code() {
                Some(code) => format!("yt-dlp terminó con el código {code}"),
                None => "yt-dlp terminó por una señal".to_owned(),
            });
            Err(Error::Failed(message))
        }
    }
}

impl MediaResolver for YtDlpResolver {
    fn resolve(
        &self,
        url: String,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, antea_core::Result<Resolved>> {
        Box::pin(async move {
            let resolved = self.resolve_url(&url, &cancel).await;
            if let Err(err) = &resolved {
                tracing::debug!(%url, %err, "yt-dlp no resolvió la URL");
            }
            Ok(resolved?)
        })
    }
}

/// Lee todo hasta [`MAX_STDOUT_BYTES`]; más es [`Error::TooLarge`].
async fn read_capped(reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let limit = u64::try_from(MAX_STDOUT_BYTES).unwrap_or(u64::MAX);
    reader
        .take(limit + 1)
        .read_to_end(&mut out)
        .await
        .map_err(Error::Spawn)?;
    if out.len() > MAX_STDOUT_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(out)
}

/// Lee todo y conserva los últimos [`MAX_STDERR_BYTES`] (sin bloquear al hijo).
async fn read_tail(mut reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, Error> {
    let mut tail = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk).await.map_err(Error::Spawn)?;
        if n == 0 {
            return Ok(tail);
        }
        tail.extend_from_slice(&chunk[..n]);
        if tail.len() > MAX_STDERR_BYTES {
            tail.drain(..tail.len() - MAX_STDERR_BYTES);
        }
    }
}

/// Último `ERROR: …` de yt-dlp o, si no hay, la última línea no vacía; sin
/// los prefijos de la herramienta (`ERROR:`, `[extractor] id:`), para que la
/// UI pueda reconocer y traducir los motivos habituales.
fn error_message(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("ERROR:"))
        .or_else(|| lines.last().copied())
        .map(|line| strip_extractor(line.trim()).to_owned())
}

/// `[youtube] abc: Video unavailable` → `Video unavailable`.
fn strip_extractor(message: &str) -> &str {
    let Some(rest) = message.strip_prefix('[') else {
        return message;
    };
    let Some((_, rest)) = rest.split_once("] ") else {
        return message;
    };
    match rest.split_once(": ") {
        Some((_, reason)) if !reason.trim().is_empty() => reason.trim(),
        _ => message,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::OnceLock;

    use super::*;

    /// yt-dlp falso. Se crea una sola vez: escribir un ejecutable mientras
    /// otro hilo lanza procesos puede dar `ETXTBSY`.
    fn fake() -> &'static Path {
        static FAKE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
        let (_dir, path) = FAKE.get_or_init(|| {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("yt-dlp");
            std::fs::write(&path, FAKE_SCRIPT).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            (dir, path)
        });
        path
    }

    const FAKE_SCRIPT: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo " 2026.12.01 "; exit 0; fi
for last; do :; done
case "$last" in
  https://fake/video)
    printf '%s' '{"id":"abc","title":"Charla","duration":61,"webpage_url":"https://www.youtube.com/watch?v=abc"}' ;;
  https://fake/args)
    printf '{"title":"%s"}' "$*" ;;
  https://fake/fail)
    echo "[youtube] abc: Downloading webpage" >&2
    echo "ERROR: [youtube] abc: Video unavailable" >&2
    exit 1 ;;
  https://fake/silent-fail) exit 3 ;;
  https://fake/hang) exec sleep 30 ;;
  https://fake/huge) head -c 40000000 /dev/zero ;;
  https://fake/garbage) echo "no json" ;;
esac
"#;

    fn resolver(timeout_secs: u64) -> YtDlpResolver {
        YtDlpResolver::new(&YtdlSettings {
            path: Some(fake().to_path_buf()),
            timeout_secs,
            ..YtdlSettings::default()
        })
    }

    async fn resolve(url: &str) -> Result<Resolved, Error> {
        resolver(10)
            .resolve_url(url, &CancellationToken::new())
            .await
    }

    #[tokio::test]
    async fn resolves_a_video() {
        let Ok(Resolved::Single(item)) = resolve("https://fake/video").await else {
            panic!("no es un video");
        };
        assert_eq!(item.title.as_deref(), Some("Charla"));
        assert_eq!(item.duration, Some(Duration::from_secs(61)));
    }

    #[tokio::test]
    async fn url_goes_after_double_dash() {
        let Ok(Resolved::Single(item)) = resolve("https://fake/args").await else {
            panic!("no es un video");
        };
        assert_eq!(
            item.title.as_deref(),
            Some("-J --flat-playlist --no-warnings -- https://fake/args")
        );
    }

    #[tokio::test]
    async fn failures_carry_the_ytdlp_message() {
        let err = resolve("https://fake/fail").await.unwrap_err();
        assert_eq!(err.to_string(), "Video unavailable");
        assert_eq!(
            antea_core::Error::from(err),
            antea_core::Error::Resolve("Video unavailable".into())
        );
        let err = resolve("https://fake/silent-fail").await.unwrap_err();
        assert_eq!(err.to_string(), "yt-dlp terminó con el código 3");
        assert!(matches!(
            resolve("https://fake/garbage").await,
            Err(Error::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn only_web_urls() {
        for url in [
            "file:///etc/passwd",
            "-o/tmp/x",
            "av://lavfi:testsrc",
            "/v/a.mkv",
        ] {
            assert!(
                matches!(resolve(url).await, Err(Error::Unsupported(_))),
                "{url}"
            );
        }
    }

    #[tokio::test]
    async fn timeout_kills_the_process() {
        let started = std::time::Instant::now();
        let err = resolver(1)
            .resolve_url("https://fake/hang", &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Timeout(_)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn cancellation_stops_waiting() {
        let cancel = CancellationToken::new();
        let resolver = resolver(30);
        let pending = resolver.resolve_url("https://fake/hang", &cancel);
        let started = std::time::Instant::now();
        let cancel_soon = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cancel.cancel();
        };
        let (result, ()) = tokio::join!(pending, cancel_soon);
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn huge_output_is_rejected() {
        assert!(matches!(
            resolve("https://fake/huge").await,
            Err(Error::TooLarge)
        ));
    }

    #[tokio::test]
    async fn missing_binary_means_unavailable() {
        let resolver = YtDlpResolver::new(&YtdlSettings {
            path: Some("/no/existe/yt-dlp".into()),
            ..YtdlSettings::default()
        });
        let err = resolver
            .resolve("https://fake/video".into(), CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(err, antea_core::Error::ResolverUnavailable);
        assert!(matches!(resolver.version().await, Err(Error::NotFound(_))));
    }

    #[tokio::test]
    async fn reports_the_version() {
        assert_eq!(resolver(10).version().await.unwrap(), "2026.12.01");
    }

    #[test]
    fn error_message_prefers_the_last_error_line() {
        assert_eq!(
            error_message(b"ERROR: uno\nWARNING: x\nERROR: dos\n\n").as_deref(),
            Some("dos")
        );
        assert_eq!(
            error_message(b"algo\n  final  \n").as_deref(),
            Some("final")
        );
        assert_eq!(error_message(b""), None);
        assert_eq!(
            error_message(b"ERROR: [youtube] abc: Private video. Sign in").as_deref(),
            Some("Private video. Sign in")
        );
        assert_eq!(
            error_message(b"ERROR: Unsupported URL: https://x").as_deref(),
            Some("Unsupported URL: https://x")
        );
        assert_eq!(error_message(b"ERROR: [raro]").as_deref(), Some("[raro]"));
    }
}
