//! `antea-core`: dominio, estado y puertos de antea-player.
//!
//! Este crate es Rust 100 % seguro y no conoce `libmpv`, Qt ni la CLI
//! (ver `docs/audit.md`, §2).
#![forbid(unsafe_code)]

pub mod cache;
pub mod coalesce;
pub mod config;
pub mod error;
pub mod m3u;
pub mod model;
pub mod natural;
pub mod playlist;
pub mod ports;
pub mod reload;
pub mod resume;
pub mod service;
#[cfg(any(test, feature = "test-util"))]
pub mod testutil;

mod sync;

pub use error::{Error, Result};
