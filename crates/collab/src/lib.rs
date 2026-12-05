//! Dexterity Sheets LAN co-authoring.
//!
//! One server on the office network keeps each shared workbook, orders every edit and stores it
//! durably with who made it. Clients send what their edits changed as [`patch::WbPatch`]es and
//! apply everyone's patches in the server's order ([`sync`]), so all replicas converge. Every
//! connection is a named person (their Windows account) on an approved device: there is no
//! anonymous access, and nobody has a password.
//!
//! - [`patch`]: diff and apply workbook changes.
//! - [`proto`]: messages and framing.
//! - [`auth`]: device keys, device codes and the login signature.
//! - [`identity`]: the Windows account and where this PC's device key is kept.
//! - [`client`]: the client connection (background threads, reconnects).
//! - [`sync`]: keeping an open workbook in step with the server.
//! - [`server`]: the server.
//! - [`discovery`]: finding servers on the LAN.
//! - [`mention`]: @mentions in comments, notes and cells.
//! - [`tasks`]: cells assigned to people, and the log of who was mentioned.
//! - [`api`]: the read API Dexterity Connect asks (HTTP, TCP 47812).
//! - [`connect`]: notices posted to Dexterity Connect.
//! - [`digest`]: the morning overdue digest.
//! - [`dexone`]: reading Dexterity One's data for Sheets (token, trust, 60 s cache).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod api;
pub mod auth;
pub mod client;
pub mod connect;
pub mod dexone;
pub mod digest;
pub mod discovery;
pub mod identity;
pub mod mention;
pub mod moved;
pub mod mytrackers;
pub mod patch;
pub mod proto;
pub mod server;
pub mod sync;
pub mod tasks;
pub mod tracker;
pub mod watch;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Json(serde_json::Error),
    Protocol(String),
    Engine(String),
    Denied(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "network or disk error: {e}"),
            Error::Json(e) => write!(f, "malformed data: {e}"),
            Error::Protocol(e) => write!(f, "protocol error: {e}"),
            Error::Engine(e) => write!(f, "{e}"),
            Error::Denied(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
impl From<gridcraft_engine::EngineError> for Error {
    fn from(e: gridcraft_engine::EngineError) -> Self {
        Error::Engine(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The Dexterity Sheets version (`packaging/dexterity/VERSION`), separate from the upstream
/// GridCraft version in Cargo.toml so merging upstream never touches it. Updates compare this.
pub const APP_VERSION: &str = include_str!("../../../packaging/dexterity/VERSION");

/// The official GridCraft release this build contains (`packaging/dexterity/GRIDCRAFT_RELEASE`,
/// written by the upstream sync). The workspace version in Cargo.toml is not it: upstream bumps
/// that on its release branches, so on `main` it lags behind the newest release.
pub const GRIDCRAFT_RELEASE: &str = include_str!("../../../packaging/dexterity/GRIDCRAFT_RELEASE");

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
