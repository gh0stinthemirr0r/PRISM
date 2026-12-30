//! PRISM core: everything PRISM knows about networks, with no I/O.
//!
//! This crate is pure. It never opens a socket or reads a file, and whoever asks for a
//! decision says what time it is, so every rule in it can be tested without Cisco hardware.
#![forbid(unsafe_code)]

pub mod analysis;
pub mod change;
pub mod cli;
pub mod config;
pub mod ifname;
pub mod model;
pub mod policy;
pub mod query;
pub mod redact;
pub mod script;
pub mod snapshot;
pub mod time;

/// Lower-case hexadecimal SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}
