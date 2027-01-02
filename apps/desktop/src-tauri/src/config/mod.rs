//! Persistent user configuration: one JSON file in the per-user, per-machine app data directory.
//!
//! [`ConfigStore`] owns the file (atomic writes, recovery of a bad file, versioned migrations).
//! [`ResolvedConfig`] is what the runtime acts on. File paths never leave this module: callers see
//! only a [`ConfigNotice`] and a fixed error text (ADR-0005).

pub mod legacy_names;
pub mod migrate;
pub mod profiles;
pub mod resolve;
pub mod schema;
pub mod store;
mod usage_display;

use crate::desk::actions::Macros;
use crate::desk::profile::{builtins, Profile};

pub use legacy_names::{
    adopt_earlier_config, keep_own_settings, keep_settings_as_they_are, kept_folder,
    missing_copies, missing_settings, note_unfinished, use_earlier_settings, Adoption, Unfinished,
};
pub use schema::{
    ActionSpec, AsaSettings, ButtonOverride, ConfigFile, CustomProfile, DisplaySettings, Intensity,
    MacroSpec, ProfileId, ProfileOverride, ProfileRef, RotateSpec, SecondaryView, SlotSpec,
    StepSpec, UpdateSettings, UpdateSnooze, View, CONFIG_VERSION, MAX_CUSTOM_PROFILES,
    MAX_PROFILE_APPS, PROFILE_NAME_MAX,
};
pub use store::{ConfigError, ConfigNotice, ConfigStore};

/// The config as the device thread applies it: the built-in profiles with the user's overrides
/// layered on, and the display and asa settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub profiles: Vec<Profile>,
    /// The user's macros by id; bindings hold the same `Arc`s.
    pub macros: Macros,
    pub display: DisplaySettings,
    pub asa: AsaSettings,
    /// From its own file ([`ConfigStore::usage_display`]).
    pub usage_display: solmarin_protocol::bobber::displays::DisplaySettings,
}

impl Default for ResolvedConfig {
    /// The built-ins for this OS and default settings.
    fn default() -> Self {
        Self {
            profiles: builtins(),
            macros: Macros::new(),
            display: DisplaySettings::default(),
            asa: AsaSettings::default(),
            usage_display: Default::default(),
        }
    }
}
