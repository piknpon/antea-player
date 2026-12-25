//! Puertos (traits) que implementan los adaptadores.
//!
//! **Decisión sobre asincronía:** los métodos asíncronos devuelven
//! [`BoxFuture`] en lugar de `async fn` en el trait, para que los puertos sigan
//! siendo *object-safe* (`Arc<dyn …>`) y los futuros sean `Send`.

mod config;
mod engine;
mod library;
mod playlists;
mod resolver;

use std::future::Future;
use std::pin::Pin;

pub use config::ConfigStore;
pub use engine::{PlaybackEngine, DEFAULT_COMMAND_CAPACITY, DEFAULT_EVENT_CAPACITY};
pub use library::{MediaLibraryStore, SCAN_BATCH_CAPACITY};
pub use playlists::{PlaylistStore, PlaylistSummary, StoredPlaylist};
pub use resolver::{MediaResolver, NoResolver, Resolved};

/// Futuro `Send` en caja, usado por los puertos asíncronos.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
