//! Wire message set (docs/architecture.md, wire protocol). The top-level [`Message`] is an **append-only** enum;
//! the `postcard` variant index is the wire tag.

use crate::error::{ByeReason, ErrorCategory};
use serde::{Deserialize, Serialize};
use solmarin_model::desk::{
    ActionKind, ControlLabels, DeskStatus, FeedbackKind, MediaInfo, MicState,
};
use solmarin_model::input::Direction;
use solmarin_model::internals::DeviceInternals;
use solmarin_model::picker::{HoldActions, ProfileChoices, ProfilePick};
use solmarin_model::presentation::{PrimaryState, ValueDisplay};
use solmarin_model::{
    Capabilities, CompanionState, MascotAction, MascotPersonality, SendableState,
};

/// A handshake nonce the device must echo to prove liveness/identity.
pub type Nonce = u32;

/// An opaque device identity. Never logged raw — hashed before it reaches any log field.
pub type DeviceId = [u8; 16];

/// A firmware or desktop application version (`major.minor.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FirmwareVersion {
    /// Major version.
    pub major: u16,
    /// Minor version.
    pub minor: u16,
    /// Patch version.
    pub patch: u16,
}

/// `Hello` — desktop → device: opens the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// Desktop application version.
    pub desktop_version: FirmwareVersion,
    /// Capabilities the desktop advertises.
    pub desktop_caps: Capabilities,
    /// A fresh nonce the device must echo.
    pub nonce: Nonce,
}

/// `HelloAck` — device → desktop: answers the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloAck {
    /// Capabilities the device advertises.
    pub device_caps: Capabilities,
    /// Opaque device identity.
    pub device_id: DeviceId,
    /// Device firmware version.
    pub firmware_version: FirmwareVersion,
    /// Echo of the `Hello` nonce.
    pub nonce_echo: Nonce,
}

/// `Ready` — desktop → device: confirms the negotiated session parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// Negotiated minor version (`min` of both peers).
    pub negotiated_minor: u16,
    /// Negotiated capability set (intersection of both peers).
    pub negotiated_caps: Capabilities,
}

/// `Bye` — either side: closes the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bye {
    /// Why the session is closing.
    pub reason: ByeReason,
}

/// `SetState` — desktop → device: command a sendable companion state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetState {
    /// The desired sendable state (production boundary — never `booting`/`offline`).
    pub desired: SendableState,
    /// Optional canonical timeline position (ms) at which to apply the state.
    pub at_ms: Option<u32>,
}

/// `StateReport` — device → desktop: the device's current companion state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateReport {
    /// The state the device is currently showing (any of the six).
    pub reported: CompanionState,
    /// The device's current canonical elapsed time (ms).
    pub elapsed_ms: u32,
}

/// `Ping` — desktop → device: heartbeat request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Desktop timestamp (ms), echoed in the `Pong`.
    pub t_ms: u32,
}

/// `Pong` — device → desktop: heartbeat reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pong {
    /// Echo of the `Ping` timestamp.
    pub t_ms_echo: u32,
    /// Device uptime (ms).
    pub uptime_ms: u32,
}

/// `Health` — device → desktop: safe device health diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// Free heap/SRAM in bytes (a safe diagnostic).
    pub free_bytes: u32,
}

/// `Diagnostic` — device → desktop: a safe, categorized diagnostic (no payload contents).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Diagnostic category.
    pub category: ErrorCategory,
    /// A category-specific code.
    pub code: u16,
}

/// `Error` — either side: a categorized protocol error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReport {
    /// Error category.
    pub category: ErrorCategory,
    /// A category-specific code.
    pub code: u16,
}

/// `PlayMascotAction` — desktop → device: start one transient social reaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayMascotAction {
    /// Social action to perform.
    pub action: MascotAction,
    /// Personality shaping reaction motion strength.
    pub personality: MascotPersonality,
    /// Explicit seed keeping any variation deterministic across preview and hardware.
    pub seed: u32,
}

/// `MascotActionApplied` — device → desktop: confirms when a reaction entered its timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MascotActionApplied {
    /// Social action accepted by the device.
    pub action: MascotAction,
    /// Personality accepted by the device, matching the originating cue.
    pub personality: MascotPersonality,
    /// Deterministic cue seed, used to correlate an acknowledgment with one action.
    pub seed: u32,
    /// Device uptime at application, in milliseconds.
    pub applied_at_ms: u32,
}

/// Which physical control produced an event. Append-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlId {
    /// The rotary encoder knob.
    Rotary,
    /// The encoder's push switch (M1, capability `BUTTON_INPUT_V1`).
    Button,
    /// Contextual button 0, 1 or 2, left to right (capability `CONTEXT_BUTTONS_V1`). Press and
    /// Hold only; it never runs the recovery hold.
    ContextButton(u8),
    /// Rotary encoder while its push switch is down (`HELD_ROTATION_V1`).
    PressedRotary,
}

/// How many contextual buttons there are; a `ContextButton` index must be below this.
pub const CONTEXT_BUTTONS: u8 = 3;

/// Semantic input. Raw electrical edges never reach the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    /// A gesture (e.g. a rotation) has begun.
    GestureStarted,
    /// One completed, validated logical detent in the given direction.
    Detent(Direction),
    /// The gesture has ended.
    GestureEnded,
    /// The push switch was released within the short-press window (M1). Fires once per press.
    Press,
    /// The push switch was released inside the Hold window, before recovery took the gesture
    /// (M1). Fires once per press.
    Hold,
    /// Two short presses in a row (capability `DOUBLE_PRESS_V1`). Replaces both `Press` events.
    DoublePress,
}

/// Device -> desktop physical input.
///
/// `session` is the handshake nonce of the session that produced this event; the
/// desktop rejects any event that does not match its current session.
/// `device_ms` is the device clock at the edge that produced the event. It is a wrapping `u32`
/// on the device's own clock, never comparable to host time directly: the desktop relates it to
/// host time through the `Pong` clock offset to judge how old a discrete action is (issue #26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEvent {
    /// The handshake nonce of the session that produced this event.
    pub session: Nonce,
    /// Identifies the gesture this event belongs to; stable across a gesture's lifetime.
    pub gesture_id: u16,
    /// Which physical control produced this event.
    pub control: ControlId,
    /// What kind of input this event represents.
    pub kind: InputKind,
    /// Device-local elapsed time (ms, wraps) at which this event was produced. Same clock as
    /// `Pong::uptime_ms`; the desktop drops an old `Press`, `Hold`, `DoublePress`, or
    /// `PressedRotary` detent. Ordinary rotary detents and gesture boundaries are never dropped.
    pub device_ms: u32,
}

/// Desktop -> device semantic presentation.
///
/// `primary` is the underlying truth; `value` is a transient overlay that the
/// device expires locally after `transient_ms` (0 = persistent), falling back to
/// `primary`. `revision` is strictly increasing WITHIN a session and resets with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presentation {
    /// The handshake nonce of the session this presentation applies to.
    pub session: Nonce,
    /// Strictly increasing within a session; resets with it.
    pub revision: u32,
    /// The underlying truth beneath any transient overlay.
    pub primary: PrimaryState,
    /// A transient value overlay, if any.
    pub value: Option<ValueDisplay>,
    /// How long (ms) the device should show `value` before falling back to `primary`. 0 = persistent.
    pub transient_ms: u16,
}

/// Desktop -> device desk status: display mode and monitored desktop state (M1, capability
/// `DESK_STATUS_V1`). The whole status is sent on every change; the device keeps the latest of
/// the current session and forgets it when the session ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The handshake nonce of the session this status applies to.
    pub session: Nonce,
    /// The status itself.
    pub status: DeskStatus,
}

/// Desktop -> device action outcome (M1, capability `ACTION_FEEDBACK_V1`). The device shows it
/// for `FeedbackKind::transient_ms`, and a newer one replaces it at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    /// The handshake nonce of the session this feedback applies to.
    pub session: Nonce,
    /// Which action.
    pub action: ActionKind,
    /// What is known about its outcome.
    pub kind: FeedbackKind,
}

/// Desktop -> device now-playing text (capability `MEDIA_INFO_V1`). `None` clears it. Session
/// scoped like `Status`; the playback state itself stays in `Status::media`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfoUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// Title and artist, or `None` when nothing (observable) is playing.
    pub info: Option<MediaInfo>,
}

/// Desktop -> device control labels (capability `CONTROL_LABELS_V1`): what the knob, press and
/// hold do under the active bindings. Sent once per session and again whenever a binding changes;
/// session scoped like `Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlLabelsUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// The labels.
    pub labels: ControlLabels,
}

/// Desktop -> device: asks for one `Internals` snapshot (capability `DEVICE_INTERNALS_V1`). Sent
/// about once a second, and only while the developer-mode card is visible; a device that did not
/// negotiate the capability ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternalsRequest {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
}

/// Device -> desktop: the answer to an `InternalsRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternalsReport {
    /// The handshake nonce of the session that asked.
    pub session: Nonce,
    /// What the device could measure; `None` fields are unavailable.
    pub internals: DeviceInternals,
}

/// Desktop -> device: Asa and display settings the device applies itself (capability
/// `IDLE_LIFE_V1`). Sent on every session start and whenever one changes; the device keeps the
/// last values until it restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsaSettings {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// Motion amplitude and cadence of Asa's idle life.
    pub personality: MascotPersonality,
    /// Whether Asa plays reactions on its own. Glances and blinks are not reactions.
    pub self_play: bool,
    /// Backlight step, `1..=BRIGHTNESS_STEPS` (1 is the dimmest that is still clearly on).
    pub brightness: u8,
}

/// Desktop -> device: what the computer's microphones are doing (capability `MIC_STATE_V1`). Sent
/// on every session start and whenever it changes; session scoped like `Status`, and the device
/// forgets it when the session ends (unknown shows nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicStateUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// Muted (only when every microphone reads muted) and in use, each possibly unknown.
    pub mic: MicState,
}

/// Where an `Identity` came from. Append-only. "Legacy" (a device that sent no identity at all) is
/// a desktop-side notion and never on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IdentitySource {
    /// Compiled into the running firmware build.
    Build,
    /// Read from the chip's one-time identity record (ADR-0014).
    Chip,
}

/// Device -> desktop: which product and board this is (capability `PRODUCT_IDENTITY_V1`). Sent once,
/// right after the handshake; connection scoped. The numbers come from `products/registry.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// Product wire number (registry `[products]`), never 0.
    pub product: u16,
    /// Board wire number (registry `[boards]`), never 0.
    pub board: u16,
    /// Hardware revision, `None` until provisioning burned one.
    pub hw_rev: Option<u8>,
    /// Where the numbers came from.
    pub source: IdentitySource,
}

/// Length of a firmware source id on the wire: 12 hex digits (48 bits) packed into 6 bytes.
pub const SOURCE_ID_LEN: usize = 6;

/// Device -> desktop: which exact build of the firmware runs (capability `BUILD_INFO_V1`). Sent once,
/// right after `Identity`; connection scoped. A developer's unit can run a build that differs from
/// the repository, so this names the firmware source and says whether the tree had uncommitted changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// The firmware source id: a content hash of the committed firmware input files (excluding
    /// Cargo manifests and lockfiles), 12 hex digits packed into 6 bytes, or `None`
    /// when the build could not tell (no git, such as a source tarball).
    pub source_id: Option<[u8; SOURCE_ID_LEN]>,
    /// The working tree had uncommitted changes in the files that make up the firmware, so the
    /// source id alone does not describe the build. Meaningless (`false`) when `source_id` is `None`.
    pub dirty: bool,
}

/// Desktop -> device: the profiles the picker offers and the pin the desktop runs (capability
/// `PROFILE_PICKER_V1`). Sent once per session and again whenever the list or the pin changes;
/// session scoped like `Status`. The device confirms a pick only when `choices.selected` says the
/// desktop now runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileChoicesUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// Auto, then the pinned profiles.
    pub choices: ProfileChoices,
}

/// Device -> desktop: the knob switch was released on a picker entry (capability
/// `PROFILE_PICKER_V1`). The desktop pins it (or returns to Auto), and says what it now runs with
/// a `ProfileChoicesUpdate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePickReport {
    /// The handshake nonce of the session that produced this.
    pub session: Nonce,
    /// The entry picked and the list it was picked from.
    pub pick: ProfilePick,
}

/// Desktop -> device: which contextual buttons have a Hold, and what it does (capability
/// `HOLD_RING_V1`). Sent once per session and again when a binding or the context changes; session
/// scoped like `ControlLabelsUpdate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldActionsUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// The Hold labels; an empty label means no Hold.
    pub actions: HoldActions,
}

/// Desktop -> device: whether Hold + turn opens the profile picker (capability `HELD_TURN_MODE_V1`).
/// Sent once per session and again when the active profile's Hold + turn binding changes. Until one
/// arrives the device keeps the picker. `picker: false` forwards held detents as `PressedRotary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldTurnModeUpdate {
    /// The handshake nonce of the session this applies to.
    pub session: Nonce,
    /// `true` is today's picker. `false` forwards held turns and opens no picker.
    pub picker: bool,
}

/// The top-level wire message.
///
/// **Append-only**: new variants are added at the end within a major version — the `postcard`
/// variant index is the wire tag, so reordering or removing variants is a breaking change.
/// The optional usage display messages occupy the tail. Keep shared tags stable in both builds
/// before adding messages after a feature-gated variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    /// Desktop → device: opens the handshake.
    Hello(Hello),
    /// Device → desktop: answers the handshake.
    HelloAck(HelloAck),
    /// Desktop → device: confirms the negotiated session.
    Ready(Ready),
    /// Either side: closes the session.
    Bye(Bye),
    /// Desktop → device: command a companion state.
    SetState(SetState),
    /// Device → desktop: reports the current companion state.
    StateReport(StateReport),
    /// Desktop → device: heartbeat request.
    Ping(Ping),
    /// Device → desktop: heartbeat reply.
    Pong(Pong),
    /// Device → desktop: health report.
    Health(Health),
    /// Device → desktop: a safe diagnostic.
    Diagnostic(Diagnostic),
    /// Either side: a categorized protocol error.
    Error(ErrorReport),
    /// Desktop requests a transient social reaction.
    PlayMascotAction(PlayMascotAction),
    /// Device confirms the reaction's canonical start time.
    MascotActionApplied(MascotActionApplied),
    /// Tag 13 — device -> desktop physical input (capability `PHYSICAL_INPUT_V1`).
    InputEvent(InputEvent),
    /// Tag 14 — desktop -> device semantic presentation (capability `PRESENTATION_V1`).
    Presentation(Presentation),
    /// Tag 15 — desktop -> device desk status (capability `DESK_STATUS_V1`).
    Status(Status),
    /// Tag 16 — desktop -> device action outcome (capability `ACTION_FEEDBACK_V1`).
    Feedback(Feedback),
    /// Tag 17 — desktop -> device now-playing text (capability `MEDIA_INFO_V1`).
    MediaInfo(MediaInfoUpdate),
    /// Tag 18 — desktop -> device control labels (capability `CONTROL_LABELS_V1`).
    ControlLabels(ControlLabelsUpdate),
    /// Tag 19 — desktop -> device request for the internals snapshot (capability
    /// `DEVICE_INTERNALS_V1`).
    InternalsRequest(InternalsRequest),
    /// Tag 20 — device -> desktop internals snapshot (capability `DEVICE_INTERNALS_V1`).
    Internals(InternalsReport),
    /// Tag 21 — desktop -> device asa and display settings (capability `IDLE_LIFE_V1`).
    AsaSettings(AsaSettings),
    /// Tag 22 — desktop -> device microphone state (capability `MIC_STATE_V1`).
    MicState(MicStateUpdate),
    /// Tag 23 — device -> desktop product identity (capability `PRODUCT_IDENTITY_V1`).
    Identity(Identity),
    /// Tag 24 — device -> desktop firmware source id and dirty flag (capability `BUILD_INFO_V1`).
    BuildInfo(BuildInfo),
    /// Tag 25 — desktop -> device the profile picker's entries and the desktop's pin (capability
    /// `PROFILE_PICKER_V1`).
    ProfileChoices(ProfileChoicesUpdate),
    /// Tag 26 — device -> desktop the picked entry (capability `PROFILE_PICKER_V1`).
    ProfilePick(ProfilePickReport),
    /// Tag 27 — desktop -> device which contextual buttons have a Hold (capability
    /// `HOLD_RING_V1`).
    HoldActions(HoldActionsUpdate),
    /// Tag 28 — desktop -> device whether Hold + turn is the profile picker (capability
    /// `HELD_TURN_MODE_V1`).
    HeldTurnMode(HeldTurnModeUpdate),
    /// Tag 29 — desktop usage readings (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberUsage(crate::bobber::Usage),
    /// Tag 30 — desktop agent states (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberAgents(crate::bobber::Agents),
    /// Tag 31 — desktop local time (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberTime(crate::bobber::Time),
    /// Tag 32 — desktop alert or cancellation (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberAlert(crate::bobber::Alert),
    /// Tag 33 — device receipt or action request (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberAction(crate::bobber::Action),
    /// Tag 34 — desktop action outcome (`BOBBER_LINK_V1`).
    #[cfg(feature = "usage-display")]
    BobberResult(crate::bobber::Result),
    /// Tag 35 — settings and host clock format (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberSettings(crate::bobber::displays::Preferences),
    /// Tag 36 — context for the matching usage snapshot (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberUsageDetails(crate::bobber::displays::UsageDetails),
    /// Tag 37 — current media (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberMedia(crate::bobber::displays::Media),
    /// Tag 38 — computer load (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberLoad(crate::bobber::displays::Load),
    /// Tag 39 — welcome summary (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberWelcome(crate::bobber::displays::Welcome),
    /// Tag 40 — device request for play/pause, microphone toggle or lock (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberControl(crate::bobber::displays::Control),
    /// Tag 41 — desktop control outcome (`BOBBER_DISPLAYS_V1`).
    #[cfg(feature = "usage-display")]
    BobberControlResult(crate::bobber::displays::ControlResult),
    /// Tag 42 — device screen and settled taps on this session (`USAGE_SCREEN_V1`).
    #[cfg(feature = "usage-display")]
    UsageScreen(crate::usage_screen::Report),
    /// Tag 43 — a disposable output peak (`USAGE_MEDIA_V1`).
    #[cfg(feature = "usage-display")]
    UsageMediaLevel(crate::bobber::displays::MediaLevel),
}
