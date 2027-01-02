//! Discrete desk actions (M1): what Press and Hold do, how each outcome is classified, and the
//! worker thread that runs them off the device thread.
//!
//! Classification follows docs/product.md (actions and confirmation): an observed resulting state
//! is State Confirmed, a known start with nothing lasting to observe is Execution Confirmed, a
//! dispatched input whose effect cannot be seen is Unverified (never success), and a known failure
//! is Error. Nothing falls back to another mechanism when an action cannot run (invariant 19).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use solmarin_model::desk::{ActionKind, FeedbackKind};
use solmarin_model::input::Direction;

use super::catalog::ActionToken;
use crate::action::volume::apply_step;
use crate::platform::{
    mics_muted, ActionAvailability, ActionError, AppVolumeBackend, AppVolumeError, BackendError,
    Foreground, ForegroundObserver, InputGuard, InputSynth, MediaKey, MediaObserver, MicBackend,
    MicDevice, MicMute, Shortcut, VolumeBackend,
};

/// The user's macros by id. A binding holds the same `Arc` the table does.
pub type Macros = BTreeMap<String, Arc<Macro>>;

/// A user macro, resolved: its steps run in order on the action worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    pub id: String,
    pub name: String,
    pub steps: Vec<Step>,
}

/// One step of a [`Macro`]. A `Run` step is never itself a macro (no nesting).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Run(Action),
    Delay(Duration),
}

impl Macro {
    /// The action steps, in order.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.steps.iter().filter_map(|step| match step {
            Step::Run(action) => Some(action),
            Step::Delay(_) => None,
        })
    }
}

/// One discrete action a control can be bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Media play/pause.
    PlayPause,
    /// Media previous track.
    PreviousTrack,
    /// Media next track.
    NextTrack,
    /// Toggle master mute on the default output device.
    ToggleMute,
    /// Toggle mute on every active capture device (the OS microphones, not an app's own button).
    ToggleMicMute,
    /// Send a keyboard shortcut.
    Shortcut(Shortcut),
    /// Launch an application (validated target).
    Launch(String),
    /// Toggle mute on one app's audio sessions (`app` is a lowercase foreground-style id).
    AppMute { app: String },
    /// One knob detent of an app's volume. Only the knob produces it; no slot binds it.
    AppVolumeStep { app: String, direction: Direction },
    /// A rotate test: nudge a volume one detent (up, or down when already at the top) and put it
    /// back exactly. `app` is an app's volume, `None` the system's. Only the Test button produces
    /// it; no slot binds it.
    VolumeNudge { app: Option<String> },
    /// The on-screen knob: moves a volume by `detents` steps and leaves it there. Positive is
    /// clockwise. Only the desktop window produces it; no slot binds it.
    VolumeTurn { app: Option<String>, detents: i8 },
    /// Run a user macro's steps in order.
    Macro(Arc<Macro>),
    /// Switch the screen between the views chosen under Display. The desk runs this by calling
    /// `next_mode`; it is not a macro step.
    SwitchView,
}

impl Action {
    /// The wire kind of this action: what the device is told (`Feedback.action`). A macro shows
    /// as its first action step: the wire has no macro kind (firmware rejects unknown variants).
    #[must_use]
    pub fn wire_kind(&self) -> ActionKind {
        match self {
            Action::PlayPause => ActionKind::PlayPause,
            Action::PreviousTrack => ActionKind::PreviousTrack,
            Action::NextTrack => ActionKind::NextTrack,
            Action::ToggleMute | Action::ToggleMicMute => ActionKind::Mute,
            Action::Shortcut(_) => ActionKind::Shortcut,
            Action::Launch(_) => ActionKind::Launch,
            Action::AppMute { .. } => ActionKind::Mute,
            Action::AppVolumeStep { .. }
            | Action::VolumeNudge { .. }
            | Action::VolumeTurn { .. } => ActionKind::Volume,
            Action::Macro(m) => m
                .actions()
                .next()
                .map_or(ActionKind::Shortcut, Action::wire_kind),
            // Not sent as device action feedback: the desk changes the view itself.
            Action::SwitchView => ActionKind::Launch,
        }
    }
}

impl Action {
    /// The desktop-only identity of this action (`lastAction`, the activity log).
    #[must_use]
    pub const fn token(&self) -> ActionToken {
        match self {
            Action::PlayPause => ActionToken::PlayPause,
            Action::PreviousTrack => ActionToken::PreviousTrack,
            Action::NextTrack => ActionToken::NextTrack,
            Action::ToggleMute => ActionToken::Mute,
            Action::ToggleMicMute => ActionToken::MicMute,
            Action::Shortcut(_) => ActionToken::Shortcut,
            Action::Launch(_) => ActionToken::Launch,
            Action::AppMute { .. } => ActionToken::AppMute,
            Action::AppVolumeStep { .. }
            | Action::VolumeNudge { app: Some(_) }
            | Action::VolumeTurn { app: Some(_), .. } => ActionToken::AppVolume,
            Action::VolumeNudge { app: None } | Action::VolumeTurn { app: None, .. } => {
                ActionToken::Volume
            }
            Action::Macro(_) => ActionToken::Macro,
            Action::SwitchView => ActionToken::SwitchView,
        }
    }

    /// A system action (volume, media keys, mute) still runs in a protected context; shortcuts
    /// and launches are suspended there (docs/product.md, permissions and protected contexts).
    /// Spelled out so a new action must choose.
    #[must_use]
    pub const fn is_system(&self) -> bool {
        match self {
            Action::PlayPause
            | Action::PreviousTrack
            | Action::NextTrack
            | Action::ToggleMute
            | Action::ToggleMicMute
            | Action::AppMute { .. }
            | Action::AppVolumeStep { .. }
            | Action::VolumeNudge { .. }
            | Action::VolumeTurn { .. }
            | Action::SwitchView => true,
            Action::Shortcut(_) | Action::Launch(_) | Action::Macro(_) => false,
        }
    }

    /// Whether running this makes Solmarin press keys, which macOS allows only with the
    /// Accessibility permission. Media keys do not: macOS sends them through the player directly
    /// (the key event is only a fallback), and volume, mute and launching never press keys.
    #[must_use]
    pub fn needs_key_events(&self) -> bool {
        match self {
            Action::Shortcut(_) => true,
            Action::Macro(m) => m.actions().any(Action::needs_key_events),
            Action::PlayPause
            | Action::PreviousTrack
            | Action::NextTrack
            | Action::ToggleMute
            | Action::ToggleMicMute
            | Action::Launch(_)
            | Action::AppMute { .. }
            | Action::AppVolumeStep { .. }
            | Action::VolumeNudge { .. }
            | Action::VolumeTurn { .. }
            | Action::SwitchView => false,
        }
    }

    /// What the device legend calls this action: short, in the user's terms.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Action::PlayPause => "Play/Pause".into(),
            Action::PreviousTrack => "Previous".into(),
            Action::NextTrack => "Next".into(),
            Action::ToggleMute | Action::AppMute { .. } => "Mute".into(),
            Action::ToggleMicMute => "Mic".into(),
            Action::SwitchView => "View".into(),
            Action::AppVolumeStep { .. }
            | Action::VolumeNudge { .. }
            | Action::VolumeTurn { .. } => "Volume".into(),
            Action::Macro(m) => m.name.clone(),
            Action::Shortcut(shortcut) => shortcut.to_string(),
            // An app name, not a path.
            Action::Launch(target) => std::path::Path::new(target)
                .file_stem()
                .map_or_else(|| target.clone(), |s| s.to_string_lossy().into_owned()),
        }
    }
}

/// One bindable gesture: what it runs and, optionally, what the device calls it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Slot {
    /// `None` = unbound: no label, no action.
    pub action: Option<Action>,
    /// What the device calls it when the action's own label says too little ("Reload", not
    /// `Ctrl+R`). `None` = the action's label.
    pub label: Option<String>,
}

impl Slot {
    #[must_use]
    pub const fn bound(action: Action) -> Self {
        Self {
            action: Some(action),
            label: None,
        }
    }

    #[must_use]
    pub fn named(action: Action, label: &str) -> Self {
        Self {
            action: Some(action),
            label: Some(label.to_string()),
        }
    }

    /// What the device legend shows for this slot (empty = unbound).
    #[must_use]
    pub fn device_label(&self) -> String {
        self.action.as_ref().map_or_else(String::new, |action| {
            self.label.clone().unwrap_or_else(|| action.label())
        })
    }
}

/// A contextual button's Press and Hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ButtonSlots {
    pub press: Slot,
    pub hold: Slot,
}

/// What the push switch and the contextual buttons do in one profile (`profile.rs` owns the knob).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings {
    pub press: Slot,
    pub hold: Slot,
    /// Knob double press. Unbound does nothing.
    pub double_press: Slot,
    /// The three contextual buttons, left to right. The middle one's Hold defaults to mic mute.
    pub buttons: [ButtonSlots; 3],
}

impl Default for Bindings {
    fn default() -> Self {
        let mut buttons =
            [Action::PreviousTrack, Action::PlayPause, Action::NextTrack].map(|action| {
                ButtonSlots {
                    press: Slot::bound(action),
                    hold: Slot::default(),
                }
            });
        // The ring keeps the words it has always shown. The action's own label is only "Mic".
        buttons[1].hold = Slot::named(Action::ToggleMicMute, "Mic mute");
        Self {
            press: Slot::bound(Action::ToggleMute),
            hold: Slot::default(),
            double_press: Slot::bound(Action::SwitchView),
            // A media row: the most common use, and every result is honest (Unverified).
            buttons,
        }
    }
}

impl Bindings {
    /// Whether any bound action presses keys (see [`Action::needs_key_events`]).
    #[must_use]
    pub fn needs_key_events(&self) -> bool {
        [&self.press, &self.hold, &self.double_press]
            .into_iter()
            .chain(self.buttons.iter().flat_map(|b| [&b.press, &b.hold]))
            .any(|slot| slot.action.as_ref().is_some_and(Action::needs_key_events))
    }
}

/// How one executed action ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub kind: FeedbackKind,
    /// The OS needs a permission before this can work (macOS Accessibility).
    pub permission_required: bool,
}

impl Outcome {
    /// A known failure with no further detail.
    #[must_use]
    pub const fn error() -> Self {
        Self::of(FeedbackKind::Error)
    }

    const fn of(kind: FeedbackKind) -> Self {
        Self {
            kind,
            permission_required: false,
        }
    }

    fn from_error(error: &ActionError) -> Self {
        Self {
            kind: if matches!(error, ActionError::Uncertain) {
                FeedbackKind::Unverified
            } else {
                FeedbackKind::Error
            },
            permission_required: matches!(error, ActionError::PermissionRequired),
        }
    }
}

/// The OS services actions run against.
pub struct Platform {
    pub volume: Arc<dyn VolumeBackend>,
    pub app_volume: Arc<dyn AppVolumeBackend>,
    pub mic: Arc<dyn MicBackend>,
    pub synth: Arc<dyn InputSynth>,
    pub media: Arc<dyn MediaObserver>,
    /// Where keys would land: a macro checks it before each shortcut or launch step.
    pub foreground: Arc<dyn ForegroundObserver>,
    pub launch: fn(&str) -> Result<(), ActionError>,
}

/// Runs `action` and classifies what is known about its outcome. Call it on the action worker,
/// never the device thread (a launch can take a moment).
pub fn execute(action: &Action, platform: &Platform) -> Outcome {
    let current: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    execute_while(
        action,
        platform,
        &current,
        None,
        &platform.foreground.foreground(),
    )
}

pub enum BobberOutcome {
    Ready(solmarin_protocol::bobber::displays::ControlStatus),
    WaitForLock,
    WaitForMedia(Option<solmarin_model::desk::MediaStatus>, Instant),
}

/// Runs a display control under the same session guard and input rules as other desk actions.
pub fn execute_bobber(
    kind: solmarin_protocol::bobber::displays::ControlKind,
    platform: &Platform,
    current: Arc<dyn Fn() -> bool + Send + Sync>,
) -> BobberOutcome {
    use solmarin_protocol::bobber::displays::{ControlKind, ControlStatus};
    if !current() {
        return BobberOutcome::Ready(ControlStatus::Unconfirmed);
    }
    let action = match kind {
        ControlKind::PlayPause => Action::PlayPause,
        ControlKind::Microphone => Action::ToggleMicMute,
        ControlKind::Lock => {
            return match crate::platform::bobber::request_lock(current.as_ref()) {
                Some(true) => BobberOutcome::WaitForLock,
                Some(false) => BobberOutcome::Ready(ControlStatus::Unconfirmed),
                None => BobberOutcome::Ready(ControlStatus::Unavailable),
            }
        }
    };
    let before = if kind == ControlKind::PlayPause {
        platform.media.status()
    } else {
        None
    };
    let outcome = execute_while(
        &action,
        platform,
        &current,
        None,
        &platform.foreground.foreground(),
    );
    let status = match (kind, outcome.kind) {
        (ControlKind::PlayPause, FeedbackKind::Triggered) => {
            return BobberOutcome::WaitForMedia(before, Instant::now());
        }
        (ControlKind::Microphone, FeedbackKind::StateConfirmed) => {
            match platform
                .mic
                .devices()
                .ok()
                .and_then(|devices| mics_muted(&devices))
            {
                Some(true) => ControlStatus::MicrophoneMuted,
                Some(false) => ControlStatus::MicrophoneOn,
                None => ControlStatus::Unconfirmed,
            }
        }
        _ => ControlStatus::Unconfirmed,
    };
    BobberOutcome::Ready(status)
}

/// Carries the session and original target through worker and main-thread queueing.
fn execute_while(
    action: &Action,
    platform: &Platform,
    current: &Arc<dyn Fn() -> bool + Send + Sync>,
    deadline: Option<Instant>,
    start: &Foreground,
) -> Outcome {
    if !current() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        return Outcome::error();
    }
    let input_guard = |targeted: bool| {
        let current = Arc::clone(current);
        let foreground = Arc::clone(&platform.foreground);
        let start = start.clone();
        InputGuard {
            deadline,
            current: Arc::new(move || {
                (!targeted || same_place(&start, &foreground.foreground())) && current()
            }),
        }
    };
    match action {
        Action::Macro(m) => execute_macro(m, platform, current, start),
        // A media key's effect cannot be tied to this press: the observer's state may be stale
        // or changed by something else, so a matching state is never proof. Always Triggered (the
        // quiet Unverified: named so in words, never success); the media indicator and view show the playback the OS actually reports.
        Action::PlayPause | Action::PreviousTrack | Action::NextTrack => {
            let key = match action {
                Action::PreviousTrack => MediaKey::Previous,
                Action::NextTrack => MediaKey::Next,
                _ => MediaKey::PlayPause,
            };
            match platform.synth.send_media_key(key, input_guard(false)) {
                Ok(()) => Outcome::of(FeedbackKind::Triggered),
                Err(error) => Outcome::from_error(&error),
            }
        }
        Action::ToggleMute => {
            let Ok(muted) = platform.volume.read_mute() else {
                return Outcome::of(FeedbackKind::Error);
            };
            match platform.volume.set_mute(!muted) {
                Ok(observed) if observed != muted => Outcome::of(FeedbackKind::StateConfirmed),
                // The OS reports the old state after the write: known not to have happened.
                Ok(_) => Outcome::of(FeedbackKind::Error),
                Err(BackendError::ReadBackUnavailable) => Outcome::of(FeedbackKind::Unverified),
                Err(_) => Outcome::of(FeedbackKind::Error),
            }
        }
        // A press's freshness deadline only says when it must have started; what ends a
        // request while the devices are read is in `current`.
        Action::ToggleMicMute => toggle_mic_mute(
            platform.mic.as_ref(),
            InputGuard {
                deadline: None,
                current: Arc::clone(current),
            },
        ),
        // The desk applies this by calling `next_mode` and does not enqueue it. The resulting
        // view is the app's own state, so the outcome is confirmed.
        Action::SwitchView => Outcome::of(FeedbackKind::StateConfirmed),
        Action::AppMute { app } => {
            // Never falls back to the system mute (invariant 19).
            if !matches!(
                platform.app_volume.availability(),
                ActionAvailability::Available { .. }
            ) {
                return Outcome::error();
            }
            let Ok(muted) = platform.app_volume.read_mute(app) else {
                return Outcome::error();
            };
            match platform.app_volume.set_mute(app, !muted) {
                Ok(observed) if observed != muted => Outcome::of(FeedbackKind::StateConfirmed),
                Ok(_) => Outcome::error(),
                Err(AppVolumeError::ReadBackUnavailable) => Outcome::of(FeedbackKind::Unverified),
                Err(_) => Outcome::error(),
            }
        }
        Action::AppVolumeStep { app, direction } => {
            if !matches!(
                platform.app_volume.availability(),
                ActionAvailability::Available { .. }
            ) {
                return Outcome::error();
            }
            let Ok(current) = platform.app_volume.read(app) else {
                return Outcome::error();
            };
            let (next, at_boundary) = apply_step(current, *direction);
            if at_boundary {
                // Nothing to write; the read just observed the state the detent asked for.
                return Outcome::of(FeedbackKind::StateConfirmed);
            }
            match platform.app_volume.set(app, next) {
                Ok(observed) if observed == next => Outcome::of(FeedbackKind::StateConfirmed),
                // The OS reports another value than the one written: not the state asked for.
                Ok(_) => Outcome::error(),
                Err(AppVolumeError::ReadBackUnavailable) => Outcome::of(FeedbackKind::Unverified),
                Err(_) => Outcome::error(),
            }
        }
        Action::VolumeNudge { app } => nudge_volume(platform, app.as_deref()),
        Action::VolumeTurn { app, detents } => turn_volume(platform, app.as_deref(), *detents),
        Action::Shortcut(shortcut) => {
            match platform.synth.send_shortcut(shortcut, input_guard(true)) {
                Ok(()) => Outcome::of(FeedbackKind::Triggered),
                Err(error) => Outcome::from_error(&error),
            }
        }
        Action::Launch(target) => match (platform.launch)(target) {
            Ok(()) => Outcome::of(FeedbackKind::ExecutionConfirmed),
            Err(error) => Outcome::from_error(&error),
        },
    }
}

/// How a mic mute request ended, from what the OS read back for each device (ADR-0011). Muting
/// is State Confirmed only when every device reads muted: one that stays live, or has no mute to
/// set while capturing or not known to be idle, is a known failure (the panel names it); one with
/// no mute that is observed idle is fine, but muting only such devices muted nothing, so it is an
/// Error; one that cannot be read back is Unverified. Unmuting is confirmed when every device reads live; a device with no mute cannot have been
/// muted, so it does not count against it.
fn mic_outcome(target_muted: bool, devices: &[MicDevice]) -> FeedbackKind {
    if devices.is_empty() {
        return FeedbackKind::Error;
    }
    let failed = |d: &MicDevice| {
        if target_muted {
            d.mute == MicMute::Live || (d.mute == MicMute::Unsettable && d.capturing != Some(false))
        } else {
            d.mute == MicMute::Muted
        }
    };
    // Only unmutable idle devices: nothing was muted, whatever they are doing now.
    let nothing_muted = target_muted && devices.iter().all(|d| d.mute == MicMute::Unsettable);
    if devices.iter().any(failed) || nothing_muted {
        FeedbackKind::Error
    } else if devices.iter().any(|d| d.mute == MicMute::Unreadable) {
        FeedbackKind::Unverified
    } else {
        FeedbackKind::StateConfirmed
    }
}

/// Toggles every microphone: mutes all unless they are all muted already, then unmutes all.
fn toggle_mic_mute(mic: &dyn MicBackend, guard: InputGuard) -> Outcome {
    if !matches!(mic.availability(), ActionAvailability::Available { .. }) {
        return Outcome::error();
    }
    let Ok(before) = mic.devices() else {
        return Outcome::error();
    };
    let target_muted = mics_muted(&before) != Some(true);
    match mic.set_mute(target_muted, guard) {
        Ok(after) => Outcome::of(mic_outcome(target_muted, &after)),
        Err(BackendError::ReadBackUnavailable) => Outcome::of(FeedbackKind::Unverified),
        Err(_) => Outcome::error(),
    }
}

/// Reads one app's volume, or the system volume for `None`. `None` when it cannot be controlled or
/// read right now.
fn read_volume(platform: &Platform, app: Option<&str>) -> Option<u8> {
    let available = match app {
        Some(_) => platform.app_volume.availability(),
        None => platform.volume.availability(),
    };
    if !matches!(available, ActionAvailability::Available { .. }) {
        return None;
    }
    match app {
        Some(app) => platform.app_volume.read(app).ok(),
        None => platform.volume.read().ok(),
    }
}

/// Writes one app's volume, or the system volume for `None`, and returns what the OS read back.
/// `Err(true)`: the write landed but its read-back could not be observed.
fn write_volume(platform: &Platform, app: Option<&str>, percent: u8) -> Result<u8, bool> {
    match app {
        Some(app) => platform
            .app_volume
            .set(app, percent)
            .map_err(|error| error == AppVolumeError::ReadBackUnavailable),
        None => platform
            .volume
            .set(percent)
            .map_err(|error| matches!(error, BackendError::ReadBackUnavailable)),
    }
}

/// A rotate test: one detent clockwise, then back to exactly where the volume was, so the net
/// change is zero. At the top, where a clockwise detent would be absorbed, it goes down first.
/// `app` is one app's volume, `None` the system volume. The outcome is the restore's read-back.
fn nudge_volume(platform: &Platform, app: Option<&str>) -> Outcome {
    let Some(current) = read_volume(platform, app) else {
        return Outcome::error();
    };
    let (up, absorbed) = apply_step(current, Direction::Cw);
    let first = if absorbed {
        apply_step(current, Direction::Ccw).0
    } else {
        up
    };
    let mut known = true;
    match write_volume(platform, app, first) {
        Ok(_) => {}
        Err(true) => known = false,
        Err(false) => return Outcome::error(),
    }
    match write_volume(platform, app, current) {
        Ok(observed) if observed == current && known => Outcome::of(FeedbackKind::StateConfirmed),
        Ok(observed) if observed == current => Outcome::of(FeedbackKind::Unverified),
        Ok(_) | Err(false) => Outcome::error(),
        Err(true) => Outcome::of(FeedbackKind::Unverified),
    }
}

/// The on-screen knob: `detents` steps from where the volume is now, clamped like the real knob.
/// At the end of the range there is nothing to write, and the read already observed the result.
fn turn_volume(platform: &Platform, app: Option<&str>, detents: i8) -> Outcome {
    let Some(current) = read_volume(platform, app) else {
        return Outcome::error();
    };
    let direction = if detents >= 0 {
        Direction::Cw
    } else {
        Direction::Ccw
    };
    let next =
        (0..detents.unsigned_abs()).fold(current, |percent, _| apply_step(percent, direction).0);
    if next == current {
        return Outcome::of(FeedbackKind::StateConfirmed);
    }
    match write_volume(platform, app, next) {
        Ok(observed) if observed == next => Outcome::of(FeedbackKind::StateConfirmed),
        Ok(_) | Err(false) => Outcome::error(),
        Err(true) => Outcome::of(FeedbackKind::Unverified),
    }
}

/// How well an outcome is known; a macro is as known as its least-known step.
const fn rank(kind: FeedbackKind) -> u8 {
    match kind {
        FeedbackKind::Error => 0,
        FeedbackKind::Unverified | FeedbackKind::Processing => 1,
        // A trigger-only outcome is better known than a state that could not be read back: the
        // user relies on the latter, so a macro keeps the amber one.
        FeedbackKind::Triggered => 2,
        FeedbackKind::ExecutionConfirmed => 3,
        FeedbackKind::StateConfirmed => 4,
    }
}

/// How long a Delay waits between looking at `current`, so a cancel is seen promptly.
const DELAY_SLICE: Duration = Duration::from_millis(10);

/// Waits `total`; `false` if `current` went false while waiting.
fn pause(total: Duration, current: &dyn Fn() -> bool) -> bool {
    let end = Instant::now() + total;
    loop {
        if !current() {
            return false;
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(DELAY_SLICE));
    }
}

/// Whether `now` is still the app the macro started in (Unknown stays Unknown; Protected or any
/// other app is a different place).
fn same_place(start: &Foreground, now: &Foreground) -> bool {
    match (start, now) {
        (Foreground::App { id: a, .. }, Foreground::App { id: b, .. }) => a == b,
        (Foreground::Unknown, Foreground::Unknown) => true,
        _ => false,
    }
}

/// Runs a macro's steps in order and keeps the least-confirmed outcome (Error < Unverified <
/// Triggered < Started < Confirmed). Error or unfinished native input stops it; no rollback.
///
/// It also stops, as an Error, when `current` goes false between steps (the session ended), and
/// before a shortcut or launch step when the foreground became Protected or is no longer the app
/// the macro started in (invariants 9 and 12): no key or launch lands somewhere the user did not
/// press. System actions do not depend on the foreground target.
fn execute_macro(
    m: &Macro,
    platform: &Platform,
    current: &Arc<dyn Fn() -> bool + Send + Sync>,
    start: &Foreground,
) -> Outcome {
    let mut least: Option<Outcome> = None;
    for (index, step) in m.steps.iter().enumerate() {
        if index > 0 && !current() {
            return Outcome::error();
        }
        let outcome = match step {
            Step::Delay(wait) => {
                if !pause(*wait, current.as_ref()) {
                    return Outcome::error();
                }
                continue;
            }
            // Nesting and view switches are refused when a macro is resolved; refuse them here too.
            // A view switch runs on the desk, which this worker cannot reach.
            Step::Run(Action::Macro(_) | Action::SwitchView) => Outcome::error(),
            Step::Run(action) => {
                let injects = matches!(action, Action::Shortcut(_) | Action::Launch(_));
                if injects && !same_place(start, &platform.foreground.foreground()) {
                    return Outcome::error();
                }
                let outcome = execute_while(action, platform, current, None, start);
                if outcome.kind == FeedbackKind::Unverified
                    && matches!(
                        action,
                        Action::Shortcut(_)
                            | Action::PlayPause
                            | Action::PreviousTrack
                            | Action::NextTrack
                    )
                {
                    // Unfinished input must not overlap the next macro step.
                    return outcome;
                }
                outcome
            }
        };
        if outcome.kind == FeedbackKind::Error {
            return outcome;
        }
        if least.is_none_or(|l| rank(outcome.kind) < rank(l.kind)) {
            least = Some(outcome);
        }
    }
    least.unwrap_or_else(Outcome::error)
}

/// A finished action, as reported by the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub id: u64,
    pub action: ActionToken,
    pub outcome: Outcome,
}

/// One invocation owns this bounded completion channel; dropping it cancels the wait.
pub type TestReply = tauri::async_runtime::Sender<Outcome>;

/// One queued action, its admission context and optional UI completion reply.
type Request = (
    u64,
    u64,
    Option<Instant>,
    Foreground,
    Action,
    Option<TestReply>,
);

/// Runs actions one at a time on a `solmarin-actions` thread, so a slow action never stalls the
/// device link. Dropping it stops the thread after the action in progress.
///
/// The queue is single, so a slow launch delays everything behind it. A request carrying a
/// deadline that has passed by the time it is dequeued is skipped, never run late (issue #26).
pub struct ActionWorker {
    requests: Option<Sender<Request>>,
    finished: Receiver<Finished>,
    /// Ids of requests skipped because their deadline passed while they waited.
    expired: Receiver<u64>,
    /// Requests stamped with an older epoch are skipped, not run.
    epoch: Arc<AtomicU64>,
    foreground: Arc<dyn ForegroundObserver>,
    thread: Option<JoinHandle<()>>,
}

impl ActionWorker {
    #[must_use]
    pub fn spawn(platform: Platform) -> Self {
        let (request_tx, request_rx) = mpsc::channel::<Request>();
        let (finished_tx, finished_rx) = mpsc::channel();
        let (expired_tx, expired_rx) = mpsc::channel();
        let epoch = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&epoch);
        let foreground = Arc::clone(&platform.foreground);
        let thread = std::thread::Builder::new()
            .name("solmarin-actions".to_string())
            .spawn(move || {
                while let Ok((id, stamped, deadline, start, action, reply)) = request_rx.recv() {
                    if stamped != current.load(Ordering::SeqCst) {
                        continue;
                    }
                    if deadline.is_some_and(|deadline| Instant::now() > deadline) {
                        if expired_tx.send(id).is_err() {
                            break;
                        }
                        continue;
                    }
                    let epoch = Arc::clone(&current);
                    let active: Arc<dyn Fn() -> bool + Send + Sync> =
                        Arc::new(move || stamped == epoch.load(Ordering::SeqCst));
                    let outcome = execute_while(&action, &platform, &active, deadline, &start);
                    if let Some(reply) = reply {
                        let _ = reply.try_send(outcome);
                    }
                    let finished = Finished {
                        id,
                        action: action.token(),
                        outcome,
                    };
                    if finished_tx.send(finished).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self {
            requests: Some(request_tx),
            finished: finished_rx,
            expired: expired_rx,
            epoch,
            foreground,
            thread,
        }
    }

    /// Queues `action` under `id`. Returns `false` if the worker is gone.
    pub fn request(&self, id: u64, action: Action) -> bool {
        self.request_by(id, action, None)
    }

    /// Like [`Self::request`], but the action is skipped (see [`Self::try_expired`]) if it has
    /// not started by `deadline`.
    pub fn request_by(&self, id: u64, action: Action, deadline: Option<Instant>) -> bool {
        self.queue(id, action, deadline, None)
    }

    /// A UI test owns its reply independently of the global last action and feedback ladder.
    pub fn request_test(&self, id: u64, action: Action, reply: TestReply) -> bool {
        self.queue(id, action, None, Some(reply))
    }

    fn queue(
        &self,
        id: u64,
        action: Action,
        deadline: Option<Instant>,
        reply: Option<TestReply>,
    ) -> bool {
        let epoch = self.epoch.load(Ordering::SeqCst);
        self.requests.as_ref().is_some_and(|tx| {
            tx.send((
                id,
                epoch,
                deadline,
                self.foreground.foreground(),
                action,
                reply,
            ))
            .is_ok()
        })
    }

    /// Every request queued so far is skipped instead of run.
    pub fn cancel_pending(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// The id of one request skipped for waiting past its deadline, if any. Never blocks.
    #[must_use]
    pub fn try_expired(&self) -> Option<u64> {
        self.expired.try_recv().ok()
    }

    /// One finished action, if any. Never blocks.
    #[must_use]
    pub fn try_finished(&self) -> Option<Finished> {
        self.finished.try_recv().ok()
    }
}

impl Drop for ActionWorker {
    fn drop(&mut self) {
        self.cancel_pending();
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{
        ActionAvailability, FakeAppVolumeBackend, FakeForeground, FakeInputSynth,
        FakeMediaObserver, FakeMicBackend, FakeMicQuirk, FakeVolumeBackend,
    };
    use solmarin_model::desk::MediaStatus;
    use std::sync::atomic::AtomicBool;

    fn platform(
        synth: Result<(), ActionError>,
        media: Option<MediaStatus>,
        volume: FakeVolumeBackend,
    ) -> (Platform, Arc<FakeMediaObserver>) {
        let observer = Arc::new(FakeMediaObserver::default());
        *observer.status.lock().unwrap() = media;
        (
            Platform {
                volume: Arc::new(volume),
                app_volume: Arc::new(FakeAppVolumeBackend::new().with_session("spotify.exe", 50)),
                mic: Arc::new(
                    FakeMicBackend::new()
                        .with_device("Built-in", FakeMicQuirk::Works)
                        .with_device("USB headset", FakeMicQuirk::Works),
                ),
                synth: Arc::new(FakeInputSynth::new(synth)),
                media: observer.clone(),
                foreground: Arc::new(FakeForeground::default()),
                launch: |target| {
                    if target == "Missing" {
                        Err(ActionError::Failed("application not found".into()))
                    } else {
                        Ok(())
                    }
                },
            },
            observer,
        )
    }

    fn kind(action: &Action, p: &Platform) -> FeedbackKind {
        execute(action, p).kind
    }

    #[test]
    fn mute_is_state_confirmed_only_when_the_os_reports_the_new_state() {
        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::new(50));
        assert_eq!(kind(&Action::ToggleMute, &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.volume.read_mute(), Ok(true));
        assert_eq!(kind(&Action::ToggleMute, &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.volume.read_mute(), Ok(false));

        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::unreadable_after_write(50));
        assert_eq!(kind(&Action::ToggleMute, &p), FeedbackKind::Unverified);

        let unavailable = FakeVolumeBackend::with_availability(ActionAvailability::Unknown);
        let (p, _) = platform(Ok(()), None, unavailable);
        assert_eq!(kind(&Action::ToggleMute, &p), FeedbackKind::Error);
    }

    fn mic_platform(mic: FakeMicBackend) -> Platform {
        Platform {
            mic: Arc::new(mic),
            ..platform(Ok(()), None, FakeVolumeBackend::new(50)).0
        }
    }

    fn mics(p: &Platform) -> Vec<MicMute> {
        p.mic.devices().unwrap().iter().map(|d| d.mute).collect()
    }

    #[test]
    fn mic_mute_mutes_every_device_and_is_confirmed_only_when_all_read_muted() {
        let p = platform(Ok(()), None, FakeVolumeBackend::new(50)).0;
        assert_eq!(
            kind(&Action::ToggleMicMute, &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(mics(&p), [MicMute::Muted, MicMute::Muted]);
        assert_eq!(
            kind(&Action::ToggleMicMute, &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(mics(&p), [MicMute::Live, MicMute::Live]);
        // It never touches the system output mute.
        assert_eq!(p.volume.read_mute(), Ok(false));
    }

    #[test]
    fn a_partly_muted_set_is_muted_fully_never_unmuted() {
        // The user unmutes one in the OS: the next press mutes it again.
        let fake = FakeMicBackend::new().with_device("A", FakeMicQuirk::Works);
        fake.set_mute(true, InputGuard::always()).unwrap();
        fake.external_mute("A", false);
        fake.add_device("B", FakeMicQuirk::Works);
        let p = mic_platform(fake);
        assert_eq!(
            kind(&Action::ToggleMicMute, &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(mics(&p), [MicMute::Muted, MicMute::Muted]);
    }

    #[test]
    fn a_device_that_stays_live_or_cannot_mute_is_an_error_never_confirmed() {
        for quirk in [FakeMicQuirk::StaysLive, FakeMicQuirk::Unsettable] {
            let p = mic_platform(
                FakeMicBackend::new()
                    .with_device("Built-in", FakeMicQuirk::Works)
                    .with_device("Stubborn", quirk),
            );
            assert_eq!(
                kind(&Action::ToggleMicMute, &p),
                FeedbackKind::Error,
                "{quirk:?}"
            );
        }
    }

    #[test]
    fn incomplete_mic_coverage_never_confirms_a_mute_action() {
        for (mute, target, expected) in [
            (MicMute::Muted, true, FeedbackKind::Unverified),
            (MicMute::Live, false, FeedbackKind::Unverified),
            (MicMute::Live, true, FeedbackKind::Error),
            (MicMute::Muted, false, FeedbackKind::Error),
        ] {
            let devices = [mute, MicMute::Unreadable].map(|mute| MicDevice {
                name: "mic or unresolved coverage".into(),
                mute,
                capturing: None,
            });
            assert_ne!(mics_muted(&devices), Some(true));
            assert_eq!(mic_outcome(target, &devices), expected);
        }
    }

    #[test]
    fn an_unmutable_device_counts_as_muted_only_while_observed_idle() {
        let dev = |mute, capturing| MicDevice {
            name: "d".into(),
            mute,
            capturing,
        };
        let muted = || dev(MicMute::Muted, None);
        let idle = || dev(MicMute::Unsettable, Some(false));
        let busy = || dev(MicMute::Unsettable, Some(true));
        let unknown = || dev(MicMute::Unsettable, None);
        // (devices, mics_muted, muting outcome)
        let cases = [
            (
                vec![muted(), idle()],
                Some(true),
                FeedbackKind::StateConfirmed,
            ),
            (vec![muted(), busy()], Some(false), FeedbackKind::Error),
            (vec![muted(), unknown()], Some(false), FeedbackKind::Error),
            // None actually muted: never muted, and the press did nothing.
            (vec![idle()], Some(false), FeedbackKind::Error),
            (vec![idle(), idle()], Some(false), FeedbackKind::Error),
            (
                vec![muted(), dev(MicMute::Unreadable, None), idle()],
                None,
                FeedbackKind::Unverified,
            ),
            (
                vec![dev(MicMute::Live, None), idle()],
                Some(false),
                FeedbackKind::Error,
            ),
        ];
        for (devices, expected, outcome) in cases {
            assert_eq!(mics_muted(&devices), expected, "{devices:?}");
            assert_eq!(mic_outcome(true, &devices), outcome, "{devices:?}");
        }
        // Unmuting is confirmed with an unmutable device present, whatever it does.
        let unmuted = [dev(MicMute::Live, None), busy()];
        assert_eq!(mic_outcome(false, &unmuted), FeedbackKind::StateConfirmed);
    }

    #[test]
    fn the_fake_unmutable_quirks_press_to_confirmed_or_error() {
        let press = |quirk| {
            let p = mic_platform(
                FakeMicBackend::new()
                    .with_device("Built-in", FakeMicQuirk::Works)
                    .with_device("Phone", quirk),
            );
            kind(&Action::ToggleMicMute, &p)
        };
        assert_eq!(
            press(FakeMicQuirk::UnsettableIdle),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(
            press(FakeMicQuirk::UnsettableCapturing),
            FeedbackKind::Error
        );
        assert_eq!(press(FakeMicQuirk::Unsettable), FeedbackKind::Error);
    }

    #[test]
    fn a_device_that_cannot_be_read_back_is_unverified() {
        let p = mic_platform(
            FakeMicBackend::new()
                .with_device("Built-in", FakeMicQuirk::Works)
                .with_device("Odd", FakeMicQuirk::Unreadable),
        );
        assert_eq!(kind(&Action::ToggleMicMute, &p), FeedbackKind::Unverified);
        // A live device outranks an unreadable one: still a known failure.
        let p = mic_platform(
            FakeMicBackend::new()
                .with_device("Odd", FakeMicQuirk::Unreadable)
                .with_device("Stubborn", FakeMicQuirk::StaysLive),
        );
        assert_eq!(kind(&Action::ToggleMicMute, &p), FeedbackKind::Error);
    }

    #[test]
    fn mic_mute_with_no_microphone_or_no_backend_is_an_error() {
        assert_eq!(
            kind(&Action::ToggleMicMute, &mic_platform(FakeMicBackend::new())),
            FeedbackKind::Error
        );
        let off = FakeMicBackend::with_availability(ActionAvailability::Unknown);
        assert_eq!(
            kind(&Action::ToggleMicMute, &mic_platform(off)),
            FeedbackKind::Error
        );
    }

    #[test]
    fn a_device_that_arrives_while_muted_is_muted_too_or_reads_live() {
        let fake = Arc::new(FakeMicBackend::new().with_device("Built-in", FakeMicQuirk::Works));
        fake.set_mute(true, InputGuard::always()).unwrap();
        fake.add_device("USB", FakeMicQuirk::Works);
        fake.add_device("Stubborn", FakeMicQuirk::StaysLive);
        let devices = fake.devices().unwrap();
        assert_eq!(devices[1].mute, MicMute::Muted);
        assert_eq!(devices[2].mute, MicMute::Live);
        assert_eq!(mics_muted(&devices), Some(false), "live, not muted");
    }

    /// Microphones that take so long to list that the request is over by then.
    struct SlowMic {
        inner: FakeMicBackend,
        over: Arc<AtomicBool>,
    }

    impl MicBackend for SlowMic {
        fn availability(&self) -> ActionAvailability {
            self.inner.availability()
        }
        fn devices(&self) -> Result<Vec<MicDevice>, BackendError> {
            self.over.store(true, Ordering::SeqCst);
            self.inner.devices()
        }
        fn set_mute(&self, muted: bool, guard: InputGuard) -> Result<Vec<MicDevice>, BackendError> {
            self.inner.set_mute(muted, guard)
        }
        fn in_use(&self) -> Option<bool> {
            self.inner.in_use()
        }
    }

    #[test]
    fn a_bobber_request_that_ends_while_the_microphones_are_read_writes_nothing() {
        use solmarin_protocol::bobber::displays::{ControlKind, ControlStatus};
        let over = Arc::new(AtomicBool::new(false));
        let mic = Arc::new(SlowMic {
            inner: FakeMicBackend::new().with_device("Built-in", FakeMicQuirk::Works),
            over: Arc::clone(&over),
        });
        let p = Platform {
            mic: mic.clone(),
            ..platform(Ok(()), None, FakeVolumeBackend::new(50)).0
        };
        let current = Arc::new(move || !over.load(Ordering::SeqCst));
        assert!(matches!(
            execute_bobber(ControlKind::Microphone, &p, current),
            BobberOutcome::Ready(ControlStatus::Unconfirmed)
        ));
        assert_eq!(mic.inner.devices().unwrap()[0].mute, MicMute::Live);
    }

    #[test]
    fn the_guard_is_asked_again_before_each_microphone() {
        let fake = FakeMicBackend::new()
            .with_device("A", FakeMicQuirk::Works)
            .with_device("B", FakeMicQuirk::Works);
        let asked = AtomicBool::new(false);
        let guard = InputGuard {
            current: Arc::new(move || !asked.swap(true, Ordering::SeqCst)),
            ..InputGuard::always()
        };
        assert!(fake.set_mute(true, guard).is_err());
        // It did not finish, so no standing mute is left behind either.
        fake.add_device("C", FakeMicQuirk::Works);
        let devices = fake.devices().unwrap();
        assert_eq!(
            devices.iter().map(|d| d.mute).collect::<Vec<_>>(),
            [MicMute::Muted, MicMute::Live, MicMute::Live]
        );
    }

    #[test]
    fn previous_and_next_send_their_media_key_and_stay_triggered() {
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let p = Platform {
            synth: synth.clone(),
            ..platform(Ok(()), None, FakeVolumeBackend::new(0)).0
        };
        assert_eq!(kind(&Action::PreviousTrack, &p), FeedbackKind::Triggered);
        assert_eq!(kind(&Action::NextTrack, &p), FeedbackKind::Triggered);
        assert_eq!(
            *synth.sent.lock().unwrap(),
            ["media-previous", "media-next"]
        );
    }

    #[test]
    fn play_pause_is_never_more_than_triggered() {
        for media in [
            None,
            Some(MediaStatus::Stopped),
            Some(MediaStatus::Paused),
            Some(MediaStatus::Playing),
        ] {
            let (p, _) = platform(Ok(()), media, FakeVolumeBackend::new(0));
            assert_eq!(kind(&Action::PlayPause, &p), FeedbackKind::Triggered);
        }
    }

    #[test]
    fn requests_queued_before_a_cancel_are_skipped_not_run() {
        let (mut p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        p.launch = |target| {
            if target == "Slow" {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Ok(())
        };
        let volume = Arc::clone(&p.volume);
        let worker = ActionWorker::spawn(p);
        assert!(worker.request(1, Action::Launch("Slow".into())));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(
            worker.request(2, Action::ToggleMute),
            "queued behind the slow launch"
        );
        worker.cancel_pending();
        assert!(worker.request(3, Action::Launch("Calculator".into())));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut ids = Vec::new();
        while ids.len() < 2 {
            if let Some(f) = worker.try_finished() {
                ids.push(f.id);
            }
            assert!(std::time::Instant::now() < deadline, "got only {ids:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            ids,
            [1, 3],
            "the in-flight launch finishes; the stale mute never runs"
        );
        assert_eq!(volume.read_mute(), Ok(false));
    }

    fn app_platform(app_volume: FakeAppVolumeBackend) -> Platform {
        Platform {
            app_volume: Arc::new(app_volume),
            ..platform(Ok(()), None, FakeVolumeBackend::new(40)).0
        }
    }

    const SPOTIFY: &str = "spotify.exe";

    fn app_mute() -> Action {
        Action::AppMute {
            app: SPOTIFY.into(),
        }
    }

    fn step(direction: Direction) -> Action {
        Action::AppVolumeStep {
            app: SPOTIFY.into(),
            direction,
        }
    }

    #[test]
    fn app_mute_is_state_confirmed_by_the_read_back_and_never_touches_the_system_mute() {
        let p = app_platform(FakeAppVolumeBackend::new().with_session(SPOTIFY, 50));
        assert_eq!(kind(&app_mute(), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.app_volume.read_mute(SPOTIFY), Ok(true));
        assert_eq!(kind(&app_mute(), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.app_volume.read_mute(SPOTIFY), Ok(false));
        assert_eq!(p.volume.read_mute(), Ok(false));

        let p =
            app_platform(FakeAppVolumeBackend::unreadable_after_write().with_session(SPOTIFY, 50));
        assert_eq!(kind(&app_mute(), &p), FeedbackKind::Unverified);
    }

    #[test]
    fn app_volume_steps_are_confirmed_by_the_read_back_and_clamp_at_the_ends() {
        let p = app_platform(
            FakeAppVolumeBackend::new()
                .with_session(SPOTIFY, 50)
                .with_session("vlc.exe", 100),
        );
        assert_eq!(kind(&step(Direction::Cw), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.app_volume.read(SPOTIFY), Ok(52));
        assert_eq!(
            kind(&step(Direction::Ccw), &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(p.app_volume.read(SPOTIFY), Ok(50));
        let vlc = Action::AppVolumeStep {
            app: "vlc.exe".into(),
            direction: Direction::Cw,
        };
        assert_eq!(kind(&vlc, &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.app_volume.read("vlc.exe"), Ok(100));
        assert_eq!(p.volume.read(), Ok(40), "the system volume is not touched");

        let p =
            app_platform(FakeAppVolumeBackend::unreadable_after_write().with_session(SPOTIFY, 50));
        assert_eq!(kind(&step(Direction::Cw), &p), FeedbackKind::Unverified);
    }

    fn nudge(app: Option<&str>) -> Action {
        Action::VolumeNudge {
            app: app.map(Into::into),
        }
    }

    #[test]
    fn a_rotate_test_nudges_the_volume_and_puts_it_back() {
        let p = app_platform(
            FakeAppVolumeBackend::new()
                .with_session(SPOTIFY, 51)
                .with_session("vlc.exe", 100),
        );
        // The system volume (40) and an odd app volume both end where they began.
        assert_eq!(kind(&nudge(None), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.volume.read(), Ok(40));
        assert_eq!(
            kind(&nudge(Some(SPOTIFY)), &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(p.app_volume.read(SPOTIFY), Ok(51));
        // At the top a clockwise detent would be absorbed, so it goes down first and still returns.
        assert_eq!(
            kind(&nudge(Some("vlc.exe")), &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(p.app_volume.read("vlc.exe"), Ok(100));
        assert!(nudge(None).is_system());
        assert_eq!(nudge(None).token(), ActionToken::Volume);
        assert_eq!(nudge(Some(SPOTIFY)).token(), ActionToken::AppVolume);
    }

    #[test]
    fn the_on_screen_knob_moves_a_volume_and_leaves_it_there() {
        let turn = |app: Option<&str>, detents| Action::VolumeTurn {
            app: app.map(Into::into),
            detents,
        };
        let p = app_platform(FakeAppVolumeBackend::new().with_session(SPOTIFY, 97));
        // Up three steps of two, then down one.
        assert_eq!(kind(&turn(None, 3), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.volume.read(), Ok(46));
        assert_eq!(kind(&turn(None, -1), &p), FeedbackKind::StateConfirmed);
        assert_eq!(p.volume.read(), Ok(44));
        // It stops at the end of the range, and staying there is still the asked-for state.
        assert_eq!(
            kind(&turn(Some(SPOTIFY), 20), &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(p.app_volume.read(SPOTIFY), Ok(100));
        assert_eq!(
            kind(&turn(Some(SPOTIFY), 1), &p),
            FeedbackKind::StateConfirmed
        );
        assert_eq!(p.volume.read(), Ok(44), "the system volume is not touched");
        assert_eq!(kind(&turn(Some("gone.exe"), 1), &p), FeedbackKind::Error);
        assert!(turn(None, 1).is_system());
        assert_eq!(turn(None, 1).token(), ActionToken::Volume);
        assert_eq!(turn(Some(SPOTIFY), 1).token(), ActionToken::AppVolume);

        let p =
            app_platform(FakeAppVolumeBackend::unreadable_after_write().with_session(SPOTIFY, 50));
        assert_eq!(kind(&turn(Some(SPOTIFY), 1), &p), FeedbackKind::Unverified);
    }

    #[test]
    fn a_rotate_test_never_claims_what_it_could_not_read_back() {
        let p =
            app_platform(FakeAppVolumeBackend::unreadable_after_write().with_session(SPOTIFY, 50));
        assert_eq!(kind(&nudge(Some(SPOTIFY)), &p), FeedbackKind::Unverified);
        let p = app_platform(FakeAppVolumeBackend::new());
        assert_eq!(kind(&nudge(Some(SPOTIFY)), &p), FeedbackKind::Error);
    }

    #[test]
    fn an_app_without_a_session_is_an_error() {
        let p = app_platform(FakeAppVolumeBackend::new());
        assert_eq!(kind(&app_mute(), &p), FeedbackKind::Error);
        assert_eq!(kind(&step(Direction::Cw), &p), FeedbackKind::Error);
    }

    #[test]
    fn unsupported_app_volume_is_an_error_and_never_falls_back_to_the_system() {
        let unsupported = ActionAvailability::Unsupported {
            reason: "Per-app volume isn't available on macOS".into(),
        };
        let p = app_platform(FakeAppVolumeBackend::with_availability(unsupported));
        assert_eq!(kind(&app_mute(), &p), FeedbackKind::Error);
        assert_eq!(kind(&step(Direction::Cw), &p), FeedbackKind::Error);
        assert_eq!(p.volume.read(), Ok(40));
        assert_eq!(p.volume.read_mute(), Ok(false));
    }

    #[test]
    fn app_actions_are_system_actions_that_show_as_volume_and_mute() {
        assert!(app_mute().is_system());
        assert!(step(Direction::Cw).is_system());
        assert_eq!(app_mute().token(), ActionToken::AppMute);
        assert_eq!(app_mute().wire_kind(), ActionKind::Mute);
        assert_eq!(step(Direction::Cw).token(), ActionToken::AppVolume);
        assert_eq!(step(Direction::Cw).wire_kind(), ActionKind::Volume);
    }

    #[test]
    fn a_shortcut_is_never_more_than_triggered() {
        let shortcut: Shortcut = "Ctrl+Shift+M".parse().unwrap();
        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        assert_eq!(
            kind(&Action::Shortcut(shortcut), &p),
            FeedbackKind::Triggered
        );
    }

    #[test]
    fn a_missing_permission_is_an_error_that_says_so() {
        let shortcut: Shortcut = "Meta+Space".parse().unwrap();
        let (p, _) = platform(
            Err(ActionError::PermissionRequired),
            None,
            FakeVolumeBackend::new(0),
        );
        assert_eq!(
            execute(&Action::Shortcut(shortcut), &p),
            Outcome {
                kind: FeedbackKind::Error,
                permission_required: true
            }
        );
        assert!(execute(&Action::PlayPause, &p).permission_required);
    }

    #[test]
    fn launch_is_execution_confirmed_or_a_known_failure() {
        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        assert_eq!(
            kind(&Action::Launch("Calculator".into()), &p),
            FeedbackKind::ExecutionConfirmed
        );
        assert_eq!(
            kind(&Action::Launch("Missing".into()), &p),
            FeedbackKind::Error
        );
    }

    #[test]
    fn the_worker_runs_requests_and_reports_them_by_id() {
        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        let worker = ActionWorker::spawn(p);
        assert!(worker.request(7, Action::ToggleMute));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let finished = loop {
            if let Some(f) = worker.try_finished() {
                break f;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worker never answered"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(finished.id, 7);
        assert_eq!(finished.action, ActionToken::Mute);
        assert_eq!(finished.outcome.kind, FeedbackKind::StateConfirmed);
    }

    static GATE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    #[test]
    fn a_request_dequeued_past_its_deadline_is_skipped_not_run() {
        use std::time::Duration;
        let (mut p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        // A launch that holds the single queue until the test opens the gate.
        p.launch = |_| {
            while !GATE_OPEN.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        };
        let worker = ActionWorker::spawn(p);
        assert!(worker.request(1, Action::Launch("Slow".into())));
        let tight = Instant::now() + Duration::from_millis(20);
        let (reply, mut response) = tauri::async_runtime::channel(1);
        assert!(worker.queue(2, Action::PlayPause, Some(tight), Some(reply)));
        assert!(worker.request_by(
            3,
            Action::PlayPause,
            Some(Instant::now() + Duration::from_secs(30))
        ));
        std::thread::sleep(Duration::from_millis(60));
        GATE_OPEN.store(true, Ordering::SeqCst);

        let mut finished = Vec::new();
        let mut expired = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while finished.len() < 2 || expired.is_empty() {
            finished.extend(worker.try_finished().map(|f| f.id));
            expired.extend(worker.try_expired());
            assert!(Instant::now() < deadline, "worker never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(finished, [1, 3], "the late job never ran");
        assert_eq!(expired, [2]);
        assert!(response.is_closed());
        assert!(response.try_recv().is_err());
    }

    fn macro_of(steps: Vec<Step>) -> Action {
        Action::Macro(Arc::new(Macro {
            id: "m".into(),
            name: "M".into(),
            steps,
        }))
    }

    fn run(action: Action) -> Step {
        Step::Run(action)
    }

    #[test]
    fn only_shortcuts_and_macros_holding_one_press_keys() {
        assert!(chord().needs_key_events());
        for action in [
            Action::PlayPause,
            Action::PreviousTrack,
            Action::NextTrack,
            Action::ToggleMute,
            Action::ToggleMicMute,
            Action::Launch("notes".into()),
            Action::AppMute { app: "a".into() },
            Action::SwitchView,
        ] {
            assert!(!action.needs_key_events(), "{action:?}");
        }
        assert!(macro_of(vec![run(Action::PlayPause), run(chord())]).needs_key_events());
        assert!(!macro_of(vec![
            run(Action::PlayPause),
            Step::Delay(Duration::from_millis(50))
        ])
        .needs_key_events());
    }

    #[test]
    fn the_default_bindings_press_no_keys_until_a_shortcut_is_bound() {
        let mut bindings = Bindings::default();
        assert!(!bindings.needs_key_events());
        bindings.buttons[2].hold = Slot::bound(chord());
        assert!(bindings.needs_key_events());
    }

    fn chord() -> Action {
        Action::Shortcut("Ctrl+M".parse().unwrap())
    }

    fn app(id: &str) -> Foreground {
        Foreground::App {
            id: id.into(),
            name: id.into(),
        }
    }

    /// A platform whose synth and foreground the test can inspect and move.
    fn watched() -> (Platform, Arc<FakeInputSynth>, Arc<FakeForeground>) {
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let foreground = Arc::new(FakeForeground::default());
        *foreground.0.lock().unwrap() = app("code.exe");
        let p = Platform {
            synth: synth.clone(),
            foreground: foreground.clone(),
            ..platform(Ok(()), None, FakeVolumeBackend::new(0)).0
        };
        (p, synth, foreground)
    }

    /// A fake main-thread wait: receives the production guard and checks it only on release.
    struct DeferredSynth {
        queued: Sender<InputGuard>,
        resume: std::sync::Mutex<Receiver<()>>,
    }

    impl DeferredSynth {
        fn dispatch(&self, guard: InputGuard) -> Result<(), ActionError> {
            self.queued.send(guard.clone()).unwrap();
            self.resume.lock().unwrap().recv().unwrap();
            guard.check()
        }
    }

    impl InputSynth for DeferredSynth {
        fn send_media_key(&self, _: MediaKey, guard: InputGuard) -> Result<(), ActionError> {
            self.dispatch(guard)
        }
        fn send_shortcut(&self, _: &Shortcut, guard: InputGuard) -> Result<(), ActionError> {
            self.dispatch(guard)
        }
    }

    fn deferred() -> (
        Platform,
        Arc<FakeForeground>,
        Receiver<InputGuard>,
        Sender<()>,
    ) {
        let (mut platform, _, foreground) = watched();
        let (queued, waiting) = mpsc::channel();
        let (resume, release) = mpsc::channel();
        platform.synth = Arc::new(DeferredSynth {
            queued,
            resume: std::sync::Mutex::new(release),
        });
        (platform, foreground, waiting, resume)
    }

    fn finished(worker: &ActionWorker) -> Finished {
        worker
            .finished
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
    }

    #[test]
    fn delayed_input_rechecks_session_and_foreground_but_media_does_not_target_an_app() {
        for action in [chord(), Action::PlayPause] {
            for change in ["session", "app", "protected"] {
                let (platform, foreground, waiting, resume) = deferred();
                let targeted = matches!(action, Action::Shortcut(_));
                let worker = ActionWorker::spawn(platform);
                assert!(worker.request(1, action.clone()));
                waiting.recv_timeout(Duration::from_secs(2)).unwrap();
                match change {
                    "session" => worker.cancel_pending(),
                    "app" => *foreground.0.lock().unwrap() = app("other.exe"),
                    _ => *foreground.0.lock().unwrap() = Foreground::Protected,
                }
                resume.send(()).unwrap();
                let expected = if change == "session" || targeted {
                    FeedbackKind::Error
                } else {
                    FeedbackKind::Triggered
                };
                assert_eq!(
                    finished(&worker).outcome.kind,
                    expected,
                    "{action:?}: {change}"
                );
            }
        }
    }

    #[test]
    fn a_shortcut_keeps_the_app_captured_before_waiting_in_the_worker_queue() {
        let (platform, foreground, waiting, resume) = deferred();
        let worker = ActionWorker::spawn(platform);
        assert!(worker.request(1, Action::PlayPause));
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(worker.request(2, chord()));
        *foreground.0.lock().unwrap() = app("other.exe");
        resume.send(()).unwrap();
        assert_eq!(finished(&worker).id, 1);
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        resume.send(()).unwrap();
        let result = finished(&worker);
        assert_eq!(result.id, 2);
        assert_eq!(result.outcome.kind, FeedbackKind::Error);
    }

    #[test]
    fn test_replies_are_independent_of_hardware_and_other_test_outcomes() {
        let (p, _) = platform(
            Err(ActionError::PermissionRequired),
            None,
            FakeVolumeBackend::new(20),
        );
        let worker = ActionWorker::spawn(p);
        let (mute, mut mute_result) = tauri::async_runtime::channel(1);
        let (keys, mut keys_result) = tauri::async_runtime::channel(1);
        assert!(worker.request_test(1, Action::ToggleMute, mute));
        assert!(worker.request(2, Action::Launch("Calculator".into())));
        assert!(worker.request_test(3, Action::PlayPause, keys));
        let outcomes = [finished(&worker), finished(&worker), finished(&worker)];
        assert_eq!(outcomes.map(|f| f.id), [1, 2, 3]);
        assert_eq!(mute_result.try_recv().unwrap(), outcomes[0].outcome);
        assert_eq!(keys_result.try_recv().unwrap(), outcomes[2].outcome);
        assert_eq!(outcomes[0].outcome.kind, FeedbackKind::StateConfirmed);
        assert_eq!(outcomes[1].outcome.kind, FeedbackKind::ExecutionConfirmed);
        assert!(outcomes[2].outcome.permission_required);
    }

    #[test]
    fn a_session_cancel_drops_the_queued_test_reply_without_running_it() {
        let (p, _, queued, resume) = deferred();
        let volume = Arc::clone(&p.volume);
        let worker = ActionWorker::spawn(p);
        assert!(worker.request(1, Action::PlayPause));
        queued.recv_timeout(Duration::from_secs(2)).unwrap();
        let (reply, mut response) = tauri::async_runtime::channel(1);
        assert!(worker.request_test(2, Action::ToggleMute, reply));
        worker.cancel_pending();
        assert!(worker.request(3, Action::Launch("Calculator".into())));
        resume.send(()).unwrap();
        assert_eq!(finished(&worker).id, 1);
        assert_eq!(finished(&worker).id, 3);
        assert!(response.is_closed());
        assert!(response.try_recv().is_err());
        assert_eq!(volume.read_mute(), Ok(false));
    }

    #[test]
    fn a_missing_worker_drops_the_test_reply() {
        let (p, _) = platform(Ok(()), None, FakeVolumeBackend::new(0));
        let mut worker = ActionWorker::spawn(p);
        worker.requests = None;
        let (reply, mut response) = tauri::async_runtime::channel(1);
        assert!(!worker.request_test(1, Action::PlayPause, reply));
        assert!(response.is_closed());
        assert!(response.try_recv().is_err());
    }

    #[test]
    fn a_worker_deadline_reaches_the_delayed_dispatch() {
        let (platform, _, waiting, resume) = deferred();
        let worker = ActionWorker::spawn(platform);
        let deadline = Instant::now() + Duration::from_secs(1);
        assert!(worker.request_by(1, Action::PlayPause, Some(deadline)));
        let guard = waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(guard.deadline, Some(deadline));
        worker.cancel_pending();
        resume.send(()).unwrap();
        assert_eq!(finished(&worker).outcome.kind, FeedbackKind::Error);
    }

    #[test]
    fn an_admitted_macro_can_delay_past_its_original_admission_deadline() {
        let (platform, synth, _) = watched();
        let current: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
        let action = macro_of(vec![Step::Delay(Duration::from_millis(150)), run(chord())]);
        let outcome = execute_while(
            &action,
            &platform,
            &current,
            Some(Instant::now() + Duration::from_millis(100)),
            &app("code.exe"),
        );
        assert_eq!(outcome.kind, FeedbackKind::Triggered);
        assert_eq!(synth.sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn uncertain_input_remains_unverified_in_actions_and_macros() {
        let (platform, _) = platform(Err(ActionError::Uncertain), None, FakeVolumeBackend::new(0));
        assert_eq!(kind(&chord(), &platform), FeedbackKind::Unverified);
        assert_eq!(
            kind(&Action::PlayPause, &platform),
            FeedbackKind::Unverified
        );
        for action in [
            chord(),
            Action::PlayPause,
            Action::PreviousTrack,
            Action::NextTrack,
        ] {
            assert_eq!(
                kind(
                    &macro_of(vec![run(action), run(Action::ToggleMute)]),
                    &platform
                ),
                FeedbackKind::Unverified
            );
            assert_eq!(platform.volume.read_mute(), Ok(false));
        }
    }

    #[test]
    fn completed_write_with_unknown_readback_does_not_stop_later_macro_steps() {
        let (mut platform, _) =
            platform(Ok(()), None, FakeVolumeBackend::unreadable_after_write(50));
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        platform.synth = synth.clone();
        assert_eq!(
            kind(
                &macro_of(vec![run(Action::ToggleMute), run(chord())]),
                &platform
            ),
            FeedbackKind::Unverified
        );
        assert_eq!(platform.volume.read_mute(), Ok(true));
        assert_eq!(*synth.sent.lock().unwrap(), ["Ctrl+M"]);
    }

    #[test]
    fn a_macro_keeps_the_least_confirmed_outcome_of_its_steps() {
        let (p, _, _) = watched();
        let kind_of = |steps| kind(&macro_of(steps), &p);
        assert_eq!(
            kind_of(vec![run(Action::ToggleMute), run(Action::PlayPause)]),
            FeedbackKind::Triggered,
            "confirmed + trigger-only"
        );
        assert_eq!(
            kind_of(vec![run(Action::PlayPause), run(Action::ToggleMute)]),
            FeedbackKind::Triggered,
            "order does not matter"
        );
        assert_eq!(
            kind_of(vec![
                run(Action::ToggleMute),
                run(Action::Launch("Calculator".into()))
            ]),
            FeedbackKind::ExecutionConfirmed,
            "confirmed + started"
        );
        assert_eq!(
            kind_of(vec![run(Action::ToggleMute)]),
            FeedbackKind::StateConfirmed
        );
    }

    #[test]
    fn the_first_error_stops_a_macro_and_nothing_after_it_runs() {
        let (p, synth, _) = watched();
        let m = macro_of(vec![
            run(Action::PlayPause),
            run(Action::Launch("Missing".into())),
            run(Action::NextTrack),
        ]);
        assert_eq!(kind(&m, &p), FeedbackKind::Error);
        assert_eq!(
            *synth.sent.lock().unwrap(),
            ["media-play-pause"],
            "step 3 never ran, step 1 is not rolled back"
        );
    }

    #[test]
    fn a_macro_shows_as_its_first_step_and_is_not_a_system_action() {
        let m = macro_of(vec![Step::Delay(Duration::from_millis(50)), run(chord())]);
        assert_eq!(m.wire_kind(), ActionKind::Shortcut);
        assert_eq!(m.token(), ActionToken::Macro);
        assert!(!m.is_system(), "suspended under Protected");
        let m = macro_of(vec![run(Action::ToggleMute), run(chord())]);
        assert_eq!(m.wire_kind(), ActionKind::Mute);
    }

    #[test]
    fn cancel_pending_mid_macro_stops_the_remaining_steps() {
        let (p, synth, _) = watched();
        let worker = ActionWorker::spawn(p);
        let m = macro_of(vec![
            run(Action::PlayPause),
            Step::Delay(Duration::from_millis(1000)),
            run(Action::NextTrack),
        ]);
        assert!(worker.request(1, m));
        std::thread::sleep(Duration::from_millis(100));
        worker.cancel_pending();
        let deadline = Instant::now() + Duration::from_secs(3);
        let finished = loop {
            if let Some(f) = worker.try_finished() {
                break f;
            }
            assert!(Instant::now() < deadline, "the macro never stopped");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(finished.outcome.kind, FeedbackKind::Error);
        assert_eq!(*synth.sent.lock().unwrap(), ["media-play-pause"]);
    }

    #[test]
    fn a_macro_stops_before_a_shortcut_when_the_foreground_became_protected() {
        let (p, synth, foreground) = watched();
        let flip = Arc::clone(&foreground);
        let flipper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            *flip.0.lock().unwrap() = Foreground::Protected;
        });
        let m = macro_of(vec![
            run(Action::ToggleMute),
            Step::Delay(Duration::from_millis(300)),
            run(chord()),
        ]);
        assert_eq!(kind(&m, &p), FeedbackKind::Error);
        flipper.join().unwrap();
        assert!(synth.sent.lock().unwrap().is_empty(), "no key was sent");
    }

    #[test]
    fn a_macro_stops_before_a_launch_when_the_user_moved_to_another_app() {
        let (mut p, _, foreground) = watched();
        p.launch = |_| panic!("launched somewhere the user did not press");
        let flip = Arc::clone(&foreground);
        let flipper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            *flip.0.lock().unwrap() = app("chrome.exe");
        });
        let m = macro_of(vec![
            Step::Delay(Duration::from_millis(300)),
            run(Action::Launch("Calculator".into())),
        ]);
        assert_eq!(kind(&m, &p), FeedbackKind::Error);
        flipper.join().unwrap();
    }

    #[test]
    fn a_system_step_still_runs_after_the_foreground_became_protected() {
        let (p, _, foreground) = watched();
        *foreground.0.lock().unwrap() = Foreground::Protected;
        // The macro started on a protected surface: only steps that inject nothing may run.
        let m = macro_of(vec![run(Action::ToggleMute), run(chord())]);
        assert_eq!(kind(&m, &p), FeedbackKind::Error);
        assert_eq!(p.volume.read_mute(), Ok(true));
    }
}
