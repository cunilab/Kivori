//! Built-in profiles and the context that picks one (docs/product.md, context and profiles;
//! permissions and protected contexts).
//!
//! [`Context`] is pure: it is fed the observed foreground with an injected time. A new foreground
//! commits after [`STABLE_FOR`]; deliberate input commits a pending app at once (invariant 8);
//! Protected commits at once and beats everything, a pinned profile included (invariant 9).

use std::time::Duration;

use solmarin_model::desk::{ContextMood, ControlLabels, MediaText};
use solmarin_model::picker::{HoldActions, PICKER_PINNED_MAX};

use super::actions::{Action, Bindings, ButtonSlots, Slot};
use crate::config::{ProfileId, ProfileRef};
use crate::input::LogicalInput;
use crate::platform::foreground::is_own_app;
use crate::platform::{Foreground, Shortcut};

/// A new foreground owns the controls after it has been stable this long (product: 300-500 ms).
pub const STABLE_FOR: Duration = Duration::from_millis(400);

/// What the knob does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RotateBinding {
    /// Hold + turn opens the profile picker on the device. Not a desktop action.
    ProfilePicker,
    /// Master volume (the rotary volume loop).
    Volume,
    /// One shortcut per detent, one per direction (invariant 54: the binding owns both).
    Shortcuts {
        label: String,
        cw: Shortcut,
        ccw: Shortcut,
    },
    /// One app's volume (`app` is a lowercase foreground-style id), through the knob gesture path.
    AppVolume { app: String, label: String },
}

impl RotateBinding {
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            RotateBinding::ProfilePicker => "Profiles",
            RotateBinding::Volume => "Volume",
            RotateBinding::Shortcuts { label, .. } | RotateBinding::AppVolume { label, .. } => {
                label
            }
        }
    }
}

/// One profile: which apps it matches and what every control does there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: ProfileRef,
    pub name: String,
    /// Lowercase foreground ids, Windows executables and macOS bundle ids in one list. Config
    /// resolution keeps an id in one profile only.
    pub ids: Vec<String>,
    /// Pinned to the device: the knob's Hold-and-turn picker offers it.
    pub in_pin_cycle: bool,
    pub mood: ContextMood,
    pub rotate: RotateBinding,
    /// Hold + turn. The built-in is the device's profile picker.
    pub held_rotate: RotateBinding,
    pub bindings: Bindings,
}

impl Profile {
    /// Whether this profile makes Solmarin press keys (a shortcut on a button or on the knob).
    #[must_use]
    pub fn needs_key_events(&self) -> bool {
        matches!(self.rotate, RotateBinding::Shortcuts { .. })
            || matches!(self.held_rotate, RotateBinding::Shortcuts { .. })
            || self.bindings.needs_key_events()
    }
}

fn shortcut(text: &str) -> Shortcut {
    text.parse()
        .unwrap_or_else(|e| panic!("built-in shortcut {text:?}: {e}"))
}

/// The built-in profiles, General first (the fallback). `mac` picks Command-based shortcuts.
#[must_use]
pub fn builtins_for(mac: bool) -> Vec<Profile> {
    let os = |windows: &str, macos: &str| shortcut(if mac { macos } else { windows });
    let named = |name: &str, s: Shortcut| ButtonSlots {
        press: Slot::named(Action::Shortcut(s), name),
        hold: Slot::default(),
    };
    // The OS microphones, not the call app's own mute button: it reads back and works the same in
    // every meeting app (ADR-0011).
    let mic_mute = ButtonSlots {
        press: Slot::bound(Action::ToggleMicMute),
        hold: Slot::default(),
    };
    let with_buttons = |mut buttons: [ButtonSlots; 3]| {
        // The table replaces the whole row. Middle Hold still starts as mic mute.
        buttons[1].hold = Slot::named(Action::ToggleMicMute, "Mic mute");
        Bindings {
            buttons,
            ..Bindings::default()
        }
    };
    let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
    let general = Profile {
        id: ProfileRef::Builtin(ProfileId::General),
        name: "General".into(),
        ids: Vec::new(),
        in_pin_cycle: true,
        mood: ContextMood::Neutral,
        rotate: RotateBinding::Volume,
        held_rotate: RotateBinding::ProfilePicker,
        bindings: Bindings::default(),
    };
    vec![
        general.clone(),
        Profile {
            id: ProfileRef::Builtin(ProfileId::Browser),
            name: "Browser".into(),
            ids: ids(&[
                "chrome.exe",
                "msedge.exe",
                "firefox.exe",
                "brave.exe",
                "com.google.chrome",
                "com.apple.safari",
                "org.mozilla.firefox",
                "com.microsoft.edgemac",
                "com.brave.browser",
                "company.thebrowser.browser",
                // Linux: the lowercase executable file name (`platform::linux::foreground`).
                "firefox",
                "google-chrome",
                "chrome",
                "chromium",
                "chromium-browser",
                "brave",
                "brave-browser",
                "microsoft-edge",
            ]),
            bindings: with_buttons([
                named("Back", os("Alt+Left", "Meta+[")),
                named("Reload", os("Ctrl+R", "Meta+R")),
                named("Forward", os("Alt+Right", "Meta+]")),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Code),
            name: "Code".into(),
            // Terminals are not here: these shortcuts mean nothing in them. A JetBrains IDE or
            // Visual Studio can rebind the three buttons, but its apps are listed by default.
            ids: ids(&[
                "code.exe",
                "com.microsoft.vscode",
                "cursor.exe",
                "com.todesktop.230313mzl4w4u92",
                "devenv.exe",
                "idea64.exe",
                "pycharm64.exe",
                "webstorm64.exe",
                "goland64.exe",
                "clion64.exe",
                "rider64.exe",
                "rustrover64.exe",
                "com.jetbrains.intellij",
                "com.jetbrains.intellij.ce",
                "com.jetbrains.pycharm",
                "com.jetbrains.pycharm.ce",
                "com.jetbrains.webstorm",
                "com.jetbrains.goland",
                "com.jetbrains.clion",
                "com.jetbrains.rider",
                "com.jetbrains.rustrover",
                "code",
                "cursor",
                "idea",
                "pycharm",
                "webstorm",
                "goland",
                "clion",
                "rider",
                "rustrover",
            ]),
            bindings: with_buttons([
                named("Terminal", shortcut("Ctrl+`")),
                named("Run", shortcut("F5")),
                named("Git", shortcut("Ctrl+Shift+G")),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Media),
            name: "Media".into(),
            ids: ids(&[
                "spotify.exe",
                "com.spotify.client",
                "com.apple.music",
                "spotify",
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Zoom),
            name: "Zoom".into(),
            ids: ids(&["zoom.exe", "us.zoom.xos", "zoom"]),
            mood: ContextMood::Meeting,
            bindings: with_buttons([
                mic_mute.clone(),
                named("Camera", os("Alt+V", "Meta+Shift+V")),
                named("Leave", os("Alt+Q", "Meta+W")),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Teams),
            name: "Teams".into(),
            ids: ids(&[
                "ms-teams.exe",
                "teams.exe",
                "com.microsoft.teams2",
                // Linux: the lowercase executable file name (`platform::linux::foreground`).
                "teams",
                "teams-for-linux",
                "ms-teams",
                "com.microsoft.teams",
            ]),
            mood: ContextMood::Meeting,
            bindings: with_buttons([
                mic_mute,
                named("Camera", os("Ctrl+Shift+O", "Meta+Shift+O")),
                named("Leave", os("Ctrl+Shift+H", "Meta+Shift+H")),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Capcut),
            name: "CapCut".into(),
            ids: ids(&["capcut.exe", "com.lemon.lvoverseas"]),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Play", shortcut("Space")),
                named("Split", os("Ctrl+B", "Meta+B")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Photoshop),
            name: "Photoshop".into(),
            ids: ids(&["photoshop.exe", "com.adobe.photoshop"]),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Undo", os("Ctrl+Z", "Meta+Z")),
                named("Redo", os("Ctrl+Shift+Z", "Meta+Shift+Z")),
                named("Brush", shortcut("B")),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Aftereffects),
            name: "After Effects".into(),
            ids: ids(&["afterfx.exe", "com.adobe.aftereffects"]),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Undo", os("Ctrl+Z", "Meta+Z")),
                named("Redo", os("Ctrl+Shift+Z", "Meta+Shift+Z")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Premiere),
            name: "Premiere Pro".into(),
            ids: ids(&[
                "adobe premiere pro.exe",
                "com.adobe.premierepro.15",
                "com.adobe.premierepro.22",
                "com.adobe.premierepro.23",
            ]),
            in_pin_cycle: false,
            bindings: with_buttons([
                ButtonSlots::default(),
                named("Play", shortcut("Space")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Blender),
            name: "Blender".into(),
            ids: ids(&["blender.exe", "org.blenderfoundation.blender", "blender"]),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Undo", os("Ctrl+Z", "Meta+Z")),
                named("Redo", os("Ctrl+Shift+Z", "Meta+Shift+Z")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Claudecode),
            name: "Claude Code".into(),
            ids: Vec::new(),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Search", shortcut("Ctrl+R")),
                named("Transcript", shortcut("Ctrl+O")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Codex),
            name: "Codex".into(),
            ids: Vec::new(),
            in_pin_cycle: false,
            bindings: with_buttons([
                named("Search", shortcut("Ctrl+R")),
                named("Copy", shortcut("Ctrl+O")),
                ButtonSlots::default(),
            ]),
            ..general.clone()
        },
        Profile {
            id: ProfileRef::Builtin(ProfileId::Opencode),
            name: "OpenCode".into(),
            ids: Vec::new(),
            in_pin_cycle: false,
            bindings: with_buttons([
                ButtonSlots::default(),
                ButtonSlots::default(),
                ButtonSlots::default(),
            ]),
            ..general
        },
    ]
}

/// The built-in profiles for this OS.
#[must_use]
pub fn builtins() -> Vec<Profile> {
    builtins_for(cfg!(target_os = "macos"))
}

/// The index of the profile matching foreground `id`, General (0) when none does.
#[must_use]
pub fn match_profile(profiles: &[Profile], id: &str) -> usize {
    profiles
        .iter()
        .position(|p| p.ids.iter().any(|known| known.eq_ignore_ascii_case(id)))
        .unwrap_or(0)
}

/// The middle contextual button. Its Hold defaults to mic mute.
pub const MIC_BUTTON: u8 = 1;

/// What a discrete input does under the active context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Unbound: nothing happens.
    Nothing,
    Run(Action),
    /// Bound, but suspended in a protected context: it can't run and says so (invariant 19).
    Suspended(Action),
}

/// Which profile owns the controls right now.
#[derive(Debug)]
pub struct Context {
    profiles: Vec<Profile>,
    committed: Foreground,
    pending: Option<(Foreground, Duration)>,
    /// The profile of the last committed app (or General for Unknown); kept under Protected.
    app_profile: usize,
    pinned: Option<usize>,
    /// The last app that held focus long enough to commit and is not Solmarin itself: what "add the
    /// app in front of me" means while the user is clicking in Solmarin's own window, and whose
    /// profile stays in use there.
    recent_app: Option<Foreground>,
}

impl Context {
    #[must_use]
    pub fn new(profiles: Vec<Profile>) -> Self {
        assert!(!profiles.is_empty(), "General is always there");
        Self {
            profiles,
            committed: Foreground::Unknown,
            pending: None,
            app_profile: 0,
            pinned: None,
            recent_app: None,
        }
    }

    /// One foreground observation at `now`. Protected commits at once; anything else commits once
    /// it has been observed unchanged for [`STABLE_FOR`].
    pub fn observe(&mut self, foreground: Foreground, now: Duration) {
        if foreground == self.committed {
            self.pending = None;
            return;
        }
        if foreground == Foreground::Protected {
            return self.commit(foreground);
        }
        match &self.pending {
            Some((seen, since)) if *seen == foreground => {
                if now.saturating_sub(*since) >= STABLE_FOR {
                    self.commit(foreground);
                }
            }
            _ => self.pending = Some((foreground, now)),
        }
    }

    /// Deliberate input: a pending app commits at once (invariant 8). A pending Unknown does not
    /// (General is never a stand-in during a race). Call after [`Self::observe`], so Protected is
    /// classified first.
    pub fn commit_pending(&mut self) {
        if let Some((app @ Foreground::App { .. }, _)) = &self.pending {
            let app = app.clone();
            self.commit(app);
        }
    }

    fn commit(&mut self, foreground: Foreground) {
        match &foreground {
            Foreground::App { id, .. } => {
                if !is_own_app(id) {
                    self.recent_app = Some(foreground.clone());
                }
                self.app_profile = self.profile_for(id);
            }
            Foreground::Unknown => self.app_profile = 0,
            Foreground::Protected => {}
        }
        let app_id = match &foreground {
            Foreground::App { id, .. } => Some(id.as_str()),
            _ => None,
        };
        tracing::info!(app_id, profile = ?self.profile().id, pinned = self.pinned(), protected = foreground == Foreground::Protected, "foreground profile resolved");
        self.committed = foreground;
        self.pending = None;
    }

    /// The profile an app in front selects. Solmarin's own window is not an app to control: it keeps
    /// the profile of the app the user came from, so opening the settings never changes what the
    /// device does (General until an app has been in front).
    fn profile_for(&self, id: &str) -> usize {
        let id = match &self.recent_app {
            Some(Foreground::App { id: recent, .. }) if is_own_app(id) => recent,
            _ => id,
        };
        match_profile(&self.profiles, id)
    }

    /// Swaps in re-resolved profiles (custom ones may have come or gone). The pin and the
    /// committed app's profile are kept by identity; a pinned profile that is gone falls back to
    /// Auto. `pending` is left alone.
    pub fn set_profiles(&mut self, profiles: Vec<Profile>) {
        assert!(!profiles.is_empty(), "General is always there");
        let find =
            |profiles: &[Profile], id: &ProfileRef| profiles.iter().position(|p| p.id == *id);
        let pinned = self.pinned.map(|i| self.profiles[i].id.clone());
        let kept = self.profiles[self.app_profile].id.clone();
        self.profiles = profiles;
        self.pinned = pinned.and_then(|id| find(&self.profiles, &id));
        self.app_profile = match &self.committed {
            Foreground::App { id, .. } => self.profile_for(id),
            Foreground::Unknown => 0,
            // Protected keeps the last app's profile.
            Foreground::Protected => find(&self.profiles, &kept).unwrap_or(0),
        };
    }

    /// What the device's picker offers after Auto, as indexes into the profiles: the pinned
    /// profiles in list order (at most [`PICKER_PINNED_MAX`]), then the profile pinned from the
    /// desktop when it is not one of them, so the picker always shows what is in force.
    #[must_use]
    pub fn picker_list(&self) -> Vec<usize> {
        let mut list: Vec<usize> = (0..self.profiles.len())
            .filter(|&i| self.profiles[i].in_pin_cycle)
            .take(PICKER_PINNED_MAX)
            .collect();
        if let Some(pinned) = self.pinned.filter(|p| !list.contains(p)) {
            if list.len() == PICKER_PINNED_MAX {
                list.pop();
            }
            list.push(pinned);
        }
        list
    }

    /// Auto -> the pinned profiles ([`Self::picker_list`]) in order -> Auto.
    #[cfg(test)]
    pub fn cycle_pin(&mut self) {
        let list = self.picker_list();
        let next = match self.pinned {
            None => 0,
            Some(p) => list
                .iter()
                .position(|&i| i == p)
                .map_or(list.len(), |k| k + 1),
        };
        self.pinned = list.get(next).copied();
    }

    /// The picker's entries by identity (what the device was last offered) and which one is in
    /// force: 0 is Auto, `n` the `n`-th profile.
    #[must_use]
    pub fn picker_entries(&self) -> (Vec<ProfileRef>, u8) {
        let list = self.picker_list();
        let selected = self
            .pinned
            .and_then(|p| list.iter().position(|&i| i == p))
            .map_or(0, |k| k as u8 + 1);
        let ids = list
            .into_iter()
            .map(|i| self.profiles[i].id.clone())
            .collect();
        (ids, selected)
    }

    /// The display name of the profile `id`, if it still exists.
    #[must_use]
    pub fn name_of(&self, id: &ProfileRef) -> Option<&str> {
        self.profiles
            .iter()
            .find(|p| p.id == *id)
            .map(|p| p.name.as_str())
    }

    /// The Hold labels of the three contextual buttons, for the device's hold ring. Each shows
    /// the bound Hold in the profile's words, and nothing when it is unbound or suspended (a
    /// protected context).
    #[must_use]
    pub fn hold_actions(&self) -> HoldActions {
        let protected = self.protected();
        let bindings = &self.profile().bindings;
        HoldActions {
            buttons: std::array::from_fn(|i| match &bindings.buttons[i].hold.action {
                None => MediaText::default(),
                Some(action) if protected && !action.is_system() => MediaText::default(),
                Some(_) => MediaText::from_text(&bindings.buttons[i].hold.device_label()),
            }),
        }
    }

    /// Pin a profile by identity, or return to automatic matching.
    pub fn pin(&mut self, id: Option<&ProfileRef>) {
        if let Some(id) = id {
            if let Some(index) = self.profiles.iter().position(|p| p.id == *id) {
                self.pinned = Some(index);
            }
        } else {
            self.pinned = None;
        }
    }

    /// The last non-Solmarin app that held focus, as `(id, display name)`; `None` until one has.
    #[must_use]
    pub fn recent_app(&self) -> Option<(&str, &str)> {
        match &self.recent_app {
            Some(Foreground::App { id, name }) => Some((id, name)),
            _ => None,
        }
    }

    /// The most recent focus observation, committed or not: where synthesized keys land now.
    #[must_use]
    pub fn latest(&self) -> &Foreground {
        self.pending
            .as_ref()
            .map_or(&self.committed, |(seen, _)| seen)
    }

    #[must_use]
    pub fn protected(&self) -> bool {
        self.committed == Foreground::Protected
    }

    #[must_use]
    pub const fn pinned(&self) -> bool {
        self.pinned.is_some()
    }

    /// The profile whose bindings apply (under Protected, with custom actions suspended).
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profiles[self.pinned.unwrap_or(self.app_profile)]
    }

    /// Hold + turn. The profile picker is the device's own screen; volume still runs here.
    #[must_use]
    pub fn held_rotate(&self) -> Option<&RotateBinding> {
        let held = &self.profile().held_rotate;
        let runs = matches!(
            held,
            RotateBinding::ProfilePicker | RotateBinding::Volume | RotateBinding::AppVolume { .. }
        );
        (!self.protected() || runs).then_some(held)
    }

    /// The knob's binding, `None` while it is suspended (a shortcut knob in a protected context).
    #[must_use]
    pub fn rotate(&self) -> Option<&RotateBinding> {
        let rotate = &self.profile().rotate;
        // Volume (system or one app's) changes no input, so it runs in a protected context.
        let runs = matches!(
            rotate,
            RotateBinding::Volume | RotateBinding::AppVolume { .. }
        );
        (!self.protected() || runs).then_some(rotate)
    }

    /// What a discrete input does now.
    #[must_use]
    pub fn resolve(&self, input: &LogicalInput) -> Resolved {
        match super::bound_action(&self.profile().bindings, input) {
            None => Resolved::Nothing,
            Some(action) if self.protected() && !action.is_system() => {
                Resolved::Suspended(action.clone())
            }
            Some(action) => Resolved::Run(action.clone()),
        }
    }

    /// The device legend: labels and bindings come from the same state, so they switch together.
    #[must_use]
    pub fn labels(&self) -> ControlLabels {
        let profile = self.profile();
        let protected = self.protected();
        let bindings = &profile.bindings;
        let label = |slot: &Slot| {
            match &slot.action {
                // Unbound, or suspended in a protected context: nothing to show.
                None => MediaText::default(),
                Some(action) if protected && !action.is_system() => MediaText::default(),
                Some(_) => MediaText::from_text(&slot.device_label()),
            }
        };
        let name = if protected {
            "Protected"
        } else if self.pinned.is_none() && self.app_profile == 0 {
            // The Auto/General fallback keeps the screen calm.
            ""
        } else {
            profile.name.as_str()
        };
        ControlLabels {
            rotate: MediaText::from_text(self.rotate().map_or("", RotateBinding::label)),
            press: label(&bindings.press),
            hold: label(&bindings.hold),
            buttons: std::array::from_fn(|i| label(&bindings.buttons[i].press)),
            profile: MediaText::from_text(name),
            pinned: self.pinned(),
            mood: if protected {
                ContextMood::Neutral
            } else {
                profile.mood
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn general_and_media_press_no_keys_but_the_app_profiles_do() {
        let needs = |id: ProfileId| {
            builtins_for(true)
                .into_iter()
                .find(|p| p.id == ProfileRef::Builtin(id))
                .unwrap()
                .needs_key_events()
        };
        assert!(!needs(ProfileId::General));
        assert!(!needs(ProfileId::Media));
        assert!(needs(ProfileId::Browser));
        assert!(needs(ProfileId::Code));
        assert!(needs(ProfileId::Zoom));
    }

    #[test]
    fn starters_match_creative_apps_but_never_claim_terminal_agents() {
        for mac in [false, true] {
            let profiles = builtins_for(mac);
            for (app, expected) in [
                ("capcut.exe", ProfileId::Capcut),
                ("photoshop.exe", ProfileId::Photoshop),
                ("afterfx.exe", ProfileId::Aftereffects),
                ("adobe premiere pro.exe", ProfileId::Premiere),
                ("blender.exe", ProfileId::Blender),
            ] {
                assert_eq!(
                    profiles[match_profile(&profiles, app)].id,
                    ProfileRef::Builtin(expected)
                );
            }
            assert_eq!(
                profiles[match_profile(&profiles, "windowsterminal.exe")].id,
                ProfileRef::Builtin(ProfileId::General)
            );
            for id in [ProfileId::Claudecode, ProfileId::Codex, ProfileId::Opencode] {
                let profile = profiles
                    .iter()
                    .find(|p| p.id == ProfileRef::Builtin(id))
                    .unwrap();
                assert!(profile.ids.is_empty());
                assert!(!profile.in_pin_cycle);
            }
            let photoshop = profiles
                .iter()
                .find(|p| p.id == ProfileRef::Builtin(ProfileId::Photoshop))
                .unwrap();
            let Action::Shortcut(undo) =
                photoshop.bindings.buttons[0].press.action.as_ref().unwrap()
            else {
                panic!("undo shortcut")
            };
            assert_eq!(undo.ctrl, !mac);
            assert_eq!(undo.meta, mac);
        }
    }

    #[test]
    fn starter_pin_cycle_choice_survives_config_round_trip() {
        let mut file = crate::config::ConfigFile::default();
        let id = ProfileRef::Builtin(ProfileId::Codex);
        crate::config::profiles::set_pin_cycle(&mut file, &id, true).unwrap();
        let saved = serde_json::to_string(&file).unwrap();
        let loaded: crate::config::ConfigFile = serde_json::from_str(&saved).unwrap();
        let resolved = crate::config::resolve::resolve(builtins_for(false), &loaded).unwrap();
        assert!(
            resolved
                .profiles
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .in_pin_cycle
        );
        let mut ctx = Context::new(resolved.profiles);
        for _ in 0..7 {
            ctx.cycle_pin();
        }
        assert_eq!(ctx.profile().id, id);
        crate::config::profiles::set_pin_cycle(&mut file, &id, false).unwrap();
        assert!(!file.profiles.contains_key(&ProfileId::Codex));
    }

    #[test]
    fn direct_pin_changes_profile_and_auto_restores_foreground_matching() {
        let mut ctx = Context::new(builtins_for(false));
        ctx.observe(app("chrome.exe"), ms(0));
        ctx.commit_pending();
        ctx.pin(Some(&ProfileRef::Builtin(ProfileId::Codex)));
        assert_eq!(ctx.profile().id, ProfileRef::Builtin(ProfileId::Codex));
        assert!(ctx.pinned());
        ctx.pin(Some(&ProfileRef::Custom("custom-999".into())));
        assert_eq!(ctx.profile().id, ProfileRef::Builtin(ProfileId::Codex));
        ctx.observe(Foreground::Protected, ms(1));
        assert!(ctx.protected());
        assert_eq!(ctx.rotate(), Some(&RotateBinding::Volume));
        ctx.observe(app("chrome.exe"), ms(2));
        ctx.commit_pending();
        ctx.pin(None);
        assert_eq!(ctx.profile().id, ProfileRef::Builtin(ProfileId::Browser));
        assert!(!ctx.pinned());
    }

    fn app(id: &str) -> Foreground {
        Foreground::App {
            id: id.into(),
            name: id.into(),
        }
    }

    fn text(t: MediaText) -> String {
        t.as_latin1().iter().map(|&b| char::from(b)).collect()
    }

    fn name(ctx: &Context) -> &str {
        &ctx.profile().name
    }

    #[test]
    fn every_listed_id_matches_its_profile_on_both_oses() {
        for mac in [false, true] {
            let profiles = builtins_for(mac);
            let expect = [
                ("chrome.exe", "Browser"),
                ("msedge.exe", "Browser"),
                ("firefox.exe", "Browser"),
                ("brave.exe", "Browser"),
                ("com.google.chrome", "Browser"),
                ("com.apple.safari", "Browser"),
                ("org.mozilla.firefox", "Browser"),
                ("com.microsoft.edgemac", "Browser"),
                ("com.brave.browser", "Browser"),
                ("company.thebrowser.browser", "Browser"),
                ("code.exe", "Code"),
                ("com.microsoft.vscode", "Code"),
                ("cursor.exe", "Code"),
                ("com.todesktop.230313mzl4w4u92", "Code"),
                ("devenv.exe", "Code"),
                ("idea64.exe", "Code"),
                ("pycharm64.exe", "Code"),
                ("webstorm64.exe", "Code"),
                ("goland64.exe", "Code"),
                ("clion64.exe", "Code"),
                ("rider64.exe", "Code"),
                ("rustrover64.exe", "Code"),
                ("com.jetbrains.intellij", "Code"),
                ("com.jetbrains.pycharm.ce", "Code"),
                ("com.jetbrains.rustrover", "Code"),
                // Terminals keep General: the Code shortcuts mean nothing in them.
                ("windowsterminal.exe", "General"),
                ("com.apple.terminal", "General"),
                ("com.googlecode.iterm2", "General"),
                ("spotify.exe", "Media"),
                ("com.spotify.client", "Media"),
                ("com.apple.music", "Media"),
                ("zoom.exe", "Zoom"),
                ("us.zoom.xos", "Zoom"),
                ("ms-teams.exe", "Teams"),
                ("teams.exe", "Teams"),
                ("com.microsoft.teams2", "Teams"),
                ("teams", "Teams"),
                ("teams-for-linux", "Teams"),
                ("ms-teams", "Teams"),
                ("com.microsoft.teams", "Teams"),
                ("notepad.exe", "General"),
                ("", "General"),
            ];
            for (id, profile) in expect {
                assert_eq!(profiles[match_profile(&profiles, id)].name, profile, "{id}");
            }
        }
    }

    /// The left button in the meeting profiles is the OS microphone mute, on every OS, not the
    /// call app's own mute shortcut (ADR-0011); the other two stay the app's shortcuts.
    #[test]
    fn meeting_profiles_bind_the_left_button_to_mic_mute() {
        for mac in [false, true] {
            for profile in builtins_for(mac)
                .iter()
                .filter(|p| ["Zoom", "Teams"].contains(&p.name.as_str()))
            {
                let left = &profile.bindings.buttons[0];
                assert_eq!(
                    left.press.action,
                    Some(Action::ToggleMicMute),
                    "{}",
                    profile.name
                );
                assert_eq!(left.press.device_label(), "Mic");
                assert!(left.hold.action.is_none());
                for other in &profile.bindings.buttons[1..] {
                    assert!(matches!(other.press.action, Some(Action::Shortcut(_))));
                }
            }
        }
    }

    #[test]
    fn built_in_shortcuts_follow_the_os() {
        let button = |p: &Profile, i: usize| match &p.bindings.buttons[i].press.action {
            Some(Action::Shortcut(s)) => s.to_string(),
            other => panic!("{other:?}"),
        };
        let win = builtins_for(false);
        let mac = builtins_for(true);
        assert_eq!(button(&win[1], 0), "Alt+Left");
        assert_eq!(button(&mac[1], 0), "Meta+[");
        assert_eq!(button(&mac[1], 2), "Meta+]");
        assert_eq!(button(&win[2], 0), "Ctrl+`");
        assert_eq!(
            button(&mac[2], 0),
            "Ctrl+`",
            "VS Code keeps Ctrl+` on macOS"
        );
        assert_eq!(button(&win[4], 2), "Alt+Q");
        assert_eq!(button(&mac[4], 2), "Meta+W");
        assert_eq!(button(&mac[5], 2), "Shift+Meta+H");
        for profile in win.iter().chain(&mac) {
            assert_eq!(profile.rotate, RotateBinding::Volume, "{}", profile.name);
            assert_eq!(profile.held_rotate, RotateBinding::ProfilePicker);
            assert_eq!(profile.bindings.press.action, Some(Action::ToggleMute));
            assert_eq!(profile.bindings.hold, Slot::default());
        }
        assert_eq!(
            win[3].bindings, win[0].bindings,
            "Media is General's media row"
        );
        assert_eq!(win[4].mood, ContextMood::Meeting);
        assert_eq!(win[5].mood, ContextMood::Meeting);
    }

    #[test]
    fn a_new_foreground_commits_after_400_ms_of_stability() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("chrome.exe"), ms(0));
        ctx.observe(app("chrome.exe"), ms(300));
        assert_eq!(name(&ctx), "General", "not yet stable");
        // Focus bounces: the clock restarts.
        ctx.observe(app("code.exe"), ms(350));
        ctx.observe(app("chrome.exe"), ms(400));
        ctx.observe(app("chrome.exe"), ms(799));
        assert_eq!(name(&ctx), "General");
        ctx.observe(app("chrome.exe"), ms(800));
        assert_eq!(name(&ctx), "Browser");
        assert_eq!(text(ctx.labels().profile), "Browser");
        // Unknown also needs to be stable, then falls back to a calm General.
        ctx.observe(Foreground::Unknown, ms(900));
        assert_eq!(name(&ctx), "Browser");
        ctx.observe(Foreground::Unknown, ms(1_300));
        assert_eq!(name(&ctx), "General");
        assert_eq!(text(ctx.labels().profile), "", "the fallback is calm");
    }

    #[test]
    fn deliberate_input_commits_a_pending_app_at_once_but_not_unknown() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("zoom.exe"), ms(0));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Zoom");
        assert_eq!(ctx.labels().mood, ContextMood::Meeting);
        ctx.observe(Foreground::Unknown, ms(100));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Zoom", "General is never a stand-in in a race");
    }

    #[test]
    fn protected_commits_at_once_beats_a_pin_and_suspends_shortcuts() {
        let mut ctx = Context::new(builtins());
        ctx.cycle_pin();
        ctx.cycle_pin(); // Browser
        assert_eq!(name(&ctx), "Browser");
        ctx.observe(Foreground::Protected, ms(0));
        assert!(ctx.protected());
        let labels = ctx.labels();
        assert_eq!(text(labels.profile), "Protected");
        assert_eq!(
            text(labels.rotate),
            "Volume",
            "system volume stays available"
        );
        assert!(labels.buttons.iter().all(MediaText::is_empty));
        assert_eq!(text(labels.press), "Mute", "system actions still run");
        assert_eq!(text(labels.hold), "");
        assert_eq!(ctx.rotate(), Some(&RotateBinding::Volume));
        let button = LogicalInput::ButtonPress {
            button: 1,
            gesture_id: 1,
        };
        assert!(matches!(
            ctx.resolve(&button),
            Resolved::Suspended(Action::Shortcut(_))
        ));
        assert_eq!(
            ctx.resolve(&LogicalInput::Hold { gesture_id: 2 }),
            Resolved::Nothing
        );
        // Leaving Protected follows the normal stability rule, then the pin applies again.
        ctx.observe(app("code.exe"), ms(100));
        assert!(ctx.protected());
        ctx.observe(app("code.exe"), ms(500));
        assert!(!ctx.protected());
        assert_eq!(name(&ctx), "Browser", "still pinned");
        assert_eq!(text(ctx.labels().rotate), "Volume");
    }

    #[test]
    fn protected_keeps_the_volume_knob() {
        let mut ctx = Context::new(builtins());
        ctx.observe(Foreground::Protected, ms(0));
        assert_eq!(ctx.rotate(), Some(&RotateBinding::Volume));
        assert_eq!(text(ctx.labels().rotate), "Volume");
        assert_eq!(text(ctx.labels().buttons[0]), "Previous");
    }

    #[test]
    fn the_pin_cycles_through_every_profile_and_wraps_to_auto() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("spotify.exe"), ms(0));
        ctx.commit_pending();
        let mut seen: Vec<(String, String, bool)> = Vec::new();
        for _ in 0..7 {
            ctx.cycle_pin();
            let labels = ctx.labels();
            seen.push((name(&ctx).to_string(), text(labels.profile), labels.pinned));
        }
        let expect = [
            ("General", "General", true),
            ("Browser", "Browser", true),
            ("Code", "Code", true),
            ("Media", "Media", true),
            ("Zoom", "Zoom", true),
            ("Teams", "Teams", true),
            ("Media", "Media", false),
        ];
        let seen: Vec<_> = seen
            .iter()
            .map(|(n, t, p)| (n.as_str(), t.as_str(), *p))
            .collect();
        assert_eq!(seen, expect, "Auto follows the foreground app again");
    }

    #[test]
    fn a_pin_ignores_the_foreground() {
        let mut ctx = Context::new(builtins());
        ctx.cycle_pin(); // General
        ctx.observe(app("zoom.exe"), ms(0));
        ctx.observe(app("zoom.exe"), ms(400));
        assert_eq!(name(&ctx), "General");
        assert_eq!(
            text(ctx.labels().profile),
            "General",
            "a pinned General says so"
        );
        assert_eq!(
            ctx.resolve(&LogicalInput::ButtonHold {
                button: MIC_BUTTON,
                gesture_id: 1
            }),
            Resolved::Run(Action::ToggleMicMute)
        );
        assert_eq!(
            ctx.resolve(&LogicalInput::ButtonHold {
                button: 0,
                gesture_id: 2
            }),
            Resolved::Nothing
        );
    }

    #[test]
    fn button_labels_name_what_the_shortcut_does() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("com.microsoft.vscode"), ms(0));
        ctx.commit_pending();
        let labels = ctx.labels();
        assert_eq!(labels.buttons.map(text), ["Terminal", "Run", "Git"]);
        assert_eq!(text(labels.rotate), "Volume");
    }

    #[test]
    fn set_profiles_keeps_the_pin_and_the_committed_apps_profile() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("zoom.exe"), ms(0));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Zoom");
        let mut next = builtins();
        next[4].bindings.press = Slot::bound(Action::NextTrack);
        ctx.set_profiles(next.clone());
        assert_eq!(name(&ctx), "Zoom", "the committed app keeps its profile");
        assert_eq!(ctx.profile().bindings.press.action, Some(Action::NextTrack));

        ctx.cycle_pin();
        ctx.cycle_pin(); // Browser
        ctx.set_profiles(next);
        assert!(ctx.pinned());
        assert_eq!(name(&ctx), "Browser", "the pin survives the swap");

        // Under Protected the last app's profile is kept for when it ends.
        ctx.cycle_pin();
        ctx.cycle_pin();
        ctx.cycle_pin();
        ctx.cycle_pin();
        ctx.cycle_pin(); // back to Auto
        assert!(!ctx.pinned());
        ctx.observe(Foreground::Protected, ms(10));
        ctx.set_profiles(builtins());
        ctx.observe(app("zoom.exe"), ms(20));
        ctx.observe(app("zoom.exe"), ms(500));
        assert_eq!(name(&ctx), "Zoom");
    }

    #[test]
    fn a_button_hold_runs_its_bound_action_and_the_middle_one_defaults_to_mic_mute() {
        let hold = |button| LogicalInput::ButtonHold {
            button,
            gesture_id: 1,
        };
        let ctx = Context::new(builtins());
        assert_eq!(
            ctx.resolve(&hold(MIC_BUTTON)),
            Resolved::Run(Action::ToggleMicMute)
        );
        let mut profiles = builtins();
        profiles[0].bindings.buttons[0].hold = Slot::bound(Action::ToggleMute);
        profiles[0].bindings.buttons[1].hold = Slot::bound(Action::PlayPause);
        let ctx = Context::new(profiles);
        assert_eq!(ctx.resolve(&hold(0)), Resolved::Run(Action::ToggleMute));
        assert_eq!(
            ctx.resolve(&hold(MIC_BUTTON)),
            Resolved::Run(Action::PlayPause)
        );
        assert_eq!(ctx.resolve(&hold(2)), Resolved::Nothing);
    }

    #[test]
    fn every_built_in_profile_mutes_on_middle_hold_and_switches_view_on_double_press() {
        for profile in builtins_for(false) {
            assert_eq!(
                profile.bindings.buttons[usize::from(MIC_BUTTON)].hold,
                Slot::named(Action::ToggleMicMute, "Mic mute"),
                "{}",
                profile.name
            );
            assert_eq!(
                profile.bindings.double_press.action,
                Some(Action::SwitchView),
                "{}",
                profile.name
            );
        }
    }

    /// Resolved profiles for `file`, as the device thread gets them.
    fn resolved(file: &crate::config::ConfigFile) -> Vec<Profile> {
        crate::config::resolve::resolve(builtins(), file)
            .unwrap()
            .profiles
    }

    fn file_with_custom(apps: &[&str], in_pin_cycle: bool) -> crate::config::ConfigFile {
        let mut file = crate::config::ConfigFile::default();
        let id = crate::config::profiles::add_custom_profile(
            &mut file,
            apps[0],
            "Design",
            crate::config::ProfileOverride::default(),
        )
        .unwrap();
        let id = ProfileRef::Custom(id);
        for app in &apps[1..] {
            crate::config::profiles::assign_app(&mut file, &id, app).unwrap();
        }
        file.custom_profiles[0].in_pin_cycle = in_pin_cycle;
        file
    }

    #[test]
    fn a_custom_profile_beats_the_built_in_that_listed_the_app() {
        let mut ctx = Context::new(resolved(&file_with_custom(&["chrome.exe"], false)));
        ctx.observe(app("chrome.exe"), ms(0));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Design");
        ctx.observe(app("msedge.exe"), ms(10));
        ctx.commit_pending();
        assert_eq!(
            name(&ctx),
            "Browser",
            "the other browsers keep their profile"
        );
        assert_eq!(text(ctx.labels().profile), "Browser");
    }

    #[test]
    fn a_moved_built_in_app_follows_its_new_profile() {
        let mut file = crate::config::ConfigFile::default();
        let code = ProfileRef::Builtin(ProfileId::Code);
        crate::config::profiles::assign_app(&mut file, &code, "pycharm64.exe").unwrap();
        crate::config::profiles::assign_app(&mut file, &code, "chrome.exe").unwrap();
        let mut ctx = Context::new(resolved(&file));
        ctx.observe(app("chrome.exe"), ms(0));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Code");
        let general = ProfileRef::Builtin(ProfileId::General);
        crate::config::profiles::assign_app(&mut file, &general, "pycharm64.exe").unwrap();
        ctx.set_profiles(resolved(&file));
        ctx.observe(app("pycharm64.exe"), ms(10));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "General", "a built-in app moved out to General");
    }

    #[test]
    fn protected_still_wins_over_a_custom_profile_and_a_pin_to_it() {
        let mut ctx = Context::new(resolved(&file_with_custom(&["figma.exe"], true)));
        ctx.observe(app("figma.exe"), ms(0));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "Design");
        ctx.observe(Foreground::Protected, ms(10));
        assert!(ctx.protected());
        assert_eq!(text(ctx.labels().profile), "Protected");
        assert_eq!(ctx.rotate(), Some(&RotateBinding::Volume));
    }

    #[test]
    fn the_pin_cycle_adds_only_the_marked_custom_profiles_after_the_built_ins() {
        let cycle = |file: &crate::config::ConfigFile| {
            let mut ctx = Context::new(resolved(file));
            let mut seen = Vec::new();
            loop {
                ctx.cycle_pin();
                if !ctx.pinned() {
                    break;
                }
                seen.push(name(&ctx).to_string());
            }
            seen
        };
        let builtin = ["General", "Browser", "Code", "Media", "Zoom", "Teams"];
        assert_eq!(cycle(&file_with_custom(&["figma.exe"], false)), builtin);
        let mut file = file_with_custom(&["figma.exe"], true);
        let second = crate::config::profiles::add_custom_profile(
            &mut file,
            "obs64.exe",
            "Stream",
            crate::config::ProfileOverride::default(),
        )
        .unwrap();
        let third = crate::config::profiles::add_custom_profile(
            &mut file,
            "slack.exe",
            "Chat",
            crate::config::ProfileOverride::default(),
        )
        .unwrap();
        crate::config::profiles::set_pin_cycle(&mut file, &ProfileRef::Custom(third), true)
            .unwrap();
        let _ = second;
        let seen = cycle(&file);
        assert_eq!(seen[..6], builtin);
        assert_eq!(
            seen[6..],
            ["Design", "Chat"],
            "in list order, unmarked skipped"
        );
    }

    #[test]
    fn a_pin_survives_a_swap_by_identity_and_falls_to_auto_when_its_profile_goes() {
        let file = file_with_custom(&["figma.exe"], true);
        let mut ctx = Context::new(resolved(&file));
        for _ in 0..7 {
            ctx.cycle_pin();
        }
        assert_eq!(name(&ctx), "Design");
        let mut more = file.clone();
        crate::config::profiles::add_custom_profile(
            &mut more,
            "obs64.exe",
            "Stream",
            crate::config::ProfileOverride::default(),
        )
        .unwrap();
        ctx.set_profiles(resolved(&more));
        assert_eq!(name(&ctx), "Design");
        ctx.set_profiles(builtins());
        assert!(!ctx.pinned(), "the pinned profile was deleted");
        assert_eq!(name(&ctx), "General");
    }

    #[test]
    fn the_app_in_front_is_the_last_committed_app_that_is_not_solmarin() {
        let mut ctx = Context::new(builtins());
        assert_eq!(ctx.recent_app(), None);
        ctx.observe(app("id.cunilab.solmarin"), ms(0));
        ctx.commit_pending();
        assert_eq!(ctx.recent_app(), None);
        assert_eq!(name(&ctx), "General", "no app has been in front yet");
        ctx.observe(app("figma.exe"), ms(0));
        assert_eq!(ctx.recent_app(), None, "not stable yet");
        ctx.observe(app("figma.exe"), ms(400));
        assert_eq!(ctx.recent_app(), Some(("figma.exe", "figma.exe")));
        // The user clicks into Solmarin's own window: it commits, and the answer stays Figma.
        ctx.observe(app("id.cunilab.solmarin"), ms(500));
        ctx.observe(app("id.cunilab.solmarin"), ms(900));
        assert_eq!(name(&ctx), "General");
        assert_eq!(ctx.recent_app(), Some(("figma.exe", "figma.exe")));
        // Protected and Unknown never replace it.
        ctx.observe(Foreground::Protected, ms(1_000));
        ctx.observe(Foreground::Unknown, ms(1_100));
        ctx.observe(Foreground::Unknown, ms(1_600));
        assert_eq!(ctx.recent_app(), Some(("figma.exe", "figma.exe")));
        // A deliberate input commits a pending app at once.
        ctx.observe(app("obs64.exe"), ms(1_700));
        ctx.commit_pending();
        assert_eq!(ctx.recent_app(), Some(("obs64.exe", "obs64.exe")));
    }

    #[test]
    fn solmarins_own_window_keeps_the_profile_of_the_app_before_it() {
        let mut ctx = Context::new(builtins());
        ctx.observe(app("chrome.exe"), ms(0));
        ctx.commit_pending();
        ctx.observe(app("id.cunilab.solmarin"), ms(100));
        ctx.observe(app("id.cunilab.solmarin"), ms(600));
        assert_eq!(name(&ctx), "Browser");
        // Saving a change while the window is open keeps it too.
        ctx.set_profiles(builtins());
        assert_eq!(name(&ctx), "Browser");
        // Giving that app a profile of its own, from the window, takes effect at once.
        let mut file = crate::config::ConfigFile::default();
        crate::config::profiles::add_custom_profile(
            &mut file,
            "chrome.exe",
            "Web",
            crate::config::ProfileOverride::default(),
        )
        .unwrap();
        ctx.set_profiles(resolved(&file));
        assert_eq!(name(&ctx), "Web");
        // An app without a profile still means General, and so does an unknown one.
        ctx.observe(app("figma.exe"), ms(700));
        ctx.commit_pending();
        ctx.observe(app("id.cunilab.solmarin"), ms(800));
        ctx.commit_pending();
        assert_eq!(name(&ctx), "General");
    }
}
