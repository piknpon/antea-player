//! `antea-cli playlist …`: gestiona la biblioteca de playlists `.m3u8`
//! (`$XDG_DATA_HOME/antea-player/playlists`) sin abrir la GUI.
//!
//! Los índices son de 1 en adelante, como los muestra `show`. Los `ITEM` son
//! rutas (se canonizan; un `.m3u8` se sustituye por sus entradas) o URLs (se
//! resuelven con yt-dlp para el título y la duración, salvo `--no-resolve`;
//! una playlist remota se sustituye por sus entradas).

use std::path::{Path, PathBuf};

use antea_core::m3u::M3u;
use antea_core::model::{is_remote, MediaItem};
use antea_core::ports::Resolved;
use antea_storage::canonical_media_path;
use clap::Subcommand;

use super::resolve::{self, duration};
use crate::app::Library;
use crate::exit::{CliError, CliResult, Code};

/// Subcomandos de `playlist`.
#[derive(Debug, Subcommand)]
pub enum PlaylistCmd {
    /// Lista las playlists de la biblioteca.
    List,
    /// Muestra las entradas de una playlist.
    Show {
        /// Nombre de la playlist.
        name: String,
    },
    /// Crea una playlist (falla si ya existe).
    Create {
        /// Nombre de la playlist.
        name: String,
        /// Archivos, URLs o playlists que añadir.
        items: Vec<String>,
        /// No consultar yt-dlp: las URLs se guardan sin título.
        #[arg(long)]
        no_resolve: bool,
    },
    /// Añade entradas al final (las repetidas se descartan).
    Add {
        /// Nombre de la playlist.
        name: String,
        /// Archivos, URLs o playlists que añadir.
        #[arg(required = true)]
        items: Vec<String>,
        /// No consultar yt-dlp: las URLs se guardan sin título.
        #[arg(long)]
        no_resolve: bool,
    },
    /// Quita una entrada (posición desde 1, como en `show`).
    Remove {
        /// Nombre de la playlist.
        name: String,
        /// Posición (desde 1).
        index: usize,
    },
    /// Mueve una entrada a otra posición (desde 1).
    Move {
        /// Nombre de la playlist.
        name: String,
        /// Posición actual (desde 1).
        from: usize,
        /// Posición nueva (desde 1).
        to: usize,
    },
    /// Renombra una playlist.
    Rename {
        /// Nombre actual.
        from: String,
        /// Nombre nuevo.
        to: String,
    },
    /// Borra una playlist.
    Delete {
        /// Nombre de la playlist.
        name: String,
    },
    /// Copia un .m3u/.m3u8 a la biblioteca (por defecto con su nombre de archivo).
    Import {
        /// Archivo .m3u o .m3u8.
        file: PathBuf,
        /// Nombre en la biblioteca.
        name: Option<String>,
    },
    /// Escribe una playlist de la biblioteca en un archivo .m3u8.
    Export {
        /// Nombre de la playlist.
        name: String,
        /// Archivo de destino.
        file: PathBuf,
    },
}

pub async fn run(library: Library, cmd: PlaylistCmd) -> CliResult<()> {
    let store = &library.playlists;
    match cmd {
        PlaylistCmd::List => {
            for summary in store.list().await? {
                println!("{}\t{}", summary.name, summary.path.display());
            }
        }
        PlaylistCmd::Show { name } => {
            let stored = store.load(&name).await?;
            for (idx, item) in stored.items.iter().enumerate() {
                println!(
                    "{:>4}. {} [{}] {}",
                    idx + 1,
                    item.display_title(),
                    duration(item),
                    item.path.display()
                );
            }
        }
        PlaylistCmd::Create {
            name,
            items,
            no_resolve,
        } => {
            if tokio::fs::try_exists(store.path_of(&name)?)
                .await
                .unwrap_or(false)
            {
                return Err(CliError::new(
                    Code::Failure,
                    format!("ya existe la playlist «{name}»"),
                ));
            }
            let items = dedup(collect(&library, &items, no_resolve).await?);
            let summary = store.save(&name, &items).await?;
            println!(
                "creada «{}» ({} entradas): {}",
                summary.name,
                items.len(),
                summary.path.display()
            );
        }
        PlaylistCmd::Add {
            name,
            items,
            no_resolve,
        } => {
            let mut stored = store.load(&name).await?.items;
            let before = stored.len();
            stored.extend(collect(&library, &items, no_resolve).await?);
            let stored = dedup(stored);
            store.save(&name, &stored).await?;
            println!("añadidas {} entradas a «{name}»", stored.len() - before);
        }
        PlaylistCmd::Remove { name, index } => {
            let mut items = store.load(&name).await?.items;
            let idx = position(index, items.len())?;
            let removed = items.remove(idx);
            store.save(&name, &items).await?;
            println!("quitada: {}", removed.display_title());
        }
        PlaylistCmd::Move { name, from, to } => {
            let mut items = store.load(&name).await?.items;
            let from = position(from, items.len())?;
            let to = position(to, items.len())?;
            let item = items.remove(from);
            items.insert(to, item);
            store.save(&name, &items).await?;
        }
        PlaylistCmd::Rename { from, to } => {
            let summary = store.rename(&from, &to).await?;
            println!("{}", summary.path.display());
        }
        PlaylistCmd::Delete { name } => store.delete(&name).await?,
        PlaylistCmd::Import { file, name } => {
            let file = canonical_media_path(&file).await;
            let M3u::Playlist(items) = store.load_file(&file).await? else {
                return Err(CliError::new(
                    Code::Failure,
                    format!("{} es un stream HLS, no una playlist", file.display()),
                ));
            };
            let name = match name {
                Some(name) => name,
                None => file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            };
            let summary = store.save(&name, &dedup(items)).await?;
            println!("importada «{}»: {}", summary.name, summary.path.display());
        }
        PlaylistCmd::Export { name, file } => {
            let items = store.load(&name).await?.items;
            store.save_file(&file, &items).await?;
        }
    }
    Ok(())
}

/// Índice humano (desde 1) → índice del vector.
fn position(index: usize, len: usize) -> CliResult<usize> {
    if (1..=len).contains(&index) {
        Ok(index - 1)
    } else {
        Err(CliError::new(
            Code::Failure,
            format!("posición {index} fuera de rango (1..={len})"),
        ))
    }
}

/// Quita rutas repetidas conservando la primera aparición.
fn dedup(items: Vec<MediaItem>) -> Vec<MediaItem> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.path.clone()))
        .collect()
}

/// Convierte los argumentos en entradas (ver la documentación del módulo).
async fn collect(
    library: &Library,
    args: &[String],
    no_resolve: bool,
) -> CliResult<Vec<MediaItem>> {
    let mut out = Vec::new();
    for arg in args {
        let path = Path::new(arg);
        if is_remote(path) {
            out.extend(remote(library, arg, no_resolve).await?);
            continue;
        }
        let path = canonical_media_path(path).await;
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Err(CliError::new(
                Code::Failure,
                format!("no existe: {}", path.display()),
            ));
        }
        let is_playlist = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
        match is_playlist {
            true => match library.playlists.load_file(&path).await? {
                M3u::Playlist(items) => out.extend(items),
                M3u::HlsStream => out.push(MediaItem::from_path(path)),
            },
            false => out.push(MediaItem::from_path(path)),
        }
    }
    Ok(out)
}

async fn remote(library: &Library, url: &str, no_resolve: bool) -> CliResult<Vec<MediaItem>> {
    let web = url.to_ascii_lowercase();
    if no_resolve || !(web.starts_with("http://") || web.starts_with("https://")) {
        return Ok(vec![MediaItem::from_path(url)]);
    }
    match resolve::resolve(library, url).await? {
        Resolved::Single(item) => Ok(vec![item]),
        Resolved::Playlist { items, .. } => Ok(items),
    }
}
