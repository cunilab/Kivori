//! Bounded, session-scoped data and actions for `BOBBER_LINK_V1`. Names on this link are labels.

#![allow(missing_docs)]

use serde::{Deserialize, Serialize};
use solmarin_model::desk::ClockTime;

pub mod displays;
pub use crate::usage_screen as screen;

pub const ACCOUNTS: usize = 12;
pub const AGENTS: usize = 8;

/// A fixed-width label using the firmware font's printable ASCII subset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name([u8; 16]);

impl Name {
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut out = Self::default();
        for (index, ch) in text.chars().enumerate() {
            if index == out.0.len() {
                out.0[index - 1] = b'~';
                break;
            }
            out.0[index] = if ch == ' ' || ch.is_ascii_graphic() {
                ch as u8
            } else {
                b'?'
            };
        }
        out
    }

    #[must_use]
    pub fn text(&self) -> &str {
        let end = self.0.iter().position(|&b| b == 0).unwrap_or(self.0.len());
        core::str::from_utf8(&self.0[..end]).unwrap_or("?")
    }
}

/// A reading and its remaining lifetime in milliseconds, capped beyond the refresh deadline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Limit {
    #[default]
    Absent,
    Unknown,
    Passed,
    Fresh {
        left: u8,
        valid_ms: u16,
    },
    Stale {
        left: u8,
        valid_ms: u16,
    },
    /// No reported limit. Only sent with USAGE_TOKENS_V1.
    NoLimit {
        tokens: u64,
    },
    /// The tool's limits could not be read. Only sent with USAGE_LIMIT_STATUS_V1.
    Unavailable {
        last: Option<LastLimit>,
        tokens: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastLimit {
    pub left: u8,
    pub valid_ms: u16,
    pub stale: bool,
}

impl Limit {
    /// Removes expired readings and invalid percentages before rendering them.
    #[must_use]
    pub const fn at(self, elapsed_ms: u32) -> Self {
        match self {
            Self::Fresh { left, .. } | Self::Stale { left, .. } if left > 100 => Self::Unknown,
            Self::Fresh { valid_ms, .. } | Self::Stale { valid_ms, .. }
                if elapsed_ms >= valid_ms as u32 =>
            {
                Self::Passed
            }
            Self::Unavailable {
                last: Some(last),
                tokens,
            } if last.left > 100 || elapsed_ms >= last.valid_ms as u32 => {
                Self::Unavailable { last: None, tokens }
            }
            _ => self,
        }
    }

    #[must_use]
    pub const fn left(self) -> Option<u8> {
        match self {
            Self::Fresh { left, .. } | Self::Stale { left, .. } => Some(left),
            Self::Unavailable {
                last: Some(last), ..
            } => Some(last.left),
            _ => None,
        }
    }

    #[must_use]
    pub const fn last(self) -> Option<LastLimit> {
        match self {
            Self::Fresh { left, valid_ms } => Some(LastLimit {
                left,
                valid_ms,
                stale: false,
            }),
            Self::Stale { left, valid_ms } => Some(LastLimit {
                left,
                valid_ms,
                stale: true,
            }),
            Self::Unavailable { last, .. } => last,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub name: Name,
    pub week: Limit,
    pub five_hours: Limit,
    pub headline: Limit,
}

impl Account {
    #[must_use]
    pub fn for_usage_caps(mut self, tokens: bool, limits_status: bool) -> Self {
        self.headline = match self.headline {
            Limit::NoLimit { .. } if !tokens => Limit::Unknown,
            Limit::Unavailable { last, .. } if !limits_status => match last {
                Some(LastLimit {
                    left,
                    valid_ms,
                    stale: false,
                }) => Limit::Fresh { left, valid_ms },
                Some(LastLimit {
                    left,
                    valid_ms,
                    stale: true,
                }) => Limit::Stale { left, valid_ms },
                None => Limit::Unknown,
            },
            limit => limit,
        };
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub session: u32,
    pub count: u8,
    pub accounts: [Account; ACCOUNTS],
}

impl Usage {
    #[must_use]
    pub fn for_usage_caps(mut self, tokens: bool, limits_status: bool) -> Self {
        for account in &mut self.accounts {
            *account = account.for_usage_caps(tokens, limits_status);
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentState {
    NeedsYou,
    Working,
    Finished,
    Failed,
    #[default]
    Idle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub name: Name,
    pub id: u16,
    pub state: AgentState,
    pub minutes: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agents {
    pub session: u32,
    pub total: u16,
    pub count: u8,
    pub agents: [Agent; AGENTS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTime {
    pub time: ClockTime,
    pub month: u8,
    pub day: u8,
    /// Monday is 1, Sunday is 7.
    pub weekday: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Time {
    pub session: u32,
    pub local: Option<LocalTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertKind {
    NeedsYou,
    Finished,
    UsageLow,
    LimitReset,
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub session: u32,
    pub id: u32,
    pub kind: AlertKind,
    pub name: Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionKind {
    Seen(u32),
    OpenAlert(u32),
    Later(u32),
    OpenAgent(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub session: u32,
    pub id: u32,
    pub kind: ActionKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultKind {
    AgentOpened,
    SolmarinOpened,
    RemindLater,
    Unavailable,
    /// Solmarin is visible in the background, where the user can find it.
    SolmarinWaiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Result {
    pub session: u32,
    pub id: u32,
    pub kind: ResultKind,
}
