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
    let config = Config::default();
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

    f.engine.emit(loaded("/v/a.mkv", 100)).await;
    let commands = f.engine.wait_until(|c| c.iter().any(is_seek)).await;
    assert_eq!(
        commands,
        vec![
            load("/v/a.mkv"),
            PlayerCommand::Seek(SeekTarget::Absolute(secs(30)))
        ]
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
