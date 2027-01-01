use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;

use super::*;
use crate::config::Config;
use crate::m3u::M3u;
use crate::ports::{NoResolver, Resolved};
use crate::testutil::{
    FakeEngine, FakeResolver, InMemoryLibrary, InMemoryPlaylists, LibraryOp, StaticConfig,
};

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

struct Fixture {
    engine: Arc<FakeEngine>,
    library: Arc<InMemoryLibrary>,
    playlists: Arc<InMemoryPlaylists>,
    service: PlayerService,
}

fn fixture(library: InMemoryLibrary) -> Fixture {
    fixture_with(library, Config::default())
}

fn fixture_with(library: InMemoryLibrary, config: Config) -> Fixture {
    fixture_full(
        library,
        config,
        Arc::new(FakeResolver::new()),
        InMemoryPlaylists::new(),
    )
}

fn fixture_full(
    library: InMemoryLibrary,
    config: Config,
    resolver: Arc<dyn MediaResolver>,
    playlists: InMemoryPlaylists,
) -> Fixture {
    let engine = Arc::new(FakeEngine::new());
    let library = Arc::new(library);
    let playlists = Arc::new(playlists);
    let service = PlayerService::new(
        Ports {
            engine: engine.clone(),
            library: library.clone(),
            config: Arc::new(StaticConfig::new(config)),
            resolver,
            playlists: playlists.clone(),
        },
        Handle::current(),
    );
    Fixture {
        engine,
        library,
        playlists,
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
            kind: FailureKind::Playback,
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

// --- T08-05: URLs, playlists .m3u8, biblioteca y edición --------------------

const URL: &str = "https://youtu.be/x";

fn remote(url: &str, title: &str) -> MediaItem {
    MediaItem::remote(url, Some(title.into()), Some(secs(60)))
}

fn with_resolver(resolver: FakeResolver, playlists: InMemoryPlaylists) -> Fixture {
    fixture_full(
        InMemoryLibrary::new().with_folder("/v", &["a.mkv", "b.mkv"]),
        Config::default(),
        Arc::new(resolver),
        playlists,
    )
}

fn origin(service: &PlayerService) -> PlaylistOrigin {
    service.with_playlist(|p| p.origin().clone())
}

fn current_path(service: &PlayerService) -> Option<PathBuf> {
    service.with_playlist(|p| p.current().map(|i| i.path.clone()))
}

fn manual_list(names: &[&str]) -> M3u {
    M3u::Playlist(
        names
            .iter()
            .map(|n| MediaItem::from_path(format!("/l/{n}")))
            .collect(),
    )
}

#[tokio::test(start_paused = true)]
async fn url_is_resolved_then_loaded() {
    let video = remote(URL, "Charla");
    let f = with_resolver(
        FakeResolver::new()
            .with(URL, Ok(Resolved::Single(video.clone())))
            .with_delay(secs(1)),
        InMemoryPlaylists::new(),
    );
    let resolving = f.service.subscribe_resolving();
    f.service.open(URL).unwrap();
    assert_eq!(resolving.borrow().as_deref(), Some(URL));
    tokio::time::sleep(ms(10)).await;
    assert!(f.engine.commands().is_empty(), "no carga antes de resolver");

    assert_eq!(f.engine.wait_for_commands(1).await, [load(URL)]);
    assert_eq!(*resolving.borrow(), None);
    assert_eq!(f.service.with_playlist(|p| p.items().to_vec()), [video]);
    assert_eq!(
        origin(&f.service),
        PlaylistOrigin::Remote {
            url: URL.into(),
            title: None
        }
    );
}

#[tokio::test(start_paused = true)]
async fn remote_playlist_starts_at_its_start_entry() {
    let items = vec![
        remote("https://youtu.be/1", "Uno"),
        remote("https://youtu.be/2", "Dos"),
        remote("https://youtu.be/3", "Tres"),
    ];
    let url = "https://www.youtube.com/watch?v=2&list=L";
    let f = with_resolver(
        FakeResolver::new().with(
            url,
            Ok(Resolved::Playlist {
                title: Some("Lista".into()),
                items: items.clone(),
                start: 1,
            }),
        ),
        InMemoryPlaylists::new(),
    );
    f.service.open(url).unwrap();
    assert_eq!(
        f.engine.wait_for_commands(1).await,
        [load("https://youtu.be/2")]
    );
    assert_eq!(f.service.with_playlist(|p| p.items().to_vec()), items);
    assert_eq!(f.service.with_playlist(Playlist::current_index), Some(1));
    // Las entradas ya resueltas se cargan sin volver a resolver.
    f.service.next().unwrap();
    assert_eq!(f.engine.commands()[1], load("https://youtu.be/3"));
    assert!(matches!(
        origin(&f.service),
        PlaylistOrigin::Remote { title: Some(t), .. } if t == "Lista"
    ));
}

#[tokio::test(start_paused = true)]
async fn a_new_open_cancels_a_pending_resolution() {
    let f = with_resolver(
        FakeResolver::new()
            .with(URL, Ok(Resolved::Single(remote(URL, "Charla"))))
            .with_delay(secs(5)),
        InMemoryPlaylists::new(),
    );
    let resolving = f.service.subscribe_resolving();
    f.service.open(URL).unwrap();
    tokio::time::sleep(secs(1)).await;
    f.service.open("/v/a.mkv").unwrap();
    assert_eq!(*resolving.borrow(), None);
    tokio::time::sleep(secs(10)).await;
    assert_eq!(f.engine.commands(), [load("/v/a.mkv")]);
    assert_eq!(origin(&f.service), PlaylistOrigin::Folder);
    assert_eq!(f.service.with_playlist(Playlist::len), 2);
}

#[tokio::test(start_paused = true)]
async fn without_resolver_urls_load_directly_and_failures_say_why() {
    let f = fixture_full(
        InMemoryLibrary::new(),
        Config::default(),
        Arc::new(NoResolver),
        InMemoryPlaylists::new(),
    );
    let _streams = f.service.start().unwrap();
    let mut failures = f.service.subscribe_failures();
    failures.borrow_and_update();
    f.service.open(URL).unwrap();
    f.engine.wait_until(|c| c.contains(&load(URL))).await;

    f.engine
        .emit(PlayerEvent::Error("loading failed".into()))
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
    let failure = failures.borrow_and_update().clone().unwrap();
    assert_eq!(failure.kind, FailureKind::ResolverMissing);
    assert_eq!(failure.path, PathBuf::from(URL));
}

#[tokio::test(start_paused = true)]
async fn resolve_errors_are_reported_and_keep_the_current_list() {
    let f = with_resolver(
        FakeResolver::new().with(URL, Err(crate::Error::Resolve("Video unavailable".into()))),
        InMemoryPlaylists::new(),
    );
    let mut failures = f.service.subscribe_failures();
    failures.borrow_and_update();
    f.service.open("/v/a.mkv").unwrap();
    f.service.open(URL).unwrap();
    tokio::time::timeout(ms(500), failures.changed())
        .await
        .expect("aviso de fallo")
        .unwrap();
    let failure = failures.borrow_and_update().clone().unwrap();
    assert_eq!(failure.kind, FailureKind::Resolve);
    assert_eq!(failure.message, "Video unavailable");
    assert_eq!(f.engine.commands(), [load("/v/a.mkv")]);
    assert_eq!(current_path(&f.service), Some("/v/a.mkv".into()));
}

#[tokio::test(start_paused = true)]
async fn urls_load_directly_when_ytdl_is_disabled() {
    let mut config = Config::default();
    config.ytdl.enabled = false;
    let f = fixture_full(
        InMemoryLibrary::new(),
        config,
        Arc::new(FakeResolver::new()),
        InMemoryPlaylists::new(),
    );
    f.service.open(URL).unwrap();
    assert_eq!(f.engine.commands(), [load(URL)]);
}

#[tokio::test(start_paused = true)]
async fn m3u8_files_open_as_editable_lists() {
    let f = with_resolver(
        FakeResolver::new(),
        InMemoryPlaylists::new().with_file("/l/lista.M3U8", manual_list(&["z.mkv", "a.mkv"])),
    );
    f.service.open("/l/lista.M3U8").unwrap();
    assert_eq!(f.engine.wait_for_commands(1).await, [load("/l/z.mkv")]);
    assert_eq!(
        playlist_paths(&f.service),
        [PathBuf::from("/l/z.mkv"), PathBuf::from("/l/a.mkv")]
    );
    assert_eq!(
        origin(&f.service),
        PlaylistOrigin::Manual {
            name: None,
            file: Some("/l/lista.M3U8".into())
        }
    );
    assert!(f
        .library
        .ops()
        .iter()
        .all(|op| !matches!(op, LibraryOp::Scan(_))));
}

#[tokio::test(start_paused = true)]
async fn hls_manifests_play_as_a_single_stream() {
    let f = with_resolver(
        FakeResolver::new(),
        InMemoryPlaylists::new().with_file("/l/directo.m3u8", M3u::HlsStream),
    );
    f.service.open("/l/directo.m3u8").unwrap();
    assert_eq!(
        f.engine.wait_for_commands(1).await,
        [load("/l/directo.m3u8")]
    );
    assert_eq!(f.service.with_playlist(Playlist::len), 1);
}

#[tokio::test(start_paused = true)]
async fn empty_or_missing_playlists_are_failures() {
    let f = with_resolver(
        FakeResolver::new(),
        InMemoryPlaylists::new().with_file("/l/vacia.m3u8", M3u::Playlist(Vec::new())),
    );
    let mut failures = f.service.subscribe_failures();
    failures.borrow_and_update();
    for path in ["/l/vacia.m3u8", "/l/no-existe.m3u"] {
        f.service.open(path).unwrap();
        tokio::time::timeout(ms(500), failures.changed())
            .await
            .expect("aviso de fallo")
            .unwrap();
        let failure = failures.borrow_and_update().clone().unwrap();
        assert_eq!(failure.kind, FailureKind::Playlist, "{path}");
        assert_eq!(failure.path, PathBuf::from(path));
    }
    assert!(f.engine.commands().is_empty());
}

#[tokio::test(start_paused = true)]
async fn save_and_reopen_from_the_library() {
    let f = with_resolver(FakeResolver::new(), InMemoryPlaylists::new());
    f.service.open("/v/b.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;
    assert_eq!(
        f.service.with_playlist(Playlist::len),
        2,
        "carpeta escaneada"
    );

    f.service.move_item(1, 0);
    assert!(f.service.with_playlist(Playlist::is_modified));
    f.service.move_item(1, 0);
    let summary = f.service.save_playlist("serie").await.unwrap();
    assert!(!f.service.with_playlist(Playlist::is_modified), "guardada");
    assert_eq!(summary.name, "serie");
    assert_eq!(
        origin(&f.service),
        PlaylistOrigin::Manual {
            name: Some("serie".into()),
            file: Some(summary.path.clone())
        }
    );
    assert_eq!(
        f.playlists.playlist("serie").unwrap(),
        [
            MediaItem::from_path("/v/a.mkv"),
            MediaItem::from_path("/v/b.mkv")
        ]
    );
    assert_eq!(f.service.list_playlists().await.unwrap(), [summary]);

    f.service.open("/v/a.mkv").unwrap();
    f.service.open_playlist("serie");
    f.engine.wait_for_commands(3).await;
    assert_eq!(f.engine.commands()[2], load("/v/a.mkv"));
    assert!(matches!(
        origin(&f.service),
        PlaylistOrigin::Manual { name: Some(n), .. } if n == "serie"
    ));

    f.service
        .rename_playlist("serie", "favoritos")
        .await
        .unwrap();
    assert!(matches!(
        origin(&f.service),
        PlaylistOrigin::Manual { name: Some(n), .. } if n == "favoritos"
    ));
    f.service.delete_playlist("favoritos").await.unwrap();
    assert_eq!(origin(&f.service), PlaylistOrigin::manual());

    f.service
        .export_playlist("/fuera/x.m3u8".into())
        .await
        .unwrap();
    assert_eq!(
        f.playlists.file(Path::new("/fuera/x.m3u8")),
        Some(manual_like(&["/v/a.mkv", "/v/b.mkv"]))
    );
}

fn manual_like(paths: &[&str]) -> M3u {
    M3u::Playlist(paths.iter().map(|p| MediaItem::from_path(*p)).collect())
}

#[tokio::test(start_paused = true)]
async fn editing_keeps_the_current_and_loads_on_removal() {
    let f = with_resolver(
        FakeResolver::new(),
        InMemoryPlaylists::new().with_file("/l/x.m3u8", manual_list(&["a.mkv", "b.mkv", "c.mkv"])),
    );
    f.service.open("/l/x.m3u8").unwrap();
    f.engine.wait_for_commands(1).await;
    f.service.jump(1).unwrap(); // actual: b
    let mut playlist = f.service.subscribe_playlist();
    playlist.borrow_and_update();

    assert!(f.service.move_item(2, 0)); // c a b
    assert!(playlist.has_changed().unwrap());
    assert_eq!(current_path(&f.service), Some("/l/b.mkv".into()));
    assert!(!f.service.move_item(0, 9));

    // Quitar otro no carga nada.
    assert_eq!(
        f.service.remove_item(0).unwrap().map(|i| i.path),
        Some("/l/c.mkv".into())
    );
    assert_eq!(f.engine.commands().len(), 2);
    // Quitar el actual (el último) carga el anterior.
    f.service.remove_item(1).unwrap();
    assert_eq!(f.engine.commands()[2], load("/l/a.mkv"));
    // Vaciar la lista detiene.
    f.service.remove_item(0).unwrap();
    assert_eq!(f.engine.commands()[3], PlayerCommand::Stop);
    assert!(f.service.with_playlist(Playlist::is_empty));
    assert_eq!(f.service.remove_item(0).unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn adding_turns_a_folder_into_a_list_and_completes_urls() {
    let expanded = vec![
        remote("https://youtu.be/p1", "P1"),
        remote("https://youtu.be/p2", "P2"),
    ];
    let f = with_resolver(
        FakeResolver::new()
            .with(URL, Ok(Resolved::Single(remote(URL, "Charla"))))
            .with(
                "https://youtube.com/playlist?list=L",
                Ok(Resolved::Playlist {
                    title: None,
                    items: expanded.clone(),
                    start: 0,
                }),
            ),
        InMemoryPlaylists::new().with_file("/l/otra.m3u8", manual_list(&["z.mkv"])),
    );
    f.service.open("/v/a.mkv").unwrap();
    tokio::time::sleep(ms(10)).await;
    let added = f.service.add_items(vec![
        URL.into(),
        "/v/a.mkv".into(), // repetido
        "https://youtube.com/playlist?list=L".into(),
        "/l/otra.m3u8".into(),
        "/x/suelto.mkv".into(),
    ]);
    assert_eq!(added, 4);
    assert_eq!(origin(&f.service), PlaylistOrigin::manual());
    tokio::time::sleep(ms(10)).await;

    let items = f.service.with_playlist(|p| p.items().to_vec());
    let paths: Vec<_> = items
        .iter()
        .map(|i| i.path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        paths,
        [
            "/v/a.mkv",
            "/v/b.mkv",
            URL,
            "https://youtu.be/p1",
            "https://youtu.be/p2",
            "/l/z.mkv",
            "/x/suelto.mkv",
        ]
    );
    assert_eq!(items[2].title.as_deref(), Some("Charla"));
    assert_eq!(items[2].duration, Some(secs(60)));
    assert_eq!(current_path(&f.service), Some("/v/a.mkv".into()));
    assert_eq!(f.engine.commands(), [load("/v/a.mkv")], "añadir no carga");
}

#[tokio::test(start_paused = true)]
async fn completions_of_a_replaced_list_are_dropped() {
    let f = with_resolver(
        FakeResolver::new()
            .with(URL, Ok(Resolved::Single(remote(URL, "Charla"))))
            .with_delay(secs(1)),
        InMemoryPlaylists::new().with_file(
            "/l/x.m3u8",
            M3u::Playlist(vec![
                MediaItem::from_path("/l/a.mkv"),
                MediaItem::from_path(URL),
            ]),
        ),
    );
    f.service.open("/v/a.mkv").unwrap();
    f.service.add_items(vec![URL.into()]);
    // Antes de que responda el resolvedor, otra lista que también contiene la URL.
    f.service.open("/l/x.m3u8").unwrap();
    f.engine.wait_for_commands(2).await;
    tokio::time::sleep(secs(2)).await;
    let title = f
        .service
        .with_playlist(|p| p.get(1).and_then(|i| i.title.clone()));
    assert_eq!(title, None, "la respuesta era de la lista anterior");
}

// --- Varios archivos a la vez ------------------------------------------------

#[tokio::test(start_paused = true)]
async fn several_files_play_alone_and_in_order() {
    let f =
        fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv", "b.mkv", "c.mkv", "d.mkv"]));
    f.service.open("/v/d.mkv").unwrap();
    let chosen = ["/v/c.mkv", "/w/x.mkv", "/v/a.mkv", "/v/c.mkv"];
    f.service
        .open_all(chosen.iter().map(PathBuf::from).collect())
        .unwrap();
    // Sin esperar nada, como un archivo solo.
    assert_eq!(f.engine.commands().last(), Some(&load("/v/c.mkv")));
    tokio::time::sleep(secs(5)).await;
    // Ni el resto de la carpeta ni el escaneo de la anterior.
    let expected = ["/v/c.mkv", "/w/x.mkv", "/v/a.mkv"].map(PathBuf::from);
    assert_eq!(playlist_paths(&f.service), expected);
    assert_eq!(origin(&f.service), PlaylistOrigin::Selection);
    assert!(!f.service.with_playlist(Playlist::is_modified));
    f.service.on_end_of_file().unwrap();
    assert_eq!(current_path(&f.service), Some("/w/x.mkv".into()));
}

#[tokio::test(start_paused = true)]
async fn one_file_still_brings_its_folder() {
    let f = fixture(InMemoryLibrary::new().with_folder("/v", &["a.mkv", "b.mkv"]));
    f.service.open_all(Vec::new()).unwrap();
    assert!(f.engine.commands().is_empty());
    f.service.open_all(vec!["/v/b.mkv".into()]).unwrap();
    tokio::time::sleep(secs(1)).await;
    assert_eq!(origin(&f.service), PlaylistOrigin::Folder);
    assert_eq!(f.service.with_playlist(Playlist::len), 2);
}

#[tokio::test(start_paused = true)]
async fn a_selection_expands_its_playlists_and_names_its_urls() {
    let video = remote("https://s/v", "Charla");
    let f = with_resolver(
        FakeResolver::new().with("https://s/v", Ok(Resolved::Single(video))),
        InMemoryPlaylists::new().with_file("/l/lista.m3u8", manual_list(&["1.mkv", "2.mkv"])),
    );
    let chosen = ["/l/falta.m3u8", "/l/lista.m3u8", "https://s/v", "/v/3.mkv"];
    f.service
        .open_all(chosen.iter().map(PathBuf::from).collect())
        .unwrap();
    tokio::time::sleep(secs(5)).await;
    let expected = ["/l/1.mkv", "/l/2.mkv", "https://s/v", "/v/3.mkv"].map(PathBuf::from);
    assert_eq!(playlist_paths(&f.service), expected);
    assert_eq!(f.engine.commands(), vec![load("/l/1.mkv")]);
    let title = f.service.with_playlist(|p| p.items()[2].title.clone());
    assert_eq!(title.as_deref(), Some("Charla"));
}

#[tokio::test(start_paused = true)]
async fn a_busy_engine_keeps_the_previous_list() {
    let f = fixture(InMemoryLibrary::new());
    f.service.open("/v/a.mkv").unwrap();
    f.engine.set_busy(true);
    let result = f
        .service
        .open_all(vec!["/v/b.mkv".into(), "/v/c.mkv".into()]);
    assert!(result.is_err());
    assert_eq!(playlist_paths(&f.service), [PathBuf::from("/v/a.mkv")]);
}
