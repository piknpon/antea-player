//! `antea-storage`: persistencia y configuración en disco (XDG, TOML).

pub mod error;
pub mod paths;
pub mod scan;

pub use error::{Error, Result};
pub use paths::AppPaths;
pub use scan::FolderScanner;
