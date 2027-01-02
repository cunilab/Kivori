//! Host tests for the production runtime (T074).
//!
//! These drive the *same* [`Runtime`] the device binary runs, through the host sim adapters. Every
//! behaviour the firmware promises — the device-owned boot transition, handshake, heartbeat, state
//! commands, change-driven tile output, malformed-frame survival, safe diagnostics, and health cadence —
//! is asserted here, with no hardware.
//!
//! Nothing here validates a physical panel: `CaptureDisplay` is a buffer, not glass.
#![cfg(feature = "host-sim")]

use heapless::Vec as HVec;
use solmarin_asset_compiler::compile_default_blob;
use solmarin_assets::AssetBlob;
use solmarin_firmware::ports::{Clock, InputSource, Transport};
use solmarin_firmware::proto::{DeviceIdentity, RX_BYTES_PER_POLL};
use solmarin_firmware::render::{TILE_COLS, TILE_COUNT};
use solmarin_firmware::runtime::{Runtime, RuntimeConfig, Tick};
use solmarin_firmware::sim::{CaptureDisplay, SimPipe, VirtualClock};
use solmarin_model::input::InputLevels;
use solmarin_model::{
    Capabilities, CompanionState, MascotAction, MascotPersonality, ProtocolVersion, SendableState,
};
use solmarin_protocol::{
    decode_message, encode_message, Bye, ByeReason, ErrorCategory, FirmwareVersion, Hello, Message,
    Ping, PlayMascotAction, Ready, SetState, MAX_FRAME, MAX_WIRE, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};

fn identity() -> DeviceIdentity {
    DeviceIdentity {
        device_id: [0xAB; 16],
        firmware_version: FirmwareVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        capabilities: Capabilities::MASCOT_INTERACTION,
    }
}

fn wire_version() -> ProtocolVersion {
    ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR)
}

/// Host → device: frames `msg` with sequence `seq` onto the pipe.
fn host_write(pipe: &mut SimPipe, msg: &Message, seq: u16) {
    let mut wire: HVec<u8, MAX_WIRE> = HVec::new();
    encode_message(msg, wire_version(), seq, &mut wire).expect("encode");
    pipe.host_send(&wire).expect("pipe has capacity");
}

/// Decodes every complete device→host frame currently queued.
fn host_drain(pipe: &mut SimPipe) -> Vec<Message> {
    let bytes = pipe.host_recv();
    let mut messages = Vec::new();
    let mut scratch: HVec<u8, MAX_FRAME> = HVec::new();
    for packet in bytes.split(|&b| b == 0) {
        if packet.is_empty() {
            continue;
        }
        if let Ok((_, msg)) = decode_message(packet, &mut scratch, &[PROTOCOL_MAJOR]) {
            messages.push(msg);
        }
    }
    messages
}

/// A stub input source: this suite exercises the protocol/lifecycle/render loop, not physical
/// input, so it always reports no motion (the physical adapter is `physical_rotary::PhysicalRotary`).
struct NoInput;

impl InputSource for NoInput {
    fn sample(&mut self) -> InputLevels {
        InputLevels {
            a: false,
            b: false,
            sw: false,
            keys: [false; 3],
        }
    }
}

struct EndlessRx {
    pattern: Vec<u8>,
    at: usize,
    bytes: usize,
}

impl Transport for EndlessRx {
    type Error = core::convert::Infallible;

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.bytes += buf.len();
        assert!(
            self.bytes <= RX_BYTES_PER_POLL,
            "receive loop exceeded its tick budget"
        );
        for byte in buf.iter_mut() {
            *byte = self.pattern[self.at];
            self.at = (self.at + 1) % self.pattern.len();
        }
        Ok(buf.len())
    }

    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        Ok(buf.len())
    }
}

struct HeldSwitch {
    samples: usize,
}

impl InputSource for HeldSwitch {
    fn sample(&mut self) -> InputLevels {
        self.samples += 1;
        InputLevels {
            sw: true,
            ..NoInput.sample()
        }
    }
}

#[test]
fn endless_receive_traffic_still_polls_input_renders_and_completes_recovery() {
    let mut ping: HVec<u8, MAX_WIRE> = HVec::new();
    encode_message(
        &Message::Ping(Ping { t_ms: 1 }),
        wire_version(),
        0,
        &mut ping,
    )
    .unwrap();
    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    for pattern in [ping.to_vec(), vec![0x55]] {
        let mut transport = EndlessRx {
            pattern,
            at: 0,
            bytes: 0,
        };
        let mut runtime = Runtime::new(identity(), RuntimeConfig::default());
        let clock = VirtualClock::new();
        let mut input = HeldSwitch { samples: 0 };
        let mut display = Box::new(CaptureDisplay::new());
        for seconds in 0..=10 {
            transport.bytes = 0;
            let previous_samples = input.samples;
            let tick = runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
            assert_eq!(transport.bytes, RX_BYTES_PER_POLL);
            assert!(input.samples > previous_samples, "input was starved");
            assert!(tick.frame_rendered, "render cadence was starved");
            assert_eq!(tick.reboot, seconds == 10, "recovery deadline changed");
            clock.advance(1_000);
        }
    }
}

/// The whole test rig: runtime plus its four ports and the compiled asset blob.
struct Harness {
    runtime: Runtime<'static>,
    clock: VirtualClock,
    pipe: SimPipe,
    input: NoInput,
    display: Box<CaptureDisplay>,
    blob_bytes: Vec<u8>,
}

impl Harness {
    fn new() -> Self {
        Self {
            runtime: Runtime::new(identity(), RuntimeConfig::default()),
            clock: VirtualClock::new(),
            pipe: SimPipe::new(),
            input: NoInput,
            display: Box::new(CaptureDisplay::new()),
            blob_bytes: compile_default_blob(),
        }
    }

    /// One production tick at the current virtual time.
    fn step(&mut self) -> Tick {
        let blob = AssetBlob::parse(&self.blob_bytes).expect("valid blob");
        self.runtime.step(
            &self.clock,
            &mut self.pipe,
            &mut self.input,
            self.display.as_mut(),
            &blob,
        )
    }

    /// Advances the clock past the frame interval and ticks.
    fn tick_next_frame(&mut self) -> Tick {
        self.clock
            .advance(RuntimeConfig::default().frame_interval_ms);
        self.step()
    }
}

#[test]
fn boot_transitions_to_offline_and_paints_the_first_frame() {
    let mut h = Harness::new();
    let tick = h.step();

    // The device owns `booting` at power-on and falls back to `offline` with no host (FR-014/015).
    assert_eq!(tick.state, Some(CompanionState::Offline));
    assert_eq!(h.runtime.state(), CompanionState::Offline);
    assert_eq!(
        tick.tiles_flushed as usize, TILE_COUNT,
        "first frame flushes every tile"
    );
    assert_eq!(h.display.blits as usize, TILE_COUNT);
}

#[test]
fn a_tick_before_the_next_frame_flushes_nothing() {
    let mut h = Harness::new();
    h.step();
    let quiet = h.step();
    assert_eq!(
        quiet.tiles_flushed, 0,
        "no tile changed, so nothing may reach the panel (FR-013)"
    );
}

#[test]
fn a_late_frame_keeps_the_original_cadence_without_queuing_stale_frames() {
    let mut h = Harness::new();
    h.step();

    h.clock.advance(50);
    assert!(h.step().frame_rendered, "the overdue frame renders once");

    h.clock.advance(15);
    assert!(
        !h.step().frame_rendered,
        "the next anchored deadline is 66 ms"
    );

    h.clock.advance(1);
    assert!(h.step().frame_rendered, "the 66 ms deadline is preserved");
}

#[test]
fn the_handshake_is_answered_with_identity_and_nonce_echo() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::NONE,
            nonce: 0xDEAD_BEEF,
        }),
        0,
    );
    h.tick_next_frame();

    let replies = host_drain(&mut h.pipe);
    let ack = replies
        .iter()
        .find_map(|m| match m {
            Message::HelloAck(ack) => Some(ack),
            _ => None,
        })
        .expect("HelloAck");
    assert_eq!(ack.nonce_echo, 0xDEAD_BEEF);
    assert_eq!(ack.device_id, identity().device_id);
}

#[test]
fn ping_is_answered_with_pong_echoing_the_timestamp() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::NONE,
            nonce: 7,
        }),
        0,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);

    host_write(&mut h.pipe, &Message::Ping(Ping { t_ms: 4242 }), 1);
    h.tick_next_frame();

    let pong = host_drain(&mut h.pipe)
        .into_iter()
        .find_map(|m| match m {
            Message::Pong(p) => Some(p),
            _ => None,
        })
        .expect("Pong");
    assert_eq!(pong.t_ms_echo, 4242);
}

#[test]
fn set_state_is_applied_reported_and_repainted() {
    let mut h = Harness::new();
    h.step();
    for (seq, desired, expected) in [
        (0u16, SendableState::Idle, CompanionState::Idle),
        (1, SendableState::Happy, CompanionState::Happy),
    ] {
        host_write(
            &mut h.pipe,
            &Message::SetState(SetState {
                desired,
                at_ms: None,
            }),
            seq,
        );
        let tick = h.tick_next_frame();

        assert_eq!(h.runtime.state(), expected);
        assert!(
            tick.tiles_flushed as usize <= TILE_COUNT - TILE_COLS,
            "the unchanged top background row is not retransmitted"
        );
        let report = host_drain(&mut h.pipe)
            .into_iter()
            .find_map(|m| match m {
                Message::StateReport(r) => Some(r),
                _ => None,
            })
            .expect("StateReport");
        assert_eq!(report.reported, expected);
        let initial = h.display.frame().to_vec();
        h.clock.advance(600);
        h.step();
        assert_ne!(
            h.display.frame(),
            initial.as_slice(),
            "the transition advances after the immediate state report"
        );
    }
}

#[test]
fn social_action_changes_pixels_without_changing_semantic_state_and_is_acknowledged() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::MASCOT_INTERACTION,
            nonce: 1,
        }),
        0,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);
    host_write(
        &mut h.pipe,
        &Message::Ready(Ready {
            negotiated_minor: PROTOCOL_MINOR,
            negotiated_caps: Capabilities::MASCOT_INTERACTION,
        }),
        1,
    );
    h.tick_next_frame();
    host_write(
        &mut h.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Idle,
            at_ms: None,
        }),
        2,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);
    h.clock.advance(600);
    h.step();
    let before = h.display.frame().to_vec();

    host_write(
        &mut h.pipe,
        &Message::PlayMascotAction(PlayMascotAction {
            action: MascotAction::Tickle,
            personality: MascotPersonality::Playful,
            seed: 23,
        }),
        3,
    );
    let first_tick = h.tick_next_frame();
    let applied_at_ms = h.clock.now_ms();
    assert_eq!(
        first_tick.tiles_flushed, 0,
        "action begins from the current rendered pose"
    );
    let tick = h.tick_next_frame();

    assert_eq!(h.runtime.state(), CompanionState::Idle);
    assert!(tick.tiles_flushed > 0);
    assert_ne!(h.display.frame(), before.as_slice());
    let applied = host_drain(&mut h.pipe)
        .into_iter()
        .find_map(|message| match message {
            Message::MascotActionApplied(applied) => Some(applied),
            _ => None,
        })
        .expect("MascotActionApplied");
    assert_eq!(applied.action, MascotAction::Tickle);
    assert_eq!(applied.personality, MascotPersonality::Playful);
    assert_eq!(applied.seed, 23);
    assert_eq!(applied.applied_at_ms, applied_at_ms);
}

#[test]
fn social_actions_require_ready_and_the_negotiated_capability() {
    let action = Message::PlayMascotAction(PlayMascotAction {
        action: MascotAction::Pet,
        personality: MascotPersonality::Cozy,
        seed: 9,
    });
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::Ready(Ready {
            negotiated_minor: PROTOCOL_MINOR,
            negotiated_caps: Capabilities::MASCOT_INTERACTION,
        }),
        0,
    );
    h.tick_next_frame();
    host_write(&mut h.pipe, &action, 1);
    h.tick_next_frame();
    assert!(!host_drain(&mut h.pipe)
        .iter()
        .any(|m| matches!(m, Message::MascotActionApplied(_))));

    host_write(&mut h.pipe, &action, 0);
    h.tick_next_frame();
    assert!(!host_drain(&mut h.pipe)
        .iter()
        .any(|m| matches!(m, Message::MascotActionApplied(_))));

    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::NONE,
            nonce: 2,
        }),
        2,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);
    host_write(
        &mut h.pipe,
        &Message::Ready(Ready {
            negotiated_minor: PROTOCOL_MINOR,
            negotiated_caps: Capabilities::MASCOT_INTERACTION,
        }),
        3,
    );
    h.tick_next_frame();
    host_write(&mut h.pipe, &action, 4);
    h.tick_next_frame();
    assert!(!host_drain(&mut h.pipe)
        .iter()
        .any(|m| matches!(m, Message::MascotActionApplied(_))));
}

#[test]
fn a_malformed_frame_is_dropped_reported_safely_and_survived() {
    let mut h = Harness::new();
    h.step();

    // Garbage that cannot decode, terminated so the framer sees a complete packet.
    h.pipe.host_send(&[0x02, 0xFF, 0xFF, 0x00]).expect("send");
    let tick = h.tick_next_frame();

    assert_eq!(h.runtime.rejected_frames(), 1, "the frame was rejected");
    assert_eq!(tick.rejected_frames, 1);
    let diagnostic = host_drain(&mut h.pipe)
        .into_iter()
        .find_map(|m| match m {
            Message::Diagnostic(d) => Some(d),
            _ => None,
        })
        .expect("a safe Diagnostic was emitted");
    // Category + code only — the wire type has no field that could carry the offending bytes.
    assert!(matches!(
        diagnostic.category,
        ErrorCategory::Framing | ErrorCategory::Checksum | ErrorCategory::BadPayload
    ));
    assert!(diagnostic.code > 0);

    // And the very next valid frame still works: no resync deadlock (SC-008).
    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::NONE,
            nonce: 7,
        }),
        0,
    );
    h.tick_next_frame();
    assert!(
        host_drain(&mut h.pipe)
            .iter()
            .any(|m| matches!(m, Message::HelloAck(_))),
        "the loop recovered and answered the next valid frame"
    );
}

#[test]
fn a_duplicate_sequence_does_not_re_apply_side_effects() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Busy,
            at_ms: None,
        }),
        5,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);

    // Same sequence number again: the state is already Busy, so no second StateReport may appear.
    host_write(
        &mut h.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Idle,
            at_ms: None,
        }),
        5,
    );
    h.tick_next_frame();
    assert_eq!(
        h.runtime.state(),
        CompanionState::Busy,
        "a duplicate must not change state"
    );
    assert!(
        !host_drain(&mut h.pipe)
            .iter()
            .any(|m| matches!(m, Message::StateReport(_))),
        "a duplicate must not re-report"
    );
}

#[test]
fn bye_drops_the_link_to_offline_and_reports_it() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Happy,
            at_ms: None,
        }),
        0,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);

    host_write(
        &mut h.pipe,
        &Message::Bye(Bye {
            reason: ByeReason::Shutdown,
        }),
        1,
    );
    h.tick_next_frame();

    assert_eq!(h.runtime.state(), CompanionState::Offline);
    let diagnostics: Vec<_> = host_drain(&mut h.pipe)
        .into_iter()
        .filter_map(|m| match m {
            Message::Diagnostic(d) => Some(d),
            _ => None,
        })
        .collect();
    assert!(
        diagnostics.iter().any(|d| d.category == ErrorCategory::Io),
        "the dropped link is reported as a safe Io diagnostic"
    );
}

#[test]
fn health_is_emitted_on_its_own_cadence_not_every_tick() {
    let mut h = Harness::new();
    let first = h.step();
    assert!(first.health_sent, "a report goes out at boot");

    // Well inside the interval: no second report.
    let soon = h.tick_next_frame();
    assert!(!soon.health_sent, "health must not fire every frame");

    h.clock.advance(RuntimeConfig::default().health_interval_ms);
    let later = h.step();
    assert!(later.health_sent, "the next interval fires one report");

    assert!(
        host_drain(&mut h.pipe)
            .iter()
            .any(|m| matches!(m, Message::Health(_))),
        "Health reached the host"
    );
}

#[test]
fn the_loop_keeps_running_across_many_ticks() {
    // A long run must not wedge, wrap the clock into the past, or stop flushing on state changes.
    let mut h = Harness::new();
    h.step();
    for round in 0..40u16 {
        if round % 10 == 0 {
            let desired = if round % 20 == 0 {
                SendableState::Idle
            } else {
                SendableState::Happy
            };
            host_write(
                &mut h.pipe,
                &Message::SetState(SetState {
                    desired,
                    at_ms: None,
                }),
                round,
            );
        }
        h.tick_next_frame();
        let _ = host_drain(&mut h.pipe);
    }
    assert!(matches!(
        h.runtime.state(),
        CompanionState::Idle | CompanionState::Happy
    ));
    assert_eq!(
        h.runtime.rejected_frames(),
        0,
        "no valid frame was rejected"
    );
}

/// docs/product.md, display and asa: a reaction never masks Busy, and a refused reaction is never acknowledged.
#[test]
fn social_action_over_busy_is_refused_unacknowledged_and_draws_nothing() {
    let mut h = Harness::new();
    h.step();
    host_write(
        &mut h.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::MASCOT_INTERACTION,
            nonce: 1,
        }),
        0,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);
    host_write(
        &mut h.pipe,
        &Message::Ready(Ready {
            negotiated_minor: PROTOCOL_MINOR,
            negotiated_caps: Capabilities::MASCOT_INTERACTION,
        }),
        1,
    );
    h.tick_next_frame();
    host_write(
        &mut h.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Busy,
            at_ms: None,
        }),
        2,
    );
    h.tick_next_frame();
    let _ = host_drain(&mut h.pipe);
    // Let the Busy transition settle so any later pixel change could only come from the reaction.
    h.clock.advance(1_000);
    h.tick_next_frame();

    host_write(
        &mut h.pipe,
        &Message::PlayMascotAction(PlayMascotAction {
            action: MascotAction::Greet,
            personality: MascotPersonality::Playful,
            seed: 5,
        }),
        3,
    );
    h.tick_next_frame();
    h.tick_next_frame();

    assert_eq!(h.runtime.state(), CompanionState::Busy);
    assert!(!host_drain(&mut h.pipe)
        .iter()
        .any(|m| matches!(m, Message::MascotActionApplied(_))));
}

#[test]
fn a_set_state_that_changes_nothing_is_still_answered_with_the_current_state() {
    let mut h = Harness::new();
    h.step();
    for seq in [5, 6] {
        host_write(
            &mut h.pipe,
            &Message::SetState(SetState {
                desired: SendableState::Idle,
                at_ms: None,
            }),
            seq,
        );
        h.tick_next_frame();
        let reports: Vec<_> = host_drain(&mut h.pipe)
            .into_iter()
            .filter_map(|m| match m {
                Message::StateReport(r) => Some(r.reported),
                _ => None,
            })
            .collect();
        assert_eq!(
            reports,
            [CompanionState::Idle],
            "a reconnecting desktop must learn the state even when it did not change"
        );
    }
}

/// A host that left the port unread for a while: the device's outbound queue is full of stale
/// frames. A new `Hello` must still get a complete, decodable `HelloAck`.
#[test]
fn a_hello_after_an_unread_backlog_still_gets_a_whole_hello_ack() {
    use solmarin_firmware::ports::Transport;
    use solmarin_firmware::tx_buffer::TxBuffered;
    use solmarin_protocol::{decode_message, Hello, MAX_FRAME, PROTOCOL_MAJOR};

    /// A hardware link the host is not draining: it accepts nothing.
    struct Stalled<'p>(&'p mut SimPipe, bool);
    impl Transport for Stalled<'_> {
        type Error = core::convert::Infallible;
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
            self.0.read(buf)
        }
        fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            if self.1 {
                Ok(0)
            } else {
                self.0.write(buf)
            }
        }
    }

    let mut pipe = SimPipe::new();
    let mut runtime = Runtime::new(identity(), RuntimeConfig::default());
    let clock = VirtualClock::new();
    let mut display = Box::new(CaptureDisplay::new());
    let blob_bytes = solmarin_asset_compiler::compile_default_blob();
    let blob = solmarin_assets::AssetBlob::parse(&blob_bytes).expect("blob");
    let mut input = NoInput;
    {
        let mut tx = TxBuffered::new(Stalled(&mut pipe, true));
        // Two minutes of Health with nobody reading.
        for _ in 0..120 {
            clock.advance(1_000);
            runtime.step(&clock, &mut tx, &mut input, display.as_mut(), &blob);
        }
        // The host opens the port: reads work, the backlog starts draining, a Hello arrives.
        tx.inner_mut().1 = false;
        host_write(
            tx.inner_mut().0,
            &Message::Hello(Hello {
                desktop_version: solmarin_protocol::FirmwareVersion {
                    major: 1,
                    minor: 0,
                    patch: 0,
                },
                desktop_caps: solmarin_model::Capabilities::NONE,
                nonce: 77,
            }),
            0,
        );
        for _ in 0..5 {
            clock.advance(10);
            runtime.step(&clock, &mut tx, &mut input, display.as_mut(), &blob);
        }
    }
    let bytes = pipe.host_recv();
    let mut scratch = heapless::Vec::<u8, MAX_FRAME>::new();
    let acked = bytes.split(|&b| b == 0).any(|packet| {
        matches!(
            decode_message(packet, &mut scratch, &[PROTOCOL_MAJOR]),
            Ok((_, Message::HelloAck(ack))) if ack.nonce_echo == 77
        )
    });
    assert!(
        acked,
        "the HelloAck must arrive whole after a stale backlog"
    );
}

#[test]
fn normal_ticks_drain_queued_output_without_another_message() {
    use solmarin_firmware::ports::Transport;
    use solmarin_firmware::tx_buffer::TxBuffered;

    struct Gate {
        blocked: bool,
        output: Vec<u8>,
    }

    impl Transport for Gate {
        type Error = core::convert::Infallible;

        fn read(&mut self, _buf: &mut [u8]) -> Result<usize, Self::Error> {
            Ok(0)
        }

        fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            if self.blocked {
                Ok(0)
            } else {
                self.output.extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }

    let mut runtime = Runtime::new(identity(), RuntimeConfig::default());
    let clock = VirtualClock::new();
    let mut transport = TxBuffered::new(Gate {
        blocked: true,
        output: Vec::new(),
    });
    let mut input = NoInput;
    let mut display = Box::new(CaptureDisplay::new());
    let blob_bytes = compile_default_blob();
    let blob = AssetBlob::parse(&blob_bytes).expect("blob");

    assert!(
        runtime
            .step(&clock, &mut transport, &mut input, display.as_mut(), &blob)
            .health_sent
    );
    assert!(transport.pending() > 0, "Health is queued while blocked");

    transport.inner_mut().blocked = false;
    let quiet = runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
    assert!(!quiet.health_sent, "the drain tick emitted no new Health");
    assert_eq!(transport.pending(), 0, "the old frame drained");
    assert!(!transport.inner_mut().output.is_empty());
}

#[test]
fn a_failed_periodic_write_drops_the_accepted_session() {
    use solmarin_firmware::ports::Transport;

    struct GatePipe {
        pipe: SimPipe,
        blocked: bool,
    }

    impl Transport for GatePipe {
        type Error = core::convert::Infallible;

        fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
            self.pipe.read(buf)
        }

        fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            if self.blocked {
                Ok(0)
            } else {
                self.pipe.write(buf)
            }
        }
    }

    let mut runtime = Runtime::new(identity(), RuntimeConfig::default());
    let clock = VirtualClock::new();
    let mut transport = GatePipe {
        pipe: SimPipe::new(),
        blocked: false,
    };
    let mut input = NoInput;
    let mut display = Box::new(CaptureDisplay::new());
    let blob_bytes = compile_default_blob();
    let blob = AssetBlob::parse(&blob_bytes).expect("blob");
    runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
    let _ = transport.pipe.host_recv();

    host_write(
        &mut transport.pipe,
        &Message::Hello(Hello {
            desktop_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            desktop_caps: Capabilities::NONE,
            nonce: 7,
        }),
        0,
    );
    runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
    let _ = transport.pipe.host_recv();
    host_write(
        &mut transport.pipe,
        &Message::SetState(SetState {
            desired: SendableState::Happy,
            at_ms: None,
        }),
        1,
    );
    runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
    let _ = transport.pipe.host_recv();
    assert_eq!(runtime.state(), CompanionState::Happy);

    transport.blocked = true;
    clock.advance(RuntimeConfig::default().health_interval_ms);
    let failed = runtime.step(&clock, &mut transport, &mut input, display.as_mut(), &blob);
    assert!(failed.link_dropped);
    assert_eq!(failed.state, Some(CompanionState::Offline));
    assert_eq!(runtime.state(), CompanionState::Offline);
}

#[test]
fn input_loss_never_splices_quadrature_and_the_next_clean_detent_survives() {
    struct Captured {
        phases: Vec<u8>,
        last: u8,
        dropped: u32,
        lose_during_drain: bool,
        lose_after_final_sample: bool,
    }
    impl InputSource for Captured {
        fn sample(&mut self) -> InputLevels {
            InputLevels {
                a: self.last & 2 != 0,
                b: self.last & 1 != 0,
                ..NoInput.sample()
            }
        }
        fn drain(&mut self, now: u32, f: &mut dyn FnMut(InputLevels, u32)) {
            for phase in core::mem::take(&mut self.phases) {
                self.last = phase;
                f(self.sample(), now);
            }
            if self.lose_during_drain {
                self.dropped += 2;
                self.lose_during_drain = false;
            }
            f(self.sample(), now);
            if self.lose_after_final_sample {
                self.dropped += 2;
                self.lose_after_final_sample = false;
            }
        }
        fn dropped_edges(&self) -> u32 {
            self.dropped
        }
    }

    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    // Local overflow, loss before/during/after a drain, and a saturated loss counter.
    for loss in 0..5 {
        let mut id = identity();
        id.capabilities = Capabilities::PHYSICAL_INPUT_V1;
        let mut runtime = Runtime::new(id, RuntimeConfig::default());
        let clock = VirtualClock::new();
        let mut pipe = SimPipe::new();
        let mut display = Box::new(CaptureDisplay::new());
        let mut input = Captured {
            phases: Vec::new(),
            last: 0,
            dropped: 0,
            lose_during_drain: false,
            lose_after_final_sample: false,
        };
        host_write(
            &mut pipe,
            &Message::Hello(Hello {
                desktop_version: id.firmware_version,
                desktop_caps: id.capabilities,
                nonce: 77,
            }),
            0,
        );
        runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
        host_write(
            &mut pipe,
            &Message::Ready(Ready {
                negotiated_minor: PROTOCOL_MINOR,
                negotiated_caps: id.capabilities,
            }),
            1,
        );
        runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
        let _ = host_drain(&mut pipe);

        // Full motion 00->10->11->01->11->10->00 reverses without completing a detent.
        // Losing 10,11 makes the suffix look like one legal clockwise cycle from 00.
        input.phases = if loss == 0 {
            let mut full = vec![2, 3, 1, 3, 2, 0];
            full.resize(130, 0); // plus final sample: Runtime drops the first two snapshots
            full
        } else if loss == 1 {
            vec![1, 3, 2, 0]
        } else if loss == 2 {
            vec![0, 1, 3, 2, 0] // the unknown gap may be after the first retained sample
        } else if loss == 3 {
            Vec::new() // ISR loss after the closing sample affects the next queue
        } else {
            vec![1, 3, 2, 0]
        };
        input.dropped = match loss {
            1 => 2,
            4 => u32::MAX,
            _ => 0,
        };
        input.lose_during_drain = loss == 2;
        input.lose_after_final_sample = loss == 3;
        clock.advance(1);
        runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
        assert!(
            !host_drain(&mut pipe).iter().any(|message| matches!(
                message,
                Message::InputEvent(event) if matches!(event.kind, solmarin_protocol::InputKind::Detent(_))
            )),
            "loss mode {loss} invented a detent"
        );

        if loss >= 3 {
            input.phases = vec![1, 3, 2, 0];
            clock.advance(1);
            runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
            assert!(
                !host_drain(&mut pipe).iter().any(|message| matches!(
                    message,
                    Message::InputEvent(event) if matches!(event.kind, solmarin_protocol::InputKind::Detent(_))
                )),
                "loss mode {loss} trusted a later queue with unaccounted loss"
            );
        }
        // A loss during a drain may belong to the next queue too; settle it before fresh motion.
        clock.advance(1);
        runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
        let _ = host_drain(&mut pipe);
        input.phases = vec![1, 3, 2, 0];
        clock.advance(1);
        runtime.step(&clock, &mut pipe, &mut input, display.as_mut(), &blob);
        let detents: Vec<_> = host_drain(&mut pipe)
            .into_iter()
            .filter_map(|message| match message {
                Message::InputEvent(event)
                    if matches!(event.kind, solmarin_protocol::InputKind::Detent(_)) =>
                {
                    Some(event.kind)
                }
                _ => None,
            })
            .collect();
        if loss == 4 {
            assert!(
                detents.is_empty(),
                "saturated loss counter must stay fail-closed"
            );
        } else {
            assert_eq!(
                detents,
                [solmarin_protocol::InputKind::Detent(
                    solmarin_model::input::Direction::Cw
                )],
                "loss mode {loss} blocked fresh motion"
            );
        }
    }
}

/// While a frame is composed the run loop moves what the host sent into RAM, so the hardware's
/// 64-byte receive FIFO never fills and blocks the host. Bytes come back in order, buffered ones
/// first, and what does not fit stays in the hardware for the next read.
#[test]
fn inbound_bytes_buffered_during_a_frame_are_read_back_in_order() {
    use solmarin_firmware::ports::Transport;
    use solmarin_firmware::tx_buffer::{TxBuffered, FIFO_BYTES, RX_BUFFER_BYTES};

    /// A receive FIFO holding `pending`, handing out at most one FIFO's worth per read.
    struct Fifo(std::collections::VecDeque<u8>);
    impl Transport for Fifo {
        type Error = core::convert::Infallible;
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
            let n = buf.len().min(FIFO_BYTES).min(self.0.len());
            for slot in &mut buf[..n] {
                *slot = self.0.pop_front().unwrap();
            }
            Ok(n)
        }
        fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
            Ok(buf.len())
        }
    }

    let sent: Vec<u8> = (0..RX_BUFFER_BYTES + 300)
        .map(|i| (i % 251) as u8)
        .collect();
    let mut transport = TxBuffered::new(Fifo(sent.iter().copied().collect()));
    transport.buffer_inbound().unwrap();
    assert_eq!(
        transport.inner_mut().0.len(),
        300,
        "only the buffer's worth is taken"
    );

    let mut received = Vec::new();
    let mut buf = [0u8; 100];
    loop {
        let n = transport.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        received.extend_from_slice(&buf[..n]);
    }
    assert_eq!(received, sent);
}
