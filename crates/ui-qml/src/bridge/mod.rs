//! Puentes FFI de la UI (lista blanca de `unsafe` en `scripts/check-arch.sh`).
//!
//! Solo contienen declaraciones `cxx`/`cxx-qt`; el `unsafe` se limita a los
//! bloques `extern "C++"` que exige la sintaxis de los puentes.

// La sintaxis de los puentes exige `unsafe extern "C++"`; solo aquí.
#![allow(unsafe_code)]

pub mod controller;
pub mod graphics;
pub mod keymap;
pub mod library;
pub mod palette;
pub mod playlist;
pub mod tracks;
pub mod video;
