//! The persisted config file. Everything the user can change lives here and nowhere else.
//!
//! The file is strict (`deny_unknown_fields`): an unknown field is treated as corruption, backed up
//! and reported, rather than silently dropped on the next save. Version 4 adds display settings.

use std::collections::BTreeMap;

use kivori_model::desk::{DisplayMode, BRIGHTNESS_DEFAULT, BRIGHTNESS_STEPS};
use kivori_model::MascotPersonality;
use kivori_protocol::buoy::displays::{Display, DisplaySettings as BuoySettings};
use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

/// The schema version this build reads and writes.
pub const CONFIG_VERSION: u32 = 4;

/// The whole config file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigFile {
    pub version: u32,
    /// Sparse per-profile overrides of the built-in profiles.
    #[serde(default)]
    pub profiles: BTreeMap<ProfileId, ProfileOverride>,
    /// The user's own profiles, in list order, at most [`MAX_CUSTOM_PROFILES`].
    #[serde(default)]
    pub custom_profiles: Vec<CustomProfile>,
    /// User macros, at most [`MAX_MACROS`].
    #[serde(default)]
    pub macros: Vec<MacroSpec>,
    #[serde(default)]
    pub display: DisplaySettings,
    #[serde(default)]
    pub buddy: BuddySettings,
    /// First-run setup. An absent field loads as not completed; [`super::store::ConfigStore::open`]
    /// treats a pre-existing valid file without it as an existing user who has already set up.
    #[serde(default)]
    pub onboarding: OnboardingState,
    /// App updates (ADR-0015): the automatic check and what the user said about an offer.
    #[serde(default)]
    pub updates: UpdateSettings,
    /// Display preferences recover individually if a value was damaged on disk.
    #[serde(default, deserialize_with = "buoy_from_disk")]
    pub buoy: BuoySettings,
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            profiles: BTreeMap::new(),
            custom_profiles: Vec::new(),
            macros: Vec::new(),
            display: DisplaySettings::default(),
            buddy: BuddySettings::default(),
            onboarding: OnboardingState::default(),
            updates: UpdateSettings::default(),
            buoy: BuoySettings::default(),
        }
    }
}

fn buoy_from_disk<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BuoySettings, D::Error> {
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    fn value<T: DeserializeOwned>(raw: &Value, field: &str, default: T) -> T {
        raw.get(field)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or(default)
    }

    let raw = Value::deserialize(deserializer)?;
    let defaults = BuoySettings::DEFAULT;
    let mut order = [None; Display::ALL.len()];
    let mut count = 0;
    for display in raw
        .get("order")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| serde_json::from_value::<Display>(item.clone()).ok())
        .chain(Display::ALL)
    {
        if !order.contains(&Some(display)) {
            order[count] = Some(display);
            count += 1;
        }
    }
    let order =
        order.map(|display| display.expect("the canonical order supplies missing displays"));
    let mut enabled = defaults.enabled;
    if let Some(saved) = raw.get("enabled").and_then(Value::as_array) {
        for (enabled, item) in enabled.iter_mut().zip(saved) {
            *enabled = item.as_bool().unwrap_or(*enabled);
        }
    }
    if enabled.iter().all(|&enabled| !enabled) {
        enabled[order[0] as usize] = true;
    }
    let brightness = value(&raw, "brightness", defaults.brightness);
    let volume = value(&raw, "volume", defaults.volume);
    Ok(BuoySettings {
        order,
        enabled,
        usage_face: value(&raw, "usageFace", defaults.usage_face),
        clock_face: value(&raw, "clockFace", defaults.clock_face),
        hold: value(&raw, "hold", defaults.hold),
        by_itself: value(&raw, "byItself", defaults.by_itself),
        welcome: value(&raw, "welcome", defaults.welcome),
        clock_format: value(&raw, "clockFormat", defaults.clock_format),
        brightness: if (1..=BRIGHTNESS_STEPS).contains(&brightness) {
            brightness
        } else {
            defaults.brightness
        },
        volume: if volume <= 100 {
            volume
        } else {
            defaults.volume
        },
    })
}

/// Whether the first-run setup has been finished (or skipped), and whether the one automatic
/// macOS Accessibility ask has been made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnboardingState {
    #[serde(default)]
    pub completed: bool,
    /// Kivori has shown its Accessibility ask on this install (the setup step or the one-time
    /// card). Set once and never cleared; after it nothing asks by itself again. A file from
    /// before this field loads as not asked, so an existing install is asked once, if needed.
    #[serde(default)]
    pub accessibility_asked: bool,
}

/// App update settings (ADR-0015). Every field has a default, so older files load unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSettings {
    /// "Check for updates automatically": at start and once a day. On by default.
    #[serde(default = "default_true")]
    pub auto_check: bool,
    /// "Skip this version": that version is never offered again (a newer one is).
    #[serde(default)]
    pub skipped_version: Option<String>,
    /// "Later": that version is not offered again until 3 days after `at`.
    #[serde(default)]
    pub snoozed: Option<UpdateSnooze>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto_check: true,
            skipped_version: None,
            snoozed: None,
        }
    }
}

/// One "Later": the version and when it was pressed (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSnooze {
    pub version: String,
    pub at: u64,
}

const fn default_true() -> bool {
    true
}

impl ConfigFile {
    /// Whether any binding of any profile runs macro `id`.
    #[must_use]
    pub fn macro_bound(&self, id: &str) -> bool {
        let is_it = |slot: &Option<SlotSpec>| {
            matches!(
                slot,
                Some(SlotSpec { action: Some(ActionSpec::Macro { id: bound }), .. }) if bound == id
            )
        };
        let in_override = |over: &ProfileOverride| {
            is_it(&over.press)
                || is_it(&over.hold)
                || is_it(&over.double_press)
                || over
                    .buttons
                    .iter()
                    .any(|b| is_it(&b.press) || is_it(&b.hold))
        };
        self.profiles.values().any(in_override)
            || self
                .custom_profiles
                .iter()
                .any(|p| in_override(&p.bindings))
    }

    /// Drops a `heldRotate` stored before it meant a binding (a pre-v3 pair the picker ignored) and
    /// then the override entries that held nothing else.
    pub fn drop_legacy(&mut self) {
        for over in self.profiles.values_mut() {
            over.held_rotate = None;
        }
        for custom in &mut self.custom_profiles {
            custom.bindings.held_rotate = None;
        }
        self.drop_empty();
    }

    /// Drops override entries that name nothing, so a load never leaves an empty `{}` behind.
    pub fn drop_empty(&mut self) {
        self.profiles.retain(|_, over| !over.is_empty());
    }

    /// Checks the rules serde cannot express.
    ///
    /// # Errors
    /// A short, path-free reason when the file is not acceptable.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != CONFIG_VERSION {
            return Err("unsupported config version");
        }
        if !self.buoy.valid() {
            return Err("invalid Buoy display settings");
        }
        self.display.validate()
    }
}

/// A built-in profile a user override is keyed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileId {
    General,
    Browser,
    Code,
    Media,
    Zoom,
    Teams,
    Capcut,
    Photoshop,
    Aftereffects,
    Premiere,
    Blender,
    Claudecode,
    Codex,
    Opencode,
}

impl ProfileId {
    pub const ALL: [Self; 14] = [
        Self::General,
        Self::Browser,
        Self::Code,
        Self::Media,
        Self::Zoom,
        Self::Teams,
        Self::Capcut,
        Self::Photoshop,
        Self::Aftereffects,
        Self::Premiere,
        Self::Blender,
        Self::Claudecode,
        Self::Codex,
        Self::Opencode,
    ];

    /// The lowercase token used in the file and over IPC.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Browser => "browser",
            Self::Code => "code",
            Self::Media => "media",
            Self::Zoom => "zoom",
            Self::Teams => "teams",
            Self::Capcut => "capcut",
            Self::Photoshop => "photoshop",
            Self::Aftereffects => "aftereffects",
            Self::Premiere => "premiere",
            Self::Blender => "blender",
            Self::Claudecode => "claudecode",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    /// Starter profiles are opt-in to the device pin cycle.
    #[must_use]
    pub const fn is_starter(self) -> bool {
        matches!(
            self,
            Self::Capcut
                | Self::Photoshop
                | Self::Aftereffects
                | Self::Premiere
                | Self::Blender
                | Self::Claudecode
                | Self::Codex
                | Self::Opencode
        )
    }

    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.token() == token)
    }
}

/// Which profile something belongs to: a built-in one, or one of the user's (`custom-<n>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileRef {
    Builtin(ProfileId),
    Custom(String),
}

impl ProfileRef {
    /// The token used over IPC: the built-in's own, or the custom profile's id.
    #[must_use]
    pub fn token(&self) -> &str {
        match self {
            Self::Builtin(id) => id.token(),
            Self::Custom(id) => id,
        }
    }

    /// Parses a webview token; `None` for anything that is neither a built-in nor a well-formed
    /// custom id.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        ProfileId::from_token(token)
            .map(Self::Builtin)
            .or_else(|| custom_id_ok(token).then(|| Self::Custom(token.to_string())))
    }
}

/// A custom profile id: `custom-` and 1 to 4 digits.
#[must_use]
pub fn custom_id_ok(id: &str) -> bool {
    id.strip_prefix("custom-")
        .is_some_and(|n| (1..=4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The most custom profiles a config holds.
pub const MAX_CUSTOM_PROFILES: usize = 16;
/// The most apps one profile lists on its own: a custom profile's apps, or those added to a
/// built-in profile.
pub const MAX_PROFILE_APPS: usize = 32;
/// The longest profile name, in characters: what the panel's profile slot is sent.
pub const PROFILE_NAME_MAX: usize = 32;

/// One profile of the user's own. It matches only the apps it lists and starts as a copy of
/// General's bindings (made once, when it is created or reset), so `bindings` holds every slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomProfile {
    /// Stable identity (`custom-<n>`); never reused while the profile exists.
    pub id: String,
    pub name: String,
    /// Lowercase foreground ids (Windows executables, macOS bundle ids).
    #[serde(default)]
    pub apps: Vec<String>,
    /// Whether the profile is pinned to the device: in the knob's Hold-and-turn picker and the
    /// middle button's Hold cycle.
    #[serde(default)]
    pub in_pin_cycle: bool,
    #[serde(default)]
    pub bindings: ProfileOverride,
}

/// One profile's overrides. Every field is sparse: `None` inherits the built-in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<RotateSpec>,
    /// Hold + turn. Absent means the device's profile picker. A file from before this was a binding
    /// has the field removed while migrating to version 3, so an old unused pair does not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_rotate: Option<RotateSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<SlotSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<SlotSpec>,
    /// Knob double press. Absent on a file from before it was bindable: the built-in view switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub double_press: Option<SlotSpec>,
    #[serde(default, skip_serializing_if = "buttons_untouched")]
    pub buttons: [ButtonOverride; 3],
    /// Apps the user moved into this built-in profile (lowercase ids). Never used by a custom
    /// profile, which lists its own `apps`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_apps: Vec<String>,
    /// Built-in apps the user moved out of this built-in profile to General.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_apps: Vec<String>,
    /// Pinned to the device, when the user decided: `None` keeps the profile's default (the core
    /// built-in profiles are pinned, starter profiles are not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_pin_cycle: Option<bool>,
}

fn buttons_untouched(buttons: &[ButtonOverride; 3]) -> bool {
    buttons.iter().all(|b| *b == ButtonOverride::default())
}

impl ProfileOverride {
    /// Nothing overridden: the entry can be dropped from the file.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A contextual button's overrides. The middle button's Hold defaults to mic mute.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ButtonOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<SlotSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<SlotSpec>,
}

/// A replacement for one slot: the whole slot, not a patch of the built-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlotSpec {
    /// `null` = explicitly unbound.
    #[serde(default)]
    pub action: Option<ActionSpec>,
    /// What the device calls it; `None` = the action's own label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The discrete actions a slot can be bound to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActionSpec {
    PlayPause,
    PreviousTrack,
    NextTrack,
    SystemMute,
    /// Toggles mute on every microphone the OS has, not an app's own mute button.
    MicMute,
    /// Toggles mute on one app's audio (`app` is its lowercase executable name on Windows).
    AppMute {
        app: String,
    },
    Shortcut {
        keys: String,
    },
    Launch {
        target: String,
    },
    /// Switches the screen between the views chosen under Display. Not valid as a macro step:
    /// it runs on the desk, not in the action worker.
    SwitchView,
    /// Runs a user macro by id. Never valid as a macro's own step (no nesting).
    Macro {
        id: String,
    },
}

/// What the knob does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RotateSpec {
    /// Hold + turn opens the profile picker on the device. Not valid for the plain knob.
    ProfilePicker,
    SystemVolume,
    Shortcuts {
        cw: String,
        ccw: String,
        label: String,
    },
    /// One app's volume. `label` = the app id without its extension.
    AppVolume {
        app: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

/// The most macros a config holds.
pub const MAX_MACROS: usize = 32;
/// The most steps a macro holds.
pub const MAX_STEPS: usize = 8;
/// The shortest and longest a Delay step may wait, in milliseconds.
pub const DELAY_MS: std::ops::RangeInclusive<u16> = 50..=2000;

/// One user macro: its steps run in order, and it is bound by `id` like any other action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MacroSpec {
    /// Stable identity (1 to 64 of `a-z 0-9 - _`); bindings refer to it, so it never changes.
    pub id: String,
    /// What the device calls it unless a binding names it otherwise.
    pub name: String,
    pub steps: Vec<StepSpec>,
}

/// One step of a macro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum StepSpec {
    /// Runs an action; never a Macro.
    Action { action: ActionSpec },
    /// Waits `ms` (see [`DELAY_MS`]).
    Delay { ms: u16 },
}

/// A device view, mirrored here so `kivori-model` stays untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Buddy,
    Clock,
    Volume,
    Media,
    System,
}

impl View {
    #[must_use]
    pub const fn mode(self) -> DisplayMode {
        match self {
            Self::Buddy => DisplayMode::Buddy,
            Self::Clock => DisplayMode::Clock,
            Self::Volume => DisplayMode::Volume,
            Self::Media => DisplayMode::Media,
            Self::System => DisplayMode::System,
        }
    }

    #[must_use]
    pub const fn from_mode(mode: DisplayMode) -> Self {
        match mode {
            DisplayMode::Buddy => Self::Buddy,
            DisplayMode::Clock => Self::Clock,
            DisplayMode::Volume => Self::Volume,
            DisplayMode::Media => Self::Media,
            DisplayMode::System => Self::System,
        }
    }
}

/// What a double press shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryView {
    /// Toggle between the default view and this one.
    View(View),
    /// Step through every view in turn (the M1 behaviour).
    Cycle,
}

/// Serialized as the view's lowercase token, or `"cycle"`.
impl Serialize for SecondaryView {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Cycle => serializer.serialize_str("cycle"),
            Self::View(view) => view.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SecondaryView {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let token = String::deserialize(deserializer)?;
        if token == "cycle" {
            return Ok(Self::Cycle);
        }
        serde_json::from_value::<View>(serde_json::Value::String(token))
            .map(Self::View)
            .map_err(|_| de::Error::custom("unknown secondary view"))
    }
}

/// Which view the device starts on and what a double press does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplaySettings {
    pub default_view: View,
    pub secondary_view: SecondaryView,
    /// Backlight step, `1..=BRIGHTNESS_STEPS`; the lowest is still clearly on. A file written
    /// before the setting existed loads at the top step (the always-on backlight it had).
    #[serde(default = "default_brightness")]
    pub brightness: u8,
}

const fn default_brightness() -> u8 {
    BRIGHTNESS_DEFAULT
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            default_view: View::Buddy,
            secondary_view: SecondaryView::View(View::System),
            brightness: BRIGHTNESS_DEFAULT,
        }
    }
}

impl DisplaySettings {
    /// A double press that would toggle a view with itself would do nothing, so it is refused, and
    /// so is a brightness step the device does not have.
    ///
    /// # Errors
    /// A short reason when the secondary view equals the default view or the brightness is out
    /// of range.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=BRIGHTNESS_STEPS).contains(&self.brightness) {
            return Err("unknown brightness step");
        }
        match self.secondary_view {
            SecondaryView::View(view) if view == self.default_view => {
                Err("the double-press view must differ from the default view")
            }
            _ => Ok(()),
        }
    }
}

/// How lively the buddy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intensity {
    Low,
    Normal,
    High,
}

impl Intensity {
    /// Low, Normal and High are the calm, cozy and playful personalities.
    #[must_use]
    pub const fn personality(self) -> MascotPersonality {
        match self {
            Self::Low => MascotPersonality::Calm,
            Self::Normal => MascotPersonality::Cozy,
            Self::High => MascotPersonality::Playful,
        }
    }
}

/// The buddy's ambient behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuddySettings {
    /// Whether the buddy plays reactions on its own while idle.
    pub reactions: bool,
    pub intensity: Intensity,
}

impl Default for BuddySettings {
    fn default() -> Self {
        Self {
            reactions: true,
            intensity: Intensity::Normal,
        }
    }
}
