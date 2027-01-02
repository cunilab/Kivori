//! The M1 desk pipeline owned by the device task: push-switch bindings, the action worker, the
//! feedback ladder, and the desk status the device displays.
//!
//! Everything here is driven by the device thread with an injected elapsed time, so the timing
//! rules are host-testable: Processing at ~500 ms, Unverified at ~1,500 ms (timeout alone is never
//! Error), newest deliberate input replaces older feedback, and a status is re-sent whenever what
//! it shows changes (docs/product.md, actions and confirmation).

pub mod actions;
pub mod catalog;
pub mod profile;

use std::sync::Arc;
use std::time::{Duration, Instant};

use solmarin_model::desk::{
    ActionFeedback, ActionKind, ClockTime, ControlLabels, DeskStatus, DisplayMode, FeedbackKind,
    MediaInfo, MediaStatus, MediaText, MicState,
};
use solmarin_model::picker::{HoldActions, ProfileChoices};

use crate::activity::{ActivityEventKind, ActivityMetadata, SessionActivity};
use crate::config::{DisplaySettings, ResolvedConfig, SecondaryView};
use crate::input::LogicalInput;
use crate::platform::system::{SystemMonitor, SystemProbe, SystemSample};
use crate::platform::{
    mic_state, Foreground, ForegroundObserver, LocalClock, MediaObserver, MicBackend, MicChange,
    MicDevice, NowPlaying, OsServices, Shortcut, VolumeBackend, VolumeChange,
};
pub use actions::{Action, ActionWorker, Bindings, ButtonSlots, Finished, Outcome, Platform, Slot};
pub use catalog::ActionToken;
use profile::{Context, Resolved, RotateBinding};
use solmarin_model::input::Direction;

/// Show Processing when an action has not finished after this long.
pub const PROCESSING_AFTER: Duration = Duration::from_millis(500);
/// Give up waiting and show Unverified after this long.
pub const ACTION_TIMEOUT: Duration = Duration::from_millis(1_500);
/// Re-send an unchanged status this often, so the device clock never drifts far.
// A lost initial status must recover within the ten-second reconnect/restore budget.
pub const STATUS_REFRESH: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
struct Pending {
    id: u64,
    action: ActionToken,
    /// What the device is told about it (a macro shows as its first step).
    wire: ActionKind,
    started: Duration,
    processing_sent: bool,
}

/// Turns action progress into at most one visible feedback at a time.
#[derive(Debug, Default)]
pub struct FeedbackLadder {
    pending: Option<Pending>,
    next_id: u64,
}

impl FeedbackLadder {
    /// Starts tracking a new deliberate action, replacing any older one (no queue). Returns its id.
    pub fn start(&mut self, action: ActionToken, now: Duration) -> u64 {
        self.start_as(action, action.wire_kind(), now)
    }

    /// [`Self::start`] for an action whose wire kind is not its token's (a macro).
    pub fn start_as(&mut self, action: ActionToken, wire: ActionKind, now: Duration) -> u64 {
        self.next_id += 1;
        self.pending = Some(Pending {
            id: self.next_id,
            action,
            wire,
            started: now,
            processing_sent: false,
        });
        self.next_id
    }

    /// The outcome of action `id`. Shown only if it is still the newest and has not timed out.
    pub fn on_outcome(&mut self, id: u64, kind: FeedbackKind) -> Option<ActionFeedback> {
        let pending = self.pending.filter(|p| p.id == id)?;
        self.pending = None;
        Some(ActionFeedback {
            action: pending.wire,
            kind,
        })
    }

    /// The action `poll` would report on, if one is in flight.
    #[must_use]
    pub fn pending_token(&self) -> Option<ActionToken> {
        self.pending.map(|p| p.action)
    }

    /// Time-driven steps: Processing once at [`PROCESSING_AFTER`], Unverified at
    /// [`ACTION_TIMEOUT`] (after which a late outcome is no longer shown).
    pub fn poll(&mut self, now: Duration) -> Option<ActionFeedback> {
        let pending = self.pending.as_mut()?;
        let age = now.saturating_sub(pending.started);
        if age >= ACTION_TIMEOUT {
            let action = pending.wire;
            self.pending = None;
            return Some(ActionFeedback {
                action,
                kind: FeedbackKind::Unverified,
            });
        }
        if age >= PROCESSING_AFTER && !pending.processing_sent {
            pending.processing_sent = true;
            return Some(ActionFeedback {
                action: pending.wire,
                kind: FeedbackKind::Processing,
            });
        }
        None
    }

    /// Action `id` never ran (it expired in the queue): nothing is shown for it.
    pub fn cancel(&mut self, id: u64) {
        if self.pending.is_some_and(|p| p.id == id) {
            self.pending = None;
        }
    }

    /// The session ended: nothing in flight will be shown (no stale replay).
    pub fn clear(&mut self) {
        self.pending = None;
    }
}

/// Everything the desk status is built from, as last observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Observed {
    pub volume_percent: Option<u8>,
    pub muted: Option<bool>,
    pub media: Option<MediaStatus>,
    pub system: SystemSample,
}

/// Decides when the device needs a fresh [`DeskStatus`].
#[derive(Debug, Default)]
pub struct StatusPublisher {
    mode: DisplayMode,
    observed: Observed,
    /// What was last sent, without its clock, and when.
    last_sent: Option<(DeskStatus, Duration)>,
}

impl StatusPublisher {
    #[must_use]
    pub const fn mode(&self) -> DisplayMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: DisplayMode) {
        self.mode = mode;
    }

    #[must_use]
    pub const fn observed(&self) -> Observed {
        self.observed
    }

    pub fn observe(&mut self, observed: Observed) {
        self.observed = observed;
    }

    /// The status as it stands, stamped with `clock`.
    #[must_use]
    pub fn status(&self, clock: Option<ClockTime>) -> DeskStatus {
        DeskStatus {
            mode: self.mode,
            clock,
            volume_percent: self.observed.volume_percent,
            muted: self.observed.muted,
            media: self.observed.media,
            cpu_percent: self.observed.system.cpu_percent,
            ram_percent: self.observed.system.ram_percent,
            high_load: self.observed.system.high_load,
        }
    }

    /// The status to send now, if any: when what it shows changed (clock aside — the device runs
    /// its own), when the minute rolled over, or every [`STATUS_REFRESH`].
    pub fn due(&mut self, clock: Option<ClockTime>, now: Duration) -> Option<DeskStatus> {
        let status = self.status(clock);
        let unclocked = DeskStatus {
            clock: clock.map(|c| ClockTime { second: 0, ..c }),
            ..status
        };
        let fresh = match self.last_sent {
            None => true,
            Some((sent, at)) => sent != unclocked || now.saturating_sub(at) >= STATUS_REFRESH,
        };
        if fresh {
            self.last_sent = Some((unclocked, now));
            return Some(status);
        }
        None
    }

    /// Forget what the device has: a new session starts with nothing (send on next `due`).
    pub fn invalidate(&mut self) {
        self.last_sent = None;
    }
}

/// How often CPU/RAM, volume/mute and media are sampled.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(1);
/// How often the focused app is observed.
pub const FOCUS_POLL: Duration = Duration::from_millis(100);
/// Worker ids of knob-shortcut detents carry this bit; the feedback ladder never tracks them.
const KNOB: u64 = 1 << 63;

/// What a knob gesture drives, fixed when it begins (invariant 12).
#[derive(Debug, Clone)]
enum KnobTarget {
    /// No binding for this gesture.
    Unbound,
    /// `(cw, ccw)`; `None` = suspended (a protected context), every detent is refused.
    Shortcuts(Option<(Shortcut, Shortcut)>),
    /// One app's volume: a lowercase foreground-style id.
    AppVolume(String),
}

/// A rotary gesture that owns a knob binding other than system Volume (a Volume gesture belongs to
/// the volume loop).
#[derive(Debug, Clone)]
struct KnobGesture {
    gesture_id: u16,
    /// The focused app when the gesture began. Shortcut keys go to whatever has focus, so once
    /// focus moves the gesture is Context Lost, never retargeted (invariant 12).
    target: Foreground,
    /// Worker id for its detents: `KNOB` plus a per-gesture counter.
    id: u64,
    binding: KnobTarget,
}

/// What an app-volume gesture's detents have reported so far. Its detents show nothing one by
/// one; when it has ended and every detent has finished, the device gets one feedback.
#[derive(Debug)]
struct AppVolumeGesture {
    /// The gesture's worker id.
    id: u64,
    /// Detents handed to the worker, and how many of them have finished.
    sent: u32,
    done: u32,
    ended: bool,
    /// An Error was already shown for this gesture.
    failed: bool,
    /// The least-confirmed outcome among the finished detents.
    least: Option<FeedbackKind>,
}

/// How far `kind` is from known failure: the least-confirmed outcome has the lowest rank.
const fn confirmation_rank(kind: FeedbackKind) -> u8 {
    match kind {
        FeedbackKind::Error => 0,
        FeedbackKind::Processing | FeedbackKind::Unverified => 1,
        FeedbackKind::Triggered => 2,
        FeedbackKind::ExecutionConfirmed => 3,
        FeedbackKind::StateConfirmed => 4,
    }
}

/// What one [`DeskRuntime::tick`] wants sent to the device (if the session negotiated it).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DeskOutput {
    pub status: Option<DeskStatus>,
    pub feedback: Vec<ActionFeedback>,
    /// New now-playing text to send (`Some(None)` clears it on the device).
    pub media_info: Option<Option<MediaInfo>>,
    /// Control labels to send: once per session, and again if a binding changes.
    pub controls: Option<ControlLabels>,
    /// The microphone state to send: when it changes, and with each status refresh while known.
    pub mic: Option<MicState>,
    /// The profile picker's entries and the pin the desktop runs: when either changes, and
    /// always in answer to a pick.
    pub picker: Option<ProfileChoices>,
    /// Which contextual buttons have a Hold: when that changes.
    pub holds: Option<HoldActions>,
    /// Whether Hold + turn should open the profile picker. Sent on session start and whenever
    /// the active profile's binding changes. `None` means nothing new to send.
    pub held_turn_picker: Option<bool>,
}

/// The last action outcome, for the desktop UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastAction {
    pub action: ActionToken,
    pub kind: FeedbackKind,
    pub permission_required: bool,
}

/// The desk pipeline the device task drives once per loop iteration.
pub struct DeskRuntime {
    context: Context,
    /// Which view is the home view and what a double press shows.
    display: DisplaySettings,
    foreground: Arc<dyn ForegroundObserver>,
    next_focus_poll: Duration,
    knob: Option<KnobGesture>,
    knob_count: u64,
    /// The knob gesture whose failure was already shown (once per gesture).
    knob_failed: Option<u64>,
    /// App-volume gestures whose feedback is still owed (normally zero or one).
    app_gestures: Vec<AppVolumeGesture>,
    worker: ActionWorker,
    ladder: FeedbackLadder,
    publisher: StatusPublisher,
    monitor: SystemMonitor<Box<dyn SystemProbe>>,
    sample_system: bool,
    volume: Arc<dyn VolumeBackend>,
    mic: Arc<dyn MicBackend>,
    /// Every active capture device as last read, with what the OS says about each one.
    mic_devices: Vec<MicDevice>,
    /// An app is capturing audio, where the OS reports it (`None` = unknown).
    mic_in_use: Option<bool>,
    /// The microphone state the device was last sent (`UNKNOWN` = nothing, which is what a fresh
    /// session shows).
    sent_mic: MicState,
    media: Arc<dyn MediaObserver>,
    clock: LocalClock,
    next_sample: Duration,
    outbox: Vec<ActionFeedback>,
    last_action: Option<LastAction>,
    now_playing: Option<NowPlaying>,
    /// What the device was last sent, `None` = nothing sent this session.
    sent_media: Option<Option<MediaInfo>>,
    /// The control labels the device was last sent, `None` = nothing sent this session.
    sent_controls: Option<ControlLabels>,
    /// The picker's entries as the device last saw them, and their generation: a pick names the
    /// generation it was made from, and only the list the device saw can be indexed.
    picker_entries: Vec<crate::config::ProfileRef>,
    picker_generation: u8,
    /// The choices the device was last sent, `None` = nothing sent this session (or a pick asked
    /// for an answer).
    sent_picker: Option<ProfileChoices>,
    /// The Hold labels the device was last sent, `None` = nothing sent this session.
    sent_holds: Option<HoldActions>,
    /// The Hold + turn mode the device was last sent, `None` = nothing sent this session.
    sent_held_turn: Option<bool>,
}

impl DeskRuntime {
    /// Takes the OS services and starts the action worker.
    #[must_use]
    pub fn new(services: OsServices) -> Self {
        Self::with_launcher(services, crate::platform::launch::launch)
    }

    /// The isolated developer tool cannot start applications, even if a binding is changed later.
    #[cfg(feature = "virtual-device")]
    #[must_use]
    pub fn new_simulated(services: OsServices) -> Self {
        Self::with_launcher(services, |_| {
            Err(crate::platform::ActionError::NotImplemented {
                target: "simulated",
            })
        })
    }

    fn with_launcher(
        services: OsServices,
        launch: fn(&str) -> Result<(), crate::platform::ActionError>,
    ) -> Self {
        let OsServices {
            volume,
            app_volume,
            mic,
            synth,
            media,
            system,
            clock,
            foreground,
        } = services;
        let worker = ActionWorker::spawn(Platform {
            volume: Arc::clone(&volume),
            app_volume,
            mic: Arc::clone(&mic),
            synth,
            media: Arc::clone(&media),
            foreground: Arc::clone(&foreground),
            launch,
        });
        Self {
            context: Context::new(profile::builtins()),
            display: DisplaySettings::default(),
            foreground,
            next_focus_poll: Duration::ZERO,
            knob: None,
            knob_count: 0,
            knob_failed: None,
            app_gestures: Vec::new(),
            worker,
            ladder: FeedbackLadder::default(),
            publisher: StatusPublisher::default(),
            monitor: SystemMonitor::new(system),
            sample_system: true,
            volume,
            mic,
            mic_devices: Vec::new(),
            mic_in_use: None,
            sent_mic: MicState::UNKNOWN,
            media,
            clock,
            next_sample: Duration::ZERO,
            outbox: Vec::new(),
            last_action: None,
            now_playing: None,
            sent_media: None,
            sent_controls: None,
            picker_entries: Vec::new(),
            picker_generation: 0,
            sent_picker: None,
            sent_holds: None,
            sent_held_turn: None,
        }
    }

    /// Starts on `display`'s default view, quietly: nothing changed yet that anyone could log.
    #[must_use]
    pub fn with_display(mut self, display: DisplaySettings) -> Self {
        self.publisher.set_mode(display.default_view.mode());
        self.display = display;
        self
    }

    /// Starts on `config`'s profiles and display, quietly (like [`Self::with_display`]).
    #[must_use]
    pub fn with_config(mut self, config: &ResolvedConfig) -> Self {
        self.context.set_profiles(config.profiles.clone());
        self.with_display(config.display)
    }

    /// Adopts a saved config live: new profiles (the pin and the committed app's profile stay),
    /// the display settings, and a forced label re-send so the device never shows stale labels.
    /// A knob gesture in progress keeps the keys it began with (invariant 12).
    pub fn apply_config(
        &mut self,
        config: &ResolvedConfig,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        self.context.set_profiles(config.profiles.clone());
        self.apply_display(config.display, observe);
        self.resend_labels();
    }

    /// Forces the labels, the picker's entries and the Hold labels out again on the next tick.
    fn resend_labels(&mut self) {
        self.sent_controls = None;
        self.sent_picker = None;
        self.sent_holds = None;
        self.sent_held_turn = None;
    }

    /// The device released its knob switch on a picker entry (`ProfilePick`): pin that profile, or
    /// follow the app in front again for Auto, and answer with what is now in force. A pick made
    /// from a list the device no longer has (the pins changed meanwhile) is not applied; the
    /// answer still goes out, so the device sees the real state and confirms nothing it did not get.
    /// In a protected context nothing is changed either: the answer says what is in force, so the
    /// device shows "not confirmed" instead of claiming a profile that Protected overrides.
    pub fn on_profile_pick(&mut self, pick: solmarin_model::picker::ProfilePick) {
        if pick.generation == self.picker_generation && !self.context.protected() {
            match usize::from(pick.index).checked_sub(1) {
                None => self.context.pin(None),
                Some(i) => {
                    if let Some(id) = self.picker_entries.get(i).cloned() {
                        self.context.pin(Some(&id));
                    }
                }
            }
        }
        self.resend_labels();
    }

    /// Adopts new display settings. Moving the default view takes the device there now; changing
    /// only the double-press view leaves what is showing alone.
    pub fn apply_display(
        &mut self,
        display: DisplaySettings,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        let moved = display.default_view != self.display.default_view;
        self.display = display;
        if moved {
            self.set_mode(display.default_view.mode(), observe);
        }
    }

    /// Pin a profile from the desktop, or follow the foreground app again.
    pub fn pin_profile(&mut self, profile: Option<&crate::config::ProfileRef>) {
        self.context.pin(profile);
        self.resend_labels();
    }

    /// The active profile's bindings.
    #[must_use]
    pub fn bindings(&self) -> &Bindings {
        &self.context.profile().bindings
    }

    /// Whether the active profile makes Solmarin press keys (shortcuts), which macOS allows only
    /// with Accessibility.
    #[must_use]
    pub fn needs_key_events(&self) -> bool {
        self.context.profile().needs_key_events()
    }

    /// Which profile owns the controls.
    #[must_use]
    pub const fn context(&self) -> &Context {
        &self.context
    }

    /// The device legend for the active profile.
    #[must_use]
    pub fn labels(&self) -> ControlLabels {
        self.context.labels()
    }

    #[must_use]
    pub const fn mode(&self) -> DisplayMode {
        self.publisher.mode()
    }

    #[must_use]
    pub const fn observed(&self) -> Observed {
        self.publisher.observed()
    }

    #[must_use]
    pub const fn last_action(&self) -> Option<LastAction> {
        self.last_action
    }

    /// The microphones as last observed: what the device is told, and the devices behind it.
    #[must_use]
    pub fn mic(&self) -> (MicState, &[MicDevice]) {
        (
            mic_state(&self.mic_devices, self.mic_in_use),
            &self.mic_devices,
        )
    }

    /// What is playing, as last observed.
    #[must_use]
    pub const fn now_playing(&self) -> Option<&NowPlaying> {
        self.now_playing.as_ref()
    }

    /// Handles a double press on the device. With a chosen double-press view it toggles between
    /// that and the default view (from any other view it returns to the default); `Cycle` steps
    /// through every view in turn.
    pub fn next_mode(&mut self, observe: &mut impl FnMut(SessionActivity)) {
        let next = match self.display.secondary_view {
            SecondaryView::View(secondary) => {
                let home = self.display.default_view.mode();
                if self.mode() == home {
                    secondary.mode()
                } else {
                    home
                }
            }
            SecondaryView::Cycle => {
                let all = DisplayMode::ALL;
                let at = all.iter().position(|m| *m == self.mode()).unwrap_or(0);
                all[(at + 1) % all.len()]
            }
        };
        self.set_mode(next, observe);
    }

    /// The user picked a display mode.
    pub fn set_mode(&mut self, mode: DisplayMode, observe: &mut impl FnMut(SessionActivity)) {
        if mode != self.publisher.mode() {
            self.publisher.set_mode(mode);
            observe(SessionActivity::new(
                ActivityEventKind::DisplayModeChanged,
                None,
            ));
        }
    }

    /// Runs one action the user asked to try from the desktop, exactly as if its control fired.
    /// It never bypasses a protected context: a non-system action is refused there, no key sent.
    pub fn test(
        &mut self,
        action: Action,
        now: Duration,
        observe: &mut impl FnMut(SessionActivity),
        reply: actions::TestReply,
    ) {
        // Deliberate, like device input: classify Protected from the live foreground first.
        self.poll_focus(now);
        self.context.commit_pending();
        if matches!(action, Action::SwitchView) {
            // Same path as a knob double press: the view changes, with no action feedback.
            self.next_mode(observe);
            let _ = reply.try_send(Outcome {
                kind: FeedbackKind::StateConfirmed,
                permission_required: false,
            });
            return;
        }
        if self.context.protected() && !action.is_system() {
            self.refuse(&action, now, observe);
            let _ = reply.try_send(Outcome::error());
        } else {
            let token = action.token();
            let id = self.ladder.start_as(token, action.wire_kind(), now);
            observe(desk_activity(ActivityEventKind::DeskActionRequested, token));
            if !self.worker.request_test(id, action, reply) {
                self.fail(id, token, observe);
            }
        }
    }

    /// [`Self::run`] for an action driven by device input: it must start within `remaining`
    /// (what is left of its freshness budget) or the worker skips it (issue #26).
    fn run_within(
        &mut self,
        action: Action,
        now: Duration,
        remaining: Option<Duration>,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        let token = action.token();
        let id = self.ladder.start_as(token, action.wire_kind(), now);
        observe(desk_activity(ActivityEventKind::DeskActionRequested, token));
        let deadline = remaining.map(|remaining| Instant::now() + remaining);
        if !self.worker.request_by(id, action, deadline) {
            // The worker is gone: say so on the device too, never stay silent (gate 9).
            self.fail(id, token, observe);
        }
    }

    /// A control whose action can't run here (suspended in a protected context): it says so,
    /// never silently (invariant 19).
    fn refuse(
        &mut self,
        action: &Action,
        now: Duration,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        let token = action.token();
        let id = self.ladder.start_as(token, action.wire_kind(), now);
        observe(desk_activity(ActivityEventKind::DeskActionRequested, token));
        self.fail(id, token, observe);
    }

    fn fail(&mut self, id: u64, token: ActionToken, observe: &mut impl FnMut(SessionActivity)) {
        self.finish(token, Outcome::error(), observe);
        if let Some(feedback) = self.ladder.on_outcome(id, FeedbackKind::Error) {
            self.outbox.push(feedback);
        }
    }

    /// A validated input from the device, resolved against the active profile. Returns whether
    /// the rotary volume loop owns it too (a detent or end of a gesture that began bound to
    /// Volume); every other input is handled here.
    pub fn on_input(
        &mut self,
        input: &LogicalInput,
        now: Duration,
        observe: &mut impl FnMut(SessionActivity),
    ) -> bool {
        self.handle_input(input, now, None, observe)
    }

    /// [`Self::on_input`] for input whose age is known: a discrete action it triggers must start
    /// within `remaining` of its freshness budget, or it is skipped and logged as `InputStale`.
    pub fn on_input_within(
        &mut self,
        input: &LogicalInput,
        now: Duration,
        remaining: Duration,
        observe: &mut impl FnMut(SessionActivity),
    ) -> bool {
        self.handle_input(input, now, Some(remaining), observe)
    }

    fn handle_input(
        &mut self,
        input: &LogicalInput,
        now: Duration,
        remaining: Option<Duration>,
        observe: &mut impl FnMut(SessionActivity),
    ) -> bool {
        match *input {
            LogicalInput::Detent {
                gesture_id,
                direction,
            } => return self.on_detent(gesture_id, direction, None, observe),
            LogicalInput::PressedDetent {
                gesture_id,
                direction,
            } => return self.on_detent(gesture_id, direction, remaining, observe),
            LogicalInput::GestureEnded { gesture_id } => {
                let ours = self
                    .knob
                    .as_ref()
                    .is_some_and(|k| k.gesture_id == gesture_id);
                if ours {
                    if let Some(knob) = self.knob.take() {
                        self.end_app_gesture(knob.id, observe);
                    }
                }
                return !ours;
            }
            _ => {}
        }
        // Deliberate input: Protected is classified first, then a pending app commits at once
        // (invariants 8 and 9).
        self.poll_focus(now);
        self.context.commit_pending();
        match *input {
            // A gesture keeps the binding it began with until it ends (invariant 12).
            LogicalInput::GestureStarted { gesture_id }
            | LogicalInput::PressedGestureStarted { gesture_id } => {
                // A new gesture means the device dropped the old one without ending it.
                if let Some(old) = self.knob.take() {
                    self.end_app_gesture(old.id, observe);
                }
                let pressed = matches!(input, LogicalInput::PressedGestureStarted { .. });
                let binding = match if pressed {
                    self.context.held_rotate()
                } else {
                    self.context.rotate()
                } {
                    // The profile picker runs on the device. A pressed turn only arrives when the
                    // device was told not to open it.
                    Some(RotateBinding::ProfilePicker) => KnobTarget::Unbound,
                    Some(RotateBinding::Volume) => return true,
                    Some(RotateBinding::Shortcuts { cw, ccw, .. }) => {
                        KnobTarget::Shortcuts((!self.context.protected()).then_some((*cw, *ccw)))
                    }
                    Some(RotateBinding::AppVolume { app, .. }) => {
                        KnobTarget::AppVolume(app.clone())
                    }
                    None => KnobTarget::Shortcuts(None),
                };
                self.knob_count += 1;
                let id = KNOB | self.knob_count;
                if matches!(binding, KnobTarget::AppVolume(_)) {
                    self.app_gestures.push(AppVolumeGesture {
                        id,
                        sent: 0,
                        done: 0,
                        ended: false,
                        failed: false,
                        least: None,
                    });
                }
                self.knob = Some(KnobGesture {
                    gesture_id,
                    target: self.context.latest().clone(),
                    id,
                    binding,
                });
            }
            _ => match self.context.resolve(input) {
                Resolved::Nothing => {}
                Resolved::Run(Action::SwitchView) => self.next_mode(observe),
                Resolved::Run(action) => self.run_within(action, now, remaining, observe),
                Resolved::Suspended(action) => self.refuse(&action, now, observe),
            },
        }
        false
    }

    /// One detent of a knob gesture: its key press or volume step goes through the action worker
    /// with no feedback of its own (the label is the feedback). Returns `true` for a Volume
    /// gesture.
    fn on_detent(
        &mut self,
        gesture_id: u16,
        direction: Direction,
        remaining: Option<Duration>,
        observe: &mut impl FnMut(SessionActivity),
    ) -> bool {
        let Some(knob) = self.knob.clone().filter(|k| k.gesture_id == gesture_id) else {
            return true;
        };
        let (token, sent) = match &knob.binding {
            KnobTarget::Unbound => return false,
            KnobTarget::Shortcuts(keys) => {
                // Protected beats even the binding a gesture began with: no keys into a secure
                // surface. Focus moved since the gesture began: Context Lost, its remaining
                // detents are ignored.
                let keys = keys
                    .filter(|_| !self.context.protected() && *self.context.latest() == knob.target);
                let sent = keys.is_some_and(|(cw, ccw)| {
                    let key = if direction == Direction::Cw { cw } else { ccw };
                    self.worker.request_by(
                        knob.id,
                        Action::Shortcut(key),
                        remaining.map(|left| Instant::now() + left),
                    )
                });
                (ActionToken::Shortcut, sent)
            }
            // Injects no input, so it runs under Protected and does not follow focus.
            KnobTarget::AppVolume(app) => {
                let step = Action::AppVolumeStep {
                    app: app.clone(),
                    direction,
                };
                let sent = self.worker.request(knob.id, step);
                if sent {
                    if let Some(gesture) = self.app_gesture(knob.id) {
                        gesture.sent += 1;
                    }
                }
                (ActionToken::AppVolume, sent)
            }
        };
        if !sent {
            self.knob_failure(knob.id, token, Outcome::error(), observe);
        }
        false
    }

    fn app_gesture(&mut self, id: u64) -> Option<&mut AppVolumeGesture> {
        self.app_gestures.iter_mut().find(|g| g.id == id)
    }

    /// An app-volume gesture's input is over: once its detents have all finished it reports.
    fn end_app_gesture(&mut self, id: u64, observe: &mut impl FnMut(SessionActivity)) {
        if let Some(gesture) = self.app_gesture(id) {
            gesture.ended = true;
            self.settle_app_gesture(id, observe);
        }
    }

    /// One detent of an app-volume gesture finished: fold it in and report if that was the last.
    fn app_detent_finished(
        &mut self,
        id: u64,
        outcome: Outcome,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        if let Some(gesture) = self.app_gesture(id) {
            gesture.done += 1;
            gesture.least = Some(match gesture.least {
                Some(least) if confirmation_rank(least) <= confirmation_rank(outcome.kind) => least,
                _ => outcome.kind,
            });
        }
        if outcome.kind == FeedbackKind::Error {
            self.knob_failure(id, ActionToken::AppVolume, outcome, observe);
        }
        self.settle_app_gesture(id, observe);
    }

    /// Reports an ended app-volume gesture once, at the least-confirmed outcome of its detents. A
    /// gesture that failed already showed its one Error.
    fn settle_app_gesture(&mut self, id: u64, observe: &mut impl FnMut(SessionActivity)) {
        let Some(at) = self.app_gestures.iter().position(|g| g.id == id) else {
            return;
        };
        let gesture = &self.app_gestures[at];
        if !gesture.ended || gesture.done < gesture.sent {
            return;
        }
        let gesture = self.app_gestures.remove(at);
        if let (Some(kind), false) = (gesture.least, gesture.failed) {
            self.finish(
                ActionToken::AppVolume,
                Outcome {
                    kind,
                    permission_required: false,
                },
                observe,
            );
            self.outbox.push(ActionFeedback {
                action: ActionKind::Volume,
                kind,
            });
        }
    }

    /// A knob gesture failed: shown once per gesture, never per detent.
    fn knob_failure(
        &mut self,
        id: u64,
        token: ActionToken,
        outcome: Outcome,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        if let Some(gesture) = self.app_gesture(id) {
            gesture.failed = true;
        }
        if self.knob_failed == Some(id) {
            return;
        }
        self.knob_failed = Some(id);
        self.finish(token, outcome, observe);
        self.outbox.push(ActionFeedback {
            action: token.wire_kind(),
            kind: FeedbackKind::Error,
        });
    }

    fn poll_focus(&mut self, now: Duration) {
        self.next_focus_poll = now + FOCUS_POLL;
        self.context.observe(self.foreground.foreground(), now);
    }

    /// An outcome known elsewhere (a failed volume write) shown through the same channel.
    pub fn report(&mut self, feedback: ActionFeedback) {
        self.outbox.push(feedback);
    }

    /// An OS-observed audio change: show it without waiting for the next sample.
    pub fn on_audio_change(&mut self, change: &VolumeChange) {
        self.publisher.observe(Observed {
            volume_percent: Some(change.percent),
            muted: change.muted,
            ..self.publisher.observed()
        });
    }

    /// An OS-observed change to the capture devices (the user toggled mute in Sound settings, or
    /// a device came or went): show it without waiting for the next sample. Every value in it
    /// was read from the OS.
    pub fn on_mic_change(&mut self, change: MicChange) {
        self.mic_devices = change.devices;
    }

    /// Reads the microphones now. A device list that cannot be read is empty: unknown.
    fn sample_mic(&mut self) {
        self.mic_devices = self.mic.devices().unwrap_or_default();
        self.mic_in_use = self.mic.in_use();
    }

    /// A new session: the device knows nothing yet.
    pub fn on_session_begin(&mut self) {
        self.sent_mic = MicState::UNKNOWN;
        self.publisher.invalidate();
        self.sent_media = None;
        self.resend_labels();
    }

    /// The session ended: nothing in flight reaches a later session.
    pub fn on_session_end(&mut self) {
        self.ladder.clear();
        self.outbox.clear();
        // The device drops an open gesture with the session.
        self.knob = None;
        // Its detents are cancelled below, so an owed app-volume feedback would never settle.
        self.app_gestures.clear();
        // Presses still queued for the worker belong to the old session: they must not run
        // (gate 2). One already executing cannot be recalled.
        self.worker.cancel_pending();
    }

    /// Suspends load samples when no session supports desk status.
    pub fn set_system_sampling(&mut self, enabled: bool) {
        if self.sample_system != enabled {
            self.monitor.reset();
            self.sample_system = enabled;
        }
    }

    /// Samples on schedule, collects finished actions and ladder steps, and returns what the
    /// device should receive now.
    pub fn tick(&mut self, now: Duration, observe: &mut impl FnMut(SessionActivity)) -> DeskOutput {
        if now >= self.next_sample {
            self.next_sample = now + SAMPLE_EVERY;
            let (media, now_playing) = self.media.snapshot();
            self.publisher.observe(Observed {
                volume_percent: self.volume.read().ok(),
                muted: self.volume.read_mute().ok(),
                media,
                system: if self.sample_system {
                    self.monitor.sample()
                } else {
                    SystemSample::default()
                },
            });
            self.now_playing = now_playing;
            self.sample_mic();
        }
        while let Some(change) = self.mic.try_recv_change() {
            self.on_mic_change(change);
        }
        if now >= self.next_focus_poll {
            self.poll_focus(now);
        }
        let media_info = self.now_playing.as_ref().map(|np| MediaInfo {
            title: MediaText::from_text(&np.title),
            artist: MediaText::from_text(&np.artist),
        });
        let media_update = (self.sent_media != Some(media_info)).then(|| {
            self.sent_media = Some(media_info);
            media_info
        });
        // From the same context the inputs resolve against: labels and bindings switch together.
        let labels = self.context.labels();
        let controls = (self.sent_controls != Some(labels)).then(|| {
            self.sent_controls = Some(labels);
            labels
        });
        let (entries, selected) = self.context.picker_entries();
        if entries != self.picker_entries {
            // An index only has to stay valid for the device: a list that merely grew or lost its
            // tail (the desktop's own pin appearing or going) keeps every surviving index on the
            // same profile, so a pick made from the older list still means what the device meant
            // and its confirmation is not turned into a false "not confirmed".
            let same_indexes = entries.starts_with(&self.picker_entries)
                || self.picker_entries.starts_with(&entries);
            if !same_indexes {
                self.picker_generation = self.picker_generation.wrapping_add(1);
            }
            self.picker_entries = entries;
        }
        let picker = self.picker_choices(selected);
        let picker = (self.sent_picker != Some(picker)).then(|| {
            self.sent_picker = Some(picker);
            picker
        });
        let hold_actions = self.context.hold_actions();
        let holds = (self.sent_holds != Some(hold_actions)).then(|| {
            self.sent_holds = Some(hold_actions);
            hold_actions
        });
        let held_turn_picker = matches!(
            self.context.profile().held_rotate,
            RotateBinding::ProfilePicker
        );
        let held_turn_picker = (self.sent_held_turn != Some(held_turn_picker)).then(|| {
            self.sent_held_turn = Some(held_turn_picker);
            held_turn_picker
        });
        while let Some(id) = self.worker.try_expired() {
            // Skipped, so nothing ran: no outcome, no feedback (it would claim a dispatch).
            self.ladder.cancel(id);
            observe(SessionActivity::new(ActivityEventKind::InputStale, None));
        }
        while let Some(finished) = self.worker.try_finished() {
            if finished.id & KNOB != 0 {
                if finished.action == ActionToken::AppVolume {
                    self.app_detent_finished(finished.id, finished.outcome, observe);
                } else if finished.outcome.kind == FeedbackKind::Error {
                    self.knob_failure(finished.id, finished.action, finished.outcome, observe);
                }
                continue;
            }
            if finished.action == ActionToken::MicMute {
                // The panel names what stayed live, so it must not wait for the next sample.
                self.sample_mic();
            }
            self.finish(finished.action, finished.outcome, observe);
            if let Some(feedback) = self.ladder.on_outcome(finished.id, finished.outcome.kind) {
                self.outbox.push(feedback);
            }
        }
        let in_flight = self.ladder.pending_token();
        if let Some(feedback) = self.ladder.poll(now) {
            if let (FeedbackKind::Unverified, Some(token)) = (feedback.kind, in_flight) {
                observe(desk_activity(
                    ActivityEventKind::DeskActionUnverified,
                    token,
                ));
            }
            self.outbox.push(feedback);
        }
        let status = self.publisher.due((self.clock)(), now);
        let mic = mic_state(&self.mic_devices, self.mic_in_use);
        // Resent with each status refresh, so a lost message heals; unknown is the device's default.
        let mic_update = (mic != self.sent_mic || (status.is_some() && mic != MicState::UNKNOWN))
            .then(|| {
                self.sent_mic = mic;
                mic
            });
        DeskOutput {
            status,
            feedback: std::mem::take(&mut self.outbox),
            media_info: media_update,
            controls,
            mic: mic_update,
            picker,
            holds,
            held_turn_picker,
        }
    }

    /// The picker's entries as the device is offered them, with the pin in force.
    fn picker_choices(&self, selected: u8) -> ProfileChoices {
        let mut choices = ProfileChoices {
            generation: self.picker_generation,
            count: self.picker_entries.len() as u8,
            selected,
            ..ProfileChoices::default()
        };
        for (slot, id) in choices.names.iter_mut().zip(&self.picker_entries) {
            let name = self
                .context
                .name_of(id)
                .map_or_else(String::new, ToString::to_string);
            *slot = solmarin_model::picker::PickerName::from_text(&name);
        }
        choices
    }

    fn finish(
        &mut self,
        action: ActionToken,
        outcome: Outcome,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        self.last_action = Some(LastAction {
            action,
            kind: outcome.kind,
            permission_required: outcome.permission_required,
        });
        let kind = match outcome.kind {
            _ if outcome.permission_required => ActivityEventKind::DeskActionPermissionRequired,
            FeedbackKind::StateConfirmed | FeedbackKind::ExecutionConfirmed => {
                ActivityEventKind::DeskActionConfirmed
            }
            FeedbackKind::Unverified | FeedbackKind::Triggered | FeedbackKind::Processing => {
                ActivityEventKind::DeskActionUnverified
            }
            FeedbackKind::Error => ActivityEventKind::DeskActionFailed,
        };
        observe(desk_activity(kind, action));
    }
}

fn desk_activity(kind: ActivityEventKind, action: ActionToken) -> SessionActivity {
    SessionActivity::new(kind, Some(ActivityMetadata::DeskAction { action }))
}

/// The action a push-switch input is bound to, if it is one.
#[must_use]
pub fn bound_action<'b>(bindings: &'b Bindings, input: &LogicalInput) -> Option<&'b Action> {
    match input {
        LogicalInput::Press { .. } => bindings.press.action.as_ref(),
        LogicalInput::DoublePress { .. } => bindings.double_press.action.as_ref(),
        LogicalInput::Hold { .. } => bindings.hold.action.as_ref(),
        LogicalInput::ButtonPress { button, .. } => bindings
            .buttons
            .get(usize::from(*button))?
            .press
            .action
            .as_ref(),
        LogicalInput::ButtonHold { button, .. } => bindings
            .buttons
            .get(usize::from(*button))?
            .hold
            .action
            .as_ref(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::View;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_fast_outcome_is_shown_directly() {
        let mut ladder = FeedbackLadder::default();
        let id = ladder.start(ActionToken::Mute, ms(0));
        assert_eq!(ladder.poll(ms(100)), None);
        assert_eq!(
            ladder.on_outcome(id, FeedbackKind::StateConfirmed),
            Some(ActionFeedback {
                action: ActionKind::Mute,
                kind: FeedbackKind::StateConfirmed
            })
        );
        assert_eq!(ladder.poll(ms(2_000)), None, "nothing left pending");
    }

    #[test]
    fn a_slow_action_shows_processing_once_then_its_outcome() {
        let mut ladder = FeedbackLadder::default();
        let id = ladder.start(ActionToken::Launch, ms(1_000));
        assert_eq!(ladder.poll(ms(1_499)), None);
        assert_eq!(
            ladder.poll(ms(1_500)).map(|f| f.kind),
            Some(FeedbackKind::Processing)
        );
        assert_eq!(ladder.poll(ms(1_600)), None, "Processing is sent once");
        assert_eq!(
            ladder
                .on_outcome(id, FeedbackKind::ExecutionConfirmed)
                .map(|f| f.kind),
            Some(FeedbackKind::ExecutionConfirmed)
        );
    }

    #[test]
    fn a_timeout_is_unverified_never_error_and_a_late_outcome_is_not_shown() {
        let mut ladder = FeedbackLadder::default();
        let id = ladder.start(ActionToken::Launch, ms(0));
        let _ = ladder.poll(ms(600));
        assert_eq!(
            ladder.poll(ms(1_500)).map(|f| f.kind),
            Some(FeedbackKind::Unverified)
        );
        assert_eq!(ladder.on_outcome(id, FeedbackKind::Error), None);
    }

    #[test]
    fn newer_input_replaces_older_feedback() {
        let mut ladder = FeedbackLadder::default();
        let old = ladder.start(ActionToken::Launch, ms(0));
        let new = ladder.start(ActionToken::PlayPause, ms(100));
        assert_eq!(
            ladder.on_outcome(old, FeedbackKind::ExecutionConfirmed),
            None
        );
        assert_eq!(
            ladder
                .on_outcome(new, FeedbackKind::Unverified)
                .map(|f| f.action),
            Some(ActionKind::PlayPause)
        );
    }

    #[test]
    fn a_session_end_drops_the_pending_action() {
        let mut ladder = FeedbackLadder::default();
        let id = ladder.start(ActionToken::Mute, ms(0));
        ladder.clear();
        assert_eq!(ladder.poll(ms(5_000)), None);
        assert_eq!(ladder.on_outcome(id, FeedbackKind::StateConfirmed), None);
    }

    fn clock(minute: u8, second: u8) -> Option<ClockTime> {
        Some(ClockTime {
            hour: 9,
            minute,
            second,
        })
    }

    #[test]
    fn status_is_sent_on_change_minute_rollover_and_refresh_only() {
        let mut publisher = StatusPublisher::default();
        assert!(publisher.due(clock(0, 5), ms(0)).is_some(), "first status");
        assert!(
            publisher.due(clock(0, 6), ms(500)).is_none(),
            "seconds only"
        );
        assert!(
            publisher.due(clock(1, 0), ms(55_000)).is_some(),
            "minute rolled"
        );

        publisher.observe(Observed {
            muted: Some(true),
            ..Observed::default()
        });
        let sent = publisher.due(clock(1, 1), ms(56_000)).unwrap();
        assert_eq!(sent.muted, Some(true));
        assert_eq!(sent.clock, clock(1, 1), "the real seconds go out");

        assert!(publisher.due(clock(1, 2), ms(56_500)).is_none());
        assert!(
            publisher.due(clock(1, 3), ms(57_000)).is_some(),
            "periodic refresh"
        );

        publisher.set_mode(DisplayMode::Clock);
        assert_eq!(
            publisher.due(clock(1, 4), ms(87_000)).map(|s| s.mode),
            Some(DisplayMode::Clock)
        );
        publisher.invalidate();
        assert!(
            publisher.due(clock(1, 5), ms(88_000)).is_some(),
            "new session"
        );
    }

    fn runtime(media: Arc<crate::platform::FakeMediaObserver>) -> DeskRuntime {
        use crate::platform::system::NoSystemProbe;
        use crate::platform::{FakeInputSynth, FakeVolumeBackend};
        DeskRuntime::new(OsServices {
            volume: Arc::new(FakeVolumeBackend::new(20)),
            app_volume: Arc::new(crate::platform::FakeAppVolumeBackend::new()),
            mic: Arc::new(crate::platform::FakeMicBackend::new()),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media,
            system: Box::new(NoSystemProbe),
            clock: || None,
            foreground: Arc::new(crate::platform::FakeForeground::default()),
        })
    }

    use crate::platform::{ActionError, FakeForeground, FakeInputSynth, Foreground};

    fn desk_with(foreground: &Arc<FakeForeground>, synth: &Arc<FakeInputSynth>) -> DeskRuntime {
        use crate::platform::system::NoSystemProbe;
        use crate::platform::FakeVolumeBackend;
        let mut desk = DeskRuntime::new(OsServices {
            volume: Arc::new(FakeVolumeBackend::new(20)),
            app_volume: Arc::new(crate::platform::FakeAppVolumeBackend::new()),
            mic: Arc::new(crate::platform::FakeMicBackend::new()),
            synth: synth.clone(),
            media: Arc::new(crate::platform::FakeMediaObserver::default()),
            system: Box::new(NoSystemProbe),
            clock: || None,
            foreground: foreground.clone(),
        });
        desk.on_session_begin();
        desk
    }

    fn focus(foreground: &FakeForeground, id: &str) {
        *foreground.0.lock().unwrap() = Foreground::App {
            id: id.into(),
            name: id.into(),
        };
    }

    fn sent(synth: &FakeInputSynth) -> Vec<String> {
        synth.sent.lock().unwrap().clone()
    }

    fn text(t: MediaText) -> String {
        t.as_latin1().iter().map(|&b| char::from(b)).collect()
    }

    /// Ticks until the worker has reported `n` more results' worth of time, collecting output.
    fn settle(
        desk: &mut DeskRuntime,
        at: Duration,
        until: impl Fn(&[ActionFeedback]) -> bool,
    ) -> Vec<ActionFeedback> {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut feedback = Vec::new();
        loop {
            feedback.extend(desk.tick(at, &mut |_| {}).feedback);
            if until(&feedback) || std::time::Instant::now() > deadline {
                return feedback;
            }
            std::thread::sleep(ms(5));
        }
    }

    const fn button(button: u8, gesture_id: u16) -> LogicalInput {
        LogicalInput::ButtonPress { button, gesture_id }
    }

    #[test]
    fn labels_and_bindings_switch_together_in_the_same_tick() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let first = desk.tick(ms(0), &mut |_| {}).controls.unwrap();
        assert_eq!(text(first.profile), "", "General fallback is calm");
        focus(&fg, "chrome.exe");
        let pending = desk.tick(ms(100), &mut |_| {});
        assert_eq!(pending.controls, None, "not stable yet");
        assert_eq!(desk.bindings(), &Bindings::default());
        let out = desk.tick(ms(500), &mut |_| {});
        let labels = out.controls.expect("new labels in the commit tick");
        assert_eq!(text(labels.profile), "Browser");
        assert_eq!(text(labels.rotate), "Volume");
        assert_eq!(labels.buttons.map(text), ["Back", "Reload", "Forward"]);
        assert!(matches!(
            bound_action(desk.bindings(), &button(1, 1)),
            Some(Action::Shortcut(_))
        ));
        assert_eq!(desk.labels(), labels);
    }

    #[test]
    fn deliberate_input_commits_the_pending_app_before_it_resolves() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let _ = desk.tick(ms(0), &mut |_| {});
        focus(&fg, "chrome.exe");
        // 50 ms after focus moved, long before 400 ms: the press belongs to the browser.
        let _ = desk.tick(ms(10), &mut |_| {});
        desk.on_input(&button(1, 1), ms(50), &mut |_| {});
        let feedback = settle(&mut desk, ms(60), |f| !f.is_empty());
        let reload = if cfg!(target_os = "macos") {
            "Meta+R"
        } else {
            "Ctrl+R"
        };
        assert_eq!(sent(&synth), [reload]);
        assert_eq!(feedback[0].kind, FeedbackKind::Triggered);
        assert_eq!(text(desk.labels().profile), "Browser");
    }

    #[test]
    fn protected_suspends_shortcuts_with_an_error_and_keeps_system_actions() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        desk.apply_config(
            &config(|file| {
                override_of(file, crate::config::ProfileId::Browser).rotate =
                    Some(crate::config::RotateSpec::Shortcuts {
                        cw: "Ctrl+Tab".into(),
                        ccw: "Ctrl+Shift+Tab".into(),
                        label: "Tabs".into(),
                    });
            }),
            &mut |_| {},
        );
        desk.pin_profile(Some(&crate::config::ProfileRef::Builtin(
            crate::config::ProfileId::Browser,
        )));
        assert_eq!(text(desk.labels().profile), "Browser");
        assert!(
            desk.tick(ms(0), &mut |_| {}).feedback.is_empty(),
            "a pin is not an action"
        );
        *fg.0.lock().unwrap() = Foreground::Protected;
        // The press itself classifies Protected first, without waiting for a poll.
        let mut log = Vec::new();
        desk.on_input(&button(0, 3), ms(10), &mut |o| log.push(o.kind));
        let out = desk.tick(ms(10), &mut |_| {});
        assert_eq!(
            out.feedback,
            [ActionFeedback {
                action: ActionKind::Shortcut,
                kind: FeedbackKind::Error
            }]
        );
        assert_eq!(
            log,
            [
                ActivityEventKind::DeskActionRequested,
                ActivityEventKind::DeskActionFailed
            ]
        );
        let labels = out.controls.unwrap();
        assert_eq!(text(labels.profile), "Protected");
        assert!(labels.pinned);
        assert_eq!(text(labels.rotate), "");
        assert!(labels.buttons.iter().all(MediaText::is_empty));
        // The knob's shortcuts are suspended too: one Error for the gesture, no keys.
        assert!(!desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 4 },
            ms(20),
            &mut |_| {}
        ));
        for _ in 0..3 {
            let detent = LogicalInput::Detent {
                gesture_id: 4,
                direction: Direction::Cw,
            };
            assert!(!desk.on_input(&detent, ms(30), &mut |_| {}));
        }
        assert_eq!(desk.tick(ms(30), &mut |_| {}).feedback.len(), 1);
        // A system action still runs.
        desk.on_input(&LogicalInput::Press { gesture_id: 5 }, ms(40), &mut |_| {});
        let feedback = settle(&mut desk, ms(50), |f| !f.is_empty());
        assert_eq!(feedback[0].action, ActionKind::Mute);
        assert_eq!(feedback[0].kind, FeedbackKind::StateConfirmed);
        assert!(
            sent(&synth).is_empty(),
            "no key ever reached the protected surface"
        );
    }

    #[test]
    fn a_test_action_never_bypasses_protected() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        *fg.0.lock().unwrap() = Foreground::Protected;
        let shortcut: Shortcut = "Ctrl+M".parse().unwrap();
        let mut log = Vec::new();
        let (reply, mut response) = tauri::async_runtime::channel(1);
        desk.test(
            Action::Shortcut(shortcut),
            ms(0),
            &mut |o| log.push(o.kind),
            reply,
        );
        assert_eq!(response.try_recv().unwrap(), Outcome::error());
        desk.test(
            Action::Launch("Calculator".into()),
            ms(1),
            &mut |o| {
                log.push(o.kind);
            },
            tauri::async_runtime::channel(1).0,
        );
        let out = desk.tick(ms(2), &mut |_| {});
        assert_eq!(
            out.feedback.last().map(|f| f.kind),
            Some(FeedbackKind::Error)
        );
        assert_eq!(
            log,
            [
                ActivityEventKind::DeskActionRequested,
                ActivityEventKind::DeskActionFailed,
                ActivityEventKind::DeskActionRequested,
                ActivityEventKind::DeskActionFailed
            ]
        );
        assert_eq!(
            desk.last_action().map(|l| (l.action, l.kind)),
            Some((ActionToken::Launch, FeedbackKind::Error))
        );
        // A system action still runs, and no key ever reached the protected surface.
        desk.test(
            Action::ToggleMute,
            ms(10),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let feedback = settle(&mut desk, ms(20), |f| !f.is_empty());
        assert_eq!(feedback[0].kind, FeedbackKind::StateConfirmed);
        assert!(sent(&synth).is_empty());
    }

    #[test]
    fn a_rotate_test_follows_the_protected_rules_of_its_action() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        *fg.0.lock().unwrap() = Foreground::Protected;
        // The shortcut pair is refused, no key sent; the volume nudge is a system action and runs.
        let shortcut: Shortcut = "Ctrl+M".parse().unwrap();
        desk.test(
            Action::Shortcut(shortcut),
            ms(0),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        assert_eq!(
            desk.last_action().map(|l| l.kind),
            Some(FeedbackKind::Error)
        );
        let _ = desk.tick(ms(5), &mut |_| {});
        desk.test(
            Action::VolumeNudge { app: None },
            ms(10),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let feedback = settle(&mut desk, ms(20), |f| !f.is_empty());
        assert_eq!(feedback[0].action, ActionKind::Volume);
        assert_eq!(feedback[0].kind, FeedbackKind::StateConfirmed);
        assert!(sent(&synth).is_empty());
    }

    #[test]
    fn a_test_action_runs_in_an_ordinary_app() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        focus(&fg, "chrome.exe");
        let shortcut: Shortcut = "Ctrl+M".parse().unwrap();
        desk.test(
            Action::Shortcut(shortcut),
            ms(0),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let feedback = settle(&mut desk, ms(10), |f| !f.is_empty());
        assert_eq!(feedback[0].kind, FeedbackKind::Triggered);
        assert_eq!(sent(&synth), ["Ctrl+M"]);
    }

    #[test]
    fn a_gesture_keeps_the_binding_it_began_with() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        desk.apply_config(
            &config(|file| {
                override_of(file, crate::config::ProfileId::Browser).rotate =
                    Some(crate::config::RotateSpec::Shortcuts {
                        cw: "Ctrl+Tab".into(),
                        ccw: "Ctrl+Shift+Tab".into(),
                        label: "Tabs".into(),
                    });
            }),
            &mut |_| {},
        );
        focus(&fg, "chrome.exe");
        let _ = desk.tick(ms(0), &mut |_| {});
        let _ = desk.tick(ms(400), &mut |_| {});
        let start = LogicalInput::GestureStarted { gesture_id: 1 };
        assert!(
            !desk.on_input(&start, ms(500), &mut |_| {}),
            "a Tabs gesture is not volume"
        );
        let detent = |direction| LogicalInput::Detent {
            gesture_id: 1,
            direction,
        };
        assert!(!desk.on_input(&detent(Direction::Cw), ms(520), &mut |_| {}));
        // Simulated tick time does not advance the action worker's OS thread.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Tab"]);
        // Focus moves to the editor (a Volume knob) and commits mid-gesture. The gesture is not
        // retargeted to Volume, and its keys must not land in the editor: Context Lost, shown
        // once, remaining detents ignored (invariant 12).
        focus(&fg, "code.exe");
        let _ = desk.tick(ms(600), &mut |_| {});
        let _ = desk.tick(ms(1_000), &mut |_| {});
        assert_eq!(text(desk.labels().rotate), "Volume");
        for direction in [Direction::Cw, Direction::Ccw] {
            assert!(
                !desk.on_input(&detent(direction), ms(1_100), &mut |_| {}),
                "still the Tabs gesture, never the volume loop"
            );
        }
        assert!(!desk.on_input(
            &LogicalInput::GestureEnded { gesture_id: 1 },
            ms(1_200),
            &mut |_| {}
        ));
        let feedback = settle(&mut desk, ms(1_300), |f| !f.is_empty());
        assert_eq!(sent(&synth), ["Ctrl+Tab"], "nothing after focus moved");
        assert_eq!(
            feedback.iter().map(|f| f.kind).collect::<Vec<_>>(),
            [FeedbackKind::Error],
            "Context Lost is shown once, no badge per detent"
        );

        // The next gesture is a Volume gesture, and stays one after the browser comes back.
        assert!(desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 2 },
            ms(1_300),
            &mut |_| {}
        ));
        focus(&fg, "chrome.exe");
        let _ = desk.tick(ms(1_400), &mut |_| {});
        let _ = desk.tick(ms(1_800), &mut |_| {});
        assert_eq!(text(desk.labels().rotate), "Tabs");
        let detent = LogicalInput::Detent {
            gesture_id: 2,
            direction: Direction::Cw,
        };
        assert!(
            desk.on_input(&detent, ms(1_900), &mut |_| {}),
            "the volume loop owns it"
        );
        assert!(desk.on_input(
            &LogicalInput::GestureEnded { gesture_id: 2 },
            ms(2_000),
            &mut |_| {}
        ));
        assert_eq!(sent(&synth).len(), 1);
    }

    #[test]
    fn protected_mid_gesture_stops_the_knob_keys() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        desk.apply_config(
            &config(|file| {
                override_of(file, crate::config::ProfileId::Browser).rotate =
                    Some(crate::config::RotateSpec::Shortcuts {
                        cw: "Ctrl+Tab".into(),
                        ccw: "Ctrl+Shift+Tab".into(),
                        label: "Tabs".into(),
                    });
            }),
            &mut |_| {},
        );
        focus(&fg, "brave.exe");
        let start = LogicalInput::GestureStarted { gesture_id: 1 };
        assert!(!desk.on_input(&start, ms(0), &mut |_| {}));
        *fg.0.lock().unwrap() = Foreground::Protected;
        let _ = desk.tick(ms(100), &mut |_| {});
        for _ in 0..2 {
            let detent = LogicalInput::Detent {
                gesture_id: 1,
                direction: Direction::Cw,
            };
            assert!(!desk.on_input(&detent, ms(150), &mut |_| {}));
        }
        let out = desk.tick(ms(200), &mut |_| {});
        assert_eq!(out.feedback.len(), 1, "one Error for the gesture");
        assert_eq!(out.feedback[0].kind, FeedbackKind::Error);
        std::thread::sleep(ms(20));
        assert!(sent(&synth).is_empty());
    }

    #[test]
    fn a_failing_knob_shortcut_shows_one_error_per_gesture() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Err(ActionError::PermissionRequired)));
        let mut desk = desk_with(&fg, &synth);
        desk.apply_config(
            &config(|file| {
                override_of(file, crate::config::ProfileId::Browser).rotate =
                    Some(crate::config::RotateSpec::Shortcuts {
                        cw: "Ctrl+Tab".into(),
                        ccw: "Ctrl+Shift+Tab".into(),
                        label: "Tabs".into(),
                    });
            }),
            &mut |_| {},
        );
        focus(&fg, "firefox.exe");
        for gesture_id in [1, 2] {
            let mut log = Vec::new();
            desk.on_input(
                &LogicalInput::GestureStarted { gesture_id },
                ms(0),
                &mut |o| log.push(o.kind),
            );
            for _ in 0..3 {
                let detent = LogicalInput::Detent {
                    gesture_id,
                    direction: Direction::Ccw,
                };
                desk.on_input(&detent, ms(10), &mut |o| log.push(o.kind));
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            let mut feedback = Vec::new();
            while synth.sent.lock().unwrap().len() < 3 * usize::from(gesture_id) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(ms(5));
            }
            std::thread::sleep(ms(20));
            feedback.extend(desk.tick(ms(20), &mut |o| log.push(o.kind)).feedback);
            assert_eq!(
                feedback,
                [ActionFeedback {
                    action: ActionKind::Shortcut,
                    kind: FeedbackKind::Error
                }],
                "gesture {gesture_id}"
            );
            assert_eq!(log, [ActivityEventKind::DeskActionPermissionRequired]);
            assert!(desk.last_action().unwrap().permission_required);
            desk.on_input(
                &LogicalInput::GestureEnded { gesture_id },
                ms(30),
                &mut |_| {},
            );
        }
    }

    #[test]
    fn a_double_press_cycles_through_every_view_and_wraps() {
        let mut desk = runtime(Arc::default()).with_display(DisplaySettings {
            secondary_view: SecondaryView::Cycle,
            ..DisplaySettings::default()
        });
        let mut seen = vec![desk.mode()];
        for id in 1..=DisplayMode::ALL.len() as u16 {
            desk.on_input(
                &LogicalInput::DoublePress { gesture_id: id },
                ms(0),
                &mut |_| {},
            );
            seen.push(desk.mode());
        }
        assert_eq!(&seen[..5], &DisplayMode::ALL);
        assert_eq!(seen[5], DisplayMode::Asa, "wraps back to Asa");
        assert!(
            desk.tick(ms(0), &mut |_| {}).feedback.is_empty(),
            "not an action"
        );
    }

    #[test]
    fn a_rebound_double_press_runs_that_action_and_an_unbound_one_does_nothing() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let switched = config(|file| {
            override_of(file, crate::config::ProfileId::General).double_press =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::Shortcut {
                        keys: "Ctrl+Shift+K".into(),
                    }),
                    label: None,
                });
        });
        desk.apply_config(&switched, &mut |_| {});
        let mode = desk.mode();
        desk.on_input(
            &LogicalInput::DoublePress { gesture_id: 1 },
            ms(10),
            &mut |_| {},
        );
        assert_eq!(
            desk.mode(),
            mode,
            "a rebound double press does not switch view"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Shift+K"]);

        let cleared = config(|file| {
            override_of(file, crate::config::ProfileId::General).double_press =
                Some(crate::config::SlotSpec {
                    action: None,
                    label: None,
                });
        });
        desk.apply_config(&cleared, &mut |_| {});
        desk.on_input(
            &LogicalInput::DoublePress { gesture_id: 2 },
            ms(30),
            &mut |_| {},
        );
        assert_eq!(desk.mode(), mode);
        assert_eq!(
            sent(&synth),
            ["Ctrl+Shift+K"],
            "an unbound double press does nothing"
        );
    }

    fn double_press(desk: &mut DeskRuntime, id: u16) {
        desk.on_input(
            &LogicalInput::DoublePress { gesture_id: id },
            ms(0),
            &mut |_| {},
        );
    }

    #[test]
    fn a_double_press_toggles_between_the_default_and_the_chosen_view() {
        let mut desk = runtime(Arc::default());
        assert_eq!(
            desk.mode(),
            DisplayMode::Asa,
            "default config starts on Asa"
        );
        double_press(&mut desk, 1);
        assert_eq!(desk.mode(), DisplayMode::System);
        double_press(&mut desk, 2);
        assert_eq!(desk.mode(), DisplayMode::Asa);
    }

    #[test]
    fn a_double_press_from_any_other_view_returns_to_the_default() {
        let mut desk = runtime(Arc::default()).with_display(DisplaySettings {
            default_view: View::Clock,
            secondary_view: SecondaryView::View(View::Media),
            ..DisplaySettings::default()
        });
        assert_eq!(
            desk.mode(),
            DisplayMode::Clock,
            "starts on the configured default"
        );
        desk.set_mode(DisplayMode::Volume, &mut |_| {});
        double_press(&mut desk, 1);
        assert_eq!(desk.mode(), DisplayMode::Clock);
        double_press(&mut desk, 2);
        assert_eq!(desk.mode(), DisplayMode::Media);
    }

    #[test]
    fn moving_the_default_view_takes_the_device_there_but_other_changes_do_not() {
        let mut desk = runtime(Arc::default());
        let mut log = Vec::new();
        let mut moved = DisplaySettings {
            default_view: View::Clock,
            ..DisplaySettings::default()
        };
        desk.apply_display(moved, &mut |o| log.push(o.kind));
        assert_eq!(desk.mode(), DisplayMode::Clock);
        assert_eq!(log, [ActivityEventKind::DisplayModeChanged]);

        desk.set_mode(DisplayMode::Volume, &mut |_| {});
        moved.secondary_view = SecondaryView::Cycle;
        desk.apply_display(moved, &mut |o| log.push(o.kind));
        assert_eq!(
            desk.mode(),
            DisplayMode::Volume,
            "only the double-press view changed"
        );
    }

    #[test]
    fn now_playing_is_sent_once_per_change_and_again_for_a_new_session() {
        use crate::platform::{FakeMediaObserver, NowPlaying};
        let media = Arc::new(FakeMediaObserver::default());
        let mut desk = runtime(Arc::clone(&media));
        desk.on_session_begin();
        assert_eq!(
            desk.tick(ms(0), &mut |_| {}).media_info,
            Some(None),
            "clears first"
        );
        assert_eq!(
            desk.tick(ms(100), &mut |_| {}).media_info,
            None,
            "unchanged"
        );

        *media.now_playing.lock().unwrap() = Some(NowPlaying {
            title: "Song".into(),
            artist: "Band".into(),
        });
        let sent = desk
            .tick(ms(1_000), &mut |_| {})
            .media_info
            .flatten()
            .unwrap();
        assert_eq!(sent.title.as_latin1(), b"Song");
        assert_eq!(sent.artist.as_latin1(), b"Band");
        assert_eq!(desk.tick(ms(1_100), &mut |_| {}).media_info, None);

        desk.on_session_begin();
        assert!(desk.tick(ms(1_200), &mut |_| {}).media_info.is_some());
    }

    #[test]
    fn control_labels_follow_the_bindings_once_per_session() {
        let mut desk = runtime(Arc::default());
        desk.on_session_begin();
        let labels = desk.tick(ms(0), &mut |_| {}).controls.unwrap();
        assert_eq!(labels.rotate.as_latin1(), b"Volume");
        assert_eq!(labels.press.as_latin1(), b"Mute");
        assert_eq!(labels.hold.as_latin1(), b"");
        let buttons = labels.buttons.map(|b| b.as_latin1().to_vec());
        assert_eq!(
            buttons,
            [
                b"Previous".to_vec(),
                b"Play/Pause".to_vec(),
                b"Next".to_vec()
            ]
        );
        assert_eq!(desk.tick(ms(100), &mut |_| {}).controls, None, "unchanged");
        desk.on_session_begin();
        assert!(desk.tick(ms(200), &mut |_| {}).controls.is_some());

        let launch = Action::Launch("/Applications/Spotify.app".into());
        assert_eq!(launch.label(), "Spotify", "an app name, not a path");
    }

    #[test]
    fn press_and_hold_follow_the_bindings_and_rotation_does_not() {
        let bindings = Bindings::default();
        assert_eq!(
            bound_action(&bindings, &LogicalInput::Press { gesture_id: 1 }),
            Some(&Action::ToggleMute)
        );
        assert_eq!(
            bound_action(&bindings, &LogicalInput::Hold { gesture_id: 2 }),
            None
        );
        assert_eq!(
            bound_action(&bindings, &LogicalInput::GestureStarted { gesture_id: 3 }),
            None
        );
        let press = |button| LogicalInput::ButtonPress {
            button,
            gesture_id: 4,
        };
        assert_eq!(
            bound_action(&bindings, &press(0)),
            Some(&Action::PreviousTrack)
        );
        assert_eq!(bound_action(&bindings, &press(2)), Some(&Action::NextTrack));
        assert_eq!(bound_action(&bindings, &press(3)), None, "no such button");
        let hold = LogicalInput::ButtonHold {
            button: 0,
            gesture_id: 5,
        };
        assert_eq!(bound_action(&bindings, &hold), None, "unbound by default");
        let mut bound = Bindings::default();
        bound.buttons[0].hold = Slot::bound(Action::ToggleMute);
        assert_eq!(bound_action(&bound, &hold), Some(&Action::ToggleMute));
    }

    /// The built-ins with `edit` applied to their file, as the device thread would receive it.
    fn config(edit: impl FnOnce(&mut crate::config::ConfigFile)) -> ResolvedConfig {
        let mut file = crate::config::ConfigFile::default();
        edit(&mut file);
        crate::config::resolve::resolve(profile::builtins(), &file).unwrap()
    }

    fn override_of(
        file: &mut crate::config::ConfigFile,
        id: crate::config::ProfileId,
    ) -> &mut crate::config::ProfileOverride {
        file.profiles.entry(id).or_default()
    }

    #[test]
    fn apply_config_resends_the_labels_even_when_they_are_identical() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        assert!(desk.tick(ms(0), &mut |_| {}).controls.is_some());
        assert_eq!(
            desk.tick(ms(10), &mut |_| {}).controls,
            None,
            "nothing changed"
        );
        // Saving without a label change still re-sends them.
        let same = config(|_| {});
        desk.apply_config(&same, &mut |_| {});
        assert_eq!(desk.bindings().hold.action, None);
        let again = desk.tick(ms(20), &mut |_| {}).controls;
        assert_eq!(again, Some(desk.labels()), "re-sent although identical");
        assert_eq!(
            desk.tick(ms(30), &mut |_| {}).controls,
            None,
            "and only once"
        );
    }

    #[test]
    fn apply_config_swaps_labels_live_and_keeps_the_pin() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let _ = desk.tick(ms(0), &mut |_| {});
        desk.pin_profile(Some(&crate::config::ProfileRef::Builtin(
            crate::config::ProfileId::General,
        )));
        assert!(desk.context().pinned());
        let renamed = config(|file| {
            override_of(file, crate::config::ProfileId::General).buttons[0].press =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::NextTrack),
                    label: Some("Skip".into()),
                });
        });
        desk.apply_config(&renamed, &mut |_| {});
        assert!(desk.context().pinned(), "the pin survives");
        let labels = desk.tick(ms(20), &mut |_| {}).controls.unwrap();
        assert_eq!(labels.buttons.map(text), ["Skip", "Play/Pause", "Next"]);
    }

    #[test]
    fn a_gesture_in_progress_keeps_its_keys_after_a_rebind() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        desk.apply_config(
            &config(|file| {
                override_of(file, crate::config::ProfileId::Browser).rotate =
                    Some(crate::config::RotateSpec::Shortcuts {
                        cw: "Ctrl+Tab".into(),
                        ccw: "Ctrl+Shift+Tab".into(),
                        label: "Tabs".into(),
                    });
            }),
            &mut |_| {},
        );
        focus(&fg, "chrome.exe");
        let _ = desk.tick(ms(0), &mut |_| {});
        let _ = desk.tick(ms(400), &mut |_| {});
        assert!(!desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 1 },
            ms(500),
            &mut |_| {}
        ));
        let rebound = config(|file| {
            override_of(file, crate::config::ProfileId::Browser).rotate =
                Some(crate::config::RotateSpec::Shortcuts {
                    cw: "Ctrl+Right".into(),
                    ccw: "Ctrl+Left".into(),
                    label: "Seek".into(),
                });
        });
        desk.apply_config(&rebound, &mut |_| {});
        assert_eq!(text(desk.labels().rotate), "Seek");
        let detent = LogicalInput::Detent {
            gesture_id: 1,
            direction: Direction::Cw,
        };
        assert!(!desk.on_input(&detent, ms(520), &mut |_| {}));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Tab"], "the keys it began with");
        let _ = desk.on_input(
            &LogicalInput::GestureEnded { gesture_id: 1 },
            ms(600),
            &mut |_| {},
        );
        // The next gesture picks up the new binding.
        let _ = desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 2 },
            ms(700),
            &mut |_| {},
        );
        let detent = LogicalInput::Detent {
            gesture_id: 2,
            direction: Direction::Cw,
        };
        let _ = desk.on_input(&detent, ms(720), &mut |_| {});
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Tab", "Ctrl+Right"]);
    }

    #[test]
    fn the_picker_offers_the_pinned_profiles_and_a_pick_pins_one_and_is_answered() {
        use solmarin_model::picker::ProfilePick;
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let pinned = config(|file| {
            let _ = crate::config::profiles::set_pin_cycle(
                file,
                &crate::config::ProfileRef::Builtin(crate::config::ProfileId::Zoom),
                false,
            );
            let _ = crate::config::profiles::set_pin_cycle(
                file,
                &crate::config::ProfileRef::Builtin(crate::config::ProfileId::Codex),
                true,
            );
        });
        desk.apply_config(&pinned, &mut |_| {});
        let out = desk
            .tick(ms(0), &mut |_| {})
            .picker
            .expect("sent once per session");
        let names: Vec<String> = out.names[..usize::from(out.count)]
            .iter()
            .map(|n| String::from_utf8_lossy(n.as_latin1()).into_owned())
            .collect();
        assert_eq!(
            names,
            ["General", "Browser", "Code", "Media", "Teams", "Codex"],
            "pinned profiles in list order; Zoom was taken off, Codex put on"
        );
        assert_eq!(out.selected, 0, "following the app: Auto");
        assert!(
            desk.tick(ms(20), &mut |_| {}).picker.is_none(),
            "unchanged is not resent"
        );

        // A pick from the list the device saw pins that profile, and the answer says so.
        desk.on_profile_pick(ProfilePick {
            generation: out.generation,
            index: 3,
        });
        assert!(desk.context().pinned());
        let answer = desk
            .tick(ms(40), &mut |_| {})
            .picker
            .expect("a pick is always answered");
        assert_eq!((answer.generation, answer.selected), (out.generation, 3));
        assert_eq!(text(desk.labels().profile), "Code");

        // Auto follows the app in front again.
        desk.on_profile_pick(ProfilePick {
            generation: out.generation,
            index: 0,
        });
        assert!(!desk.context().pinned());
        assert_eq!(desk.tick(ms(60), &mut |_| {}).picker.unwrap().selected, 0);

        // A pick made from an older list is not applied, but still answered with the truth.
        desk.on_profile_pick(ProfilePick {
            generation: out.generation.wrapping_add(1),
            index: 2,
        });
        assert!(!desk.context().pinned(), "a stale pick pins nothing");
        assert_eq!(desk.tick(ms(80), &mut |_| {}).picker.unwrap().selected, 0);
    }

    #[test]
    fn a_pick_that_drops_the_desktops_own_pin_from_the_list_is_still_confirmable() {
        use solmarin_model::picker::ProfilePick;
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        // Codex is not pinned to the device, but the desktop pins it: it is appended as an extra.
        let first = desk.tick(ms(0), &mut |_| {}).picker.unwrap();
        desk.pin_profile(Some(&crate::config::ProfileRef::Builtin(
            crate::config::ProfileId::Codex,
        )));
        let with_extra = desk.tick(ms(20), &mut |_| {}).picker.unwrap();
        assert_eq!(with_extra.count, first.count + 1);
        // The device picks another entry from that list: the extra goes, the answer must confirm.
        desk.on_profile_pick(ProfilePick {
            generation: with_extra.generation,
            index: 2,
        });
        let answer = desk.tick(ms(40), &mut |_| {}).picker.unwrap();
        assert_eq!(answer.count, first.count);
        assert_eq!(answer.selected, 2);
        assert_eq!(
            answer.generation, with_extra.generation,
            "the picked-from generation still names the surviving indexes"
        );
    }

    #[test]
    fn a_reordered_list_is_a_new_generation() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let before = desk.tick(ms(0), &mut |_| {}).picker.unwrap();
        let unpinned = config(|file| {
            let _ = crate::config::profiles::set_pin_cycle(
                file,
                &crate::config::ProfileRef::Builtin(crate::config::ProfileId::Browser),
                false,
            );
        });
        desk.apply_config(&unpinned, &mut |_| {});
        let after = desk.tick(ms(20), &mut |_| {}).picker.unwrap();
        assert_ne!(
            after.generation, before.generation,
            "an index in the middle now means another profile"
        );
    }

    #[test]
    fn a_pick_in_a_protected_context_changes_nothing_and_confirms_nothing() {
        use solmarin_model::picker::ProfilePick;
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let out = desk.tick(ms(0), &mut |_| {}).picker.unwrap();
        *fg.0.lock().unwrap() = Foreground::Protected;
        let _ = desk.tick(ms(10_000), &mut |_| {});
        assert!(desk.context().protected());
        desk.on_profile_pick(ProfilePick {
            generation: out.generation,
            index: 3,
        });
        assert!(!desk.context().pinned(), "no pin under Protected");
        let answer = desk.tick(ms(10_020), &mut |_| {}).picker.expect("answered");
        assert_eq!(
            answer.selected, 0,
            "nothing was applied, so nothing to confirm"
        );
    }

    #[test]
    fn hold_labels_cover_only_the_buttons_whose_hold_does_something() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let holds = desk
            .tick(ms(0), &mut |_| {})
            .holds
            .expect("sent once per session");
        let labels: Vec<String> = holds.buttons.map(text).into();
        // Nothing is bound to the side buttons' Hold in General; the middle one mutes every microphone.
        assert_eq!(labels, ["", "Mic mute", ""]);
        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).buttons[0].hold =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::SystemMute),
                    label: None,
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        let holds = desk
            .tick(ms(20), &mut |_| {})
            .holds
            .expect("re-sent on a binding change");
        assert_eq!(text(holds.buttons[0]), "Mute");
    }

    #[test]
    fn knob_hold_runs_only_when_bound_and_held_turn_follows_the_profile() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        desk.on_session_begin();
        assert_eq!(
            desk.tick(ms(0), &mut |_| {}).held_turn_picker,
            Some(true),
            "the default is the picker"
        );
        assert_eq!(desk.tick(ms(10), &mut |_| {}).held_turn_picker, None);
        assert!(!desk.on_input(&LogicalInput::Hold { gesture_id: 1 }, ms(20), &mut |_| {}));
        assert!(sent(&synth).is_empty(), "an unbound knob Hold does nothing");

        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).hold =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::Shortcut {
                        keys: "Ctrl+M".into(),
                    }),
                    label: None,
                });
            override_of(file, crate::config::ProfileId::General).held_rotate =
                Some(crate::config::RotateSpec::Shortcuts {
                    cw: "Ctrl+Right".into(),
                    ccw: "Ctrl+Left".into(),
                    label: "Seek".into(),
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        assert_eq!(desk.tick(ms(30), &mut |_| {}).held_turn_picker, Some(false));
        assert_eq!(text(desk.labels().hold), "Ctrl+M");
        desk.on_input(&LogicalInput::Hold { gesture_id: 2 }, ms(40), &mut |_| {});
        assert!(!desk.on_input(
            &LogicalInput::PressedGestureStarted { gesture_id: 3 },
            ms(50),
            &mut |_| {}
        ));
        assert!(!desk.on_input(
            &LogicalInput::PressedDetent {
                gesture_id: 3,
                direction: Direction::Cw,
            },
            ms(60),
            &mut |_| {}
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+M", "Ctrl+Right"]);

        focus(&fg, "chrome.exe");
        let _ = desk.tick(ms(500), &mut |_| {});
        assert_eq!(
            desk.tick(ms(900), &mut |_| {}).held_turn_picker,
            Some(true),
            "Browser still uses the picker, so the mode is sent again"
        );
    }

    /// A desk whose General knob drives `spotify.exe`'s volume, over the given app backend.
    fn app_volume_desk(
        fg: &Arc<FakeForeground>,
        app_volume: crate::platform::FakeAppVolumeBackend,
    ) -> (DeskRuntime, Arc<crate::platform::FakeVolumeBackend>) {
        use crate::platform::system::NoSystemProbe;
        let system = Arc::new(crate::platform::FakeVolumeBackend::new(20));
        let mut desk = DeskRuntime::new(OsServices {
            volume: system.clone(),
            app_volume: Arc::new(app_volume),
            mic: Arc::new(crate::platform::FakeMicBackend::new()),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media: Arc::new(crate::platform::FakeMediaObserver::default()),
            system: Box::new(NoSystemProbe),
            clock: || None,
            foreground: fg.clone(),
        });
        desk.on_session_begin();
        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).rotate =
                Some(crate::config::RotateSpec::AppVolume {
                    app: "Spotify.exe".into(),
                    label: Some("Spotify".into()),
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        (desk, system)
    }

    /// One app-volume gesture of `detents` clockwise detents; returns every feedback it caused.
    fn spin_app_volume(desk: &mut DeskRuntime, detents: usize) -> Vec<ActionFeedback> {
        assert!(!desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 1 },
            ms(0),
            &mut |_| {}
        ));
        for _ in 0..detents {
            let detent = LogicalInput::Detent {
                gesture_id: 1,
                direction: Direction::Cw,
            };
            assert!(
                !desk.on_input(&detent, ms(10), &mut |_| {}),
                "never the system volume loop"
            );
        }
        assert!(!desk.on_input(
            &LogicalInput::GestureEnded { gesture_id: 1 },
            ms(20),
            &mut |_| {}
        ));
        let feedback = settle(desk, ms(30), |f| !f.is_empty());
        // Nothing more arrives later: one feedback per gesture.
        std::thread::sleep(ms(30));
        let late = desk.tick(ms(60), &mut |_| {}).feedback;
        assert!(late.is_empty(), "{late:?}");
        feedback
    }

    const VOLUME: fn(FeedbackKind) -> ActionFeedback = |kind| ActionFeedback {
        action: ActionKind::Volume,
        kind,
    };

    #[test]
    fn an_app_volume_gesture_steps_the_app_and_reports_once_confirmed() {
        let fg = Arc::new(FakeForeground::default());
        let (mut desk, system) = app_volume_desk(
            &fg,
            crate::platform::FakeAppVolumeBackend::new().with_session("spotify.exe", 50),
        );
        assert_eq!(text(desk.labels().rotate), "Spotify");
        let mut log = Vec::new();
        assert!(!desk.on_input(
            &LogicalInput::GestureStarted { gesture_id: 1 },
            ms(0),
            &mut |o| log.push(o.kind)
        ));
        for _ in 0..3 {
            let detent = LogicalInput::Detent {
                gesture_id: 1,
                direction: Direction::Cw,
            };
            desk.on_input(&detent, ms(10), &mut |o| log.push(o.kind));
        }
        desk.on_input(
            &LogicalInput::GestureEnded { gesture_id: 1 },
            ms(20),
            &mut |o| log.push(o.kind),
        );
        let mut feedback = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while feedback.is_empty() && std::time::Instant::now() < deadline {
            feedback.extend(desk.tick(ms(30), &mut |o| log.push(o.kind)).feedback);
            std::thread::sleep(ms(5));
        }
        assert_eq!(feedback, [VOLUME(FeedbackKind::StateConfirmed)]);
        assert_eq!(log, [ActivityEventKind::DeskActionConfirmed]);
        assert_eq!(system.read(), Ok(20), "the system volume is untouched");
        assert_eq!(
            desk.last_action().map(|l| (l.action, l.kind)),
            Some((ActionToken::AppVolume, FeedbackKind::StateConfirmed))
        );
    }

    #[test]
    fn an_app_volume_gesture_lands_on_the_app() {
        let fg = Arc::new(FakeForeground::default());
        let backend =
            Arc::new(crate::platform::FakeAppVolumeBackend::new().with_session("spotify.exe", 50));
        let mut desk = DeskRuntime::new(OsServices {
            volume: Arc::new(crate::platform::FakeVolumeBackend::new(20)),
            app_volume: backend.clone(),
            mic: Arc::new(crate::platform::FakeMicBackend::new()),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media: Arc::new(crate::platform::FakeMediaObserver::default()),
            system: Box::new(crate::platform::system::NoSystemProbe),
            clock: || None,
            foreground: fg.clone(),
        });
        desk.on_session_begin();
        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).rotate =
                Some(crate::config::RotateSpec::AppVolume {
                    app: "spotify.exe".into(),
                    label: None,
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        assert_eq!(
            spin_app_volume(&mut desk, 3),
            [VOLUME(FeedbackKind::StateConfirmed)]
        );
        use crate::platform::AppVolumeBackend;
        assert_eq!(backend.read("spotify.exe"), Ok(56));
    }

    #[test]
    fn an_app_volume_gesture_reports_the_least_confirmed_detent() {
        let fg = Arc::new(FakeForeground::default());
        let (mut desk, _) = app_volume_desk(
            &fg,
            crate::platform::FakeAppVolumeBackend::unreadable_after_write()
                .with_session("spotify.exe", 50),
        );
        assert_eq!(
            spin_app_volume(&mut desk, 2),
            [VOLUME(FeedbackKind::Unverified)]
        );
    }

    #[test]
    fn an_app_without_a_session_shows_one_error_per_gesture_and_no_second_feedback() {
        let fg = Arc::new(FakeForeground::default());
        let (mut desk, system) = app_volume_desk(&fg, crate::platform::FakeAppVolumeBackend::new());
        assert_eq!(spin_app_volume(&mut desk, 4), [VOLUME(FeedbackKind::Error)]);
        assert_eq!(system.read(), Ok(20));
    }

    #[test]
    fn unsupported_app_volume_is_one_error_and_the_system_volume_is_unchanged() {
        let fg = Arc::new(FakeForeground::default());
        let unsupported = crate::platform::ActionAvailability::Unsupported {
            reason: "Per-app volume isn't available on macOS".into(),
        };
        let (mut desk, system) = app_volume_desk(
            &fg,
            crate::platform::FakeAppVolumeBackend::with_availability(unsupported),
        );
        assert_eq!(spin_app_volume(&mut desk, 3), [VOLUME(FeedbackKind::Error)]);
        assert_eq!(system.read(), Ok(20), "never falls back to system volume");
        assert_eq!(system.read_mute(), Ok(false));
    }

    #[test]
    fn app_volume_still_runs_under_protected() {
        let fg = Arc::new(FakeForeground::default());
        let (mut desk, _) = app_volume_desk(
            &fg,
            crate::platform::FakeAppVolumeBackend::new().with_session("spotify.exe", 50),
        );
        *fg.0.lock().unwrap() = Foreground::Protected;
        let _ = desk.tick(ms(0), &mut |_| {});
        assert_eq!(text(desk.labels().rotate), "Spotify", "not suspended");
        assert_eq!(
            spin_app_volume(&mut desk, 2),
            [VOLUME(FeedbackKind::StateConfirmed)]
        );
    }

    #[test]
    fn a_bound_button_hold_runs_and_the_middle_hold_mutes_mics() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).buttons[0].hold =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::Shortcut {
                        keys: "Ctrl+Shift+K".into(),
                    }),
                    label: None,
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        let hold = |button| LogicalInput::ButtonHold {
            button,
            gesture_id: 1,
        };
        desk.on_input(&hold(0), ms(10), &mut |_| {});
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Shift+K"]);
        assert!(!desk.context().pinned());
        desk.on_input(&hold(1), ms(20), &mut |_| {});
        assert!(
            !desk.context().pinned(),
            "middle Hold must never change profile"
        );
        let feedback = settle(&mut desk, ms(30), |f| !f.is_empty());
        assert!(feedback
            .iter()
            .any(|f| f.action == solmarin_model::desk::ActionKind::Mute));
        assert_eq!(sent(&synth).len(), 1);
    }

    #[test]
    fn rebinding_the_middle_hold_runs_that_action() {
        let fg = Arc::new(FakeForeground::default());
        let synth = Arc::new(FakeInputSynth::new(Ok(())));
        let mut desk = desk_with(&fg, &synth);
        let bound = config(|file| {
            override_of(file, crate::config::ProfileId::General).buttons[1].hold =
                Some(crate::config::SlotSpec {
                    action: Some(crate::config::ActionSpec::Shortcut {
                        keys: "Ctrl+Shift+M".into(),
                    }),
                    label: None,
                });
        });
        desk.apply_config(&bound, &mut |_| {});
        desk.on_input(
            &LogicalInput::ButtonHold {
                button: 1,
                gesture_id: 1,
            },
            ms(10),
            &mut |_| {},
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while sent(&synth).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(ms(1));
        }
        assert_eq!(sent(&synth), ["Ctrl+Shift+M"]);
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn recovery_lost_status_refreshes_within_the_restore_budget() {
        let mut publisher = StatusPublisher::default();
        publisher.set_mode(DisplayMode::Volume);
        let _lost = publisher.due(None, Duration::ZERO).unwrap();
        let retried = (1..10).find_map(|second| publisher.due(None, Duration::from_secs(second)));
        assert_eq!(retried.map(|status| status.mode), Some(DisplayMode::Volume));
    }
}

#[cfg(test)]
mod mic_tests {
    use super::*;
    use crate::platform::system::NoSystemProbe;
    use crate::platform::{
        FakeAppVolumeBackend, FakeForeground, FakeInputSynth, FakeMediaObserver, FakeMicBackend,
        FakeMicQuirk, FakeVolumeBackend,
    };

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn desk(mic: &Arc<FakeMicBackend>) -> DeskRuntime {
        let mut desk = DeskRuntime::new(OsServices {
            volume: Arc::new(FakeVolumeBackend::new(20)),
            app_volume: Arc::new(FakeAppVolumeBackend::new()),
            mic: mic.clone(),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media: Arc::new(FakeMediaObserver::default()),
            system: Box::new(NoSystemProbe),
            clock: || None,
            foreground: Arc::new(FakeForeground::default()),
        });
        desk.on_session_begin();
        desk
    }

    fn two_mics() -> Arc<FakeMicBackend> {
        Arc::new(
            FakeMicBackend::new()
                .with_device("Built-in", FakeMicQuirk::Works)
                .with_device("USB headset", FakeMicQuirk::Works),
        )
    }

    fn tick(desk: &mut DeskRuntime, at: u64) -> DeskOutput {
        desk.tick(ms(at), &mut |_| {})
    }

    fn wait_for_outcome(desk: &mut DeskRuntime, from: u64) -> (DeskOutput, u64) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut at = from;
        loop {
            at += 10;
            let out = tick(desk, at);
            if !out.feedback.is_empty() || Instant::now() > deadline {
                return (out, at);
            }
            std::thread::sleep(ms(5));
        }
    }

    #[test]
    fn an_unreadable_or_absent_microphone_sends_nothing_and_claims_nothing() {
        let mic = Arc::new(FakeMicBackend::new());
        let mut desk = desk(&mic);
        assert_eq!(
            tick(&mut desk, 0).mic,
            None,
            "unknown is the device's default"
        );
        assert_eq!(desk.mic().0, MicState::UNKNOWN);
    }

    #[test]
    fn the_state_is_sent_when_it_changes_and_refreshed_with_the_status() {
        let mic = two_mics();
        let mut desk = desk(&mic);
        let first = tick(&mut desk, 0).mic.expect("a known state is sent");
        assert_eq!(first.muted, Some(false));
        assert_eq!(first.in_use, None);
        assert_eq!(tick(&mut desk, 100).mic, None, "unchanged, no refresh due");
        // The status refresh (about once a second) carries the mic state too, so a lost message heals.
        assert_eq!(tick(&mut desk, 1_200).mic, Some(first));

        mic.set_in_use(Some(true));
        let out = tick(&mut desk, 2_400);
        assert_eq!(
            out.mic.map(|m| (m.muted, m.in_use)),
            Some((Some(false), Some(true)))
        );
        assert!(out.mic.unwrap().is_live(), "in use and unmuted is Live");
    }

    #[test]
    fn a_new_session_starts_from_unknown_and_sends_again() {
        let mic = two_mics();
        let mut desk = desk(&mic);
        let state = tick(&mut desk, 0).mic;
        assert!(state.is_some());
        desk.on_session_end();
        desk.on_session_begin();
        assert_eq!(tick(&mut desk, 100).mic, state);
    }

    #[test]
    fn incomplete_coverage_clears_confirmed_mute_before_the_next_sample() {
        let mic = two_mics();
        let mut desk = desk(&mic);
        let _ = tick(&mut desk, 0);
        mic.set_mute(true, crate::platform::InputGuard::always())
            .unwrap();
        assert_eq!(tick(&mut desk, 1_100).mic.unwrap().muted, Some(true));

        let mut devices = mic.devices().unwrap();
        devices.push(MicDevice {
            name: "Unverified microphone coverage".into(),
            mute: crate::platform::MicMute::Unreadable,
            capturing: None,
        });
        desk.on_mic_change(MicChange {
            devices,
            origin: crate::platform::ChangeOrigin::EndpointRebind,
        });
        assert_eq!(tick(&mut desk, 1_110).mic, Some(MicState::UNKNOWN));
        assert_eq!(desk.mic().0.muted, None);

        desk.on_mic_change(MicChange {
            devices: mic.devices().unwrap(),
            origin: crate::platform::ChangeOrigin::EndpointRebind,
        });
        assert_eq!(tick(&mut desk, 1_120).mic.unwrap().muted, Some(true));
    }

    #[test]
    fn mic_mute_confirms_only_when_every_device_reads_muted_and_names_what_stayed_live() {
        let mic = Arc::new(
            FakeMicBackend::new()
                .with_device("Built-in", FakeMicQuirk::Works)
                .with_device("Stubborn", FakeMicQuirk::StaysLive),
        );
        let mut desk = desk(&mic);
        let _ = tick(&mut desk, 0);
        desk.test(
            Action::ToggleMicMute,
            ms(50),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let (out, at) = wait_for_outcome(&mut desk, 50);
        assert_eq!(
            out.feedback.last().map(|f| f.kind),
            Some(FeedbackKind::Error)
        );
        let last = desk.last_action().expect("last action");
        assert_eq!(
            (last.action, last.kind),
            (ActionToken::MicMute, FeedbackKind::Error)
        );
        // The panel's device list is fresh: the one that stayed live is named, the state is live.
        let (state, devices) = desk.mic();
        assert_eq!(
            state.muted,
            Some(false),
            "never claims muted while a device is live"
        );
        let live: Vec<_> = devices
            .iter()
            .filter(|d| d.mute == crate::platform::MicMute::Live)
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(live, ["Stubborn"]);
        assert!(at > 0);
    }

    #[test]
    fn mic_mute_on_every_device_is_confirmed_and_the_device_is_told() {
        let mic = two_mics();
        let mut desk = desk(&mic);
        let _ = tick(&mut desk, 0);
        desk.test(
            Action::ToggleMicMute,
            ms(50),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let (out, at) = wait_for_outcome(&mut desk, 50);
        assert_eq!(
            out.feedback.last().map(|f| f.kind),
            Some(FeedbackKind::StateConfirmed)
        );
        assert_eq!(out.mic.map(|m| m.muted), Some(Some(true)));
        assert_eq!(desk.mic().0.muted, Some(true));
        // Pressing again unmutes them all.
        desk.test(
            Action::ToggleMicMute,
            ms(at + 10),
            &mut |_| {},
            tauri::async_runtime::channel(1).0,
        );
        let (out, _) = wait_for_outcome(&mut desk, at + 10);
        assert_eq!(
            out.feedback.last().map(|f| f.kind),
            Some(FeedbackKind::StateConfirmed)
        );
        assert_eq!(desk.mic().0.muted, Some(false));
    }

    #[test]
    fn an_outside_change_updates_the_state_at_once_and_a_new_device_is_muted_too() {
        let mic = two_mics();
        let mut desk = desk(&mic);
        let _ = tick(&mut desk, 0);
        mic.set_mute(true, crate::platform::InputGuard::always())
            .unwrap();
        // The user unmutes one device in Sound settings: External, shown on the next tick.
        mic.external_mute("USB headset", false);
        let _ = tick(&mut desk, 10);
        assert_eq!(desk.mic().0.muted, Some(false));
        assert!(desk
            .mic()
            .1
            .iter()
            .any(|d| d.name == "USB headset" && d.mute == crate::platform::MicMute::Live));
        // A device arrives while mic mute is on: it is muted, and so is everything else again.
        mic.set_mute(true, crate::platform::InputGuard::always())
            .unwrap();
        mic.add_device("Webcam", FakeMicQuirk::Works);
        let _ = tick(&mut desk, 20);
        assert_eq!(desk.mic().0.muted, Some(true));
        // One that cannot be muted reads live, so the state is live.
        mic.add_device("Stubborn", FakeMicQuirk::StaysLive);
        let _ = tick(&mut desk, 30);
        assert_eq!(desk.mic().0.muted, Some(false));
    }

    #[test]
    fn a_guarded_device_that_starts_capturing_turns_the_state_live() {
        let mic = Arc::new(
            FakeMicBackend::new()
                .with_device("Built-in", FakeMicQuirk::Works)
                .with_device("Phone", FakeMicQuirk::UnsettableIdle),
        );
        let mut desk = desk(&mic);
        let _ = tick(&mut desk, 0);
        mic.set_mute(true, crate::platform::InputGuard::always())
            .unwrap();
        let _ = tick(&mut desk, 1_100);
        assert_eq!(desk.mic().0.muted, Some(true), "idle unmutable is guarded");
        // An app starts recording from the phone: live on the next sample (1 s).
        mic.set_capturing("Phone", Some(true));
        let _ = tick(&mut desk, 2_200);
        assert_eq!(desk.mic().0.muted, Some(false));
        // ...and back to muted when it stops, and an unknown reading is live too.
        mic.set_capturing("Phone", Some(false));
        let _ = tick(&mut desk, 3_300);
        assert_eq!(desk.mic().0.muted, Some(true));
        mic.set_capturing("Phone", None);
        let _ = tick(&mut desk, 4_400);
        assert_eq!(desk.mic().0.muted, Some(false));
    }
}
