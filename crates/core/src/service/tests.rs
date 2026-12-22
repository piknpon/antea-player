use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;

use super::*;
use crate::config::Config;
use crate::testutil::{FakeEngine, InMemoryLibrary, LibraryOp, StaticConfig};

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

struct Fixture {
    engine: Arc<FakeEngine>,
    library: Arc<InMemoryLibrary>,
    service: PlayerService,
}

fn fixture(library: InMemoryLibrary) -> Fixture {
    fixture_with(library, Config::default())
}

fn fixture_with(library: InMemoryLibrary, config: Config) -> Fixture {
    let engine = Arc::new(FakeEngine::new());
    let library = Arc::new(library);
    let service = PlayerService::new(
        Ports {
            engine: engine.clone(),
            library: library.clone(),
            config: Arc::new(StaticConfig::new(config)),
        },
        Handle::current(),
    );
    Fixture {
        engine,
        library,
        service,
    }
}

fn loaded(path: &str, duration: u64) -> PlayerEvent {
    PlayerEvent::FileLoaded {
        path: path.into(),
        duration: Some(secs(duration)),
    }
}

fn load(path: &str) -> PlayerCommand {
    PlayerCommand::Load(path.into())
}

fn playlist_paths(service: &PlayerService) -> Vec<PathBuf> {
    service.with_playlist(|p| p.items().iter().map(|i| i.path.clone()).collect())
}

fn is_seek(cmd: &PlayerCommand) -> bool {
    matches!(cmd, PlayerCommand::Seek(_))
}

// --- T01-09: abrir con arranque instantáneo --------------------------------

#[tokio::test(start_paused = true)]
async fn load_is_first_even_with_slow_library() {
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv", "b.mkv", "c.mkv"])
            .with_batch_delay(secs(1))
            .with_resume_delay(secs(1)),
    );
    f.service.open("/v/b.mkv").unwrap();
    // Sin esperar nada: el `Load` ya salió y la playlist tiene el ítem actual.
    assert_eq!(f.engine.commands(), vec![load("/v/b.mkv")]);
    assert_eq!(playlist_paths(&f.service), vec![PathBuf::from("/v/b.mkv")]);
    assert_eq!(f.service.subscribe_playlist().borrow().len, 1);

    tokio::time::sleep(secs(3)).await;
    assert_eq!(f.engine.commands()[0], load("/v/b.mkv"));
    assert_eq!(
        playlist_paths(&f.service),
        ["/v/a.mkv", "/v/b.mkv", "/v/c.mkv"].map(PathBuf::from)
    );
    let snapshot = *f.service.subscribe_playlist().borrow();
    assert_eq!((snapshot.len, snapshot.current), (3, Some(1)));
}

#[tokio::test(start_paused = true)]
async fn second_open_cancels_previous_scan() {
    let old: Vec<String> = (0..50).map(|i| format!("old{i}.mkv")).collect();
    let old: Vec<&str> = old.iter().map(String::as_str).collect();
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/old", &old)
            .with_folder("/new", &["x.mkv", "y.mkv"])
            .with_batch_size(5)
            .with_batch_delay(ms(100)),
    );
    f.service.open("/old/old0.mkv").unwrap();
    tokio::time::sleep(ms(250)).await; // llegan un par de lotes de /old
    assert!(f.service.with_playlist(Playlist::len) > 1);

    f.service.open("/new/y.mkv").unwrap();
    tokio::time::sleep(secs(10)).await; // tiempo de sobra para que /old terminara

    assert_eq!(
        playlist_paths(&f.service),
        ["/new/x.mkv", "/new/y.mkv"].map(PathBuf::from)
    );
    assert_eq!(f.service.with_playlist(|p| p.current_index()), Some(1));
    let scans: Vec<LibraryOp> = f
        .library
        .ops()
        .into_iter()
        .filter(|op| matches!(op, LibraryOp::Scan(_)))
        .collect();
    assert_eq!(
        scans,
        vec![
            LibraryOp::Scan("/old".into()),
            LibraryOp::Scan("/new".into())
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn resume_seek_only_after_file_loaded() {
    let point = ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(30), Some(secs(100)));
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv"])
            .with_resume(point),
    );
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();

    tokio::time::sleep(secs(1)).await; // el punto ya se leyó
    assert_eq!(
        f.engine.commands(),
        vec![load("/v/a.mkv")],
        "nada de Seek antes de FileLoaded"
    );

    // Un FileLoaded de otro archivo no dispara el resume.
    f.engine.emit(loaded("/v/other.mkv", 100)).await;
    tokio::time::sleep(ms(10)).await;
    assert!(!f.engine.commands().iter().any(is_seek));

    let resumed = f.service.subscribe_resumed();
    assert_eq!(*resumed.borrow(), None);
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    let commands = f.engine.wait_until(|c| c.iter().any(is_seek)).await;
    assert_eq!(
        commands,
        vec![
            load("/v/a.mkv"),
            PlayerCommand::Seek(SeekTarget::Absolute(secs(30)))
        ]
    );
    assert_eq!(
        *resumed.borrow(),
        Some(ResumeApplied {
            path: "/v/a.mkv".into(),
            position: secs(30)
        }),
        "la UI recibe el aviso de reanudación"
    );
}

#[tokio::test(start_paused = true)]
async fn resume_waits_for_slow_lookup() {
    let point = ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(30), None);
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv"])
            .with_resume(point)
            .with_resume_delay(secs(2)),
    );
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    tokio::time::sleep(secs(1)).await;
    assert!(!f.engine.commands().iter().any(is_seek));
    tokio::time::sleep(secs(2)).await;
    assert_eq!(
        f.engine.commands().last(),
        Some(&PlayerCommand::Seek(SeekTarget::Absolute(secs(30))))
    );
}

#[tokio::test(start_paused = true)]
async fn end_of_file_advances_playlist() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["1.mkv", "2.mkv"]));
    let _streams = f.service.start().unwrap();
    f.service.open("/v/1.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;
    f.engine.emit(loaded("/v/1.mkv", 100)).await;
    f.engine
        .emit(PlayerEvent::EndOfFile {
            reason: EndReason::Eof,
        })
        .await;
    let commands = f.engine.wait_for_commands(2).await;
    assert_eq!(commands, vec![load("/v/1.mkv"), load("/v/2.mkv")]);
    assert_eq!(f.service.with_playlist(|p| p.current_index()), Some(1));
}

#[tokio::test(start_paused = true)]
async fn navigation_and_busy_engine() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["1.mkv", "2.mkv", "3.mkv"]));
    f.service.open("/v/2.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;

    assert_eq!(
        f.service.prev().unwrap().map(|i| i.path),
        Some("/v/1.mkv".into())
    );
    assert_eq!(f.service.prev().unwrap(), None);

    f.engine.set_busy(true);
    assert_eq!(f.service.next(), Err(crate::Error::EngineBusy));
    assert_eq!(
        f.service.with_playlist(|p| p.current_index()),
        Some(0),
        "se deshace"
    );
    assert_eq!(f.service.open("/v/3.mkv"), Err(crate::Error::EngineBusy));
    assert_eq!(
        f.service.with_playlist(Playlist::len),
        3,
        "open fallido no toca la playlist"
    );
    f.engine.set_busy(false);

    assert_eq!(
        f.service.jump(2).unwrap().map(|i| i.path),
        Some("/v/3.mkv".into())
    );
    assert_eq!(f.engine.commands().last(), Some(&load("/v/3.mkv")));
}

#[tokio::test(start_paused = true)]
async fn late_resume_lookup_is_ignored_after_end_of_file() {
    let point = ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(30), None);
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv"])
            .with_resume(point)
            .with_resume_delay(secs(2)),
    );
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine
        .emit(PlayerEvent::EndOfFile {
            reason: EndReason::Eof,
        })
        .await;
    tokio::time::sleep(secs(3)).await;
    assert!(!f.engine.commands().iter().any(is_seek));
}

// --- T01-10: guardado de resume con debounce --------------------------------

#[tokio::test(start_paused = true)]
async fn sixty_seconds_of_playback_save_at_most_13_times() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv"]));
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 3_600)).await;
    for i in 0..=600 {
        f.engine.emit(PlayerEvent::Position(ms(i * 100))).await;
        tokio::time::sleep(ms(100)).await;
    }
    let saves = f.library.save_count();
    assert!((10..=13).contains(&saves), "{saves} guardados");
    let saved = f.library.resume_for(Path::new("/v/a.mkv")).unwrap();
    assert!(
        saved.position >= secs(55),
        "último guardado en {:?}",
        saved.position
    );
}

#[tokio::test(start_paused = true)]
async fn pause_flushes_immediately() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv"]));
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine.emit(PlayerEvent::Position(secs(20))).await;
    f.engine.emit(PlayerEvent::Paused(true)).await;
    tokio::time::sleep(ms(10)).await;
    assert_eq!(f.library.save_count(), 1);
    assert_eq!(
        f.library
            .resume_for(Path::new("/v/a.mkv"))
            .unwrap()
            .position,
        secs(20)
    );
}

#[tokio::test(start_paused = true)]
async fn end_of_file_at_99_percent_clears_resume() {
    let point = ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(50), Some(secs(100)));
    let f = fixture(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv"])
            .with_resume(point),
    );
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    tokio::time::sleep(ms(10)).await; // lectura del resume y escaneo terminados
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine.emit(PlayerEvent::Position(secs(99))).await;
    f.engine
        .emit(PlayerEvent::EndOfFile {
            reason: EndReason::Eof,
        })
        .await;
    tokio::time::sleep(ms(10)).await;
    assert_eq!(f.library.clear_count(), 1);
    assert_eq!(f.library.save_count(), 0);
    assert!(matches!(
        f.library.ops().last(),
        Some(LibraryOp::ClearResume(_))
    ));
    assert!(f.library.resume_for(Path::new("/v/a.mkv")).is_none());
}

#[tokio::test(start_paused = true)]
async fn shutdown_saves_before_debounce_expires() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv"]));
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine.emit(PlayerEvent::Position(secs(42))).await;
    tokio::time::sleep(secs(1)).await; // el debounce (5 s) no ha vencido
    assert_eq!(f.library.save_count(), 0);

    f.service.shutdown().await;
    assert_eq!(f.library.save_count(), 1);
    assert_eq!(
        f.library
            .resume_for(Path::new("/v/a.mkv"))
            .unwrap()
            .position,
        secs(42)
    );
}

#[tokio::test(start_paused = true)]
async fn changing_file_flushes_previous_position() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv", "b.mkv"]));
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine.emit(PlayerEvent::Position(secs(33))).await;
    tokio::time::sleep(ms(10)).await;
    f.service.open("/v/b.mkv").unwrap();
    f.engine.emit(loaded("/v/b.mkv", 100)).await;
    tokio::time::sleep(ms(10)).await;
    assert_eq!(
        f.library
            .resume_for(Path::new("/v/a.mkv"))
            .unwrap()
            .position,
        secs(33)
    );
}

#[tokio::test(start_paused = true)]
async fn resume_disabled_does_nothing() {
    let mut config = Config::default();
    config.resume.enabled = false;
    let point = ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(30), None);
    let f = fixture_with(
        InMemoryLibrary::new()
            .with_folder("/v", &["a.mkv"])
            .with_resume(point),
        config,
    );
    let _streams = f.service.start().unwrap();
    f.service.open("/v/a.mkv").unwrap();
    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    f.engine.emit(PlayerEvent::Position(secs(60))).await;
    tokio::time::sleep(secs(10)).await;
    f.service.shutdown().await;
    assert!(!f.engine.commands().iter().any(is_seek));
    assert!(f
        .library
        .ops()
        .iter()
        .all(|op| matches!(op, LibraryOp::Scan(_))));
}

#[tokio::test(start_paused = true)]
async fn last_end_of_file_marks_playlist_finished() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["1.mkv", "2.mkv"]));
    let _streams = f.service.start().unwrap();
    let mut playlist = f.service.subscribe_playlist();
    f.service.open("/v/2.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;
    assert!(!playlist.borrow_and_update().finished);
    f.engine.emit(loaded("/v/2.mkv", 100)).await;
    f.engine
        .emit(PlayerEvent::EndOfFile {
            reason: EndReason::Eof,
        })
        .await;
    tokio::time::sleep(ms(10)).await;
    assert!(playlist.borrow_and_update().finished);
    // Volver a cargar algo reinicia la marca.
    f.service.prev().unwrap();
    assert!(!playlist.borrow_and_update().finished);
}

#[tokio::test(start_paused = true)]
async fn urls_are_not_scanned() {
    let f = fixture(InMemoryLibrary::new());
    f.service.open("av://lavfi:testsrc").unwrap();
    tokio::time::sleep(ms(10)).await;
    assert!(f
        .library
        .ops()
        .iter()
        .all(|op| !matches!(op, LibraryOp::Scan(_))));
    assert_eq!(f.service.with_playlist(Playlist::len), 1);
}

#[tokio::test(start_paused = true)]
async fn unreadable_files_are_skipped_or_finish() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["1.mkv", "2.mkv"]));
    let _streams = f.service.start().unwrap();
    let playlist = f.service.subscribe_playlist();
    f.service.set_repeat(RepeatMode::One);
    f.service.open("/v/1.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;
    let error = PlayerEvent::EndOfFile {
        reason: EndReason::Error,
    };
    f.engine.emit(error.clone()).await;
    let commands = f.engine.wait_for_commands(2).await;
    assert_eq!(
        commands[1],
        load("/v/2.mkv"),
        "se salta aunque sea RepeatMode::One"
    );

    let single = fixture(InMemoryLibrary::new());
    let _streams = single.service.start().unwrap();
    let playlist_single = single.service.subscribe_playlist();
    single.service.open("av://roto").unwrap();
    single.engine.emit(error).await;
    tokio::time::sleep(ms(10)).await;
    assert!(playlist_single.borrow().finished);
    assert!(!playlist.borrow().finished);
}

#[tokio::test(start_paused = true)]
async fn unreadable_files_are_reported_once_each() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["1.mkv", "2.mkv"]));
    let _streams = f.service.start().unwrap();
    let mut failures = f.service.subscribe_failures();
    assert!(failures.borrow_and_update().is_none());
    f.service.open("/v/1.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;

    // mpv emite el motivo y después el fin de archivo con error.
    f.engine
        .emit(PlayerEvent::Error("unrecognized file format".into()))
        .await;
    f.engine
        .emit(PlayerEvent::EndOfFile {
            reason: EndReason::Error,
        })
        .await;
    tokio::time::timeout(ms(500), failures.changed())
        .await
        .expect("aviso de fallo")
        .unwrap();
    assert_eq!(
        failures.borrow_and_update().clone(),
        Some(PlaybackFailure {
            path: "/v/1.mkv".into(),
            message: "unrecognized file format".into(),
        })
    );

    // Un error de una orden suelta (sin fin de archivo) no es un fallo de reproducción.
    f.engine
        .emit(PlayerEvent::Error("seek: property unavailable".into()))
        .await;
    tokio::time::sleep(ms(10)).await;
    assert!(!failures.has_changed().unwrap());
}

#[tokio::test(start_paused = true)]
async fn session_prefs_are_restored_saved_and_flushed() {
    use crate::model::SessionPrefs;
    let saved = SessionPrefs {
        volume: 40,
        muted: true,
    };
    let f = fixture(InMemoryLibrary::new().with_session(saved));
    let _streams = f.service.start().unwrap();
    let commands = f.engine.wait_for_commands(2).await;
    assert!(
        commands.contains(&PlayerCommand::SetVolume(40)),
        "{commands:?}"
    );
    assert!(
        commands.contains(&PlayerCommand::SetMute(true)),
        "{commands:?}"
    );

    // El motor refleja lo restaurado: no es un cambio que haya que guardar.
    f.engine.emit(PlayerEvent::Volume(40)).await;
    f.engine.emit(PlayerEvent::Muted(true)).await;
    tokio::time::sleep(ms(1_500)).await;
    assert!(!f
        .library
        .ops()
        .iter()
        .any(|op| matches!(op, LibraryOp::SaveSession(_))));

    // Cambio del usuario: se guarda tras el debounce, no antes.
    f.engine.emit(PlayerEvent::Volume(70)).await;
    tokio::time::sleep(ms(500)).await;
    assert_eq!(f.library.session(), Some(saved), "aún dentro del debounce");
    tokio::time::sleep(ms(700)).await;
    assert_eq!(
        f.library.session(),
        Some(SessionPrefs {
            volume: 70,
            muted: true
        })
    );

    // Al apagar se guarda lo pendiente aunque no haya vencido el debounce.
    f.engine.emit(PlayerEvent::Muted(false)).await;
    tokio::time::sleep(ms(10)).await;
    f.service.shutdown().await;
    assert_eq!(
        f.library.session(),
        Some(SessionPrefs {
            volume: 70,
            muted: false
        })
    );
}
