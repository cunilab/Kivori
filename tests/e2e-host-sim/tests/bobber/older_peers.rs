//! This app with a Bobber on 0.1.5, and this Bobber with the published app.

use super::{frames, HostEnd, Rig};
use solmarin_bobber::app::{Picture, Screen};
use solmarin_desktop::device::session::SessionConfig;
use solmarin_model::{Capabilities, ProtocolVersion};
use solmarin_protocol::bobber::{Account, Limit, Name, Usage, ACCOUNTS};
use solmarin_protocol::usage_screen::{Report, Surface};
use solmarin_protocol::{decode_frame, MAX_FRAME, MAX_WIRE, PROTOCOL_MAJOR};
use solmarin_protocol::{decode_message, encode_frame, encode_message, Header, Message};

/// The screen report as 0.1.5 lays it out, written out here so that it stays as it was.
mod published {
    use serde::{Deserialize, Serialize};
    use solmarin_protocol::bobber::displays::{UsageDetail, Welcome};
    use solmarin_protocol::bobber::{Alert, LocalTime, Usage};
    use solmarin_protocol::usage_screen::{Face, Motion, Notice};

    /// The message number of a screen report.
    pub const TAG: u8 = 42;

    #[derive(Serialize, Deserialize)]
    pub struct Report {
        pub session: u32,
        pub taps: u32,
        pub drawn_ms: u32,
        pub face: Face,
        pub motion: Motion,
        pub surface: Surface,
    }

    /// Up to the surface of the sea; those after it are not needed here.
    #[derive(Serialize, Deserialize)]
    #[allow(clippy::large_enum_variant, dead_code)]
    pub enum Surface {
        Notice(Notice),
        Alert(Alert),
        Welcome(Welcome),
        Usage {
            readings: Option<Usage>,
            account: u8,
            page: u8,
            detail: UsageDetail,
            local: Option<LocalTime>,
            twelve_hour: bool,
        },
    }
}

const MINOR_0_1_5: u16 = 11;

fn one_account(session: u32, left: u8) -> Usage {
    let limit = Limit::Fresh {
        left,
        valid_ms: u16::MAX,
    };
    let mut accounts = [Account::default(); ACCOUNTS];
    accounts[0] = Account {
        name: Name::from_text("Claude"),
        week: limit,
        five_hours: limit,
        headline: limit,
    };
    Usage {
        session,
        count: 1,
        accounts,
    }
}

fn without_the_step(caps: Capabilities) -> Capabilities {
    Capabilities::from_bits(caps.bits() & !Capabilities::USAGE_STEP_V1.bits())
}

/// A frame as a 0.1.5 peer has it: no step among its capabilities, its wire minor, and its layout
/// of the screen report.
fn as_0_1_5(frame: &[u8]) -> Vec<u8> {
    let mut scratch = heapless::Vec::<u8, MAX_FRAME>::new();
    let (header, message) = decode_message(
        frame.strip_suffix(&[0]).unwrap(),
        &mut scratch,
        &[PROTOCOL_MAJOR],
    )
    .expect("a whole frame");
    let mut payload = [0; 512];
    let payload: &[u8] = match message {
        Message::UsageScreen(Report {
            session,
            taps,
            drawn_ms,
            face,
            motion,
            surface:
                Surface::Usage {
                    readings,
                    account,
                    page,
                    detail,
                    local,
                    twelve_hour,
                    ..
                },
        }) => {
            let report = published::Report {
                session,
                taps,
                drawn_ms,
                face,
                motion,
                surface: published::Surface::Usage {
                    readings,
                    account,
                    page,
                    detail,
                    local,
                    twelve_hour,
                },
            };
            postcard::to_slice(&(published::TAG, report), &mut payload).unwrap()
        }
        message => {
            let message = match message {
                Message::Hello(mut hello) => {
                    hello.desktop_caps = without_the_step(hello.desktop_caps);
                    Message::Hello(hello)
                }
                Message::HelloAck(mut ack) => {
                    ack.device_caps = without_the_step(ack.device_caps);
                    Message::HelloAck(ack)
                }
                message => message,
            };
            postcard::to_slice(&message, &mut payload).unwrap()
        }
    };
    let mut wire = heapless::Vec::<u8, MAX_WIRE>::new();
    let header = Header {
        version: ProtocolVersion::new(PROTOCOL_MAJOR, MINOR_0_1_5),
        seq: header.seq,
        payload_len: payload.len() as u16,
    };
    encode_frame(&header, payload, &mut wire).unwrap();
    wire.to_vec()
}

/// Each delimited frame, leaving out the lone delimiters.
fn delimited(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split_inclusive(|&byte| byte == 0)
        .filter(|frame| frame.len() > 1)
}

impl Rig {
    /// One turn of a Bobber on 0.1.5: it reads what came, draws, and sends what it has.
    fn turn_0_1_5(&mut self, now: u64, answers_pings: bool) {
        self.now = now;
        let heard: Vec<u8> = self.wire.desktop_to_device.drain(..).collect();
        for frame in delimited(&heard) {
            for byte in as_0_1_5(frame) {
                if let Some(event) = self.link.push(byte, now) {
                    self.bobber.receive(event, now);
                }
            }
        }
        assert!(
            self.link.tick(now).is_none(),
            "the Bobber lost the link at {now} ms"
        );
        let picture = self.picture();
        self.link.report_screen(&picture, now as u32, 0, now);
        let sent = self.drain(now);
        for frame in delimited(&sent) {
            let frame = as_0_1_5(frame);
            let mut scratch = Default::default();
            let pong = matches!(
                decode_message(&frame[..frame.len() - 1], &mut scratch, &[PROTOCOL_MAJOR]),
                Ok((_, Message::Pong(_)))
            );
            if answers_pings || !pong {
                self.wire.device_to_desktop.extend(frame);
            }
        }
    }
}

#[test]
fn a_bobber_on_0_1_5_keeps_its_link_and_live_picture_for_ten_minutes() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.session
        .open(&mut HostEnd(&mut rig.wire), &mut rig.manager)
        .unwrap();
    for _ in 0..4 {
        rig.turn_0_1_5(0, true);
        rig.pump(0);
    }
    assert!(rig.session.supports_bobber_displays());
    let nonce = rig.session.current_session().unwrap();

    let (mut reports, mut last_report, mut latest) = (0, 0, None);
    for now in (50..=600_000).step_by(50) {
        // Slow turns, and for ten seconds of every half minute no answer to a ping.
        if now % 250 == 0 {
            rig.turn_0_1_5(now, !(10_000..20_000).contains(&(now % 30_000)));
        }
        rig.pump(now);
        if let Some(report) = rig.session.take_usage_screen() {
            (reports, last_report, latest) = (reports + 1, now, Some(report));
        }
        assert!(
            now - last_report < 2_000,
            "the live picture stopped after {last_report} ms"
        );
        if now % 1_000 == 0 {
            let mut transport = HostEnd(&mut rig.wire);
            let usage = Message::BobberUsage(one_account(nonce, 62));
            rig.session.send_bobber(&mut transport, &usage).unwrap();
            rig.session.send_ping(&mut transport, now as u32).unwrap();
            assert!(
                !rig.session.heartbeat_timed_out(),
                "the app lost the link at {now} ms"
            );
        }
    }
    // Two a second, for ten minutes.
    assert!(reports >= 1_190, "only {reports} reports");
    assert_eq!(rig.session.diagnostics().malformed_frames, 0);
    let picture = solmarin_bobber::report::picture(&latest.unwrap()).unwrap();
    assert_eq!(picture.screen, Screen::LivingSea);
    assert_eq!(solmarin_bobber::screens::sea_water(&picture), Some(62));
    // It says no step, so the app takes it from the number.
    assert_eq!(picture.extras.sea_step, None);
    let sea = solmarin_bobber::screens::SeaMemory::of(&Default::default());
    assert_eq!(sea.step(&picture), Some(1));
}

#[test]
fn a_frame_the_app_cannot_read_keeps_a_bobber_linked_and_silence_still_ends_it() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    for second in 1..=6_u16 {
        // A message number this app does not know; from the fifth second on, a broken frame.
        let payload = [127, 1, 2, 3];
        let header = Header {
            version: ProtocolVersion::new(PROTOCOL_MAJOR, solmarin_protocol::PROTOCOL_MINOR),
            seq: 100 + second,
            payload_len: payload.len() as u16,
        };
        let mut wire = heapless::Vec::<u8, MAX_WIRE>::new();
        encode_frame(&header, &payload, &mut wire).unwrap();
        if second >= 5 {
            let at = wire.len() - 3;
            wire[at] ^= 0x10;
            let mut scratch = heapless::Vec::<u8, MAX_FRAME>::new();
            assert!(decode_frame(&wire[..wire.len() - 1], &mut scratch).is_err());
        }
        rig.wire.device_to_desktop.extend(wire);
        rig.pump(u64::from(second) * 1_000);
        rig.session
            .send_ping(&mut HostEnd(&mut rig.wire), u32::from(second) * 1_000)
            .unwrap();
        // The third ping in a row without anything readable ends it, as before.
        assert_eq!(rig.session.heartbeat_timed_out(), second >= 6, "{second} s");
    }
}

fn sea_of(rig: &Rig, left: u8) -> Picture {
    let mut picture = rig.picture();
    picture.screen = Screen::LivingSea;
    picture.has_usage = true;
    picture.usage = one_account(1, left);
    picture
}

#[test]
fn a_new_reading_or_step_is_reported_at_once() {
    let mut rig = Rig::new(SessionConfig::default());
    rig.connect();
    let mut picture = sea_of(&rig, 62);
    let report = |rig: &mut Rig, picture: &Picture, now: u64| {
        rig.link.report_screen(picture, now as u32, 0, now);
        rig.exchange();
        rig.session.take_usage_screen()
    };
    assert!(report(&mut rig, &picture, 0).is_some());
    assert!(report(&mut rig, &picture, 10).is_none());
    picture.usage = one_account(1, 61);
    assert!(report(&mut rig, &picture, 20).is_some(), "a new reading");
    picture.extras.sea_step = Some(3);
    let stepped = report(&mut rig, &picture, 30).expect("a new step");
    assert!(matches!(
        stepped.surface,
        Surface::UsageStep { step: 3, .. }
    ));
    let drawn = solmarin_bobber::report::picture(&stepped).unwrap();
    assert_eq!(drawn.extras.sea_step, Some(3));
}

#[test]
fn an_older_app_is_sent_the_screen_report_it_knows() {
    let config = SessionConfig::default();
    let mut rig = Rig::new(SessionConfig {
        capabilities: without_the_step(config.capabilities),
        protocol_version: ProtocolVersion::new(PROTOCOL_MAJOR, MINOR_0_1_5),
        ..config
    });
    rig.connect();
    let mut picture = sea_of(&rig, 62);
    picture.extras.sea_step = Some(1);
    rig.link.report_screen(&picture, 0, 0, 0);
    let sent = rig.drain(0);
    let [(_, Message::UsageScreen(report))] = frames(&sent)[..] else {
        panic!("one screen report");
    };
    let mut wire = heapless::Vec::<u8, MAX_WIRE>::new();
    encode_message(
        &Message::UsageScreen(report),
        ProtocolVersion::new(PROTOCOL_MAJOR, MINOR_0_1_5),
        0,
        &mut wire,
    )
    .unwrap();
    let mut scratch = heapless::Vec::<u8, MAX_FRAME>::new();
    let (_, payload) = decode_frame(&sent[..sent.len() - 1], &mut scratch).unwrap();
    let ((tag, read), rest) =
        postcard::take_from_bytes::<(u8, published::Report)>(payload).expect("the published shape");
    assert_eq!(
        (tag, read.session, rest),
        (published::TAG, report.session, &[][..])
    );
    assert!(matches!(read.surface, published::Surface::Usage { .. }));
}
