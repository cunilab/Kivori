//! What the hook forwarder tells the running app, and how it finds it. No prompt, reply, path or
//! tool name is ever part of it.

use serde::{Deserialize, Serialize};

use super::model::Provider;
use super::sessions::AgentEvent;

/// The largest message accepted.
pub const MAX_MESSAGE: usize = 4 * 1024;
/// The longest session id accepted.
pub const MAX_SESSION: usize = 128;

/// Written by the app each time it starts, in its own data folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    /// New on every start.
    pub token: String,
}

/// One event, sent as one line of JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub token: String,
    pub provider: Provider,
    pub account: String,
    pub session: String,
    /// The subagent the event is about. `None` for the main agent, or when the tool does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub event: AgentEvent,
    /// When the forwarder started, which is after the shell that runs it, on the clock of [`super::clock::up_ms`].
    pub at: u64,
}

/// Whether a session or agent id is safe to keep.
#[must_use]
pub fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= MAX_SESSION && !session.chars().any(char::is_control)
}
