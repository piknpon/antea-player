//! Integración: ejecuta el binario `antea-cli` real (sin GUI).

use std::process::Command;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_antea-cli"));
    // Aislado de la config y el estado del usuario.
    let root = std::env::temp_dir().join(format!("antea-cli-test-{}", std::process::id()));
    cmd.env("ANTEA_CONFIG_DIR", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env_remove("ANTEA_LOG");
    cmd
}

#[test]
fn help_lists_subcommands() {
    let out = cli().arg("--help").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for sub in [
        "play",
        "tracks",
        "probe",
        "--config",
        "--no-resume",
        "--headless",
        "resolve",
        "playlist",
    ] {
        assert!(text.contains(sub), "falta {sub} en:\n{text}");
    }
}

#[test]
fn play_headless_lavfi_exits_zero() {
    let status = cli()
        .args(["play", "--headless", "av://lavfi:testsrc=duration=1"])
        .status()
        .unwrap();
    assert!(status.success(), "{status:?}");
}

#[test]
fn play_goes_through_every_file_and_skips_the_missing() {
    let status = cli()
        .args(["play", "--headless", "av://lavfi:testsrc=duration=0.3"])
        .args(["/no/existe/video.mkv", "av://lavfi:testsrc2=duration=0.3"])
        .status()
        .unwrap();
    assert!(status.success(), "{status:?}");
    let status = cli().args(["play", "--headless"]).status().unwrap();
    assert_eq!(status.code(), Some(2), "hace falta al menos uno");
}

#[test]
fn missing_file_exits_one() {
    let status = cli()
        .args(["play", "--headless", "/no/existe/video.mkv"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}

#[test]
fn invalid_config_exits_three() {
    let dir = std::env::temp_dir().join(format!("antea-cli-badcfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("config.toml");
    std::fs::write(&file, "[resume\n").unwrap();
    let status = cli()
        .arg("--config")
        .arg(&file)
        .args(["play", "--headless", "x"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(3));
}

#[test]
fn bad_usage_exits_two() {
    let status = cli().arg("volar").status().unwrap();
    assert_eq!(status.code(), Some(2));
}

#[test]
fn tracks_json_has_a_video_track() {
    let out = cli()
        .args(["tracks", "av://lavfi:testsrc", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    let tracks: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON válido");
    let videos = tracks
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["kind"] == "video")
        .count();
    assert!(videos >= 1, "{tracks}");
}

#[test]
fn probe_headless_reports_memory_limits() {
    let out = cli()
        .args(["probe", "--headless", "av://lavfi:testsrc=duration=3"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("demuxer-max-bytes:      64 MiB"), "{text}");
    assert!(text.contains("hwdec (pedido):         auto-safe"), "{text}");
}

// --- URLs y playlists (T08-09) ----------------------------------------------

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// yt-dlp falso, creado una sola vez (escribir un ejecutable mientras otros
/// tests lanzan procesos puede dar `ETXTBSY`).
fn fake_ytdlp() -> &'static Path {
    static FAKE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_dir, path) = FAKE.get_or_init(|| {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yt-dlp");
        std::fs::write(&path, FAKE_YTDLP).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, path)
    });
    path
}

const FAKE_YTDLP: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2026.12.01"; exit 0; fi
for last; do :; done
case "$last" in
  https://fake/video)
    printf '%s' '{"id":"v","title":"Charla","duration":61,"webpage_url":"https://fake/video"}' ;;
  https://fake/list)
    printf '%s' '{"_type":"playlist","title":"Lista","entries":[
      {"id":"1","title":"Uno","url":"https://fake/1","duration":10},
      {"id":"2","title":"Dos","url":"https://fake/2"}]}' ;;
  *) echo "ERROR: Unsupported URL: $last" >&2; exit 1 ;;
esac
"#;

/// Raíz XDG propia y config con el yt-dlp indicado.
struct Sandbox {
    root: tempfile::TempDir,
}

impl Sandbox {
    fn new(ytdlp: &Path) -> Self {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.toml"),
            format!("[ytdl]\npath = {:?}\n", ytdlp.display().to_string()),
        )
        .unwrap();
        Self { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_antea-cli"));
        cmd.env("ANTEA_CONFIG_DIR", self.path("config"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_CACHE_HOME", self.path("cache"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env_remove("ANTEA_LOG");
        cmd
    }

    /// Ejecuta y devuelve stdout; falla el test si el código no es `code`.
    fn run(&self, args: &[&str], code: i32) -> String {
        let out = self.cli().args(args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn stderr(&self, args: &[&str]) -> String {
        let out = self.cli().args(args).output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    }
}

#[test]
fn resolve_prints_video_and_playlist() {
    let sb = Sandbox::new(fake_ytdlp());
    let json: serde_json::Value =
        serde_json::from_str(&sb.run(&["resolve", "--json", "https://fake/video"], 0)).unwrap();
    assert_eq!(json["type"], "video");
    assert_eq!(json["title"], "Charla");
    assert_eq!(json["duration"], 61.0);

    let text = sb.run(&["resolve", "https://fake/list"], 0);
    assert!(text.contains("playlist: Lista (2 entradas)"), "{text}");
    assert!(text.contains("Uno [0:10.0] https://fake/1"), "{text}");

    let err = sb.stderr(&["resolve", "https://fake/otra"]);
    assert!(err.contains("Unsupported URL"), "{err}");
}

#[test]
fn resolve_without_ytdlp_explains_how_to_fix_it() {
    let sb = Sandbox::new(Path::new("/no/existe/yt-dlp"));
    sb.run(&["resolve", "https://fake/video"], 1);
    let err = sb.stderr(&["resolve", "https://fake/video"]);
    assert!(err.contains("yt-dlp"), "{err}");
    assert!(err.contains("[ytdl] path"), "{err}");
}

#[test]
fn playlist_lifecycle() {
    let sb = Sandbox::new(fake_ytdlp());
    let videos = sb.path("videos");
    std::fs::create_dir_all(&videos).unwrap();
    for name in ["a.mkv", "b.mkv"] {
        std::fs::write(videos.join(name), b"").unwrap();
    }
    let a = videos.join("a.mkv");
    let a = a.to_str().unwrap();
    let b = videos.join("b.mkv");
    let b = b.to_str().unwrap();

    let out = sb.run(&["playlist", "create", "serie", a, "https://fake/video"], 0);
    assert!(out.contains("creada «serie» (2 entradas)"), "{out}");
    sb.run(&["playlist", "create", "serie"], 1); // ya existe
    sb.run(&["playlist", "add", "serie", b, a, "https://fake/list"], 0);
    sb.run(&["playlist", "add", "serie", "/no/existe.mkv"], 1);

    let show = sb.run(&["playlist", "show", "serie"], 0);
    let lines: Vec<&str> = show.lines().collect();
    assert_eq!(
        lines.len(),
        5,
        "a, Charla, b, Uno, Dos (sin repetir a):\n{show}"
    );
    assert!(
        lines[1].contains("Charla [1:01.0] https://fake/video"),
        "{show}"
    );
    assert!(lines[3].contains("Uno"), "{show}");

    sb.run(&["playlist", "move", "serie", "5", "1"], 0);
    sb.run(&["playlist", "remove", "serie", "2"], 0); // quita a.mkv
    sb.run(&["playlist", "remove", "serie", "9"], 1);
    let show = sb.run(&["playlist", "show", "serie"], 0);
    assert!(show.lines().next().unwrap().contains("Dos"), "{show}");
    assert!(!show.contains("a.mkv"), "{show}");

    let exported = sb.path("fuera/copia.m3u8");
    sb.run(
        &["playlist", "export", "serie", exported.to_str().unwrap()],
        0,
    );
    sb.run(
        &["playlist", "import", exported.to_str().unwrap(), "copia"],
        0,
    );
    sb.run(&["playlist", "rename", "serie", "favoritos"], 0);
    let list = sb.run(&["playlist", "list"], 0);
    let names: Vec<&str> = list
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    assert_eq!(names, ["copia", "favoritos"]);
    assert_eq!(
        sb.run(&["playlist", "show", "copia"], 0),
        sb.run(&["playlist", "show", "favoritos"], 0)
    );
    sb.run(&["playlist", "delete", "copia"], 0);
    sb.run(&["playlist", "show", "copia"], 1);
    sb.run(&["playlist", "create", "a/b"], 1);
}

#[test]
fn urls_are_kept_bare_with_no_resolve() {
    let sb = Sandbox::new(Path::new("/no/existe/yt-dlp"));
    sb.run(
        &[
            "playlist",
            "create",
            "web",
            "--no-resolve",
            "https://fake/video",
        ],
        0,
    );
    let show = sb.run(&["playlist", "show", "web"], 0);
    assert!(
        show.contains("https://fake/video [--:--] https://fake/video"),
        "{show}"
    );
}

#[test]
fn play_headless_m3u8_plays_every_entry() {
    let sb = Sandbox::new(fake_ytdlp());
    let list = sb.path("lista.m3u8");
    std::fs::write(
        &list,
        "#EXTM3U\nav://lavfi:testsrc=duration=1\nav://lavfi:testsrc=duration=1:rate=10\n",
    )
    .unwrap();
    sb.run(&["play", "--headless", list.to_str().unwrap()], 0);
}

#[test]
fn play_empty_playlist_exits_one() {
    let sb = Sandbox::new(fake_ytdlp());
    let list = sb.path("vacia.m3u8");
    std::fs::write(&list, "#EXTM3U\n").unwrap();
    sb.run(&["play", "--headless", list.to_str().unwrap()], 1);
    let err = sb.stderr(&["play", "--headless", list.to_str().unwrap()]);
    assert!(err.contains("vacía"), "{err}");
}

#[test]
fn play_unresolvable_url_exits_one() {
    let sb = Sandbox::new(fake_ytdlp());
    let err = sb.stderr(&["play", "--headless", "https://fake/otra"]);
    assert!(err.contains("no se pudo resolver"), "{err}");
    assert!(err.contains("Unsupported URL"), "{err}");
}
