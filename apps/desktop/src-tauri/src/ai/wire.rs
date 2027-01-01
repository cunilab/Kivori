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
    #[serde(default)]
    pub capture_origin: bool,
    /// Whether the app takes [`AgentOrigin::parent`]; one that does not refuses the whole report.
    #[serde(default)]
    pub capture_parent: bool,
    #[serde(default)]
    pub question_ids: bool,
    #[serde(default)]
    pub async_questions: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_call: Option<QuestionCall>,
    /// OpenCode's stable event ID, shared by all plugin instances in a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_event: Option<String>,
    /// When the forwarder started on [`super::clock::up_ms`]. For OpenCode, the receiver converts
    /// the plugin's local event timestamp to that clock.
    pub at: u64,
    /// Local process identity for opening this session's window and observing program exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<AgentOrigin>,
}

/// Identifies one question within a session. Kept in memory and omitted from diagnostics.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct QuestionCall(String);

impl QuestionCall {
    pub fn new(value: String) -> Option<Self> {
        (!value.is_empty() && value.len() <= 128).then_some(Self(value))
    }
}

impl std::fmt::Debug for QuestionCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QuestionCall(..)")
    }
}

impl<'de> Deserialize<'de> for QuestionCall {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?)
            .ok_or_else(|| serde::de::Error::custom("invalid question call id length"))
    }
}

pub const MAX_ANCESTRY: usize = 16;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub created: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConsoleIdentity {
    pub window: u64,
    pub owner: ProcessIdentity,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentOrigin {
    pub ancestry: Vec<ProcessIdentity>,
    pub console: Option<ConsoleIdentity>,
    /// The process that started the last one in the chain, which is not in the chain itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
}

impl AgentOrigin {
    pub fn valid(&self) -> bool {
        !self.ancestry.is_empty()
            && self.ancestry.len() <= MAX_ANCESTRY
            && self
                .ancestry
                .iter()
                .all(|process| process.pid != 0 && process.created != 0)
            && self
                .ancestry
                .windows(2)
                .all(|pair| pair[0].created > pair[1].created)
            && self.console.is_none_or(|console| {
                console.window != 0 && console.owner.pid != 0 && console.owner.created != 0
            })
    }
}

/// Whether a session or agent id is safe to keep.
#[must_use]
pub fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= MAX_SESSION && !session.chars().any(char::is_control)
}
