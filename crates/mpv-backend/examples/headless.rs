//! Reproduce una fuente `lavfi` sin video ni audio e imprime los eventos.
//!
//! ```sh
//! cargo run -p antea-mpv-backend --example headless [URL]
//! ```

use antea_core::config::Config;
use antea_core::model::{PlayerCommand, PlayerEvent};
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::{EngineMode, MpvEngine};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "av://lavfi:testsrc=duration=3".to_owned());
    let engine = MpvEngine::new(&Config::default(), EngineMode::Headless)?;
    let mut events = engine.take_events()?;
    engine.send(PlayerCommand::Load(url.into()))?;
    // Sin runtime de tokio: `blocking_recv` desde el hilo principal.
    while let Some(event) = events.blocking_recv() {
        match &event {
            PlayerEvent::Position(_) => {}
            other => println!("{other:?}"),
        }
        if matches!(event, PlayerEvent::EndOfFile { .. }) {
            break;
        }
    }
    Ok(())
}
