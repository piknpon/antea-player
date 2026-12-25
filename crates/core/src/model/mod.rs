//! Modelos de dominio puros y serializables.

mod command;
mod media;
mod state;
mod track;

pub use command::{clamp_volume, EndReason, PlayerCommand, PlayerEvent, SeekTarget};
pub use media::{is_remote, MediaItem};
pub use state::{PlaybackState, SessionPrefs, Status, MAX_VOLUME};
pub use track::{TrackInfo, TrackKind};
