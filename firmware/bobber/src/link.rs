//! Hardware-neutral device side of the CDC link, used by the board and simulator.

use crate::app::{Layer, LinkState, Picture, Screen, TouchMotion};
use heapless::{Deque, Vec};
use solmarin_model::{Capabilities, ProtocolVersion};
use solmarin_protocol::frame::{handshake_suffixes, HANDSHAKE_WIRE_LIMIT};
use solmarin_protocol::usage_screen::Report;
use solmarin_protocol::{
    decode_frame, decode_message, encode_message, negotiate, ByeReason, DeviceId, FirmwareVersion,
    HelloAck, Identity, IdentitySource, Message, Pong, Ready, SeqClass, SequenceTracker, MAX_FRAME,
    MAX_WIRE, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};

const SILENCE_MS: u64 = 4_000;
const UPDATE_MS: u64 = 120_000;
const SCREEN_REPORT_MS: u64 = 500;
const SCREEN_STALL_MS: u64 = 1_000;
const VERSION: ProtocolVersion = ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR);
const CAPS: Capabilities = Capabilities::PRODUCT_IDENTITY_V1
    .union(Capabilities::HOST_TAKEOVERS_V1)
    .union(Capabilities::BOBBER_LINK_V1)
    .union(Capabilities::BOBBER_ATTENTION_V1)
    .union(Capabilities::BOBBER_DISPLAYS_V1)
    .union(Capabilities::USAGE_SCREEN_V1)
    .union(Capabilities::USAGE_MEDIA_V1)
    .union(Capabilities::USAGE_TOKENS_V1)
    .union(Capabilities::USAGE_LIMIT_STATUS_V1)
    .union(Capabilities::USAGE_STEP_V1);

/// The RP2040 CDC bootloader gesture, matching Capstan.
pub const fn requests_bootloader(baud: u32, dtr: bool) -> bool {
    baud == 1200 && !dtr
}

include!(concat!(env!("OUT_DIR"), "/identity.rs"));

#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant)] // The embedded target has no allocator.
pub enum Event {
    State(LinkState),
    Data(Message),
    DisplaysConnected(u32),
    Usage(solmarin_protocol::bobber::Usage, u16),
}

/// The sea's reading and the step it is shown in.
type SeaShown = (Option<u8>, Option<u8>);

pub struct Link {
    rx: Vec<u8, { MAX_WIRE + HANDSHAKE_WIRE_LIMIT }>,
    discard_rx: bool,
    tx: Deque<u8, 512>,
    tx_partial: bool,
    screen: Option<Report>,
    screen_wire: Vec<u8, MAX_WIRE>,
    screen_sent: usize,
    screen_started: u64,
    sequence: SequenceTracker,
    tx_seq: u16,
    waiting: Option<(u32, Ready)>,
    online: Option<(u32, Capabilities)>,
    last_rx: u64,
    next_screen_report: u64,
    last_screen: Option<(Layer, Screen, TouchMotion, u32, SeaShown)>,
    update_until: Option<u64>,
    device_id: DeviceId,
}

impl Link {
    pub fn new(device_id: DeviceId) -> Self {
        Self {
            rx: Vec::new(),
            discard_rx: false,
            tx: Deque::new(),
            tx_partial: false,
            screen: None,
            screen_wire: Vec::new(),
            screen_sent: 0,
            screen_started: 0,
            sequence: SequenceTracker::new(),
            tx_seq: 0,
            waiting: None,
            online: None,
            last_rx: 0,
            next_screen_report: 0,
            last_screen: None,
            update_until: None,
            device_id,
        }
    }

    pub fn push(&mut self, byte: u8, now: u64) -> Option<Event> {
        if byte != 0 {
            if !self.discard_rx && self.rx.push(byte).is_err() {
                self.discard_rx = true;
                self.rx.clear();
            }
            return None;
        }
        if core::mem::take(&mut self.discard_rx) || self.rx.is_empty() {
            return None;
        }
        let mut scratch = Vec::<u8, MAX_FRAME>::new();
        let decoded = decode_message(&self.rx, &mut scratch, &[PROTOCOL_MAJOR]).or_else(|error| {
            // An older app can be ended during a write and reopen without a delimiter.
            handshake_suffixes(&self.rx)
                .filter_map(|suffix| decode_message(suffix, &mut scratch, &[PROTOCOL_MAJOR]).ok())
                .find(|(_, message)| matches!(message, Message::Hello(_)))
                .ok_or(error)
        });
        let incompatible_hello = decoded.is_err()
            && decode_frame(&self.rx, &mut scratch).is_ok_and(|(header, payload)| {
                header.version.major != PROTOCOL_MAJOR && payload.first() == Some(&0)
            });
        self.rx.clear();
        if incompatible_hello && self.online.is_none() {
            return Some(Event::State(LinkState::UpdateBobber));
        }
        let (header, message) = decoded.ok()?;

        if let Message::Hello(hello) = message {
            return Some(Event::State(self.begin(
                hello,
                header.version.minor,
                header.seq,
            )));
        }
        if self.sequence.classify(header.seq) == SeqClass::Duplicate {
            return None;
        }
        if let Message::Ready(ready) = message {
            let (nonce, expected) = self.waiting?;
            if ready != expected {
                return None;
            }
            self.waiting = None;
            self.last_rx = now;
            self.online = Some((nonce, ready.negotiated_caps));
            self.send(&Message::Identity(Identity {
                session: nonce,
                product: PRODUCT,
                board: BOARD,
                hw_rev: None,
                source: IdentitySource::Build,
            }));
            if ready
                .negotiated_caps
                .contains(Capabilities::BOBBER_LINK_V1.union(Capabilities::BOBBER_DISPLAYS_V1))
            {
                return Some(Event::DisplaysConnected(nonce));
            }
            return Some(Event::State(
                if ready.negotiated_caps.contains(Capabilities::BOBBER_LINK_V1) {
                    LinkState::Connected(nonce)
                } else {
                    LinkState::UpdateApp
                },
            ));
        }

        let (nonce, caps) = self.online?;
        let displays = caps.contains(Capabilities::BOBBER_DISPLAYS_V1);
        let for_session = match message {
            Message::Ping(ping) => {
                self.last_rx = now;
                if self.screen_sent != 0
                    && now.saturating_sub(self.screen_started) >= SCREEN_STALL_MS
                    && self.tx.push_front(0).is_ok()
                {
                    // Under prolonged backpressure an obsolete preview must give way to the link.
                    // The delimiter ends the incomplete frame before queued replies are written.
                    self.clear_screen();
                }
                self.send(&Message::Pong(Pong {
                    t_ms_echo: ping.t_ms,
                    uptime_ms: now as u32,
                }));
                return None;
            }
            Message::Bye(bye) => return Some(Event::State(self.close(bye.reason, caps, now))),
            Message::BobberUsage(data) => data.session,
            Message::BobberAgents(data) => data.session,
            Message::BobberTime(data) => data.session,
            Message::BobberAlert(data) => data.session,
            Message::BobberResult(data) => data.session,
            Message::BobberSettings(data) if displays => data.session,
            Message::BobberUsageDetails(data) if displays => data.session,
            Message::BobberMedia(data) if displays => data.session,
            Message::UsageMediaLevel(data) if caps.contains(Capabilities::USAGE_MEDIA_V1) => {
                data.session
            }
            Message::BobberLoad(data) if displays => data.session,
            Message::BobberWelcome(data) if displays => data.session,
            Message::BobberControlResult(data)
                if displays
                    && (caps.contains(Capabilities::USAGE_MEDIA_V1)
                        || data.status == data.status.for_legacy_media()) =>
            {
                data.session
            }
            _ => return None,
        };
        if for_session == nonce && caps.contains(Capabilities::BOBBER_LINK_V1) {
            if !matches!(message, Message::UsageMediaLevel(_)) {
                self.last_rx = now;
            }
            if let Message::BobberUsage(usage) = message {
                let usage = usage.for_usage_caps(
                    caps.contains(Capabilities::USAGE_TOKENS_V1),
                    caps.contains(Capabilities::USAGE_LIMIT_STATUS_V1),
                );
                return Some(Event::Usage(usage, header.seq));
            }
            return Some(Event::Data(message));
        }
        None
    }

    fn begin(&mut self, hello: solmarin_protocol::Hello, minor: u16, seq: u16) -> LinkState {
        self.online = None;
        self.waiting = None;
        self.reset_output();
        self.update_until = None;
        self.next_screen_report = 0;
        self.last_screen = None;
        self.sequence = SequenceTracker::new();
        self.sequence.classify(seq);
        if !hello
            .desktop_caps
            .contains(Capabilities::PRODUCT_IDENTITY_V1)
        {
            return LinkState::UpdateApp;
        }
        let (negotiated_minor, negotiated_caps) =
            negotiate(PROTOCOL_MINOR, minor, CAPS, hello.desktop_caps);
        self.waiting = Some((
            hello.nonce,
            Ready {
                negotiated_minor,
                negotiated_caps,
            },
        ));
        self.send(&Message::HelloAck(HelloAck {
            device_caps: CAPS,
            device_id: self.device_id,
            firmware_version: FIRMWARE_VERSION,
            nonce_echo: hello.nonce,
        }));
        if hello.desktop_caps.contains(Capabilities::BOBBER_LINK_V1) {
            LinkState::Waiting
        } else {
            LinkState::UpdateApp
        }
    }

    fn close(&mut self, reason: ByeReason, caps: Capabilities, now: u64) -> LinkState {
        self.online = None;
        self.reset_output();
        let takeovers = caps.contains(Capabilities::HOST_TAKEOVERS_V1);
        match reason {
            ByeReason::Shutdown => LinkState::Closed,
            ByeReason::HostSleeping if takeovers => LinkState::Sleeping,
            ByeReason::FirmwareUpdate if takeovers => {
                self.update_until = Some(now + UPDATE_MS);
                LinkState::Updating
            }
            _ => LinkState::Waiting,
        }
    }

    pub fn tick(&mut self, now: u64) -> Option<Event> {
        let silence = self.online.is_some() && now.saturating_sub(self.last_rx) >= SILENCE_MS;
        if silence || self.update_until.is_some_and(|until| now >= until) {
            self.online = None;
            self.reset_output();
            self.update_until = None;
            return Some(Event::State(LinkState::Waiting));
        }
        None
    }

    pub fn send_action(&mut self, action: solmarin_protocol::bobber::Action) {
        if self.online.is_some_and(|(nonce, caps)| {
            nonce == action.session && caps.contains(Capabilities::BOBBER_LINK_V1)
        }) {
            self.send(&Message::BobberAction(action));
        }
    }

    pub fn send_control(&mut self, control: solmarin_protocol::bobber::displays::Control) {
        if self.online.is_some_and(|(nonce, caps)| {
            nonce == control.session && caps.contains(Capabilities::BOBBER_DISPLAYS_V1)
        }) {
            self.send(&Message::BobberControl(control));
        }
    }

    #[cfg(feature = "frame-timing")]
    pub fn report_timing(&mut self, samples: &[(solmarin_protocol::frame_timing::Metric, u64)]) {
        if self.online.is_some() && self.tx.is_empty() {
            for &(metric, value) in samples {
                self.send(&Message::Diagnostic(metric.diagnostic(value)));
            }
        }
    }

    pub fn report_screen(&mut self, picture: &Picture, drawn_ms: u32, taps: u32, now: u64) {
        let Some((nonce, caps)) = self.online else {
            return;
        };
        let extended = caps.contains(Capabilities::USAGE_MEDIA_V1);
        // A new reading of the sea goes at once, so that the app's Asa changes with this one.
        let sea = (crate::screens::sea_water(picture), picture.extras.sea_step);
        let current = (picture.layer(), picture.screen, picture.motion, taps, sea);
        let changed = self.last_screen != Some(current);
        if !caps.contains(Capabilities::USAGE_SCREEN_V1)
            || self.screen_sent != 0
            || (!changed && (self.screen.is_some() || now < self.next_screen_report))
            || picture.link != LinkState::Connected(nonce)
        {
            return;
        }
        let stepped = caps.contains(Capabilities::USAGE_STEP_V1);
        if let Some(mut report) = crate::report::capture(picture, drawn_ms, taps, extended, stepped)
        {
            let tokens = caps.contains(Capabilities::USAGE_TOKENS_V1);
            let limits_status = caps.contains(Capabilities::USAGE_LIMIT_STATUS_V1);
            match &mut report.surface {
                solmarin_protocol::usage_screen::Surface::Usage {
                    readings: Some(usage),
                    ..
                }
                | solmarin_protocol::usage_screen::Surface::UsageStep {
                    readings: Some(usage),
                    ..
                } => *usage = usage.for_usage_caps(tokens, limits_status),
                solmarin_protocol::usage_screen::Surface::Clock {
                    account: Some(account),
                    ..
                } => *account = account.for_usage_caps(tokens, limits_status),
                _ => {}
            }
            self.screen = Some(report);
            self.screen_wire.clear();
            self.next_screen_report = now + SCREEN_REPORT_MS;
            self.last_screen = Some(current);
        }
    }

    fn send(&mut self, message: &Message) {
        let mut wire = Vec::new();
        if encode_message(message, VERSION, self.tx_seq, &mut wire).is_ok()
            && wire.len() <= self.tx.capacity() - self.tx.len()
        {
            for byte in wire {
                let _ = self.tx.push_back(byte);
            }
            self.tx_seq = self.tx_seq.wrapping_add(1);
            if self.screen_sent == 0 {
                self.screen_wire.clear();
            }
        }
    }

    fn reset_output(&mut self) {
        self.tx.clear();
        self.clear_screen();
        if self.tx_partial {
            // Bytes accepted by USB can still reach the host after this queue is cleared.
            let _ = self.tx.push_back(0);
        }
    }

    fn clear_screen(&mut self) {
        self.screen = None;
        self.screen_wire.clear();
        self.screen_sent = 0;
    }

    /// Prioritize link traffic over a screen that has yet to start. Once a frame has begun, its
    /// suffix stays contiguous on the wire. A USB write accepting zero bytes leaves it pending.
    pub fn outgoing(&mut self) -> &[u8] {
        if self.screen_sent != 0 {
            return &self.screen_wire[self.screen_sent..];
        }
        if !self.tx.is_empty() {
            return self.tx.as_slices().0;
        }
        if let Some(report) = self.screen {
            if !self.screen_wire.is_empty()
                || encode_message(
                    &Message::UsageScreen(report),
                    VERSION,
                    self.tx_seq,
                    &mut self.screen_wire,
                )
                .is_ok()
            {
                return &self.screen_wire;
            }
            self.clear_screen();
        }
        &[]
    }

    pub fn consume(&mut self, count: usize, now: u64) {
        if count == 0 {
            return;
        }
        if self.screen_sent != 0 || (self.tx.is_empty() && self.screen.is_some()) {
            if self.screen_sent == 0 {
                self.tx_seq = self.tx_seq.wrapping_add(1);
                self.screen_started = now;
            }
            self.screen_sent += count;
            self.tx_partial = self.screen_sent < self.screen_wire.len();
            if !self.tx_partial {
                self.clear_screen();
            }
            return;
        }
        for _ in 0..count.min(self.tx.len()) {
            if let Some(byte) = self.tx.pop_front() {
                self.tx_partial = byte != 0;
            }
        }
    }
}
