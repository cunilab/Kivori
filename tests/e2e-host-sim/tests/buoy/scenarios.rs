//! Buoy acceptance over the real framed link, with deterministic clocks and fake OS actions.

use super::{ConnectionManager, HostEnd, ManagerEvent, Orchestrator, Session, SessionConfig, Wire};
use kivori_buoy::app::{App, Layer, LinkState, Screen, Sign, TouchMotion};
use kivori_buoy::link::Link;
use kivori_buoy::melody::Buzz;
use kivori_desktop::ai::buoy::displays::{Absence, UsageHistory};
use kivori_desktop::ai::buoy::{AgentKey, AgentReading, Host, Reading, Snapshot, TestAlert};
use kivori_desktop::ai::clock::Now;
use kivori_desktop::ai::model::{Provider, SessionState, UsageWindow, WindowKind};
use kivori_desktop::ai::service::UsageDto;
use kivori_desktop::ai::sessions::{AgentEvent, Sessions};
use kivori_desktop::ai::wire::QuestionCall;
use kivori_desktop::device::nonce::FixedNonceSource;
use kivori_model::desk::ClockTime;
use kivori_model::{Capabilities, ProtocolVersion};
use kivori_protocol::buoy::displays::{
    ClockFace, ControlKind, ControlResult, ControlStatus, Display, DisplaySettings, Hold, Load,
    Media, MediaState, MediaText, Preferences, UsageFace, Welcome,
};
use kivori_protocol::buoy::{Action, ActionKind, AlertKind, LocalTime, ResultKind};
use kivori_protocol::{ByeReason, Message, PROTOCOL_MAJOR};

struct Rig {
    wire: Wire,
    session: Session,
    manager: ConnectionManager,
    orch: Orchestrator,
    link: Link,
    buoy: App,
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

impl Rig {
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
            buoy: App::new(),
            host: Host::default(),
            now: 0,
            host_offset: 0,
            opened: 0,
            open_result: ResultKind::KivoriOpened,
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
                    self.buoy.receive(event, self.now);
                }
            }
            if let Some(event) = self.link.tick(self.now) {
                self.buoy.receive(event, self.now);
            }
            if let Some(action) = self.buoy.action(self.now) {
                if !self.lose_requests
                    || matches!(action.kind, kivori_protocol::buoy::ActionKind::Seen(_))
                {
                    self.link.send_action(action);
                }
            }
            if let Some(control) = self.buoy.control(self.now) {
                self.link.send_control(control);
            }
            while !self.link.outgoing().is_empty() {
                self.wire.device_to_desktop.extend(self.link.outgoing());
                self.link.consume(self.link.outgoing().len());
            }
            self.session.set_host_ms(self.now as u32);
            self.session
                .pump(
                    &mut HostEnd(&mut self.wire),
                    &mut self.manager,
                    &mut self.orch,
                )
                .unwrap();
            for action in self.session.take_buoy_actions() {
                if let Some(deferred) = self.deferred_actions.as_mut() {
                    deferred.push(action);
                } else {
                    self.handle_action(action);
                }
            }
            for (control, _) in self.session.take_buoy_controls() {
                self.controls.push(control.kind);
                let status = match control.kind {
                    ControlKind::PlayPause => ControlStatus::MediaDispatched,
                    ControlKind::Microphone => ControlStatus::MicrophoneMuted,
                    ControlKind::Lock => ControlStatus::Locked,
                };
                self.session
                    .send_buoy(
                        &mut HostEnd(&mut self.wire),
                        &Message::BuoyControlResult(ControlResult {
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
                    .send_buoy(&mut HostEnd(&mut self.wire), &Message::BuoyResult(result))
                    .unwrap();
            }
        }
    }

    fn send(&mut self, message: Message) {
        self.session
            .send_buoy(&mut HostEnd(&mut self.wire), &message)
            .unwrap();
        self.exchange();
    }

    fn configure(&mut self, settings: DisplaySettings, twelve_hour: bool) {
        let session = self.session.current_session().unwrap();
        self.send(Message::BuoySettings(Preferences {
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
                && matches!(message, Message::BuoyAlert(alert) if alert.kind == AlertKind::NeedsYou)
            {
                continue;
            }
            let usage_seq = self.session.next_outbound_sequence();
            self.session
                .send_buoy(&mut HostEnd(&mut self.wire), &message)
                .unwrap();
            if self.session.supports_buoy_displays() && matches!(message, Message::BuoyUsage(_)) {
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
                    .send_buoy(
                        &mut HostEnd(&mut self.wire),
                        &Message::BuoyUsageDetails(details),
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
            if let Some(buzz) = self.buoy.sample(touched, self.now) {
                self.tones.push(buzz);
            }
            self.exchange();
        }
    }

    fn tap(&mut self) {
        self.sample(true, 60);
        self.sample(false, 42);
    }

    fn picture(&self) -> kivori_buoy::app::Picture {
        self.buoy.picture(self.now)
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
        .report_screen(&picture, now as u32, rig.buoy.settled_taps(), now);
    rig.exchange();
    assert_eq!(rig.session.take_usage_screen().unwrap().taps, 1);

    let mut older = Rig::new(SessionConfig {
        protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, 7),
        ..SessionConfig::default()
    });
    older.connect();
    older.configure(DisplaySettings::default(), false);
    assert!(older.session.supports_buoy_displays());
    let picture = older.picture();
    older.link.report_screen(&picture, 0, 0, 0);
    older.exchange();
    assert!(older.session.take_usage_screen().is_none());
}

#[test]
fn a_lost_music_level_does_not_break_the_link_and_minor_eight_keeps_music() {
    for minor in [8, kivori_protocol::PROTOCOL_MINOR] {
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
        rig.send(Message::BuoyMedia(playing));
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
        rig.send(Message::BuoyMedia(Media {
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
    rig.open_result = ResultKind::KivoriWaiting;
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
        Some(Sign::Result(ResultKind::KivoriWaiting))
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
fn actual_buoy_firmware_gets_usage_agents_and_time_and_reconnects_after_link_loss() {
    let mut rig = Rig::part_one();
    rig.connect();
    assert!(rig.session.supports_buoy());
    assert_eq!(rig.session.identity().unwrap().product, 2);
    assert_eq!(rig.picture().usage.count, 0);
    let snapshot = sample_data();
    rig.publish(&snapshot, 1_000);
    assert_eq!(rig.picture().usage.accounts[0].week.left(), Some(62));
    assert_eq!(
        rig.picture().agents.unwrap().agents[0].state,
        kivori_protocol::buoy::AgentState::Working
    );
    assert_eq!(rig.picture().time.unwrap().time.hour, 17);

    rig.sample(true, 21);
    assert_eq!(rig.picture().motion, TouchMotion::Nudge);
    rig.sample(true, 39);
    rig.sample(false, 42);
    assert_eq!(rig.picture().screen, Screen::LivingSea);
    rig.tap();
    assert_eq!(rig.picture().screen, Screen::LivingSea);
    assert_eq!(rig.picture().account, 0, "a third tap could still follow");
    rig.sample(false, 211);
    assert_eq!(rig.picture().account, 1);
    rig.tap();
    rig.tap();
    rig.tap();
    assert_eq!(rig.picture().sign, Some(Sign::Tickle));
    assert_eq!(rig.picture().account, 1, "three taps change no view");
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
fn actual_buoy_receives_each_alert_and_a_lost_open_reply_does_not_repeat_focus() {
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
        Some(Sign::Result(ResultKind::KivoriOpened))
    );
}

#[test]
fn part_two_wire_applies_every_face_and_restores_settings_on_reconnect() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    assert!(rig.session.supports_buoy_displays());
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
    assert_eq!(rig.buoy.brightness(), 2);
    assert_eq!(rig.buoy.volume(), 0);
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
    rig.send(Message::BuoyLoad(Load {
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
    rig.send(Message::BuoyMedia(Media {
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
    assert_eq!(rig.buoy.brightness(), 2);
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
    let welcome = Message::BuoyWelcome(Welcome {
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
    rig.send(Message::BuoyWelcome(Welcome {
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
    use kivori_protocol::buoy::displays::{Forecast, LimitKind};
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
    assert_eq!(rig.buoy.brightness(), 1);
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
fn older_apps_never_get_a_buoy_data_message_or_read_a_buoy_as_legacy_pip() {
    for identity in [Capabilities::NONE, Capabilities::PRODUCT_IDENTITY_V1] {
        let mut rig = Rig::new(SessionConfig {
            capabilities: identity,
            protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, 5),
            ..SessionConfig::default()
        });
        rig.connect();
        assert_eq!(rig.picture().link, LinkState::UpdateApp);
        assert!(!rig.session.supports_buoy());
        assert_eq!(
            rig.session.identity().map(|identity| identity.product),
            if identity.is_empty() { None } else { Some(2) }
        );
    }
}

#[test]
fn a_recognizable_hello_on_a_newer_major_displays_update_buoy() {
    let mut rig = Rig::new(SessionConfig {
        protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR + 1, 0),
        supported_majors: vec![PROTOCOL_MAJOR + 1],
        ..SessionConfig::default()
    });
    rig.connect();
    assert_eq!(rig.picture().link, LinkState::UpdateBuoy);
    assert!(rig.picture().time.is_none());
    assert_eq!(rig.picture().usage.count, 0);
}
