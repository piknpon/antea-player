//! `antea-storage`: persistencia y configuración en disco (XDG, TOML).

pub mod config;
pub mod error;
pub mod library;
pub mod palette;
pub mod paths;
pub mod playlists;
pub mod resume;
pub mod scan;
pub mod session;
pub mod watch;

pub use config::{parse_config, TomlConfigStore};
pub use error::{Error, Result};
pub use library::FsMediaLibrary;
pub use palette::{Palette, PaletteWatcher};
pub use paths::AppPaths;
pub use playlists::FsPlaylistStore;
pub use resume::{canonical_media_path, ResumeStore};
pub use scan::FolderScanner;
pub use session::SessionStore;
pub use watch::FsWatcher;
