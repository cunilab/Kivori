//! What every part of `ai` shares. It names no provider-specific detail: a new provider is one more
//! [`Provider`] variant and one file under `providers/`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The longest account name that fits on the round usage display.
pub const NAME_MAX: usize = 16;

/// A closed token list: the serialized name of each variant is what the webview and the files use.
macro_rules! tokens {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $token:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $token)] $variant),+
        }

        impl $name {
            /// Every value, in the order the shared vocabulary file lists them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            #[must_use]
            pub const fn token(self) -> &'static str {
                match self {
                    $(Self::$variant => $token),+
                }
            }

            #[must_use]
            pub fn from_token(token: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.token() == token)
            }
        }
    };
}

tokens! {
    /// An AI tool Kivori can follow.
    Provider {
        Claude => "claude",
        Codex => "codex",
        Antigravity => "antigravity",
        OpenCode => "opencode",
    }
}

tokens! {
    /// Which limit a usage window is.
    WindowKind {
        FiveHour => "fiveHour",
        Weekly => "weekly",
        /// A narrower weekly limit, for example one model's.
        Scoped => "scoped",
        Other => "other",
        Monthly => "monthly",
        Budget => "budget",
    }
}

tokens! {
    /// Why the newest usage read gave no numbers.
    UsageProblem {
        NotInstalled => "notInstalled",
        SignedOut => "signedOut",
        Timeout => "timeout",
        /// The tool printed nothing at all. It is asked again, less often each time.
        NoAnswer => "noAnswer",
        BadFormat => "badFormat",
        NoLimits => "noLimits",
        /// The read was billed, or could not be confirmed free. Kivori stops reading that account.
        CostReported => "costReported",
        Failed => "failed",
    }
}

tokens! {
    /// Whether an account's alert lines are in its tool's settings.
    HookState {
        NotInstalled => "notInstalled",
        Installed => "installed",
        /// Kivori's lines are there but no longer match, for example after Kivori moved.
        Outdated => "outdated",
        /// The settings file cannot be parsed, so it is left alone.
        Unreadable => "unreadable",
    }
}

tokens! {
    /// Whether the tool runs an account's alert lines, for a tool that asks for them to be trusted.
    HookTrust {
        Trusted => "trusted",
        /// At least one is switched off in the tool by the person, and none waits for trust.
        Off => "off",
        /// Not trusted: the person has to do that in the tool.
        Needed => "needed",
    }
}

tokens! {
    /// What one agent session is doing.
    SessionState {
        Idle => "idle",
        Working => "working",
        NeedsYou => "needsYou",
        Finished => "finished",
        Failed => "failed",
    }
}

/// One usage limit of one account. Holds numbers only.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub kind: WindowKind,
    /// The tool's own name for a `scoped` limit.
    pub label: Option<String>,
    pub used_percent: f64,
    /// Unix milliseconds.
    pub resets_at: Option<u64>,
    pub window_minutes: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageRead {
    pub windows: Vec<UsageWindow>,
    pub tokens_today: Option<TokensToday>,
    pub limits: LimitsStatus,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LimitsStatus {
    #[default]
    Reported,
    Unlimited,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokensToday {
    pub total: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Provider {
    pub const fn single_account(self) -> bool {
        matches!(self, Self::Antigravity | Self::OpenCode)
    }
}

/// One sign-in of one tool, told apart by its configuration folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// 16 lowercase hex digits. It goes into hook command lines, so the store accepts nothing else.
    pub id: String,
    pub provider: Provider,
    pub name: String,
    /// `None` = the tool's own default folder.
    pub folder: Option<PathBuf>,
    pub usage_enabled: bool,
    pub alerts_enabled: bool,
    /// A usage read was billed, or may have been, so there is no other until the person turns
    /// reading on again.
    #[serde(default)]
    pub usage_billed: bool,
    /// A search added it, not the person.
    #[serde(default)]
    pub found: bool,
    /// Alerts were turned on at least once, so they are not asked about again.
    #[serde(default)]
    pub alerts_asked: bool,
}
