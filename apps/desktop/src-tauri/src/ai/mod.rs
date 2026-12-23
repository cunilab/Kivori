//! AI accounts for Buoy (ADR-0020): usage read through the official Claude Code and Codex programs,
//! agent events received from their hooks, and nothing that can act on an agent.
//!
//! Kivori never reads a credential file and never keeps a prompt or a reply.

pub mod forwarder;
pub mod hooks;
pub mod model;
pub mod process;
pub mod providers;
pub mod receiver;
pub mod sessions;
pub mod store;
pub mod wire;

/// The time as Unix milliseconds.
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
