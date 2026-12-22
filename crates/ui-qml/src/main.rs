//! `antea-player`: interfaz QML de antea-player (Qt 6 + cxx-qt, ver T05-01).

mod logging;

fn main() {
    logging::init();
    tracing::debug!(
        version = env!("CARGO_PKG_VERSION"),
        "arrancando antea-player"
    );
}
