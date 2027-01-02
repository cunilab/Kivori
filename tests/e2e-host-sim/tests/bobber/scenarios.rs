//! Bobber acceptance over the real framed link, with deterministic clocks and fake OS actions.

use super::{ConnectionManager, HostEnd, ManagerEvent, Orchestrator, Session, SessionConfig, Wire};
use solmarin_bobber::app::{App, Layer, LinkState, Screen, Sign, TouchMotion};
use solmarin_bobber::link::Link;
use solmarin_bobber::melody::Buzz;
use solmarin_desktop::ai::bobber::displays::{Absence, UsageHistory};
use solmarin_desktop::ai::bobber::{AgentKey, AgentReading, Host, Reading, Snapshot, TestAlert};
use solmarin_desktop::ai::clock::Now;
use solmarin_desktop::ai::model::{Provider, SessionState, UsageWindow, WindowKind};
use solmarin_desktop::ai::service::UsageDto;
use solmarin_desktop::ai::sessions::{AgentEvent, Sessions};
use solmarin_desktop::ai::wire::QuestionCall;
use solmarin_desktop::device::nonce::FixedNonceSource;
use solmarin_model::desk::ClockTime;
use solmarin_model::{Capabilities, ProtocolVersion};
use solmarin_protocol::bobber::displays::{
    ClockFace, ControlKind, ControlResult, ControlStatus, Display, DisplaySettings, Hold, Load,
    Media, MediaState, MediaText, Preferences, UsageFace, Welcome,
};
use solmarin_protocol::bobber::{Action, ActionKind, AlertKind, LocalTime, ResultKind};
use solmarin_protocol::{decode_message, ByeReason, Message, PROTOCOL_MAJOR};

mod older_peers;

struct Rig {
    wire: Wire,
    session: Session,
    manager: ConnectionManager,
    orch: Orchestrator,
    link: Link,
    bobber: App,
    host: Host,
    now: u64,
    host_offset: u64,
    opened: usize,
    open_result: ResultKind,
    lose_result: bool,
    lose_requests: bool,
    lose_renewals: bool,
    test_receipt: Option<u64>,
    deferred_actions: Option<Vec<Action>>,
    tones: Vec<Buzz>,
    controls: Vec<ControlKind>,
    history: UsageHistory,
}

#[test]
fn first_hello_ack_survives_an_interrupted_screen_report() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    rig.now = 500;
    let picture = rig.bobber.picture(rig.now);
    rig.link.report_screen(&picture, 500, 0, rig.now);
    let prefix = &rig.link.outgoing()[..5];
    rig.wire.device_to_desktop.extend(prefix);
    rig.link.consume(5, rig.now);

    rig.manager.apply(ManagerEvent::PortRemoved);
    rig.session
        .open(&mut HostEnd(&mut rig.wire), &mut rig.manager)
        .unwrap();
    // An older app sent Hello without the opening delimiter.
    if rig.wire.desktop_to_device.front() == Some(&0) {
        rig.wire.desktop_to_device.pop_front();
    }
    while let Some(byte) = rig.wire.desktop_to_device.pop_front() {
        rig.link.push(byte, rig.now);
    }
    assert_eq!(rig.link.outgoing().first(), Some(&0));
    rig.exchange();

    assert!(
        rig.manager.state().can_drive_device(),
        "the first reply was rejected: state={:?}, malformed={}",
        rig.manager.state(),
        rig.session.diagnostics().malformed_frames
    );
}

#[test]
fn bobber_accepts_a_legacy_hello_after_an_interrupted_host_frame() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    rig.link.push(0xff, rig.now);
    rig.manager.apply(ManagerEvent::PortRemoved);
    rig.session
        .open(&mut HostEnd(&mut rig.wire), &mut rig.manager)
        .unwrap();
    if rig.wire.desktop_to_device.front() == Some(&0) {
        rig.wire.desktop_to_device.pop_front();
    }
    rig.exchange();
    assert!(rig.manager.state().can_drive_device());
}

#[test]
fn a_slow_turn_with_a_single_usb_packet_keeps_the_link_up_for_ten_minutes() {
    use solmarin_protocol::bobber::{Account, Limit, Name, Usage, ACCOUNTS};

    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    rig.configure(DisplaySettings::default(), false);
    let nonce = rig.session.current_session().unwrap();
    let limit = Limit::Fresh {
        left: 62,
        valid_ms: u16::MAX,
    };
    let usage = Message::BobberUsage(Usage {
        session: nonce,
        count: ACCOUNTS as u8,
        accounts: [Account {
            name: Name::from_text("Developer"),
            week: limit,
            five_hours: limit,
            headline: limit,
        }; ACCOUNTS],
    });
    rig.send(usage);

    for now in (0..=600_000).step_by(50) {
        rig.now = now;
        if now % 350 == 0 {
            while let Some(byte) = rig.wire.desktop_to_device.pop_front() {
                if let Some(event) = rig.link.push(byte, now) {
                    rig.bobber.receive(event, now);
                }
            }
            assert!(
                rig.link.tick(now).is_none(),
                "device lost the link at {now} ms"
            );
            let mut capacity = 64;
            while capacity > 0 {
                let pending = rig.link.outgoing();
                let count = pending.len().min(capacity);
                if count == 0 {
                    break;
                }
                rig.wire.device_to_desktop.extend(&pending[..count]);
                rig.link.consume(count, now);
                capacity -= count;
            }
            let picture = rig.picture();
            rig.link.report_screen(&picture, now as u32, 0, now);
        }
        let mut transport = HostEnd(&mut rig.wire);
        rig.session.set_host_ms(now as u32);
        rig.session
            .pump(&mut transport, &mut rig.manager, &mut rig.orch)
            .unwrap();
        if now > 0 && now % 1_000 == 0 {
            rig.session.send_bobber(&mut transport, &usage).unwrap();
            rig.session.send_ping(&mut transport, now as u32).unwrap();
            assert!(
                !rig.session.heartbeat_timed_out(),
                "host lost the link at {now} ms"
            );
        }
    }
}

#[test]
fn a_current_screen_report_keeps_legacy_firmware_alive_until_the_link_goes_quiet() {
    use solmarin_protocol::encode_message;
    use solmarin_protocol::usage_screen::{Face, Report, Surface};

    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let nonce = rig.session.current_session().unwrap();
    for second in 1..=5 {
        let now = second * 1_000;
        let mut transport = HostEnd(&mut rig.wire);
        let report = Message::UsageScreen(Report {
            session: if second == 3 {
                nonce
            } else {
                nonce.wrapping_add(1)
            },
            drawn_ms: now,
            taps: 0,
            face: Face::Focus,
            motion: Default::default(),
            surface: Surface::Focus {
                seconds: 5,
                running: false,
                started: true,
            },
        });
        let mut frame = Default::default();
        encode_message(
            &report,
            ProtocolVersion::new(PROTOCOL_MAJOR, solmarin_protocol::PROTOCOL_MINOR),
            second as u16 + 10,
            &mut frame,
        )
        .unwrap();
        transport.0.device_to_desktop.extend(frame);
        rig.session.set_host_ms(now);
        rig.session
            .pump(&mut transport, &mut rig.manager, &mut rig.orch)
            .unwrap();
        rig.session.send_ping(&mut transport, now).unwrap();
        assert_eq!(rig.session.heartbeat_timed_out(), second == 5);
    }
}

/// Connects and gives the host the first piece of a screen report, which then stands still.
fn rig_with_a_report_half_sent() -> Rig {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let picture = rig.picture();
    rig.link.report_screen(&picture, 0, 0, 0);
    let first = rig.link.outgoing()[..5].to_vec();
    rig.wire.device_to_desktop.extend(first);
    rig.link.consume(5, 0);
    rig
}

#[test]
fn a_report_stuck_for_a_second_gives_way_to_the_pong() {
    for (now, gives_way) in [(999, false), (1_000, true)] {
        let mut rig = rig_with_a_report_half_sent();
        let rest = rig.link.outgoing().to_vec();
        rig.session
            .send_ping(&mut HostEnd(&mut rig.wire), now as u32)
            .unwrap();
        rig.hear(now);
        if !gives_way {
            assert_eq!(rig.link.outgoing(), rest, "the report is finished first");
            continue;
        }
        let sent = rig.drain(now);
        // The delimiter ends the piece of a report, and the pong follows it.
        assert_eq!(sent[0], 0);
        assert!(matches!(frames(&sent[1..])[..], [(_, Message::Pong(_))]));
    }
}

#[test]
fn a_reply_that_overtakes_a_waiting_report_keeps_the_numbers_in_order() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let picture = rig.picture();
    rig.link.report_screen(&picture, 0, 0, 0);
    // The report is encoded and offered, but the host takes none of it yet.
    assert!(!rig.link.outgoing().is_empty());
    rig.session
        .send_ping(&mut HostEnd(&mut rig.wire), 0)
        .unwrap();
    rig.hear(0);
    let sent = rig.drain(0);
    let [(first, Message::Pong(_)), (second, Message::UsageScreen(_))] = frames(&sent)[..] else {
        panic!("a pong and then the report");
    };
    assert_eq!(second, first.wrapping_add(1));
    rig.wire.device_to_desktop.extend(sent);
    rig.pump(0);
    assert!(
        rig.session.take_usage_screen().is_some(),
        "the app takes it for a new message"
    );
}

#[test]
fn a_board_that_hears_nothing_stops_its_reports_and_the_app_then_ends_the_link() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let (mut last_report, mut ended) = (0, None);
    for now in (0..=12_000).step_by(100) {
        rig.now = now;
        // Everything the app writes is lost on the way.
        rig.wire.desktop_to_device.clear();
        if let Some(event) = rig.link.tick(now) {
            rig.bobber.receive(event, now);
        }
        let picture = rig.picture();
        rig.link.report_screen(&picture, now as u32, 0, now);
        let sent = rig.drain(now);
        rig.wire.device_to_desktop.extend(sent);
        rig.pump(now);
        if rig.session.take_usage_screen().is_some() {
            last_report = now;
        }
        if now > 0 && now % 1_000 == 0 {
            rig.session
                .send_ping(&mut HostEnd(&mut rig.wire), now as u32)
                .unwrap();
        }
        if ended.is_none() && rig.session.heartbeat_timed_out() {
            ended = Some(now);
        }
    }
    assert!(
        (3_000..4_000).contains(&last_report),
        "the last report came at {last_report} ms"
    );
    let ended = ended.expect("the app ends the link");
    assert!(ended <= last_report + 4_000, "only at {ended} ms");
}

/// Each whole frame in `bytes`, with its sequence number.
fn frames(bytes: &[u8]) -> Vec<(u16, Message)> {
    bytes
        .split_inclusive(|&byte| byte == 0)
        .filter(|packet| packet.len() > 1)
        .map(|packet| {
            let mut scratch = Default::default();
            let (header, message) =
                decode_message(&packet[..packet.len() - 1], &mut scratch, &[PROTOCOL_MAJOR])
                    .expect("a whole frame");
            (header.seq, message)
        })
        .collect()
}

impl Rig {
    /// The board reads all that the app has written.
    fn hear(&mut self, now: u64) {
        while let Some(byte) = self.wire.desktop_to_device.pop_front() {
            if let Some(event) = self.link.push(byte, now) {
                self.bobber.receive(event, now);
            }
        }
    }

    /// All that the board has to send, as the host would take it.
    fn drain(&mut self, now: u64) -> Vec<u8> {
        let mut sent = Vec::new();
        loop {
            let bytes = self.link.outgoing();
            let count = bytes.len();
            if count == 0 {
                return sent;
            }
            sent.extend_from_slice(bytes);
            self.link.consume(count, now);
        }
    }

    fn pump(&mut self, now: u64) {
        self.session.set_host_ms(now as u32);
        self.session
            .pump(
                &mut HostEnd(&mut self.wire),
                &mut self.manager,
                &mut self.orch,
            )
            .unwrap();
    }

    fn new(config: SessionConfig) -> Self {
        Self {
            wire: Wire::default(),
            session: Session::with_nonce_source(
                config,
                Box::new(FixedNonceSource::new(vec![41, 42, 43, 44])),
            ),
            manager: ConnectionManager::new(),
            orch: Orchestrator::new(),
            link: Link::new([7; 16]),
            bobber: App::new(),
            host: Host::default(),
            now: 0,
            host_offset: 0,
            opened: 0,
            open_result: ResultKind::SolmarinOpened,
            lose_result: false,
            lose_requests: false,
            lose_renewals: false,
            test_receipt: None,
            deferred_actions: None,
            tones: Vec::new(),
            controls: Vec::new(),
            history: UsageHistory::default(),
        }
    }

    fn part_one() -> Self {
        let config = SessionConfig {
            protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, 6),
            ..SessionConfig::default()
        };
        Self::new(config)
    }

    fn connect(&mut self) {
        self.session
            .open(&mut HostEnd(&mut self.wire), &mut self.manager)
            .unwrap();
        self.exchange();
    }

    fn close(&mut self, reason: ByeReason) {
        self.session
            .close(&mut HostEnd(&mut self.wire), reason)
            .unwrap();
        self.exchange();
        self.manager.apply(ManagerEvent::PortRemoved);
        self.host.disconnect();
    }

    fn exchange(&mut self) {
        for _ in 0..16 {
            while let Some(byte) = self.wire.desktop_to_device.pop_front() {
                if let Some(event) = self.link.push(byte, self.now) {
                    self.bobber.receive(event, self.now);
                }
            }
            if let Some(event) = self.link.tick(self.now) {
                self.bobber.receive(event, self.now);
            }
            if let Some(action) = self.bobber.action(self.now) {
                if !self.lose_requests
                    || matches!(action.kind, solmarin_protocol::bobber::ActionKind::Seen(_))
                {
                    self.link.send_action(action);
                }
            }
            if let Some(control) = self.bobber.control(self.now) {
                self.link.send_control(control);
            }
            loop {
                let bytes = self.link.outgoing();
                let count = bytes.len();
                if count == 0 {
                    break;
                }
                self.wire.device_to_desktop.extend(bytes);
                self.link.consume(count, self.now);
            }
            self.session.set_host_ms(self.now as u32);
            self.session
                .pump(
                    &mut HostEnd(&mut self.wire),
                    &mut self.manager,
                    &mut self.orch,
                )
                .unwrap();
            for action in self.session.take_bobber_actions() {
                if let Some(deferred) = self.deferred_actions.as_mut() {
                    deferred.push(action);
                } else {
                    self.handle_action(action);
                }
            }
            for (control, _) in self.session.take_bobber_controls() {
                self.controls.push(control.kind);
                let status = match control.kind {
                    ControlKind::PlayPause => ControlStatus::MediaDispatched,
                    ControlKind::Microphone => ControlStatus::MicrophoneMuted,
                    ControlKind::Lock => ControlStatus::Locked,
                };
                self.session
                    .send_bobber(
                        &mut HostEnd(&mut self.wire),
                        &Message::BobberControlResult(ControlResult {
                            session: control.session,
                            id: control.id,
                            status,
                        }),
                    )
                    .unwrap();
            }
            if self.wire.desktop_to_device.is_empty() && self.wire.device_to_desktop.is_empty() {
                return;
            }
        }
        panic!("wire never drained");
    }

    fn handle_action(&mut self, action: Action) {
        if let Some(receipt) = self.host.test_receipt(action) {
            self.test_receipt = Some(receipt);
        }
        let result = self.host.action(action, self.now + self.host_offset, || {
            self.opened += 1;
            Some(self.open_result)
        });
        if let Some(result) = result {
            if !std::mem::take(&mut self.lose_result) {
                self.session
                    .send_bobber(&mut HostEnd(&mut self.wire), &Message::BobberResult(result))
                    .unwrap();
            }
        }
    }

    fn send(&mut self, message: Message) {
        self.session
            .send_bobber(&mut HostEnd(&mut self.wire), &message)
            .unwrap();
        self.exchange();
    }

    fn configure(&mut self, settings: DisplaySettings, twelve_hour: bool) {
        let session = self.session.current_session().unwrap();
        self.send(Message::BobberSettings(Preferences {
            session,
            settings,
            twelve_hour,
        }));
    }

    fn publish(&mut self, snapshot: &Snapshot, wall: u64) {
        let nonce = self.session.current_session().unwrap();
        let clock = LocalTime {
            time: ClockTime {
                hour: 17,
                minute: 30,
                second: 0,
            },
            month: 12,
            day: 26,
            weekday: 6,
        };
        for message in self.host.refresh(
            nonce,
            snapshot,
            Now {
                up: self.now + self.host_offset,
                wall,
            },
            Some(clock),
        ) {
            if self.lose_renewals
                && matches!(message, Message::BobberAlert(alert) if alert.kind == AlertKind::NeedsYou)
            {
                continue;
            }
            let usage_seq = self.session.next_outbound_sequence();
            self.session
                .send_bobber(&mut HostEnd(&mut self.wire), &message)
                .unwrap();
            if self.session.supports_bobber_displays() && matches!(message, Message::BobberUsage(_))
            {
                let details = self.history.details(
                    nonce,
                    usage_seq,
                    snapshot,
                    Now {
                        up: self.now + self.host_offset,
                        wall,
                    },
                    |_| Some(clock),
                );
                self.session
                    .send_bobber(
                        &mut HostEnd(&mut self.wire),
                        &Message::BobberUsageDetails(details),
                    )
                    .unwrap();
            }
        }
        self.exchange();
    }

    fn sample(&mut self, touched: bool, duration: u64) {
        for _ in 0..duration {
            self.now += 1;
            if self.now.is_multiple_of(1_000) && self.session.current_session().is_some() {
                self.session
                    .send_ping(&mut HostEnd(&mut self.wire), self.now as u32)
                    .unwrap();
            }
            if let Some(buzz) = self.bobber.sample(touched, self.now) {
                self.tones.push(buzz);
            }
            self.exchange();
        }
    }

    fn tap(&mut self) {
        self.sample(true, 60);
        self.sample(false, 42);
    }

    fn picture(&self) -> solmarin_bobber::app::Picture {
        self.bobber.picture(self.now)
    }
}

#[test]
fn screen_reports_cross_only_the_negotiated_link_and_count_settled_taps() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    rig.configure(DisplaySettings::default(), false);
    let picture = rig.picture();
    rig.link.report_screen(&picture, 0, 0, 0);
    rig.exchange();
    let first = rig.session.take_usage_screen().unwrap();
    assert_eq!(first.session, rig.session.current_session().unwrap());
    assert_eq!(first.taps, 0);
    rig.tap();
    rig.sample(false, 500);
    let now = rig.now;
    let picture = rig.picture();
    rig.link
        .report_screen(&picture, now as u32, rig.bobber.settled_taps(), now);
    rig.exchange();
    assert_eq!(rig.session.take_usage_screen().unwrap().taps, 1);

    let mut older = Rig::new(SessionConfig {
        protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, 7),
        ..SessionConfig::default()
    });
    older.connect();
    older.configure(DisplaySettings::default(), false);
    assert!(older.session.supports_bobber_displays());
    let picture = older.picture();
    older.link.report_screen(&picture, 0, 0, 0);
    older.exchange();
    assert!(older.session.take_usage_screen().is_none());
}

#[test]
fn a_screen_change_reports_before_the_periodic_sample_without_repeating() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let mut picture = rig.picture();
    rig.link.report_screen(&picture, 0, 0, 0);
    rig.exchange();
    assert!(rig.session.take_usage_screen().is_some());

    rig.now = 100;
    rig.link.report_screen(&picture, 100, 0, 100);
    rig.exchange();
    assert!(rig.session.take_usage_screen().is_none());

    picture.motion = TouchMotion::Nudge;
    rig.link.report_screen(&picture, 100, 0, 100);
    rig.exchange();
    let report = rig
        .session
        .take_usage_screen()
        .expect("the touch reports immediately");
    assert_eq!(
        report.motion,
        solmarin_protocol::usage_screen::Motion::Nudge
    );

    rig.link.report_screen(&picture, 110, 0, 110);
    rig.exchange();
    assert!(rig.session.take_usage_screen().is_none());
}

#[test]
fn a_lost_music_level_does_not_break_the_link_and_minor_eight_keeps_music() {
    for minor in [8, solmarin_protocol::PROTOCOL_MINOR] {
        let mut rig = Rig::new(SessionConfig {
            protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, minor),
            ..SessionConfig::default()
        });
        rig.connect();
        let mut settings = DisplaySettings::default();
        settings.order.swap(0, Display::Music as usize);
        rig.configure(settings, false);
        let session = rig.session.current_session().unwrap();
        let playing = Media {
            session,
            state: MediaState::Playing,
            ..Media::default()
        };
        rig.send(Message::BobberMedia(playing));
        assert_eq!(rig.picture().screen, Screen::Music);
        rig.session
            .send_usage_media_level(&mut HostEnd(&mut rig.wire), 40);
        rig.exchange();
        assert_eq!(
            rig.picture().extras.music_level,
            if minor == 8 { 0 } else { 40 }
        );

        rig.wire.disposable_limit = Some(4);
        rig.session
            .send_usage_media_level(&mut HostEnd(&mut rig.wire), 60);
        rig.send(Message::BobberMedia(Media {
            state: MediaState::Paused,
            ..playing
        }));
        assert_eq!(
            rig.picture().extras.music.unwrap().state,
            MediaState::Paused
        );
        assert_eq!(rig.picture().extras.music_level, 0);
    }
}

#[test]
fn refused_focus_shows_the_waiting_result_then_restores_the_popup_silently() {
    let mut rig = Rig::part_one();
    rig.open_result = ResultKind::SolmarinWaiting;
    rig.connect();
    let mut snapshot = sample_data();
    snapshot.sessions[0].state = SessionState::NeedsYou;
    rig.publish(&snapshot, 0);
    let original = rig.picture().alert.unwrap();
    rig.sample(false, 1);
    assert!(rig.tones.contains(&Buzz::Tone(3136)));
    rig.tap();
    rig.sample(false, 350);
    assert_eq!(rig.opened, 1);
    assert_eq!(
        rig.picture().sign,
        Some(Sign::Result(ResultKind::SolmarinWaiting))
    );
    rig.tones.clear();
    rig.publish(&snapshot, 1_000);
    rig.sample(false, 1_800);
    assert_eq!(rig.picture().alert, Some(original));
    assert!(rig.picture().sign.is_none());
    assert!(!rig.tones.iter().any(|buzz| matches!(buzz, Buzz::Tone(_))));
}

#[test]
fn a_still_open_request_recovers_silently_after_lost_renewals_and_actions() {
    let mut rig = Rig::part_one();
    rig.connect();
    let mut snapshot = sample_data();
    snapshot.sessions[0].state = SessionState::NeedsYou;
    rig.publish(&snapshot, 0);
    let original = rig.picture().alert.unwrap();
    rig.sample(false, 1);
    assert!(rig.tones.contains(&Buzz::Tone(3136)));

    rig.lose_renewals = true;
    for second in 1..=3 {
        rig.sample(false, 1_000);
        rig.publish(&snapshot, second * 1_000);
    }
    assert!(rig.picture().alert.is_none());
    rig.tones.clear();
    rig.lose_renewals = false;
    rig.publish(&snapshot, 3_001);
    assert_eq!(rig.picture().alert, Some(original));

    rig.lose_requests = true;
    rig.tap();
    for second in 4..=7 {
        rig.sample(false, 1_000);
        rig.publish(&snapshot, second * 1_000);
    }
    assert_eq!(rig.opened, 0);
    assert_eq!(rig.picture().alert, Some(original));
    assert!(rig.picture().sign.is_none());
    assert!(!rig.tones.iter().any(|buzz| matches!(buzz, Buzz::Tone(_))));
}

fn sample_data() -> Snapshot {
    let usage = |used_percent| UsageDto {
        tokens_today: None,
        read_at: Some(1),
        windows: vec![UsageWindow {
            kind: WindowKind::Weekly,
            label: None,
            used_percent,
            resets_at: Some(20_000),
            window_minutes: Some(10_080),
        }],
        problem: None,
        stale: false,
        reading: false,
        ..UsageDto::default()
    };
    Snapshot {
        test: None,
        accounts: vec![
            Reading {
                id: "host-a".into(),
                name: "Claude".into(),
                provider: Provider::Claude,
                enabled: true,
                usage: usage(38.0),
            },
            Reading {
                id: "host-b".into(),
                name: "Codex".into(),
                provider: Provider::Codex,
                enabled: true,
                usage: usage(66.0),
            },
        ],
        sessions: vec![AgentReading {
            key: AgentKey {
                account: "host-a".into(),
                session: "private-tool-id".into(),
            },
            state: SessionState::Working,
            since: 0,
            started_at: Some(0),
        }],
    }
}

#[test]
fn test_alert_plays_the_usual_melody_and_receipt_also_arrives_in_quiet() {
    for quiet in [false, true] {
        let mut rig = Rig::part_one();
        rig.connect();
        let mut snapshot = sample_data();
        rig.publish(&snapshot, 0);
        let screen = rig.picture().screen;
        if quiet {
            rig.sample(true, 1_002);
            rig.sample(false, 42);
            assert_eq!(rig.picture().sign, Some(Sign::Quiet));
        }
        rig.tones.clear();
        snapshot.test = Some(TestAlert {
            id: 7,
            account: "host-a".into(),
        });
        rig.publish(&snapshot, 1_100);
        rig.sample(false, 1);
        assert_eq!(rig.test_receipt, Some(7));
        assert_eq!(rig.picture().agents.unwrap().total, 1);
        let alert = rig.picture().alert;
        assert_eq!(
            alert.map(|item| item.kind),
            (!quiet).then_some(AlertKind::NeedsYou)
        );
        assert_eq!(rig.tones.contains(&Buzz::Tone(3136)), !quiet);

        rig.sample(false, 999);
        rig.tones.clear();
        for second in 1..5 {
            rig.publish(&snapshot, 1_100 + second * 1_000);
            assert_eq!(rig.picture().alert, alert);
            rig.sample(false, 1_000);
        }
        assert!(!rig.tones.iter().any(|tone| matches!(tone, Buzz::Tone(_))));
        snapshot.test = None;
        rig.publish(&snapshot, 6_100);
        assert!(rig.picture().alert.is_none());
        assert_eq!(rig.picture().screen, screen);
    }
}

#[test]
fn a_real_alert_stays_visible_after_a_tap_or_hold_on_the_test() {
    for hold in [false, true] {
        let mut rig = Rig::part_one();
        rig.connect();
        let mut snapshot = sample_data();
        snapshot.test = Some(TestAlert {
            id: 7,
            account: "host-a".into(),
        });
        rig.publish(&snapshot, 0);
        let test_alert = rig.picture().alert.unwrap();

        rig.deferred_actions = Some(Vec::new());
        if hold {
            rig.sample(true, 1_002);
            rig.sample(false, 42);
        } else {
            rig.tap();
            rig.sample(false, 212);
        }
        let actions = rig.deferred_actions.take().unwrap();
        assert!(actions.iter().any(|action| {
            action.kind
                == if hold {
                    ActionKind::Later(test_alert.id)
                } else {
                    ActionKind::OpenAlert(test_alert.id)
                }
        }));
        let (early, late): (Vec<_>, Vec<_>) = actions
            .into_iter()
            .partition(|&action| rig.host.action_before_refresh(action));
        for action in early {
            rig.handle_action(action);
        }
        snapshot.test = None;
        snapshot.sessions[0].state = SessionState::NeedsYou;
        snapshot.sessions[0].since = rig.now;
        rig.publish(&snapshot, rig.now);
        for action in late {
            rig.handle_action(action);
        }
        rig.exchange();
        let Layer::Alert(alert) = rig.picture().layer() else {
            panic!("the real alert was covered after a test gesture, hold={hold}");
        };
        assert_eq!(alert.kind, AlertKind::NeedsYou);
        assert_ne!(alert.id, test_alert.id);
    }
}

#[test]
fn an_abandoned_question_leaves_room_for_a_different_agents_alert() {
    for (event, expected) in [
        (AgentEvent::NeedsYou, AlertKind::NeedsYou),
        (AgentEvent::Finished, AlertKind::Finished),
    ] {
        let mut rig = Rig::part_one();
        rig.connect();
        let mut snapshot = sample_data();
        let mut sessions = Sessions::default();
        let call = QuestionCall::new("abandoned".into()).unwrap();
        let account = "host-a";
        let deadline = 30 * 60_000 + 1;
        let publish = |rig: &mut Rig, snapshot: &mut Snapshot, sessions: &Sessions| {
            snapshot.sessions = sessions
                .list()
                .iter()
                .map(|session| AgentReading {
                    key: AgentKey {
                        account: session.account_id.clone(),
                        session: session.id.clone(),
                    },
                    state: session.state,
                    since: session.since,
                    started_at: session.started_at,
                })
                .collect();
            rig.publish(snapshot, 0);
        };

        sessions.apply_event(
            account,
            "dead",
            "",
            (AgentEvent::AsyncQuestionShown, Some(&call)),
            0,
            0,
        );
        sessions.apply_event(account, "dead", "", (AgentEvent::Finished, None), 1, 1);
        publish(&mut rig, &mut snapshot, &sessions);
        assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::NeedsYou);

        let mut absence = Absence::default();
        absence.lock(2);
        rig.host_offset = deadline;
        sessions.expire(deadline);
        publish(&mut rig, &mut snapshot, &sessions);
        assert!(
            rig.picture().alert.is_none(),
            "expiration must send only a clear"
        );
        assert_eq!(rig.picture().agents.unwrap().total, 0);
        assert!(absence.unlock(deadline, &snapshot).is_none());

        sessions.apply_event(account, "live", "", (event, None), deadline, deadline);
        publish(&mut rig, &mut snapshot, &sessions);
        assert_eq!(rig.picture().alert.unwrap().kind, expected);
    }
}

#[test]
fn actual_bobber_firmware_gets_usage_agents_and_time_and_reconnects_after_link_loss() {
    let mut rig = Rig::part_one();
    rig.connect();
    assert!(rig.session.supports_bobber());
    assert_eq!(rig.session.identity().unwrap().product, 2);
    assert_eq!(rig.picture().usage.count, 0);
    let snapshot = sample_data();
    rig.publish(&snapshot, 1_000);
    assert_eq!(rig.picture().usage.accounts[0].week.left(), Some(62));
    assert_eq!(
        rig.picture().agents.unwrap().agents[0].state,
        solmarin_protocol::bobber::AgentState::Working
    );
    assert_eq!(rig.picture().time.unwrap().time.hour, 17);

    rig.sample(true, 21);
    assert_eq!(rig.picture().motion, TouchMotion::Nudge);
    rig.sample(true, 39);
    rig.sample(false, 42);
    assert_eq!(rig.picture().screen, Screen::LivingSea);
    rig.tap();
    assert_eq!(rig.picture().screen, Screen::LivingSea);
    // By itself the screen is for Codex, which is closest to running out.
    assert_eq!(rig.picture().account, 1, "a third tap could still follow");
    rig.sample(false, 211);
    assert_eq!(rig.picture().account, 0);
    rig.tap();
    rig.tap();
    rig.tap();
    assert_eq!(rig.picture().sign, Some(Sign::Tickle));
    assert_eq!(rig.picture().account, 0, "three taps change no view");
    rig.sample(false, 350);
    rig.tap();
    rig.sample(false, 350);
    assert_eq!(rig.picture().sign, None, "a tap closes the laugh");
    assert_eq!(rig.picture().screen, Screen::LivingSea);
    rig.tap();
    rig.sample(false, 350);
    rig.tap();
    rig.sample(false, 350);
    assert_eq!(rig.picture().screen, Screen::Clock);
    rig.tap();
    rig.tap();
    rig.sample(false, 211);
    assert!(rig.picture().show_date);
    rig.sample(true, 1_002);
    assert_eq!(rig.picture().sign, Some(Sign::Quiet));

    rig.close(ByeReason::Shutdown);
    assert_eq!(rig.picture().link, LinkState::Closed);
    assert_eq!(rig.picture().usage.count, 0);
    rig.connect();
    assert_eq!(rig.picture().link, LinkState::Connected(42));
    rig.publish(&snapshot, 2_000);
    rig.close(ByeReason::HostSleeping);
    assert_eq!(rig.picture().link, LinkState::Sleeping);
    assert!(rig.picture().time.is_none());
    rig.connect();
    rig.now += 4_001;
    rig.exchange();
    assert_eq!(rig.picture().link, LinkState::Waiting);
    rig.manager.apply(ManagerEvent::PortRemoved);
    rig.connect();
    rig.publish(&snapshot, 3_000);
    assert_eq!(rig.picture().link, LinkState::Connected(44));
    assert_eq!(rig.picture().usage.accounts[0].week.left(), Some(62));
}

#[test]
fn actual_bobber_receives_each_alert_and_a_lost_open_reply_does_not_repeat_focus() {
    let mut rig = Rig::part_one();
    rig.connect();
    let mut snapshot = sample_data();
    rig.publish(&snapshot, 1_000);

    snapshot.sessions[0].state = SessionState::Finished;
    rig.publish(&snapshot, 1_100);
    assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::Finished);
    rig.sample(false, 100);
    assert!(rig.tones.contains(&Buzz::Tone(1397)));
    // The serial snapshots and the melody are active while the sensor is pressed.
    rig.sample(true, 60);
    rig.publish(&snapshot, 1_200);
    rig.sample(false, 19);
    assert!(rig.picture().alert.is_some());
    rig.sample(false, 23);
    assert!(rig.picture().alert.is_some());
    assert_eq!(rig.picture().motion, TouchMotion::Nudge);
    rig.sample(false, 209);
    assert!(rig.picture().alert.is_none());
    assert!(rig.tones.contains(&Buzz::Low));
    rig.sample(false, 4_100);

    snapshot.accounts[0].usage.windows[0].used_percent = 91.0;
    rig.publish(&snapshot, 5_300);
    assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::UsageLow);
    rig.sample(false, 100);
    assert!(rig.tones.contains(&Buzz::Tone(3520)));
    rig.sample(false, 4_100);

    let window = &mut snapshot.accounts[0].usage.windows[0];
    window.used_percent = 5.0;
    window.resets_at = Some(40_000);
    rig.publish(&snapshot, 20_100);
    assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::LimitReset);
    rig.sample(false, 100);
    assert!(rig.tones.contains(&Buzz::Tone(1175)));

    snapshot.sessions[0].state = SessionState::NeedsYou;
    snapshot.sessions[0].since = rig.now;
    rig.publish(&snapshot, 20_200);
    assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::NeedsYou);
    rig.sample(false, 10);
    assert!(rig.tones.contains(&Buzz::Tone(3136)));
    rig.sample(true, 1_002);
    assert_eq!(
        rig.picture().sign,
        Some(Sign::Result(ResultKind::RemindLater))
    );
    rig.sample(false, 500);
    rig.publish(&snapshot, 20_500);
    assert!(rig.picture().alert.is_none());

    rig.host_offset = 600_000;
    rig.publish(&snapshot, 30_000);
    assert_eq!(rig.picture().alert.unwrap().kind, AlertKind::NeedsYou);
    rig.lose_result = true;
    rig.tap();
    rig.sample(false, 350);
    assert_eq!(rig.opened, 1);
    assert_eq!(rig.picture().sign, Some(Sign::Pending));
    rig.sample(false, 550);
    assert_eq!(rig.opened, 1);
    assert_eq!(
        rig.picture().sign,
        Some(Sign::Result(ResultKind::SolmarinOpened))
    );
}

#[test]
fn part_two_wire_applies_every_face_and_restores_settings_on_reconnect() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    assert!(rig.session.supports_bobber_displays());
    let mut settings = DisplaySettings {
        brightness: 2,
        volume: 0,
        ..DisplaySettings::default()
    };
    for (face, screen) in [
        (UsageFace::LivingSeaA, Screen::SeaA),
        (UsageFace::LivingSeaB, Screen::LivingSea),
        (UsageFace::Rings, Screen::Rings),
        (UsageFace::FuelDial, Screen::FuelDial),
        (UsageFace::WillItLast, Screen::Forecast),
        (UsageFace::AllAccounts, Screen::AllAccounts),
    ] {
        settings.usage_face = face;
        rig.configure(settings, true);
        assert_eq!(rig.picture().screen, screen);
    }
    assert_eq!(rig.bobber.brightness(), 2);
    assert_eq!(rig.bobber.volume(), 0);
    rig.tap();
    assert_eq!(rig.picture().screen, Screen::AllAccounts);
    rig.sample(false, 211);
    assert_eq!(rig.picture().screen, Screen::Clock);
    for (face, screen) in [
        (ClockFace::Hands, Screen::Hands),
        (ClockFace::ClockWithUsage, Screen::ClockWithUsage),
        (ClockFace::Digital, Screen::Clock),
    ] {
        settings.clock_face = face;
        rig.configure(settings, true);
        assert_eq!(rig.picture().screen, screen);
        assert!(rig.picture().extras.twelve_hour);
    }
    settings.order = [
        Display::Load,
        Display::Music,
        Display::Focus,
        Display::Agents,
        Display::Clock,
        Display::Usage,
    ];
    settings.enabled = [false, false, false, true, true, true];
    settings.by_itself = false;
    rig.configure(settings, false);
    assert_eq!(rig.picture().screen, Screen::Load);
    let session = rig.session.current_session().unwrap();
    rig.send(Message::BobberLoad(Load {
        session,
        cpu: Some(79),
        memory: Some(38),
        high: true,
    }));
    assert_eq!(rig.picture().extras.load.unwrap().cpu, Some(79));
    rig.tap();
    rig.tap();
    rig.sample(false, 211);
    assert!(rig.picture().extras.memory);
    rig.sample(false, 350);
    rig.tap();
    rig.sample(false, 211);
    assert_eq!(rig.picture().screen, Screen::Music);
    rig.send(Message::BobberMedia(Media {
        session,
        state: MediaState::Paused,
        title: MediaText::from_ascii("Harbour Lights"),
        artist: MediaText::from_ascii("Example Band"),
    }));
    assert_eq!(
        rig.picture().extras.music.unwrap().title.text(),
        "Harbour Lights"
    );
    rig.tap();
    rig.tap();
    rig.sample(false, 211);
    assert_eq!(rig.controls, [ControlKind::PlayPause]);
    rig.close(ByeReason::Shutdown);
    assert!(rig.picture().extras.music.is_none());
    rig.connect();
    rig.configure(settings, false);
    assert_eq!(rig.picture().screen, Screen::Load);
    assert_eq!(rig.bobber.brightness(), 2);
    assert!(!rig.picture().extras.twelve_hour);
}

#[test]
fn part_two_wire_keeps_focus_clock_and_uses_hold_and_welcome_choices() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let mut settings = DisplaySettings {
        hold: Hold::Microphone,
        volume: 0,
        ..DisplaySettings::default()
    };
    settings.order.swap(0, Display::Focus as usize);
    rig.configure(settings, false);
    let session = rig.session.current_session().unwrap();
    let welcome = Message::BobberWelcome(Welcome {
        session,
        id: 1,
        finished: 2,
        needs_you: 1,
        minutes: 42,
    });
    rig.send(welcome);
    assert!(rig.picture().extras.welcome.is_some());
    rig.tap();
    assert!(rig.picture().extras.welcome.is_some());
    rig.sample(false, 211);
    assert_eq!(rig.picture().screen, Screen::Agents);
    rig.sample(true, 1_002);
    assert_eq!(
        rig.picture().sign,
        Some(Sign::Control(ControlStatus::MicrophoneMuted))
    );
    rig.sample(false, 100);
    settings.hold = Hold::Lock;
    settings.by_itself = false;
    rig.configure(settings, false);
    rig.send(Message::BobberWelcome(Welcome {
        session,
        id: 2,
        finished: 2,
        needs_you: 0,
        minutes: 10,
    }));
    assert!(rig.picture().extras.welcome.is_none());
    rig.sample(true, 1_002);
    assert_eq!(
        rig.picture().sign,
        Some(Sign::Control(ControlStatus::Locked))
    );
    rig.sample(false, 100);
    settings.enabled = [false, false, false, true, false, false];
    rig.configure(settings, false);
    assert_eq!(rig.picture().screen, Screen::Focus);
    // "PC locked" still covers the timer, so a double tap would not reach it.
    rig.sample(false, 1_800);
    assert_eq!(rig.picture().sign, None);
    rig.tap();
    rig.tap();
    rig.sample(false, 211);
    assert!(rig.picture().extras.focus.running);
    let before = rig.picture().extras.focus.seconds;
    rig.close(ByeReason::Shutdown);
    rig.sample(false, 2_000);
    assert_eq!(rig.picture().extras.focus.seconds, before - 2);
    rig.connect();
    rig.configure(settings, false);
    assert_eq!(rig.picture().extras.focus.seconds, before - 2);
    rig.now += 25 * 60_000;
    rig.sample(false, 1);
    assert_eq!(rig.picture().sign, Some(Sign::FocusDone));
    assert!(rig.tones.is_empty());
}

#[test]
fn part_two_wire_applies_muted_settings_before_a_waiting_alert_and_respects_automatic_return() {
    use solmarin_protocol::bobber::displays::{Forecast, LimitKind};
    const DAY: u64 = 86_400_000;
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let mut snapshot = sample_data();
    snapshot.accounts[0].usage.windows[0].resets_at = Some(17 * DAY);
    snapshot.accounts[0].usage.read_at = Some(13 * DAY);
    snapshot.sessions[0].state = SessionState::NeedsYou;
    rig.publish(&snapshot, 13 * DAY);
    assert!(rig.picture().alert.is_none());
    let mut settings = DisplaySettings {
        volume: 0,
        brightness: 1,
        usage_face: UsageFace::WillItLast,
        ..DisplaySettings::default()
    };
    rig.configure(settings, false);
    assert_eq!(rig.bobber.brightness(), 1);
    rig.publish(&snapshot, 13 * DAY);
    assert!(rig.picture().alert.is_some());
    assert_eq!(rig.picture().extras.detail.forecast, Forecast::Lasts);
    assert_eq!(rig.picture().extras.detail.headline, LimitKind::Week);
    assert!(rig.tones.is_empty());
    snapshot.sessions[0].state = SessionState::Working;
    rig.publish(&snapshot, 13 * DAY);
    rig.tap();
    rig.sample(false, 251);
    assert_eq!(rig.picture().screen, Screen::Clock);
    rig.sample(false, 60_000);
    assert_eq!(rig.picture().screen, Screen::Forecast);
    settings.by_itself = false;
    rig.configure(settings, false);
    rig.tap();
    rig.sample(false, 251);
    rig.sample(false, 60_000);
    assert_eq!(rig.picture().screen, Screen::Clock);
}

#[test]
fn older_apps_never_get_a_bobber_data_message_or_read_a_bobber_as_legacy_capstan() {
    for identity in [Capabilities::NONE, Capabilities::PRODUCT_IDENTITY_V1] {
        let mut rig = Rig::new(SessionConfig {
            capabilities: identity,
            protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, 5),
            ..SessionConfig::default()
        });
        rig.connect();
        assert_eq!(rig.picture().link, LinkState::UpdateApp);
        assert!(!rig.session.supports_bobber());
        assert_eq!(
            rig.session.identity().map(|identity| identity.product),
            if identity.is_empty() { None } else { Some(2) }
        );
    }
}

#[test]
fn a_recognizable_hello_on_a_newer_major_displays_update_bobber() {
    let mut rig = Rig::new(SessionConfig {
        protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR + 1, 0),
        supported_majors: vec![PROTOCOL_MAJOR + 1],
        ..SessionConfig::default()
    });
    rig.connect();
    assert_eq!(rig.picture().link, LinkState::UpdateBobber);
    assert!(rig.picture().time.is_none());
    assert_eq!(rig.picture().usage.count, 0);
}
