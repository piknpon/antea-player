//! Integración: ejecuta el binario `antea-cli` real (sin GUI).

use std::process::Command;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_antea-cli"));
    // Aislado de la config y el estado del usuario.
    let root = std::env::temp_dir().join(format!("antea-cli-test-{}", std::process::id()));
    cmd.env("ANTEA_CONFIG_DIR", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CACHE_HOME", root.join("cache"))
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
