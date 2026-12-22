//! Modelos de dominio puros y serializables.

mod media;
mod state;
mod track;

pub use media::MediaItem;
pub use state::{PlaybackState, Status, MAX_VOLUME};
pub use track::{TrackInfo, TrackKind};
