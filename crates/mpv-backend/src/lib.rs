//! `antea-mpv-backend`: implementación de `PlaybackEngine` sobre `libmpv`.
//!
//! Es el único crate autorizado a contener FFI y bloques `unsafe`; cada uno
//! debe documentarse con un comentario `// SAFETY:`.

pub mod error;
mod sys;

pub use error::{Error, Result};
