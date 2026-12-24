//! What the Navette apps share: storage, synchronisation and connections.
//!
//! The cryptography and the rules of the protocol are in `navette-core`. The parts that depend on the platform (the
//! protected storage of keys, the clipboard) are given by the app.

#![forbid(unsafe_code)]

pub mod app;
pub mod cloudflare;
pub mod engine;
mod error;
mod lan;
pub mod membership;
pub mod packets;
pub mod relay;
pub mod sheet;
pub mod storage;
#[cfg(test)]
mod testing;
pub mod updates;
mod web;

pub use error::{Error, Result};
