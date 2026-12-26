//! AI accounts for Buoy (ADR-0020): usage read through the official Claude Code and Codex programs,
//! agent events received from their hooks, and nothing that can act on an agent.
//!
//! Kivori never reads a credential file and never keeps a prompt or a reply.

pub mod buoy;
pub mod clock;
pub mod discovery;
pub mod forwarder;
pub mod hooks;
pub mod model;
pub mod process;
pub mod providers;
pub mod receiver;
pub mod service;
pub mod sessions;
pub mod store;
pub mod wire;

/// The program hook lines run. Inside a Linux AppImage the running file moves on every start, so
/// the AppImage itself is named.
#[must_use]
pub fn this_program() -> std::path::PathBuf {
    if cfg!(target_os = "linux") {
        if let Some(path) = std::env::var_os("APPIMAGE") {
            return path.into();
        }
    }
    std::env::current_exe().unwrap_or_default()
}

/// The time of day as Unix milliseconds. For people to read: never measure with it ([`clock`]).
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
