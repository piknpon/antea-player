//! `antea-cli`: reproduce e inspecciona medios con `antea-core` + `antea-mpv-backend`
//! sin abrir la GUI.

mod logging;

use clap::Parser;

/// Reproductor de video antea-player (modo terminal).
#[derive(Debug, Parser)]
#[command(name = "antea-cli", version, about)]
struct Cli {}

fn main() {
    logging::init();
    tracing::debug!(version = env!("CARGO_PKG_VERSION"), "arrancando antea-cli");
    let cli = Cli::parse();
    tracing::debug!(?cli, "argumentos interpretados");
}
