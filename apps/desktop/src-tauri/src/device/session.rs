//! The desktop protocol session driver (host-testable core).
//!
//! `Session` is the synchronous, [`SerialLink`]-driven heart of the eventual async run loop: it opens
//! a session (`Hello`), verifies the device's `HelloAck`, drives the [`ConnectionManager`] from wire
//! events, resynchronizes the orchestrator's desired state on connect (FR-009), and answers/emits the
//! heartbeat. It performs no async or timing itself — the caller owns the clock and the task — so it is
//! fully host-testable against an in-memory link (and, in the E2E harness, against the real firmware
//! dispatcher). Malformed inbound frames are dropped without panicking (SC-008).

use crate::activity::{
    category_for_nonce_error, ActivityEventKind, ActivityMetadata, SessionActivity,
};
use crate::device::connection::{build_hello, hash_device_id_short, summarize};
use crate::device::fsm::{ConnectionManager, ManagerEvent};
use crate::device::heartbeat::HeartbeatMonitor;
use crate::device::nonce::{NonceSource, OsNonceSource};
use crate::device::transport::SerialLink;
use crate::identity::DeviceIdentity;
use crate::input::DeviceClock;
use crate::orchestrator::Orchestrator;
use solmarin_model::desk::{
    ActionFeedback, ControlLabels, DeskStatus, FeedbackKind, MediaInfo, MicState,
};
use solmarin_model::internals::DeviceInternals;
use solmarin_model::picker::{HoldActions, ProfileChoices, ProfilePick};
use solmarin_model::{
    Capabilities, CompanionState, MascotAction, MascotPersonality, ProtocolVersion, SendableState,
};
use solmarin_protocol::frame::{handshake_suffixes, HANDSHAKE_WIRE_LIMIT};
use solmarin_protocol::{
    decode_frame, decode_message, encode_message, evaluate_hello_ack, AsaSettings, BuildInfo, Bye,
    ByeReason, ControlLabelsUpdate, DeviceId, Feedback, FirmwareVersion, HandshakeOutcome,
    HeldTurnModeUpdate, Hello, HoldActionsUpdate, InputEvent, InternalsRequest,
    MascotActionApplied, MediaInfoUpdate, Message, MicStateUpdate, Ping, PlayMascotAction,
    Presentation, ProfileChoicesUpdate, ProtoError, SeqClass, SequenceTracker, SetState, Status,
    MAX_FRAME, MAX_WIRE, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};

/// Static session parameters (the desktop's advertised identity + compatibility).
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// The desktop application version advertised in `Hello`.
    pub app_version: FirmwareVersion,
    /// The desktop's protocol version (carried in every frame header).
    pub protocol_version: ProtocolVersion,
    /// Capabilities the desktop advertises.
    pub capabilities: Capabilities,
    /// Protocol major versions the desktop supports.
    pub supported_majors: Vec<u16>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            // The release version, from the workspace `Cargo.toml` (one source of truth).
            app_version: FirmwareVersion {
                major: env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or(0),
                minor: env!("CARGO_PKG_VERSION_MINOR").parse().unwrap_or(0),
                patch: env!("CARGO_PKG_VERSION_PATCH").parse().unwrap_or(0),
            },
            protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR),
            // The desktop implements mascot interaction, the rotary input receive path, and the
            // presentation send path, so it advertises all three — negotiation (the intersection
            // with whatever the device itself advertises) is what actually gates behaviour.
            capabilities: Capabilities::MASCOT_INTERACTION
                .union(Capabilities::PHYSICAL_INPUT_V1)
                .union(Capabilities::PRESENTATION_V1)
                .union(Capabilities::BUTTON_INPUT_V1)
                .union(Capabilities::DESK_STATUS_V1)
                .union(Capabilities::ACTION_FEEDBACK_V1)
                .union(Capabilities::DOUBLE_PRESS_V1)
                .union(Capabilities::MEDIA_INFO_V1)
                .union(Capabilities::CONTROL_LABELS_V1)
                .union(Capabilities::CONTEXT_BUTTONS_V1)
                .union(Capabilities::HOST_TAKEOVERS_V1)
                .union(Capabilities::QUIET_ACK_V1)
                .union(Capabilities::DEVICE_INTERNALS_V1)
                .union(Capabilities::IDLE_LIFE_V1)
                .union(Capabilities::MIC_STATE_V1)
                .union(Capabilities::PRODUCT_IDENTITY_V1)
                .union(Capabilities::BUILD_INFO_V1)
                // Turning with the knob switch held is the device's profile picker; the bindable
                // `HELD_ROTATION_V1` gesture it replaced is no longer offered to the device.
                .union(Capabilities::PROFILE_PICKER_V1)
                .union(Capabilities::HOLD_RING_V1)
                .union(Capabilities::KNOB_HOLD_V1)
                .union(Capabilities::HELD_TURN_MODE_V1)
                .union(Capabilities::BOBBER_LINK_V1)
                .union(Capabilities::BOBBER_ATTENTION_V1)
                .union(Capabilities::BOBBER_DISPLAYS_V1)
                .union(Capabilities::USAGE_SCREEN_V1)
                .union(Capabilities::USAGE_MEDIA_V1)
                .union(Capabilities::USAGE_TOKENS_V1)
                .union(Capabilities::USAGE_LIMIT_STATUS_V1)
                .union(Capabilities::USAGE_STEP_V1),
            supported_majors: vec![PROTOCOL_MAJOR],
        }
    }
}

/// A session failure. Malformed inbound frames are dropped internally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError<E> {
    /// The serial link read or write failed.
    Transport(E),
    /// The peer ended this session; the caller must close the serial handle.
    PeerClosed,
    /// A frame could not be completely written.
    WriteZero,
    /// A message could not be encoded within the framing bound.
    Encoding,
    /// The OS could not supply a fresh session nonce. This attempt is aborted (never a panic); the
    /// caller's existing backoff retries the connection.
    NonceUnavailable,
}

/// What the session has learned about the device's health and the link's quality. A plain copy for
/// the diagnostics page; none of it ever goes back on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionDiagnostics {
    /// Free heap/SRAM from the latest `Health` (`None` until one arrives on this connection).
    pub free_bytes: Option<u32>,
    /// Device uptime from the latest `Pong`, and when that `Pong` arrived.
    pub last_pong: Option<(std::time::Instant, u32)>,
    /// Round trip of the latest answered `Ping` (ms).
    pub rtt_ms: Option<u32>,
    /// Inbound frames dropped as malformed since the last [`Session::open`].
    pub malformed_frames: u32,
    /// Inbound sequence gaps since the last [`Session::open`].
    pub sequence_gaps: u32,
    /// `Error` messages the device sent since the last [`Session::open`].
    pub device_errors: u32,
}

/// A display control the board asked for, with the earliest it can have arrived.
pub type QueuedControl = (
    solmarin_protocol::bobber::displays::Control,
    Option<std::time::Instant>,
);

/// The desktop side of a device session.
pub struct Session {
    config: SessionConfig,
    tx_seq: u16,
    inbound: SequenceTracker,
    rx: Vec<u8>,
    discard_rx: bool,
    sent_hello: Option<Hello>,
    nonce_source: Box<dyn NonceSource>,
    /// The nonce of the currently established session, if any. Connection-scoped: `None` until a
    /// handshake is accepted, and cleared on every path out of `Connected` (including `Bye`) so a
    /// stale nonce can never be mistaken for a fresh one (no-stale-replay guarantee).
    current_session: Option<u32>,
    heartbeat: HeartbeatMonitor,
    reported: Option<CompanionState>,
    /// The capability set negotiated at the last accepted handshake. Connection-scoped, exactly
    /// like `current_session`.
    negotiated_caps: Capabilities,
    /// `InputEvent`s decoded by `pump()`, awaiting [`Session::take_input_events`].
    pending_inputs: Vec<InputEvent>,
    /// Picks the device made in its profile picker since the last [`Self::take_profile_picks`].
    pending_picks: Vec<ProfilePick>,
    pending_bobber_actions: heapless::Vec<solmarin_protocol::bobber::Action, 8>,
    pending_bobber_controls: heapless::Vec<QueuedControl, 8>,
    usage_screen: Option<solmarin_protocol::usage_screen::Report>,
    tx_needs_delimiter: bool,
    last_mascot_action_applied: Option<MascotActionApplied>,
    connection_generation: u32,
    last_device: Option<DeviceId>,
    device_epoch: u64,
    activity: Vec<SessionActivity>,
    /// The caller's host clock (ms) as of the last [`Session::set_host_ms`]; the session has no
    /// clock of its own.
    host_ms: u32,
    host_instant: Option<std::time::Instant>,
    /// Last time the port was empty between packets. A partial packet keeps its original bound.
    drained_at: Option<std::time::Instant>,
    /// Device-to-host clock offset learned from `Pong`s. Connection-scoped like
    /// `current_session`: the device clock restarts with the device.
    device_clock: DeviceClock,
    /// Health and link-quality figures for diagnostics. Connection-scoped.
    diagnostics: SessionDiagnostics,
    /// The latest `Internals` snapshot of this session (developer mode). Connection-scoped.
    internals: Option<DeviceInternals>,
    internals_received_at: Option<std::time::Instant>,
    /// The identity the device reported after the handshake (`PRODUCT_IDENTITY_V1`).
    /// Connection-scoped, exactly like `current_session`.
    identity: Option<DeviceIdentity>,
    /// The firmware build the device reported after the handshake (`BUILD_INFO_V1`).
    /// Connection-scoped, like `identity`.
    build: Option<BuildInfo>,
}

impl Session {
    /// Creates a session with the given configuration (nothing is sent until [`Session::open`]).
    ///
    /// Uses [`OsNonceSource`] for session-nonce freshness. See [`Session::with_nonce_source`] to
    /// inject a deterministic source in tests.
    #[must_use]
    pub fn new(config: SessionConfig) -> Self {
        Self::with_nonce_source(config, Box::new(OsNonceSource))
    }

    /// Creates a session with an injected nonce source (tests only — production code should use
    /// [`Session::new`], which always uses [`OsNonceSource`]).
    #[must_use]
    pub fn with_nonce_source(config: SessionConfig, source: Box<dyn NonceSource>) -> Self {
        Self {
            config,
            tx_seq: 0,
            inbound: SequenceTracker::new(),
            rx: Vec::new(),
            discard_rx: false,
            sent_hello: None,
            nonce_source: source,
            current_session: None,
            heartbeat: HeartbeatMonitor::default(),
            reported: None,
            negotiated_caps: Capabilities::NONE,
            pending_inputs: Vec::new(),
            pending_picks: Vec::new(),
            pending_bobber_actions: heapless::Vec::new(),
            pending_bobber_controls: heapless::Vec::new(),
            usage_screen: None,
            tx_needs_delimiter: false,
            last_mascot_action_applied: None,
            connection_generation: 0,
            last_device: None,
            device_epoch: 0,
            activity: Vec::new(),
            host_ms: 0,
            host_instant: None,
            drained_at: None,
            device_clock: DeviceClock::default(),
            diagnostics: SessionDiagnostics::default(),
            internals: None,
            internals_received_at: None,
            identity: None,
            build: None,
        }
    }

    /// Opens a session on a freshly-connected port: marks the manager `Connecting` and sends `Hello`.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails. [`SessionError::NonceUnavailable`] if the OS
    /// entropy source could not supply a fresh nonce for this attempt — the caller's existing
    /// backoff/retry handles recovery; this never panics.
    pub fn open<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &mut ConnectionManager,
    ) -> Result<(), SessionError<L::Error>> {
        manager.apply(ManagerEvent::PortOpened);
        self.connection_generation = self.connection_generation.wrapping_add(1).max(1);
        self.rx.clear();
        self.inbound = SequenceTracker::new();
        self.heartbeat = HeartbeatMonitor::default();
        self.reported = None;
        self.clear_session_identity();
        self.diagnostics = SessionDiagnostics::default();
        self.internals = None;
        self.identity = None;
        self.build = None;
        self.pending_inputs.clear();
        self.pending_picks.clear();
        self.last_mascot_action_applied = None;
        self.activity.clear();
        let nonce = match self.nonce_source.next_nonce() {
            Ok(nonce) => nonce,
            Err(error) => {
                // No session identity means no no-stale-replay guarantee, so refuse to open a
                // session rather than proceed without one. This aborts THIS attempt only.
                self.observe(
                    ActivityEventKind::SessionNonceUnavailable,
                    Some(ActivityMetadata::HostDiagnostic {
                        category: category_for_nonce_error(&error),
                    }),
                );
                return Err(SessionError::NonceUnavailable);
            }
        };
        let hello = build_hello(self.config.app_version, self.config.capabilities, nonce);
        self.sent_hello = Some(hello);
        // A previous process may have left part of a frame in the device's input.
        self.tx_needs_delimiter = true;
        self.send(link, &Message::Hello(hello))?;
        self.observe(ActivityEventKind::ConnectionOpened, None);
        self.observe(ActivityEventKind::HandshakeStarted, None);
        Ok(())
    }

    /// The device's most recently reported companion state (`None` until the first `StateReport`).
    #[must_use]
    pub fn reported(&self) -> Option<CompanionState> {
        self.reported
    }

    /// The nonce of the currently established session, if any.
    #[must_use]
    pub const fn current_session(&self) -> Option<u32> {
        self.current_session
    }

    /// The capability set negotiated at the last accepted handshake (`Capabilities::NONE` when no
    /// session is established).
    #[must_use]
    pub const fn negotiated_caps(&self) -> Capabilities {
        self.negotiated_caps
    }

    /// Features usable now, after this session's identity resolves to a supported catalog entry.
    #[must_use]
    pub fn effective_caps(&self) -> Capabilities {
        if self
            .identity()
            .is_some_and(|identity| identity.resolve().is_some())
        {
            self.negotiated_caps
        } else {
            Capabilities::NONE
        }
    }

    /// Baseline state synchronization is unavailable until identity resolves, or in recovery-only firmware.
    #[must_use]
    pub fn can_sync_state(&self) -> bool {
        let Some((product, _)) = self.identity().and_then(|identity| identity.resolve()) else {
            return false;
        };
        self.negotiated_caps != Capabilities::PRODUCT_IDENTITY_V1
            && (!product
                .required_capabilities
                .iter()
                .any(|cap| cap == "BOBBER_LINK_V1")
                || self
                    .negotiated_caps
                    .contains(Capabilities::MASCOT_INTERACTION))
    }

    /// A confirmed session that can exchange usage, agents and action results.
    #[must_use]
    pub fn supports_bobber(&self) -> bool {
        self.identity()
            .and_then(|identity| identity.resolve())
            .is_some_and(|(product, _)| {
                product
                    .required_capabilities
                    .iter()
                    .any(|cap| cap == "BOBBER_LINK_V1")
            })
            && self
                .negotiated_caps
                .contains(Capabilities::BOBBER_LINK_V1.union(Capabilities::PRODUCT_IDENTITY_V1))
    }

    /// A confirmed session with the 0.7 display extension.
    #[must_use]
    pub fn supports_bobber_displays(&self) -> bool {
        self.supports_bobber()
            && self
                .negotiated_caps
                .contains(Capabilities::BOBBER_DISPLAYS_V1)
    }

    pub fn supports_usage_tokens(&self) -> bool {
        self.negotiated_caps.contains(Capabilities::USAGE_TOKENS_V1)
    }

    pub fn supports_usage_limit_status(&self) -> bool {
        self.negotiated_caps
            .contains(Capabilities::USAGE_LIMIT_STATUS_V1)
    }

    pub fn supports_usage_media(&self) -> bool {
        self.supports_bobber_displays()
            && self.negotiated_caps.contains(Capabilities::USAGE_MEDIA_V1)
    }

    /// Sends an optional peak after the normal link work. Never waits for another write slot.
    pub fn send_usage_media_level<L: SerialLink>(&mut self, link: &mut L, peak: u8) {
        use solmarin_protocol::bobber::displays::MediaLevel;
        let Some(session) = self.current_session.filter(|_| self.supports_usage_media()) else {
            return;
        };
        if self.tx_needs_delimiter {
            return;
        }
        let mut wire = heapless::Vec::new();
        if encode_message(
            &Message::UsageMediaLevel(MediaLevel { session, peak }),
            self.config.protocol_version,
            self.tx_seq,
            &mut wire,
        )
        .is_ok()
        {
            if let Some(written) = link.write_disposable(&wire) {
                self.tx_seq = self.tx_seq.wrapping_add(1);
                self.tx_needs_delimiter = written < wire.len();
            }
        }
    }

    /// Sends usage display data for the confirmed session. Periodic data uses the same
    /// silent send path as heartbeat and desk status.
    pub fn send_bobber<L: SerialLink>(
        &mut self,
        link: &mut L,
        message: &Message,
    ) -> Result<(), SessionError<L::Error>> {
        let nonce = match message {
            Message::BobberUsage(msg) => msg.session,
            Message::BobberAgents(msg) => msg.session,
            Message::BobberTime(msg) => msg.session,
            Message::BobberAlert(msg) => msg.session,
            Message::BobberResult(msg) => msg.session,
            Message::BobberSettings(msg) if self.supports_bobber_displays() => msg.session,
            Message::BobberUsageDetails(msg) if self.supports_bobber_displays() => msg.session,
            Message::BobberMedia(msg) if self.supports_bobber_displays() => msg.session,
            Message::BobberLoad(msg) if self.supports_bobber_displays() => msg.session,
            Message::BobberWelcome(msg) if self.supports_bobber_displays() => msg.session,
            Message::BobberControlResult(msg) if self.supports_bobber_displays() => msg.session,
            _ => return Ok(()),
        };
        if self.supports_bobber() && self.current_session == Some(nonce) {
            if let Message::BobberControlResult(mut result) = *message {
                if !self.supports_usage_media() {
                    result.status = result.status.for_legacy_media();
                    return self.send(link, &Message::BobberControlResult(result));
                }
            }
            if let Message::BobberResult(result) = *message {
                use solmarin_protocol::bobber::ResultKind;
                if result.kind == ResultKind::SolmarinWaiting
                    && !self
                        .negotiated_caps
                        .contains(Capabilities::BOBBER_ATTENTION_V1)
                {
                    return self.send(
                        link,
                        &Message::BobberResult(solmarin_protocol::bobber::Result {
                            kind: ResultKind::Unavailable,
                            ..result
                        }),
                    );
                }
            }
            self.send(link, message)?;
        }
        Ok(())
    }

    /// Takes the current connection's requests. A full queue relies on the device's bounded retry.
    pub fn take_bobber_actions(&mut self) -> heapless::Vec<solmarin_protocol::bobber::Action, 8> {
        std::mem::take(&mut self.pending_bobber_actions)
    }

    /// Takes the current connection's queued Part 2 requests. A request is read some time after it
    /// arrived, so what limits its lifetime counts from the time that comes with it.
    pub fn take_bobber_controls(&mut self) -> heapless::Vec<QueuedControl, 8> {
        std::mem::take(&mut self.pending_bobber_controls)
    }

    pub fn take_usage_screen(&mut self) -> Option<solmarin_protocol::usage_screen::Report> {
        self.usage_screen.take()
    }

    /// Sequence assigned to the next outbound frame, for matching a usage snapshot to its details.
    #[must_use]
    pub const fn next_outbound_sequence(&self) -> u16 {
        self.tx_seq
    }

    /// Which product and board the connected device is. `None` with no session, and while a device
    /// that negotiated `PRODUCT_IDENTITY_V1` has not sent its `Identity` yet; a device that did not
    /// negotiate it uses the fixed legacy identity (revision unknown; ADR-0014).
    #[must_use]
    pub fn identity(&self) -> Option<DeviceIdentity> {
        self.current_session?;
        if self
            .negotiated_caps
            .contains(Capabilities::PRODUCT_IDENTITY_V1)
        {
            self.identity
        } else {
            Some(DeviceIdentity::legacy())
        }
    }

    /// The firmware build the device reported for this connection: `None` with no session, or from
    /// a device that did not negotiate `BUILD_INFO_V1` (older firmware) or has not sent it yet.
    #[must_use]
    pub const fn build_info(&self) -> Option<BuildInfo> {
        self.build
    }

    /// Drains every `InputEvent` decoded by [`Session::pump`] since the last call.
    pub fn take_input_events(&mut self) -> Vec<InputEvent> {
        std::mem::take(&mut self.pending_inputs)
    }

    /// Drains every profile pick the device sent since the last call (only from this session).
    pub fn take_profile_picks(&mut self) -> Vec<ProfilePick> {
        std::mem::take(&mut self.pending_picks)
    }

    /// Whether both peers negotiated transient mascot interactions for this connection.
    #[must_use]
    pub fn supports_mascot_interaction(&self) -> bool {
        self.effective_caps()
            .contains(Capabilities::MASCOT_INTERACTION)
    }

    /// Whether the device runs Asa's idle life itself (`IDLE_LIFE_V1`). If so the desktop
    /// sends it settings and no self-play; otherwise the companion director keeps playing for it.
    #[must_use]
    pub fn supports_idle_life(&self) -> bool {
        self.effective_caps().contains(Capabilities::IDLE_LIFE_V1)
    }

    /// Whether both peers negotiated host takeovers (`Bye(HostSleeping)` / `Bye(FirmwareUpdate)`)
    /// for this connection.
    #[must_use]
    pub fn supports_host_takeovers(&self) -> bool {
        self.effective_caps()
            .contains(Capabilities::HOST_TAKEOVERS_V1)
    }

    /// Most recent device acknowledgment for a social action in this connection.
    #[must_use]
    pub const fn last_mascot_action_applied(&self) -> Option<MascotActionApplied> {
        self.last_mascot_action_applied
    }

    /// Monotonic identity for the current within-process port session.
    #[must_use]
    pub const fn connection_generation(&self) -> u32 {
        self.connection_generation
    }

    /// Changes when a verified handshake identifies a different physical device.
    pub(crate) const fn device_epoch(&self) -> u64 {
        self.device_epoch
    }

    /// Drains observations created while parsing safe session events.
    ///
    /// Recording and Tauri emission remain owned by the device task.
    pub fn drain_activity(&mut self) -> Vec<SessionActivity> {
        std::mem::take(&mut self.activity)
    }

    /// Tells the session the host time (ms, the same clock its `Ping`s carry) for the frames the
    /// next [`Session::pump`] reads. Used to relate a `Pong` to the device clock.
    pub fn set_host_ms(&mut self, host_ms: u32) {
        self.host_ms = host_ms;
    }

    /// Supplies monotonic receipt time for diagnostics read by the next pump. This is separate
    /// from the wrapping protocol clock; absent injection leaves measurement age unknown.
    pub fn set_host_instant(&mut self, now: std::time::Instant) {
        self.host_instant = Some(now);
    }

    /// The current device-to-host clock estimate (empty until the first usable `Pong`), for
    /// judging how old a device-stamped input is.
    #[must_use]
    pub const fn device_clock(&self) -> DeviceClock {
        self.device_clock
    }

    /// The next outbound and the last accepted inbound sequence numbers, so the virtual endurance
    /// run can prove both directions wrapped.
    #[cfg(feature = "virtual-device")]
    #[must_use]
    pub const fn sequence_positions(&self) -> (u16, Option<u16>) {
        (self.tx_seq, self.inbound.last())
    }

    /// The device health and link-quality figures gathered on this connection.
    #[must_use]
    pub fn diagnostics(&self) -> SessionDiagnostics {
        SessionDiagnostics {
            rtt_ms: self.heartbeat.rtt_ms(),
            ..self.diagnostics
        }
    }

    /// Reads and handles all currently-available inbound frames, driving `manager`/`orchestrator` and
    /// auto-responding (`Ready` + a resync `SetState` on connect; heartbeat bookkeeping on `Pong`).
    ///
    /// # Errors
    /// [`SessionError::Transport`] if a read/write fails.
    pub fn pump<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &mut ConnectionManager,
        orchestrator: &mut Orchestrator,
    ) -> Result<(), SessionError<L::Error>> {
        let mut chunk = [0u8; 256];
        // Bound both retained bytes and work so a continuously readable peer cannot starve timers.
        for _ in 0..16 {
            let n = match link.read(&mut chunk) {
                Ok(n) => n,
                Err(error) => {
                    self.clear_session_identity();
                    return Err(SessionError::Transport(error));
                }
            };
            if n == 0 {
                if self.rx.is_empty() && !self.discard_rx {
                    self.drained_at = self.host_instant;
                }
                return Ok(());
            }
            for &byte in &chunk[..n] {
                if byte == 0 {
                    if !self.discard_rx && !self.rx.is_empty() {
                        let packet = self.rx.clone();
                        self.rx.clear();
                        self.handle(&packet, link, manager, orchestrator)?;
                    }
                    self.rx.clear();
                    self.discard_rx = false;
                } else if !self.discard_rx {
                    let limit = MAX_WIRE + self.sent_hello.map_or(0, |_| HANDSHAKE_WIRE_LIMIT);
                    if self.rx.len() == limit {
                        self.rx.clear();
                        self.discard_rx = true;
                    } else {
                        self.rx.push(byte);
                    }
                }
            }
        }
        tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
            buffered_bytes = self.rx.len(), discarding = self.discard_rx,
            "receive budget reached");
        Ok(())
    }

    /// Sets the desired companion state and, if the link is `Connected`, transmits it (FR-012).
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn set_desired<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &ConnectionManager,
        orchestrator: &mut Orchestrator,
        state: SendableState,
    ) -> Result<(), SessionError<L::Error>> {
        // A host override (locked screen) still wins on the wire; the user's state waits behind it.
        let shown = orchestrator.set_desired(state);
        if manager.state().can_drive_device() {
            self.transmit_set_state(link, shown)?;
        }
        Ok(())
    }

    /// Mirrors a preview only to a usable live session; never stages a state for a later device.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn mirror_desired<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &ConnectionManager,
        orchestrator: &mut Orchestrator,
        state: SendableState,
    ) -> Result<(), SessionError<L::Error>> {
        if manager.state().can_drive_device() && self.can_sync_state() {
            self.set_desired(link, manager, orchestrator, state)?;
        }
        Ok(())
    }

    /// Transmits the orchestrator's effective desired state if the link is `Connected`. Used after
    /// a host override changes (lock or unlock) so the device follows at once.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn resend_desired<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &ConnectionManager,
        orchestrator: &Orchestrator,
    ) -> Result<(), SessionError<L::Error>> {
        if manager.state().can_drive_device() {
            self.transmit_set_state(link, orchestrator.desired())?;
        }
        Ok(())
    }

    /// Sends one transient social reaction when the connection negotiated support.
    ///
    /// Returns `Ok(false)` without writing when disconnected or paired with older firmware.
    pub fn play_mascot_action<L: SerialLink>(
        &mut self,
        link: &mut L,
        manager: &ConnectionManager,
        action: MascotAction,
        personality: MascotPersonality,
        seed: u32,
    ) -> Result<bool, SessionError<L::Error>> {
        if !manager.state().can_drive_device() || !self.supports_mascot_interaction() {
            return Ok(false);
        }
        self.send(
            link,
            &Message::PlayMascotAction(PlayMascotAction {
                action,
                personality,
                seed,
            }),
        )?;
        Ok(true)
    }

    /// Sends Asa and display settings the device applies itself. Returns `Ok(false)` without
    /// writing when there is no session or `IDLE_LIFE_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_asa_settings<L: SerialLink>(
        &mut self,
        link: &mut L,
        personality: MascotPersonality,
        self_play: bool,
        brightness: u8,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self.supports_idle_life() {
            return Ok(false);
        }
        self.send(
            link,
            &Message::AsaSettings(AsaSettings {
                session,
                personality,
                self_play,
                brightness,
            }),
        )?;
        Ok(true)
    }

    /// Ends the session on purpose: sends `Bye(reason)` and forgets the session identity, so the
    /// device does not have to wait out its host-silence timeout.
    ///
    /// Does nothing when no session is established. The takeover reasons (`HostSleeping`,
    /// `FirmwareUpdate`) are only sent when [`Session::supports_host_takeovers`]; an older device
    /// would not know them, so for it the session just ends without a `Bye`.
    ///
    /// # Errors
    /// [`SessionError::Transport`] / [`SessionError::WriteZero`] if the write fails. The session is
    /// closed either way.
    pub fn close<L: SerialLink>(
        &mut self,
        link: &mut L,
        reason: ByeReason,
    ) -> Result<(), SessionError<L::Error>> {
        if self.current_session.is_none() {
            return Ok(());
        }
        let takeover = matches!(reason, ByeReason::HostSleeping | ByeReason::FirmwareUpdate);
        let result = if takeover && !self.supports_host_takeovers() {
            Ok(())
        } else {
            self.send(link, &Message::Bye(Bye { reason }))
        };
        self.clear_session_identity();
        result
    }

    /// Sends a heartbeat `Ping` and records it as pending (see [`Session::heartbeat_timed_out`]).
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_ping<L: SerialLink>(
        &mut self,
        link: &mut L,
        t_ms: u32,
    ) -> Result<(), SessionError<L::Error>> {
        tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
            host_ms = t_ms, previous_misses = self.heartbeat.misses(), "ping issued");
        self.heartbeat.on_ping_sent(t_ms);
        self.send(link, &Message::Ping(Ping { t_ms }))
    }

    /// Sends a `Presentation` to the device (Slice 002 return path).
    ///
    /// Unsupported or unresolved devices produce no encode.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_presentation<L: SerialLink>(
        &mut self,
        link: &mut L,
        presentation: Presentation,
    ) -> Result<(), SessionError<L::Error>> {
        if !self
            .effective_caps()
            .contains(Capabilities::PRESENTATION_V1)
        {
            return Ok(());
        }
        self.send(link, &Message::Presentation(presentation))
    }

    /// Sends the desk status for the current session. Returns `Ok(false)` without encoding
    /// anything when there is no session or `DESK_STATUS_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_status<L: SerialLink>(
        &mut self,
        link: &mut L,
        status: DeskStatus,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self.effective_caps().contains(Capabilities::DESK_STATUS_V1) {
            return Ok(false);
        }
        self.send(link, &Message::Status(Status { session, status }))?;
        Ok(true)
    }

    /// Sends now-playing text (`None` clears it) for the current session. Returns `Ok(false)`
    /// without encoding anything when there is no session or `MEDIA_INFO_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_media_info<L: SerialLink>(
        &mut self,
        link: &mut L,
        info: Option<MediaInfo>,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self.effective_caps().contains(Capabilities::MEDIA_INFO_V1) {
            return Ok(false);
        }
        self.send(link, &Message::MediaInfo(MediaInfoUpdate { session, info }))?;
        Ok(true)
    }

    /// Sends the microphone state for the current session. Returns `Ok(false)` without encoding
    /// anything when there is no session or `MIC_STATE_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_mic_state<L: SerialLink>(
        &mut self,
        link: &mut L,
        mic: MicState,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self.effective_caps().contains(Capabilities::MIC_STATE_V1) {
            return Ok(false);
        }
        self.send(link, &Message::MicState(MicStateUpdate { session, mic }))?;
        Ok(true)
    }

    /// Sends the control labels for the current session. Returns `Ok(false)` without encoding
    /// anything when there is no session or `CONTROL_LABELS_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_control_labels<L: SerialLink>(
        &mut self,
        link: &mut L,
        labels: ControlLabels,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self
            .effective_caps()
            .contains(Capabilities::CONTROL_LABELS_V1)
        {
            return Ok(false);
        }
        self.send(
            link,
            &Message::ControlLabels(ControlLabelsUpdate { session, labels }),
        )?;
        Ok(true)
    }

    /// Sends the profile picker's entries (Auto, then the pinned profiles) and the pin the desktop
    /// runs. Returns `Ok(false)` without encoding anything when there is no session or
    /// `PROFILE_PICKER_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_profile_choices<L: SerialLink>(
        &mut self,
        link: &mut L,
        choices: ProfileChoices,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self
            .effective_caps()
            .contains(Capabilities::PROFILE_PICKER_V1)
        {
            return Ok(false);
        }
        self.send(
            link,
            &Message::ProfileChoices(ProfileChoicesUpdate { session, choices }),
        )?;
        Ok(true)
    }

    /// Sends which contextual buttons have a Hold. Returns `Ok(false)` without encoding anything
    /// when there is no session or `HOLD_RING_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_hold_actions<L: SerialLink>(
        &mut self,
        link: &mut L,
        actions: HoldActions,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self.effective_caps().contains(Capabilities::HOLD_RING_V1) {
            return Ok(false);
        }
        self.send(
            link,
            &Message::HoldActions(HoldActionsUpdate { session, actions }),
        )?;
        Ok(true)
    }

    /// Sends whether Hold + turn opens the profile picker. Returns `Ok(false)` without encoding
    /// anything when there is no session or `HELD_TURN_MODE_V1` was not negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_held_turn_mode<L: SerialLink>(
        &mut self,
        link: &mut L,
        picker: bool,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self
            .effective_caps()
            .contains(Capabilities::HELD_TURN_MODE_V1)
        {
            return Ok(false);
        }
        self.send(
            link,
            &Message::HeldTurnMode(HeldTurnModeUpdate { session, picker }),
        )?;
        Ok(true)
    }

    /// Sends one action outcome for the current session. Returns `Ok(false)` without encoding
    /// anything when there is no session or `ACTION_FEEDBACK_V1` was not negotiated. `Triggered`
    /// goes out as `Unverified` unless `QUIET_ACK_V1` was negotiated.
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn send_feedback<L: SerialLink>(
        &mut self,
        link: &mut L,
        feedback: ActionFeedback,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self
            .effective_caps()
            .contains(Capabilities::ACTION_FEEDBACK_V1)
        {
            return Ok(false);
        }
        // A device that did not negotiate the quiet acknowledgement still gets today's Unverified.
        let kind = match feedback.kind {
            FeedbackKind::Triggered
                if !self.effective_caps().contains(Capabilities::QUIET_ACK_V1) =>
            {
                FeedbackKind::Unverified
            }
            kind => kind,
        };
        self.send(
            link,
            &Message::Feedback(Feedback {
                session,
                action: feedback.action,
                kind,
            }),
        )?;
        Ok(true)
    }

    /// Asks the device for one `Internals` snapshot. Returns `false` (nothing sent) without an
    /// established session or when the device did not negotiate `DEVICE_INTERNALS_V1`. The answer
    /// arrives later through [`Session::pump`] and is read with [`Session::internals`].
    ///
    /// # Errors
    /// [`SessionError::Transport`] if the write fails.
    pub fn request_internals<L: SerialLink>(
        &mut self,
        link: &mut L,
    ) -> Result<bool, SessionError<L::Error>> {
        let Some(session) = self.current_session else {
            return Ok(false);
        };
        if !self
            .effective_caps()
            .contains(Capabilities::DEVICE_INTERNALS_V1)
        {
            return Ok(false);
        }
        self.send(
            link,
            &Message::InternalsRequest(InternalsRequest { session }),
        )?;
        Ok(true)
    }

    /// The latest `Internals` snapshot of this connection (`None` until one arrives, and again
    /// after the connection ends).
    #[must_use]
    pub const fn internals(&self) -> Option<DeviceInternals> {
        self.internals
    }

    /// When the latest accepted internals report arrived; rereading the cache does not refresh it.
    #[must_use]
    pub const fn internals_received_at(&self) -> Option<std::time::Instant> {
        self.internals_received_at
    }

    /// Whether the heartbeat has missed its threshold (the caller then raises `HeartbeatTimeout`).
    #[must_use]
    pub fn heartbeat_timed_out(&self) -> bool {
        self.heartbeat.timed_out()
    }

    fn handle<L: SerialLink>(
        &mut self,
        packet: &[u8],
        link: &mut L,
        manager: &mut ConnectionManager,
        orchestrator: &mut Orchestrator,
    ) -> Result<(), SessionError<L::Error>> {
        let mut scratch: heapless::Vec<u8, MAX_FRAME> = heapless::Vec::new();
        let decoded = decode_message(packet, &mut scratch, &self.config.supported_majors);
        let decoded = decoded.or_else(|error| {
            // Older usage firmware could append its ack directly after a partial screen report.
            let hello = self.sent_hello.ok_or(error)?;
            handshake_suffixes(packet)
                .filter_map(|suffix| {
                    decode_message(suffix, &mut scratch, &self.config.supported_majors).ok()
                })
                .find(|(_, msg)| matches!(msg, Message::HelloAck(ack) if ack.nonce_echo == hello.nonce))
                .ok_or(error)
        });
        match decoded {
            Ok((header, message)) => {
                match self.inbound.classify(header.seq) {
                    SeqClass::Duplicate => return Ok(()),
                    SeqClass::Gap(skipped) => {
                        self.diagnostics.sequence_gaps =
                            self.diagnostics.sequence_gaps.saturating_add(1);
                        self.observe(
                            ActivityEventKind::ProtocolSequenceGap,
                            Some(ActivityMetadata::ProtocolSequenceGap { skipped }),
                        );
                    }
                    SeqClass::First | SeqClass::Ok => {}
                }
                self.handle_message(header.version, message, link, manager, orchestrator)?;
            }
            Err(ProtoError::UnsupportedVersion) => {
                // A supported-major gate rejected the frame. Read just the header to learn the
                // device's major and surface incompatibility (the payload layout is not trusted).
                let mut header_scratch: heapless::Vec<u8, MAX_FRAME> = heapless::Vec::new();
                if let Ok((header, _payload)) = decode_frame(packet, &mut header_scratch) {
                    self.inbound.classify(header.seq);
                    if manager.apply(ManagerEvent::HandshakeIncompatible {
                        device_major: header.version.major,
                    }) {
                        self.clear_session_identity();
                        self.observe(ActivityEventKind::IncompatibleFirmware, None);
                        self.send(
                            link,
                            &Message::Bye(Bye {
                                reason: ByeReason::IncompatibleVersion,
                            }),
                        )?;
                    }
                }
            }
            Err(error) => {
                tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                    encoded_bytes = packet.len(), ?error, "frame rejected");
                let mut header_scratch: heapless::Vec<u8, MAX_FRAME> = heapless::Vec::new();
                let safe_header = decode_frame(packet, &mut header_scratch)
                    .ok()
                    .map(|(header, _)| header);
                // An intact frame this app cannot read still comes from a live device. Only a
                // device with the usage link counts: it sends nothing outside a session, while
                // others go on sending health after a restart that ended it.
                if matches!(error, ProtoError::Postcard)
                    && safe_header.is_some()
                    && self.supports_bobber()
                {
                    self.heartbeat.on_activity();
                }
                self.diagnostics.malformed_frames =
                    self.diagnostics.malformed_frames.saturating_add(1);
                self.observe(
                    ActivityEventKind::ProtocolMalformedFrame,
                    Some(ActivityMetadata::ProtocolMalformed {
                        category: malformed_category(error),
                        payload_len: safe_header.map(|header| header.payload_len),
                        sequence: safe_header.map(|header| header.seq),
                    }),
                );
            }
        }
        Ok(())
    }

    fn handle_message<L: SerialLink>(
        &mut self,
        device_version: ProtocolVersion,
        message: Message,
        link: &mut L,
        manager: &mut ConnectionManager,
        orchestrator: &mut Orchestrator,
    ) -> Result<(), SessionError<L::Error>> {
        match message {
            Message::HelloAck(ack) => {
                tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                    host_ms = self.host_ms, firmware_major = ack.firmware_version.major,
                    firmware_minor = ack.firmware_version.minor,
                    firmware_patch = ack.firmware_version.patch, "hello ack received");
                let Some(sent) = self.sent_hello else {
                    return Ok(()); // unsolicited HelloAck — ignore
                };
                match evaluate_hello_ack(
                    &sent,
                    &ack,
                    device_version,
                    self.config.protocol_version,
                    &self.config.supported_majors,
                ) {
                    HandshakeOutcome::Compatible(ready) => {
                        if self.last_device != Some(ack.device_id) {
                            self.last_device = Some(ack.device_id);
                            self.device_epoch += 1;
                        }
                        // Session identity is scoped to this connection: the nonce we sent becomes
                        // the current session only once the handshake is accepted.
                        self.current_session = Some(sent.nonce);
                        // The handshake is over. Retiring the outstanding `Hello` makes any later
                        // `HelloAck` take the unsolicited path above and be ignored, as protocol
                        // contract section 8 requires of a message invalid for the current phase.
                        // Left set, a stray or duplicate ack would be re-evaluated and a nonce
                        // mismatch would take the `BadNonce` arm, tearing down a live session.
                        self.sent_hello = None;
                        manager.apply(ManagerEvent::HandshakeOk(summarize(&ack, device_version)));
                        self.negotiated_caps = ready.negotiated_caps;
                        self.observe(ActivityEventKind::HandshakeSucceeded, None);
                        self.observe(
                            ActivityEventKind::DeviceNegotiated,
                            Some(ActivityMetadata::Negotiated {
                                firmware_major: ack.firmware_version.major,
                                firmware_minor: ack.firmware_version.minor,
                                firmware_patch: ack.firmware_version.patch,
                                protocol_major: device_version.major,
                                protocol_minor: device_version.minor,
                                device_id_hash_short: hash_device_id_short(&ack.device_id),
                                capabilities: ready.negotiated_caps.bits(),
                            }),
                        );
                        self.send(link, &Message::Ready(ready))?;
                        // Resynchronize the device to our desired state on (re)connect (FR-009).
                        let desired = orchestrator.resync_state();
                        self.transmit_set_state(link, desired)?;
                    }
                    HandshakeOutcome::Incompatible { device_major } => {
                        self.clear_session_identity();
                        if manager.apply(ManagerEvent::HandshakeIncompatible { device_major }) {
                            self.observe(ActivityEventKind::IncompatibleFirmware, None);
                            self.send(
                                link,
                                &Message::Bye(Bye {
                                    reason: ByeReason::IncompatibleVersion,
                                }),
                            )?;
                        }
                    }
                    HandshakeOutcome::BadNonce => {
                        // Identity not confirmed — treat as a failed handshake.
                        self.clear_session_identity();
                        manager.apply(ManagerEvent::HandshakeTimeout);
                        self.observe(ActivityEventKind::HandshakeTimedOut, None);
                    }
                }
            }
            Message::Pong(pong) => {
                tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                    host_ms = self.host_ms, ping_ms = pong.t_ms_echo, device_ms = pong.uptime_ms,
                    misses = self.heartbeat.misses(), "pong received");
                self.heartbeat.on_pong(pong.t_ms_echo, self.host_ms);
                self.diagnostics.last_pong = Some((std::time::Instant::now(), pong.uptime_ms));
                self.device_clock
                    .on_pong(pong.t_ms_echo, self.host_ms, pong.uptime_ms);
            }
            Message::StateReport(report) if self.reported != Some(report.reported) => {
                self.reported = Some(report.reported);
                self.observe(
                    if report.reported == orchestrator.desired().to_companion() {
                        ActivityEventKind::StateSynchronized
                    } else {
                        ActivityEventKind::DeviceStateObserved
                    },
                    Some(ActivityMetadata::DeviceState {
                        reported: report.reported,
                    }),
                );
            }
            Message::MascotActionApplied(applied) => {
                self.last_mascot_action_applied = Some(applied);
                self.observe(
                    ActivityEventKind::SocialActionApplied,
                    Some(ActivityMetadata::Action {
                        state: None,
                        personality: Some(applied.personality),
                        self_play: None,
                        action: Some(applied.action),
                        seed: Some(applied.seed),
                        applied_at_ms: Some(applied.applied_at_ms),
                        autonomous: None,
                    }),
                );
            }
            Message::Health(health) => self.diagnostics.free_bytes = Some(health.free_bytes),
            Message::Diagnostic(diagnostic) => {
                if let Some((metric, value)) =
                    solmarin_protocol::frame_timing::Metric::decode(diagnostic)
                        .filter(|_| self.supports_bobber())
                {
                    tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                        ?metric, value, "device frame timing");
                } else {
                    self.observe(
                        device_diagnostic_kind(diagnostic.code),
                        Some(ActivityMetadata::DeviceDiagnostic {
                            category: diagnostic.category,
                            code: diagnostic.code,
                        }),
                    );
                }
            }
            Message::Error(error) => {
                self.diagnostics.device_errors = self.diagnostics.device_errors.saturating_add(1);
                self.observe(
                    match error.category {
                        solmarin_protocol::ErrorCategory::Busy => ActivityEventKind::DeviceBusy,
                        solmarin_protocol::ErrorCategory::Timeout => {
                            ActivityEventKind::DeviceTimedOut
                        }
                        _ => ActivityEventKind::DeviceError,
                    },
                    Some(ActivityMetadata::DeviceDiagnostic {
                        category: error.category,
                        code: error.code,
                    }),
                );
            }
            // Unnegotiated input stays inert, mirroring the firmware Presentation gate.
            Message::InputEvent(event) if self.supports_input(&event) => {
                self.pending_inputs.push(event);
            }
            // A pick counts only from this session with the picker negotiated; anything else is
            // dropped unseen, so an old session's pick can never pin a profile in a new one.
            Message::ProfilePick(report)
                if self
                    .effective_caps()
                    .contains(Capabilities::PROFILE_PICKER_V1)
                    && self.current_session == Some(report.session) =>
            {
                self.pending_picks.push(report.pick);
            }
            // Only a snapshot answering this session counts; a stale one is dropped unseen.
            Message::Internals(report)
                if self
                    .effective_caps()
                    .contains(Capabilities::DEVICE_INTERNALS_V1)
                    && self.current_session == Some(report.session) =>
            {
                self.internals = Some(report.internals);
                self.internals_received_at = self.host_instant;
            }
            // Only the identity of this session counts. A product or board the catalog does not
            // know is never guessed: effective support stays empty and flashing refuses it.
            Message::Identity(report)
                if self
                    .negotiated_caps
                    .contains(Capabilities::PRODUCT_IDENTITY_V1)
                    && self.current_session == Some(report.session)
                    && self.identity.is_none() =>
            {
                if self.supports_bobber() {
                    self.heartbeat.on_activity();
                }
                let identity = DeviceIdentity::from_wire(&report);
                self.identity = Some(identity);
                self.transmit_set_state(link, orchestrator.resync_state())?;
            }
            // Only the build report of this session counts, once; it never gates anything.
            Message::BuildInfo(report)
                if self.negotiated_caps.contains(Capabilities::BUILD_INFO_V1)
                    && self.current_session == Some(report.session)
                    && self.build.is_none() =>
            {
                self.build = Some(report);
            }
            Message::BobberAction(action)
                if self.current_session == Some(action.session) && self.supports_bobber() =>
            {
                self.heartbeat.on_activity();
                let _ = self.pending_bobber_actions.push(action);
            }
            Message::BobberControl(control)
                if self.current_session == Some(control.session)
                    && self.supports_bobber_displays() =>
            {
                self.heartbeat.on_activity();
                let _ = self
                    .pending_bobber_controls
                    .push((control, self.drained_at));
            }
            Message::UsageScreen(report)
                if self.current_session == Some(report.session)
                    && self.negotiated_caps.contains(Capabilities::USAGE_SCREEN_V1)
                    && self.supports_bobber_displays() =>
            {
                self.heartbeat.on_activity();
                tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                    host_ms = self.host_ms, device_ms = report.drawn_ms, "screen report received");
                self.usage_screen = Some(report);
            }
            // The device is ending the session: no connection, no session identity.
            Message::Bye(_) => {
                self.clear_session_identity();
                manager.apply(ManagerEvent::PortRemoved);
                return Err(SessionError::PeerClosed);
            }
            // `Ready` and the remaining device→desktop kinds are observed by the UI layer, not here.
            _ => {}
        }
        Ok(())
    }

    fn supports_input(&self, event: &InputEvent) -> bool {
        use solmarin_protocol::{ControlId, InputKind};
        let caps = self.effective_caps();
        caps.contains(Capabilities::PHYSICAL_INPUT_V1)
            && match event.control {
                ControlId::Rotary => true,
                ControlId::PressedRotary => {
                    caps.contains(Capabilities::BUTTON_INPUT_V1)
                        && (caps.contains(Capabilities::HELD_ROTATION_V1)
                            || caps.contains(Capabilities::HELD_TURN_MODE_V1))
                }
                ControlId::Button => {
                    caps.contains(Capabilities::BUTTON_INPUT_V1)
                        && (event.kind != InputKind::Hold
                            || caps.contains(Capabilities::KNOB_HOLD_V1))
                }
                ControlId::ContextButton(_) => caps.contains(Capabilities::CONTEXT_BUTTONS_V1),
            }
            && (event.kind != InputKind::DoublePress
                || caps.contains(Capabilities::DOUBLE_PRESS_V1))
    }

    fn transmit_set_state<L: SerialLink>(
        &mut self,
        link: &mut L,
        desired: SendableState,
    ) -> Result<(), SessionError<L::Error>> {
        if !self.can_sync_state() {
            return Ok(());
        }
        self.send(
            link,
            &Message::SetState(SetState {
                desired,
                at_ms: None,
            }),
        )
    }

    fn send<L: SerialLink>(
        &mut self,
        link: &mut L,
        message: &Message,
    ) -> Result<(), SessionError<L::Error>> {
        if self.tx_needs_delimiter {
            // Close a partial COBS packet before sending the next required frame or opening.
            match link.write(&[0]) {
                Ok(1) => self.tx_needs_delimiter = false,
                Ok(_) => {
                    self.clear_session_identity();
                    return Err(SessionError::WriteZero);
                }
                Err(error) => {
                    self.clear_session_identity();
                    return Err(SessionError::Transport(error));
                }
            }
        }
        let mut wire: heapless::Vec<u8, MAX_WIRE> = heapless::Vec::new();
        if encode_message(
            message,
            self.config.protocol_version,
            self.tx_seq,
            &mut wire,
        )
        .is_err()
        {
            self.clear_session_identity();
            return Err(SessionError::Encoding);
        }
        let sequence = self.tx_seq;
        self.tx_seq = self.tx_seq.wrapping_add(1);
        let kind = match message {
            Message::Hello(_) => Some("hello"),
            Message::Ready(_) => Some("ready"),
            Message::Ping(_) => Some("ping"),
            Message::BobberUsage(_) => Some("usage"),
            Message::BobberUsageDetails(_) => Some("usage details"),
            _ => None,
        };
        if let Some(kind) = kind {
            tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                sequence, kind, encoded_bytes = wire.len(), "frame write started");
        }
        let mut sent = 0;
        while sent < wire.len() {
            let n = match link.write(&wire[sent..]) {
                Ok(n) => n,
                Err(error) => {
                    tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                        sequence, sent, encoded_bytes = wire.len(), "frame write failed");
                    self.clear_session_identity();
                    return Err(SessionError::Transport(error));
                }
            };
            if n == 0 {
                tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                    sequence, sent, encoded_bytes = wire.len(), "frame write stopped");
                self.clear_session_identity();
                return Err(SessionError::WriteZero);
            }
            sent += n;
        }
        if let Some(kind) = kind {
            tracing::trace!(target: "solmarin_link", generation = self.connection_generation,
                sequence, kind, "frame write finished");
        }
        Ok(())
    }

    /// Drops every observation and input scoped to the ended connection.
    fn clear_session_identity(&mut self) {
        self.current_session = None;
        self.sent_hello = None;
        self.negotiated_caps = Capabilities::NONE;
        self.pending_inputs.clear();
        self.pending_picks.clear();
        self.pending_bobber_actions.clear();
        self.pending_bobber_controls.clear();
        self.usage_screen = None;
        self.rx.clear();
        self.discard_rx = false;
        self.drained_at = None;
        self.reported = None;
        self.last_mascot_action_applied = None;
        self.heartbeat = HeartbeatMonitor::default();
        self.device_clock.reset();
        // The figures describe the ended connection; the counters stay until the next `open`.
        self.diagnostics.free_bytes = None;
        self.diagnostics.last_pong = None;
        self.internals = None;
        self.internals_received_at = None;
        self.identity = None;
        self.build = None;
    }

    fn observe(&mut self, kind: ActivityEventKind, metadata: Option<ActivityMetadata>) {
        self.activity.push(SessionActivity::new(kind, metadata));
    }
}

fn device_diagnostic_kind(code: u16) -> ActivityEventKind {
    match code {
        1 => ActivityEventKind::DeviceDiagnosticFraming,
        2 => ActivityEventKind::DeviceDiagnosticChecksum,
        3 => ActivityEventKind::DeviceDiagnosticVersion,
        4 => ActivityEventKind::DeviceDiagnosticPayload,
        5 => ActivityEventKind::DeviceSequenceGap,
        6 => ActivityEventKind::DeviceDisplayFault,
        7 => ActivityEventKind::DeviceLinkLost,
        _ => ActivityEventKind::DeviceDiagnosticUnknown,
    }
}

fn malformed_category(error: ProtoError) -> crate::activity::ProtocolMalformedCategory {
    match error {
        ProtoError::BadCrc => crate::activity::ProtocolMalformedCategory::Checksum,
        ProtoError::UnsupportedVersion => crate::activity::ProtocolMalformedCategory::Version,
        ProtoError::PayloadTooLarge | ProtoError::Postcard => {
            crate::activity::ProtocolMalformedCategory::Payload
        }
        ProtoError::BufferOverflow
        | ProtoError::Cobs
        | ProtoError::TooShort
        | ProtoError::BadMagic
        | ProtoError::LengthMismatch => crate::activity::ProtocolMalformedCategory::Framing,
    }
}
#[cfg(test)]
mod tests {
    //! `HandshakeOutcome::Incompatible` from `evaluate_hello_ack` can never actually be produced
    //! through the wire path: `decode_message` (see `handle`, above) already gates every inbound
    //! frame on `self.config.supported_majors` — the exact same list `evaluate_hello_ack` checks —
    //! before `handle_message` ever runs. A frame whose major would trigger `Incompatible` here is
    //! rejected earlier as `ProtoError::UnsupportedVersion` and handled by the *other*,
    //! frame-level incompatible path in `handle()` instead. This is a structural fact of the
    //! existing dual-gate design, not something introduced here — no test built on `Session`'s
    //! public wire API (`open`/`pump`) can reach this branch, confirmed empirically. This unit
    //! test exercises the private `handle_message` directly (module-private access) so the
    //! `current_session` invariant is still proven at the point that decides it.

    use super::*;
    use crate::device::nonce::FixedNonceSource;
    use solmarin_protocol::HelloAck;

    struct NullLink;

    impl SerialLink for NullLink {
        type Error = std::convert::Infallible;

        fn read(&mut self, _buf: &mut [u8]) -> Result<usize, Self::Error> {
            Ok(0)
        }

        fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            Ok(buf.len())
        }
    }

    #[test]
    fn handle_message_clears_current_session_on_incompatible_outcome() {
        let mut session = Session::with_nonce_source(
            SessionConfig::default(),
            Box::new(FixedNonceSource::new(vec![7])),
        );
        // Simulate an already-accepted session: a Hello was sent and its nonce is the live
        // session identity (exactly the state `Compatible` leaves behind).
        session.sent_hello = Some(build_hello(
            session.config.app_version,
            session.config.capabilities,
            7,
        ));
        session.current_session = Some(7);

        let ack = HelloAck {
            device_caps: Capabilities::NONE,
            device_id: [0u8; 16],
            firmware_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            nonce_echo: 7, // correct nonce: evaluate_hello_ack must not short-circuit to BadNonce
        };
        // Not in `SessionConfig::default()`'s `supported_majors` (`[PROTOCOL_MAJOR]`) — only
        // reachable by calling `handle_message` directly, since `decode_message` would reject a
        // real wire frame at this major before `handle_message` ever saw it.
        let incompatible_version = ProtocolVersion::new(99, 0);

        let mut link = NullLink;
        let mut manager = ConnectionManager::new();
        let mut orchestrator = Orchestrator::new();

        session
            .handle_message(
                incompatible_version,
                Message::HelloAck(ack),
                &mut link,
                &mut manager,
                &mut orchestrator,
            )
            .expect("handle_message");

        assert_eq!(
            session.current_session, None,
            "an Incompatible handshake outcome must clear the live session identity"
        );
    }

    #[test]
    fn only_a_different_device_starts_a_new_epoch() {
        let mut session = Session::with_nonce_source(
            SessionConfig::default(),
            Box::new(FixedNonceSource::new(vec![7, 8, 9])),
        );
        let mut link = NullLink;
        let mut manager = ConnectionManager::new();
        let mut orchestrator = Orchestrator::new();
        let mut epochs = Vec::new();
        for (nonce_echo, device) in [(7, 1), (8, 1), (9, 2)] {
            session.open(&mut link, &mut manager).expect("open");
            let ack = HelloAck {
                device_caps: Capabilities::NONE,
                device_id: [device; 16],
                firmware_version: FirmwareVersion {
                    major: 0,
                    minor: 1,
                    patch: 6,
                },
                nonce_echo,
            };
            session
                .handle_message(
                    ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR),
                    Message::HelloAck(ack),
                    &mut link,
                    &mut manager,
                    &mut orchestrator,
                )
                .expect("handle_message");
            assert_eq!(session.current_session(), Some(nonce_echo));
            epochs.push(session.device_epoch());
        }
        assert_eq!(epochs[0], epochs[1]);
        assert_ne!(epochs[1], epochs[2]);
    }

    #[test]
    fn a_pong_teaches_the_device_clock_and_a_new_connection_forgets_it() {
        let mut session = Session::with_nonce_source(
            SessionConfig::default(),
            Box::new(FixedNonceSource::new(vec![7, 8])),
        );
        let mut link = NullLink;
        let mut manager = ConnectionManager::new();
        let mut orchestrator = Orchestrator::new();
        assert_eq!(session.device_clock().age(0, 0), None);

        session.set_host_ms(1_040);
        session
            .handle_message(
                ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR),
                Message::Pong(solmarin_protocol::Pong {
                    t_ms_echo: 1_000,
                    uptime_ms: 5_020,
                }),
                &mut link,
                &mut manager,
                &mut orchestrator,
            )
            .expect("handle_message");
        // Device 5_100 at host 1_100; stamped 5_000, so 100 ms old.
        assert_eq!(
            session.device_clock().age(5_000, 1_100),
            Some(std::time::Duration::from_millis(100))
        );

        // Reconnecting restarts the device clock: the old offset must not judge new input.
        session.open(&mut link, &mut manager).expect("open");
        assert_eq!(session.device_clock().age(5_000, 1_100), None);
    }

    fn fixtures() -> (Session, NullLink, ConnectionManager, Orchestrator) {
        (
            Session::with_nonce_source(
                SessionConfig::default(),
                Box::new(FixedNonceSource::new(vec![7, 8])),
            ),
            NullLink,
            ConnectionManager::new(),
            Orchestrator::new(),
        )
    }

    fn deliver(
        session: &mut Session,
        message: Message,
        link: &mut NullLink,
        manager: &mut ConnectionManager,
        orchestrator: &mut Orchestrator,
    ) {
        session
            .handle_message(
                ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR),
                message,
                link,
                manager,
                orchestrator,
            )
            .expect("handle_message");
    }

    #[test]
    fn health_is_stored_and_forgotten_with_the_connection() {
        let (mut session, mut link, mut manager, mut orchestrator) = fixtures();
        assert_eq!(session.diagnostics().free_bytes, None);
        deliver(
            &mut session,
            Message::Health(solmarin_protocol::Health {
                free_bytes: 123_456,
            }),
            &mut link,
            &mut manager,
            &mut orchestrator,
        );
        assert_eq!(session.diagnostics().free_bytes, Some(123_456));
        session.open(&mut link, &mut manager).expect("open");
        assert_eq!(session.diagnostics().free_bytes, None);
    }

    #[test]
    fn a_pong_stores_the_device_uptime_and_the_round_trip() {
        let (mut session, mut link, mut manager, mut orchestrator) = fixtures();
        session.send_ping(&mut link, 1_000).expect("ping");
        session.set_host_ms(1_025);
        deliver(
            &mut session,
            Message::Pong(solmarin_protocol::Pong {
                t_ms_echo: 1_000,
                uptime_ms: 77_000,
            }),
            &mut link,
            &mut manager,
            &mut orchestrator,
        );
        let diagnostics = session.diagnostics();
        assert_eq!(
            diagnostics.last_pong.map(|(_, uptime)| uptime),
            Some(77_000)
        );
        assert_eq!(diagnostics.rtt_ms, Some(25));
    }

    #[test]
    fn counters_count_errors_malformed_frames_and_gaps_and_reset_on_open() {
        let (mut session, mut link, mut manager, mut orchestrator) = fixtures();
        deliver(
            &mut session,
            Message::Error(solmarin_protocol::ErrorReport {
                category: solmarin_protocol::ErrorCategory::Busy,
                code: 1,
            }),
            &mut link,
            &mut manager,
            &mut orchestrator,
        );
        session
            .handle(&[1, 2, 3], &mut link, &mut manager, &mut orchestrator)
            .expect("handle");
        for seq in [0u16, 5] {
            let mut wire: heapless::Vec<u8, MAX_WIRE> = heapless::Vec::new();
            encode_message(
                &Message::Ping(Ping { t_ms: 0 }),
                ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR),
                seq,
                &mut wire,
            )
            .expect("encode");
            let packet = wire.strip_suffix(&[0]).unwrap_or(&wire).to_vec();
            session
                .handle(&packet, &mut link, &mut manager, &mut orchestrator)
                .expect("handle");
        }
        let counted = session.diagnostics();
        assert_eq!(counted.device_errors, 1);
        assert_eq!(counted.malformed_frames, 1);
        assert_eq!(counted.sequence_gaps, 1);

        session.open(&mut link, &mut manager).expect("open");
        let reset = session.diagnostics();
        assert_eq!(
            (
                reset.device_errors,
                reset.malformed_frames,
                reset.sequence_gaps
            ),
            (0, 0, 0)
        );
        assert_eq!(reset.last_pong, None);
        assert_eq!(reset.rtt_ms, None);
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn recovery_delimiterless_input_bounds_memory_and_read_work() {
        struct Flood {
            remaining: usize,
            reads: usize,
        }
        impl SerialLink for Flood {
            type Error = core::convert::Infallible;
            fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Self::Error> {
                self.reads += 1;
                let n = bytes.len().min(self.remaining);
                bytes[..n].fill(1);
                self.remaining -= n;
                Ok(n)
            }
            fn write(&mut self, bytes: &[u8]) -> Result<usize, Self::Error> {
                Ok(bytes.len())
            }
        }
        let mut session = Session::new(SessionConfig::default());
        let mut flood = Flood {
            remaining: 1024 * 1024,
            reads: 0,
        };
        session
            .pump(
                &mut flood,
                &mut ConnectionManager::new(),
                &mut Orchestrator::new(),
            )
            .unwrap();
        assert!(
            session.rx.len() <= MAX_WIRE,
            "retained bytes must respect the framing bound"
        );
        assert!(
            flood.reads <= 64,
            "one pump must yield while a sender still has bytes"
        );
    }
}
