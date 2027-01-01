//! `antea-cli`: reproduce e inspecciona medios con `antea-core` + `antea-mpv-backend`
//! sin abrir la GUI.

mod app;
mod cmd;
mod exit;
mod logging;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::app::{App, Globals, Library};
use crate::exit::{CliError, Code};

/// Reproductor de video antea-player (modo terminal).
#[derive(Debug, Parser)]
#[command(name = "antea-cli", version, about, propagate_version = true)]
struct Cli {
    /// Archivo config.toml (o directorio que lo contiene) a usar.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    /// No guardar ni aplicar puntos de reproducción.
    #[arg(long, global = true)]
    no_resume: bool,
    /// Sin ventana ni audio (vo=null, ao=null).
    #[arg(long, global = true)]
    headless: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Reproduce un archivo (y el resto de su carpeta), una URL o una playlist .m3u8, con resume.
    /// Con varios, solo esos.
    Play {
        /// Archivos, playlists .m3u8, URLs web (se resuelven con yt-dlp) o URLs de mpv
        /// (p. ej. av://lavfi:testsrc).
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Lista las pistas de audio, video y subtítulos.
    Tracks {
        /// Archivo o URL de mpv.
        file: PathBuf,
        /// Salida en JSON.
        #[arg(long)]
        json: bool,
    },
    /// Muestra duración, pistas, decodificador por hardware y límites de memoria.
    Probe {
        /// Archivo o URL de mpv.
        file: PathBuf,
    },
    /// Muestra lo que yt-dlp sabe de una URL (título, duración, entradas).
    Resolve {
        /// URL web.
        url: String,
        /// Salida en JSON.
        #[arg(long)]
        json: bool,
    },
    /// Gestiona la biblioteca de playlists .m3u8.
    #[command(subcommand)]
    Playlist(cmd::playlist::PlaylistCmd),
}

fn main() -> ExitCode {
    logging::init();
    tracing::debug!(version = env!("CARGO_PKG_VERSION"), "arrancando antea-cli");
    let cli = Cli::parse();
    tracing::debug!(?cli, "argumentos interpretados");
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if err.code != Code::Interrupted {
                eprintln!("antea-cli: {err}");
            }
            err.exit_code()
        }
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("antea-tokio")
        .build()
        .map_err(|e| CliError::new(Code::Failure, format!("no se pudo crear el runtime: {e}")))?;
    let globals = Globals {
        config: cli.config,
        no_resume: cli.no_resume,
        // `tracks` siempre inspecciona sin ventana ni audio.
        headless: cli.headless || matches!(cli.command, Command::Tracks { .. }),
    };
    let result = runtime.block_on(async move {
        match cli.command {
            // Sin motor de mpv: solo configuración, playlists y yt-dlp.
            Command::Resolve { url, json } => {
                cmd::resolve::run(Library::build(&globals)?, &url, json).await
            }
            Command::Playlist(cmd) => cmd::playlist::run(Library::build(&globals)?, cmd).await,
            Command::Play { files } => cmd::play::run(App::build(&globals)?, &files).await,
            Command::Tracks { file, json } => {
                cmd::tracks::run(App::build(&globals)?, &file, json).await
            }
            Command::Probe { file } => cmd::probe::run(App::build(&globals)?, &file).await,
        }
    });
    // La lectura de stdin ocupa un hilo bloqueante que no termina solo: no
    // esperar por él al cerrar.
    runtime.shutdown_timeout(std::time::Duration::from_millis(200));
    result
}
