//! The action catalog: every action Solmarin can bind, with its slot, scope, how its outcome is
//! verified, what it needs from the user, and whether it runs in a protected context.
//!
//! The catalog is data for the config UI (`list_action_catalog`); `execute` stays the one place
//! that classifies an outcome, and a test holds each entry's `verification` to it. [`ActionToken`]
//! is the desktop-only identity of an action: richer than the wire `ActionKind` (firmware's
//! postcard decoding rejects an unknown variant, so App Volume and macros reuse an existing
//! wire kind and are told apart only here).

use crate::platform::{ActionAvailability, ConfirmationClass, APP_VOLUME_UNSUPPORTED_ON_MAC};

/// Which action an outcome, a status or an activity event is about. Never carries parameters:
/// no shortcut keys, no application path, no app id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionToken {
    Volume,
    PlayPause,
    Mute,
    MicMute,
    Shortcut,
    Launch,
    PreviousTrack,
    NextTrack,
    AppVolume,
    AppMute,
    Macro,
    SwitchView,
}

impl ActionToken {
    /// Every token, in the order of `DESK_ACTIONS` in `lib/ipc/types.ts`.
    pub const ALL: [Self; 12] = [
        Self::Volume,
        Self::PlayPause,
        Self::Mute,
        Self::MicMute,
        Self::Shortcut,
        Self::Launch,
        Self::PreviousTrack,
        Self::NextTrack,
        Self::AppVolume,
        Self::AppMute,
        Self::Macro,
        Self::SwitchView,
    ];

    /// The closed webview token.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::PlayPause => "playPause",
            Self::Mute => "mute",
            Self::MicMute => "micMute",
            Self::Shortcut => "shortcut",
            Self::Launch => "launch",
            Self::PreviousTrack => "previousTrack",
            Self::NextTrack => "nextTrack",
            Self::AppVolume => "appVolume",
            Self::AppMute => "appMute",
            Self::Macro => "macro",
            Self::SwitchView => "switchView",
        }
    }

    /// What the device is told. The wire has no App Volume, App Mute or macro: they show as the
    /// kind of what they do (a macro's real kind is its first step's, decided when macros land).
    #[must_use]
    pub const fn wire_kind(self) -> solmarin_model::desk::ActionKind {
        use solmarin_model::desk::ActionKind;
        match self {
            Self::Volume | Self::AppVolume => ActionKind::Volume,
            Self::PlayPause => ActionKind::PlayPause,
            Self::Mute | Self::MicMute | Self::AppMute => ActionKind::Mute,
            Self::Shortcut | Self::Macro => ActionKind::Shortcut,
            Self::Launch | Self::SwitchView => ActionKind::Launch,
            Self::PreviousTrack => ActionKind::PreviousTrack,
            Self::NextTrack => ActionKind::NextTrack,
        }
    }
}

/// The OS a catalog is described for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
    Other,
}

impl Os {
    /// The OS this build runs on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }
}

/// What the host services report right now. Carried as values so availability stays a pure
/// function that tests drive with the fakes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Services {
    /// The system volume backend's availability (volume and mute).
    pub volume: ActionAvailability,
    /// Whether media keys can be sent.
    pub input: ActionAvailability,
    /// Whether keyboard shortcuts can be synthesized. Separate from media keys because Linux sends
    /// media keys through MPRIS (any session) but can type shortcuts on X11 only.
    pub keyboard: ActionAvailability,
    /// The per-app volume backend's availability (App Volume and App Mute).
    pub app_volume: ActionAvailability,
    /// The microphone backend's availability (Mic Mute).
    pub mic: ActionAvailability,
}

/// The device thread's latest [`Services`], shared with the IPC command that lists the catalog
/// (`None` until the thread has published once).
pub type ServicesCell = std::sync::Arc<std::sync::Mutex<Option<Services>>>;

impl Services {
    /// Publishes `live` into `cell` and returns whether it changed, so the device thread can call
    /// this every loop and only take the lock's write path when availability moved.
    pub fn publish(cell: &ServicesCell, live: Self) -> bool {
        let mut slot = cell.lock().expect("services lock");
        if slot.as_ref() == Some(&live) {
            return false;
        }
        *slot = Some(live);
        true
    }

    /// The published snapshot, or what `os` is expected to provide until the first one exists.
    #[must_use]
    pub fn current(cell: &ServicesCell, os: Os) -> Self {
        cell.lock()
            .expect("services lock")
            .clone()
            .unwrap_or_else(|| Self::expected(os))
    }

    /// What an OS is expected to provide, for callers without a live snapshot yet.
    #[must_use]
    pub fn expected(os: Os) -> Self {
        let state = |confirmation| ActionAvailability::Available { confirmation };
        match os {
            Os::Windows => Self {
                volume: state(ConfirmationClass::StateConfirmed),
                input: state(ConfirmationClass::TriggeredUnverified),
                keyboard: state(ConfirmationClass::TriggeredUnverified),
                app_volume: state(ConfirmationClass::StateConfirmed),
                mic: state(ConfirmationClass::StateConfirmed),
            },
            Os::MacOs => Self {
                volume: state(ConfirmationClass::StateConfirmed),
                input: state(ConfirmationClass::TriggeredUnverified),
                keyboard: state(ConfirmationClass::TriggeredUnverified),
                app_volume: ActionAvailability::Unsupported {
                    reason: APP_VOLUME_UNSUPPORTED_ON_MAC.to_string(),
                },
                mic: state(ConfirmationClass::StateConfirmed),
            },
            // Optimistic until the device thread publishes what the session really allows (shortcuts
            // are unavailable on Wayland, see `platform::linux`).
            Os::Linux => Self {
                volume: state(ConfirmationClass::StateConfirmed),
                input: state(ConfirmationClass::TriggeredUnverified),
                keyboard: state(ConfirmationClass::TriggeredUnverified),
                app_volume: state(ConfirmationClass::StateConfirmed),
                mic: state(ConfirmationClass::StateConfirmed),
            },
            Os::Other => {
                let target = std::env::consts::OS;
                Self {
                    volume: ActionAvailability::NotImplementedYet { target },
                    input: ActionAvailability::NotImplementedYet { target },
                    keyboard: ActionAvailability::NotImplementedYet { target },
                    app_volume: ActionAvailability::NotImplementedYet { target },
                    mic: ActionAvailability::NotImplementedYet { target },
                }
            }
        }
    }
}

/// Which control gesture an entry binds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The knob's rotation.
    Rotate,
    /// A press or hold.
    Discrete,
}

/// What an action acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    System,
    Mic,
    App,
    Media,
    Keyboard,
    Launch,
    Macro,
    /// The device's own screen. No host service is involved.
    Display,
}

/// How well the outcome can be observed, as the config UI says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The OS reported the resulting state (`StateConfirmed`).
    Confirmed,
    /// The OS reported a known start with nothing lasting to observe (`ExecutionConfirmed`).
    Started,
    /// Input was dispatched, its effect cannot be seen (`TriggeredUnverified`).
    Unverified,
    /// A macro is only as verified as its weakest step.
    LeastOfSteps,
}

impl Verification {
    /// The UI's word for a [`ConfirmationClass`].
    #[must_use]
    pub const fn of(class: ConfirmationClass) -> Self {
        match class {
            ConfirmationClass::StateConfirmed => Self::Confirmed,
            ConfirmationClass::ExecutionConfirmed => Self::Started,
            ConfirmationClass::TriggeredUnverified => Self::Unverified,
        }
    }

    /// The class `availability` reports. A macro's real class is only known per step, so it
    /// reports the floor.
    const fn class(self) -> ConfirmationClass {
        match self {
            Self::Confirmed => ConfirmationClass::StateConfirmed,
            Self::Started => ConfirmationClass::ExecutionConfirmed,
            Self::Unverified | Self::LeastOfSteps => ConfirmationClass::TriggeredUnverified,
        }
    }
}

/// What the user fills in to bind an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Params {
    None,
    App,
    Shortcut,
    ShortcutPair,
    Target,
    Macro,
}

/// One bindable action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: &'static str,
    /// What `lastAction` and the activity log call it.
    pub token: ActionToken,
    pub slot: Slot,
    pub scope: Scope,
    pub verification: Verification,
    pub params: Params,
    /// Runs while the foreground is a protected surface (it injects no input into it).
    pub runs_when_protected: bool,
}

const fn entry(
    id: &'static str,
    token: ActionToken,
    slot: Slot,
    scope: Scope,
    verification: Verification,
    params: Params,
    runs_when_protected: bool,
) -> CatalogEntry {
    CatalogEntry {
        id,
        token,
        slot,
        scope,
        verification,
        params,
        runs_when_protected,
    }
}

/// Every action, in the order the picker shows them.
///
/// App Volume and App Mute are unsupported on macOS: the config UI shows them disabled with a reason rather than hiding them.
pub const CATALOG: [CatalogEntry; 13] = {
    use ActionToken as T;
    use Verification::{Confirmed, LeastOfSteps, Started, Unverified};
    [
        entry(
            "systemVolume",
            T::Volume,
            Slot::Rotate,
            Scope::System,
            Confirmed,
            Params::None,
            true,
        ),
        entry(
            "appVolume",
            T::AppVolume,
            Slot::Rotate,
            Scope::App,
            Confirmed,
            Params::App,
            true,
        ),
        entry(
            "knobShortcuts",
            T::Shortcut,
            Slot::Rotate,
            Scope::Keyboard,
            Unverified,
            Params::ShortcutPair,
            false,
        ),
        entry(
            "playPause",
            T::PlayPause,
            Slot::Discrete,
            Scope::Media,
            Unverified,
            Params::None,
            true,
        ),
        entry(
            "previousTrack",
            T::PreviousTrack,
            Slot::Discrete,
            Scope::Media,
            Unverified,
            Params::None,
            true,
        ),
        entry(
            "nextTrack",
            T::NextTrack,
            Slot::Discrete,
            Scope::Media,
            Unverified,
            Params::None,
            true,
        ),
        entry(
            "systemMute",
            T::Mute,
            Slot::Discrete,
            Scope::System,
            Confirmed,
            Params::None,
            true,
        ),
        entry(
            "micMute",
            T::MicMute,
            Slot::Discrete,
            Scope::Mic,
            Confirmed,
            Params::None,
            true,
        ),
        entry(
            "appMute",
            T::AppMute,
            Slot::Discrete,
            Scope::App,
            Confirmed,
            Params::App,
            true,
        ),
        entry(
            "shortcut",
            T::Shortcut,
            Slot::Discrete,
            Scope::Keyboard,
            Unverified,
            Params::Shortcut,
            false,
        ),
        entry(
            "launch",
            T::Launch,
            Slot::Discrete,
            Scope::Launch,
            Started,
            Params::Target,
            false,
        ),
        entry(
            "macro",
            T::Macro,
            Slot::Discrete,
            Scope::Macro,
            LeastOfSteps,
            Params::Macro,
            false,
        ),
        entry(
            "switchView",
            T::SwitchView,
            Slot::Discrete,
            Scope::Display,
            Confirmed,
            Params::None,
            true,
        ),
    ]
};

impl CatalogEntry {
    /// Whether this action can run here and now, for `os` with `services` as reported.
    #[must_use]
    pub fn availability(&self, os: Os, services: &Services) -> ActionAvailability {
        // The one OS-restricted scope: macOS has no per-app volume, however the services report.
        if self.scope == Scope::App && os == Os::MacOs {
            return ActionAvailability::Unsupported {
                reason: APP_VOLUME_UNSUPPORTED_ON_MAC.to_string(),
            };
        }
        let backend = match self.scope {
            Scope::System => &services.volume,
            Scope::Mic => &services.mic,
            Scope::Media => &services.input,
            Scope::Keyboard => &services.keyboard,
            Scope::App => &services.app_volume,
            // A launch, a macro and a view switch need no host service.
            Scope::Launch | Scope::Macro | Scope::Display => {
                return ActionAvailability::Available {
                    confirmation: self.verification.class(),
                }
            }
        };
        match backend {
            ActionAvailability::Available { .. } => ActionAvailability::Available {
                confirmation: self.verification.class(),
            },
            other => other.clone(),
        }
    }
}

/// [`CATALOG`] with each entry's availability for `os`.
#[must_use]
pub fn catalog(os: Os, services: &Services) -> Vec<(CatalogEntry, ActionAvailability)> {
    CATALOG
        .iter()
        .map(|entry| (*entry, entry.availability(os, services)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::actions::{execute, Action, Macro, Platform, Step};
    use crate::platform::{
        FakeAppVolumeBackend, FakeForeground, FakeInputSynth, FakeMediaObserver, FakeMicBackend,
        FakeMicQuirk, FakeVolumeBackend, Shortcut, VolumeBackend,
    };
    use solmarin_model::desk::FeedbackKind;
    use solmarin_model::input::Direction;
    use std::sync::Arc;

    fn fakes() -> Platform {
        Platform {
            volume: Arc::new(FakeVolumeBackend::new(50)),
            app_volume: Arc::new(FakeAppVolumeBackend::new().with_session("spotify.exe", 50)),
            mic: Arc::new(FakeMicBackend::new().with_device("Built-in", FakeMicQuirk::Works)),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media: Arc::new(FakeMediaObserver::default()),
            foreground: Arc::new(FakeForeground::default()),
            launch: |_| Ok(()),
        }
    }

    fn entry_named(id: &str) -> &'static CatalogEntry {
        CATALOG.iter().find(|e| e.id == id).expect("catalog entry")
    }

    /// The action each runnable discrete entry binds, with example parameters.
    fn example(id: &str) -> Option<Action> {
        Some(match id {
            "playPause" => Action::PlayPause,
            "previousTrack" => Action::PreviousTrack,
            "nextTrack" => Action::NextTrack,
            "systemMute" => Action::ToggleMute,
            "micMute" => Action::ToggleMicMute,
            "shortcut" | "knobShortcuts" => Action::Shortcut("Ctrl+M".parse::<Shortcut>().unwrap()),
            "launch" => Action::Launch("Calculator".into()),
            "appMute" => Action::AppMute {
                app: "spotify.exe".into(),
            },
            "appVolume" => Action::AppVolumeStep {
                app: "spotify.exe".into(),
                direction: Direction::Cw,
            },
            "macro" => Action::Macro(Arc::new(Macro {
                id: "m".into(),
                name: "M".into(),
                steps: vec![Step::Run(Action::PlayPause), Step::Run(Action::ToggleMute)],
            })),
            "switchView" => Action::SwitchView,
            _ => return None,
        })
    }

    #[test]
    fn each_entrys_verification_is_what_execute_classifies() {
        let mut checked = 0;
        for entry in &CATALOG {
            let Some(action) = example(entry.id) else {
                continue;
            };
            if entry.verification == Verification::LeastOfSteps {
                // As verified as its weakest step: checked in `a_macro_is_as_verified_as_...`.
                continue;
            }
            let class = match execute(&action, &fakes()).kind {
                FeedbackKind::StateConfirmed => ConfirmationClass::StateConfirmed,
                FeedbackKind::ExecutionConfirmed => ConfirmationClass::ExecutionConfirmed,
                FeedbackKind::Unverified | FeedbackKind::Triggered => {
                    ConfirmationClass::TriggeredUnverified
                }
                other => panic!("{}: the fakes should succeed, got {other:?}", entry.id),
            };
            assert_eq!(entry.verification, Verification::of(class), "{}", entry.id);
            assert_eq!(entry.token, action.token(), "{}", entry.id);
            checked += 1;
        }
        assert_eq!(checked, 11, "every entry with a backend is checked");
    }

    #[test]
    fn system_volume_is_confirmed_by_the_read_back() {
        use crate::action::{execute_volume, Outcome};
        let outcome = execute_volume(&FakeVolumeBackend::new(50), 52);
        assert_eq!(outcome, Outcome::StateConfirmed { volume_percent: 52 });
        assert_eq!(
            entry_named("systemVolume").verification,
            Verification::Confirmed
        );
    }

    #[test]
    fn runs_when_protected_is_what_is_system_says() {
        for entry in &CATALOG {
            if let Some(action) = example(entry.id) {
                assert_eq!(
                    entry.runs_when_protected,
                    action.is_system(),
                    "{}",
                    entry.id
                );
            }
        }
        // Not an Action: the knob's volume is allowed in a protected context (profile.rs).
        assert!(entry_named("systemVolume").runs_when_protected);
        assert!(!entry_named("macro").runs_when_protected);
    }

    #[test]
    fn a_macro_is_as_verified_as_its_weakest_step() {
        let entry = entry_named("macro");
        assert_eq!(entry.verification, Verification::LeastOfSteps);
        assert_eq!(entry.token, ActionToken::Macro);
        // Mute is state-confirmed, play/pause trigger-only: the macro shows the lesser.
        let action = example("macro").unwrap();
        assert_eq!(execute(&action, &fakes()).kind, FeedbackKind::Triggered);
        assert_eq!(action.token(), entry.token);
    }

    #[test]
    fn macros_are_available_on_every_os_that_can_run_a_step() {
        for os in [Os::Windows, Os::MacOs, Os::Linux, Os::Other] {
            assert_eq!(
                entry_named("macro").availability(os, &Services::expected(os)),
                ActionAvailability::Available {
                    confirmation: ConfirmationClass::TriggeredUnverified
                },
                "macro on {os:?}"
            );
        }
    }

    #[test]
    fn app_volume_and_mute_are_available_on_windows_and_linux_and_unsupported_on_macos() {
        for id in ["appVolume", "appMute"] {
            for os in [Os::Windows, Os::Linux] {
                assert_eq!(
                    entry_named(id).availability(os, &Services::expected(os)),
                    ActionAvailability::Available {
                        confirmation: ConfirmationClass::StateConfirmed
                    },
                    "{id} on {os:?}"
                );
            }
            // Whatever the services claim, macOS never offers it.
            for services in [
                Services::expected(Os::MacOs),
                Services::expected(Os::Windows),
            ] {
                assert_eq!(
                    entry_named(id).availability(Os::MacOs, &services),
                    ActionAvailability::Unsupported {
                        reason: APP_VOLUME_UNSUPPORTED_ON_MAC.into()
                    },
                    "{id}"
                );
            }
            assert!(matches!(
                entry_named(id).availability(Os::Other, &Services::expected(Os::Other)),
                ActionAvailability::NotImplementedYet { .. }
            ));
        }
    }

    #[test]
    fn the_catalog_falls_back_to_expected_until_the_first_snapshot() {
        let cell = ServicesCell::default();
        assert_eq!(
            Services::current(&cell, Os::Windows),
            Services::expected(Os::Windows)
        );
    }

    #[test]
    fn a_published_snapshot_replaces_the_expectation_and_only_changes_report() {
        let cell = ServicesCell::default();
        let lost = Services {
            volume: ActionAvailability::Unknown,
            ..Services::expected(Os::Windows)
        };
        assert!(Services::publish(&cell, lost.clone()));
        assert!(!Services::publish(&cell, lost.clone()));
        let current = Services::current(&cell, Os::Windows);
        assert_eq!(current, lost);
        assert_eq!(
            entry_named("systemMute").availability(Os::Windows, &current),
            ActionAvailability::Unknown
        );
        assert!(Services::publish(&cell, Services::expected(Os::Windows)));
    }

    #[test]
    fn availability_follows_the_services() {
        let services = Services::expected(Os::MacOs);
        assert_eq!(
            entry_named("launch").availability(Os::MacOs, &services),
            ActionAvailability::Available {
                confirmation: ConfirmationClass::ExecutionConfirmed
            }
        );
        let no_endpoint = Services {
            volume: FakeVolumeBackend::with_availability(ActionAvailability::Unknown)
                .availability(),
            ..services.clone()
        };
        assert_eq!(
            entry_named("systemMute").availability(Os::MacOs, &no_endpoint),
            ActionAvailability::Unknown
        );
        let no_input = Services {
            input: ActionAvailability::NotImplementedYet { target: "linux" },
            keyboard: ActionAvailability::NotImplementedYet { target: "linux" },
            ..services
        };
        assert_eq!(
            entry_named("shortcut").availability(Os::Other, &no_input),
            ActionAvailability::NotImplementedYet { target: "linux" }
        );
        // Media keys need input too, not the volume backend.
        assert!(matches!(
            entry_named("playPause").availability(Os::Other, &no_input),
            ActionAvailability::NotImplementedYet { .. }
        ));
    }

    #[test]
    fn linux_expects_every_action_to_work_and_media_keys_are_trigger_only() {
        let services = Services::expected(Os::Linux);
        for entry in &CATALOG {
            assert!(
                matches!(
                    entry.availability(Os::Linux, &services),
                    ActionAvailability::Available { .. }
                ),
                "{} on Linux",
                entry.id
            );
        }
        // The catalog assigns the class, whatever the backend: media keys stay trigger-only.
        for id in ["playPause", "previousTrack", "nextTrack", "shortcut"] {
            assert_eq!(
                entry_named(id).availability(Os::Linux, &services),
                ActionAvailability::Available {
                    confirmation: ConfirmationClass::TriggeredUnverified
                },
                "{id}"
            );
        }
        assert_eq!(
            entry_named("systemMute").availability(Os::Linux, &services),
            ActionAvailability::Available {
                confirmation: ConfirmationClass::StateConfirmed
            }
        );
        assert_eq!(
            entry_named("launch").availability(Os::Linux, &services),
            ActionAvailability::Available {
                confirmation: ConfirmationClass::ExecutionConfirmed
            }
        );
    }

    #[test]
    fn on_wayland_shortcuts_are_unavailable_while_media_keys_and_the_volume_still_work() {
        let wayland = Services {
            keyboard: ActionAvailability::RuntimeUnavailable {
                reason: "Keyboard shortcuts can't be sent from Wayland yet.".into(),
            },
            ..Services::expected(Os::Linux)
        };
        assert!(matches!(
            entry_named("shortcut").availability(Os::Linux, &wayland),
            ActionAvailability::RuntimeUnavailable { .. }
        ));
        for id in [
            "playPause",
            "nextTrack",
            "systemVolume",
            "micMute",
            "appVolume",
        ] {
            assert!(
                matches!(
                    entry_named(id).availability(Os::Linux, &wayland),
                    ActionAvailability::Available { .. }
                ),
                "{id}"
            );
        }
    }

    #[test]
    fn tokens_are_unique() {
        let mut tokens: Vec<_> = ActionToken::ALL.iter().map(|t| t.token()).collect();
        tokens.sort_unstable();
        tokens.dedup();
        assert_eq!(tokens.len(), ActionToken::ALL.len());
    }
}
