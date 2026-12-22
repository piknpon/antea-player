//! `antea-cli tracks <FILE> [--json]`: pistas del archivo (carga headless en pausa).

use std::path::Path;

use antea_core::model::{TrackInfo, TrackKind};
use antea_core::ports::PlaybackEngine;
use antea_storage::canonical_media_path;

use super::inspect;
use crate::app::App;
use crate::exit::{CliError, CliResult, Code};

pub async fn run(app: App, file: &Path, json: bool) -> CliResult<()> {
    let path = canonical_media_path(file).await;
    let mut events = app.engine.take_events()?;
    let result = inspect::load(&app.engine, &mut events, &path, true).await;
    app.shutdown().await;
    let loaded = result?;
    if json {
        let text = serde_json::to_string_pretty(&loaded.tracks)
            .map_err(|e| CliError::new(Code::Failure, e.to_string()))?;
        println!("{text}");
    } else {
        print!("{}", table(&loaded.tracks));
    }
    Ok(())
}

fn table(tracks: &[TrackInfo]) -> String {
    let rows: Vec<[String; 6]> = tracks
        .iter()
        .map(|t| {
            let kind = match t.kind {
                TrackKind::Video => "video",
                TrackKind::Audio => "audio",
                TrackKind::Sub => "subtítulo",
            };
            let mut flags = Vec::new();
            if t.default {
                flags.push("default");
            }
            if t.selected {
                flags.push("seleccionada");
            }
            if t.external {
                flags.push("externa");
            }
            let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
            [
                t.id.to_string(),
                kind.to_owned(),
                dash(&t.lang),
                dash(&t.title),
                dash(&t.codec),
                flags.join(","),
            ]
        })
        .collect();
    let header = ["ID", "TIPO", "IDIOMA", "TÍTULO", "CÓDEC", "MARCAS"].map(str::to_owned);
    let mut widths = header.clone().map(|h| h.chars().count());
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in std::iter::once(&header).chain(&rows) {
        let line: Vec<String> = row
            .iter()
            .zip(widths)
            .map(|(cell, w)| format!("{cell:<w$}"))
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    if rows.is_empty() {
        out.push_str("(sin pistas)\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_layout() {
        let tracks = vec![
            TrackInfo {
                lang: Some("spa".into()),
                codec: Some("opus".into()),
                selected: true,
                default: true,
                ..TrackInfo::new(1, TrackKind::Audio)
            },
            TrackInfo {
                title: Some("Forzados".into()),
                external: true,
                ..TrackInfo::new(2, TrackKind::Sub)
            },
        ];
        let text = table(&tracks);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("ID  TIPO"));
        assert!(lines[1].contains("audio") && lines[1].ends_with("default,seleccionada"));
        assert!(lines[2].contains("subtítulo") && lines[2].contains("Forzados"));
    }
}
