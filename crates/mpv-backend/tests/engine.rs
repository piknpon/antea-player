//! Integración de `MpvEngine` en modo headless (`vo=null`, `ao=null`).

use std::time::{Duration, Instant};

use antea_core::config::Config;
use antea_core::model::{EndReason, PlayerCommand, PlayerEvent, SeekTarget};
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::{EngineMode, MpvEngine};
use tokio::sync::mpsc;

async fn wait_for(
    rx: &mut mpsc::Receiver<PlayerEvent>,
    what: &str,
    pred: impl Fn(&PlayerEvent) -> bool,
) -> PlayerEvent {
    let found = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = rx.recv().await {
            if pred(&event) {
                return Some(event);
            }
        }
        None
    })
    .await;
    match found {
        Ok(Some(event)) => event,
        _ => panic!("no llegó: {what}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn load_seek_volume_stop() {
    let engine = MpvEngine::new(&Config::default(), EngineMode::Headless).unwrap();
    let mut rx = engine.take_events().unwrap();
    assert!(engine.take_events().is_err());

    let path = "av://lavfi:testsrc=duration=30";
    engine.send(PlayerCommand::Load(path.into())).unwrap();
    let loaded = wait_for(&mut rx, "FileLoaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    })
    .await;
    assert!(matches!(loaded, PlayerEvent::FileLoaded { path: p, .. } if p.as_os_str() == path));

    engine
        .send(PlayerCommand::Seek(SeekTarget::Absolute(
            Duration::from_secs(5),
        )))
        .unwrap();
    wait_for(
        &mut rx,
        "Position >= 5 s",
        |e| matches!(e, PlayerEvent::Position(p) if *p >= Duration::from_secs(5)),
    )
    .await;

    engine.send(PlayerCommand::SetVolume(30)).unwrap();
    wait_for(&mut rx, "Volume(30)", |e| *e == PlayerEvent::Volume(30)).await;

    engine.send(PlayerCommand::Stop).unwrap();
    wait_for(&mut rx, "EndOfFile", |e| {
        matches!(
            e,
            PlayerEvent::EndOfFile {
                reason: EndReason::Stop
            }
        )
    })
    .await;

    drop(engine);
    let mut last = None;
    while let Some(event) = rx.recv().await {
        last = Some(event);
    }
    assert_eq!(
        last,
        Some(PlayerEvent::Shutdown),
        "Shutdown es el último evento"
    );
}

#[test]
fn send_does_not_block() {
    let engine = MpvEngine::new(&Config::default(), EngineMode::Headless).unwrap();
    let _rx = engine.take_events().unwrap();
    engine
        .send(PlayerCommand::Load("av://lavfi:testsrc=duration=30".into()))
        .unwrap();
    let mut worst = Duration::ZERO;
    let started = Instant::now();
    let n = 40u32;
    for i in 0..n {
        let t = Instant::now();
        engine
            .send(PlayerCommand::set_volume(i32::try_from(i).unwrap()))
            .unwrap();
        worst = worst.max(t.elapsed());
    }
    let mean = started.elapsed() / n;
    assert!(mean < Duration::from_millis(1), "media {mean:?}");
    assert!(worst < Duration::from_millis(10), "peor {worst:?}");
}

#[test]
fn blocked_options_never_reach_mpv() {
    let mut config = Config::default();
    config.mpv_options.insert("vo".into(), "gpu".into());
    let engine = MpvEngine::new(&config, EngineMode::Gui).unwrap();
    assert_eq!(engine.property("vo").as_deref(), Some("libmpv"));
    assert_eq!(engine.mode(), EngineMode::Gui);
}
