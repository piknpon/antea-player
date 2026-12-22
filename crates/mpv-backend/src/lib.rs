//! `antea-mpv-backend`: implementación de `PlaybackEngine` sobre `libmpv`.
//!
//! Es el único crate autorizado a contener FFI y bloques `unsafe`; cada uno
//! debe documentarse con un comentario `// SAFETY:`. Su API pública solo usa
//! tipos de `antea-core` (más [`MpvEngine`], [`EngineMode`] y [`RenderHandle`]).

mod commands;
mod engine;
pub mod error;
mod events;
mod handle;
mod node;
mod render;
mod settings;
mod sys;

pub use engine::MpvEngine;
pub use error::{Error, Result};
pub use render::{GetProcAddress, NativeDisplay, RenderHandle, UpdateCallback};
pub use settings::EngineMode;
