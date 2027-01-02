#![cfg(feature = "usage-display")]

use heapless::Vec;
use solmarin_model::{Capabilities, ProtocolVersion};
use solmarin_protocol::bobber::displays::{
    Control, ControlKind, ControlResult, ControlStatus, Display, DisplaySettings, Forecast, Load,
    Media, MediaState, MediaText, Preferences, UsageDetail, UsageDetails, Welcome,
};
use solmarin_protocol::bobber::{Account, Agent, AgentState, Agents, Limit, Name, Usage};
use solmarin_protocol::{decode_message, encode_message, negotiate, Message, MAX_FRAME, MAX_WIRE};

#[test]
fn bobber_lists_fit_a_complete_frame_at_their_maximum_sizes() {
    let limit = Limit::Fresh {
        left: 100,
        valid_ms: u16::MAX,
    };
    let name = Name::from_text("abcdefghijklmnopq");
    let usage = Message::BobberUsage(Usage {
        session: u32::MAX,
        count: 12,
        accounts: [Account {
            name,
            week: limit,
            five_hours: limit,
            headline: limit,
        }; 12],
    });
    let agents = Message::BobberAgents(Agents {
        session: u32::MAX,
        total: u16::MAX,
        count: 8,
        agents: [Agent {
            name,
            id: u16::MAX,
            state: AgentState::NeedsYou,
            minutes: u8::MAX,
        }; 8],
    });
    for (message, tag, payload_max) in [(usage, 29, 480), (agents, 30, 192)] {
        let mut wire = Vec::<u8, MAX_WIRE>::new();
        let version = ProtocolVersion::new(0, 6);
        encode_message(&message, version, u16::MAX, &mut wire).unwrap();
        let packet = &wire[..wire.len() - 1];
        let mut decoded = Vec::<u8, MAX_FRAME>::new();
        let (header, round_trip) = decode_message(packet, &mut decoded, &[0]).unwrap();
        assert_eq!(round_trip, message);
        assert!(usize::from(header.payload_len) <= payload_max);
        assert_eq!(decoded[solmarin_protocol::HEADER_LEN], tag);
    }
}

#[test]
fn capstan_keeps_the_same_negotiated_features_at_every_minor() {
    let capstan = Capabilities::MASCOT_INTERACTION
        .union(Capabilities::PRODUCT_IDENTITY_V1)
        .union(Capabilities::HOST_TAKEOVERS_V1);
    assert_eq!(solmarin_protocol::PROTOCOL_MINOR, 12);
    for minor in [5, 6, 7, 8, 9, 10, 11] {
        assert_eq!(
            negotiate(
                11,
                minor,
                capstan.union(Capabilities::BOBBER_DISPLAYS_V1),
                capstan
            ),
            (minor, capstan)
        );
    }
}

#[test]
fn token_totals_fit_the_wire_and_downgrade_to_an_unknown_reading() {
    let base = Capabilities::BOBBER_LINK_V1.union(Capabilities::BOBBER_DISPLAYS_V1);
    let tokens = base.union(Capabilities::USAGE_TOKENS_V1);
    assert_eq!(negotiate(10, 9, tokens, tokens), (9, base));
    assert_eq!(negotiate(9, 10, base, tokens), (9, base));
    assert_eq!(negotiate(10, 10, tokens, tokens), (10, tokens));
    let usage = Usage {
        session: u32::MAX,
        count: 12,
        accounts: [Account {
            name: Name::from_text("OpenCode"),
            headline: Limit::NoLimit { tokens: u64::MAX },
            ..Account::default()
        }; 12],
    };
    let mut wire = Vec::<u8, MAX_WIRE>::new();
    let mut decoded = Vec::<u8, MAX_FRAME>::new();
    let new = Message::BobberUsage(usage);
    encode_message(&new, ProtocolVersion::new(0, 10), 7, &mut wire).unwrap();
    assert_eq!(
        decode_message(&wire[..wire.len() - 1], &mut decoded, &[0])
            .unwrap()
            .1,
        new
    );
    assert!(usage
        .for_usage_caps(false, false)
        .accounts
        .iter()
        .all(|account| {
            account.name.text() == "OpenCode" && account.headline == Limit::Unknown
        }));
}

#[test]
fn unknown_limits_keep_the_last_reading_on_both_old_and_new_bobber_peers() {
    use solmarin_protocol::bobber::LastLimit;
    let old = Capabilities::BOBBER_LINK_V1.union(Capabilities::USAGE_TOKENS_V1);
    let new = old.union(Capabilities::USAGE_LIMIT_STATUS_V1);
    assert_eq!(negotiate(11, 10, new, new), (10, old));
    assert_eq!(negotiate(11, 11, old, new), (11, old));
    assert_eq!(negotiate(11, 11, new, new), (11, new));
    let last = LastLimit {
        left: 35,
        valid_ms: 45,
        stale: true,
    };
    let headline = Limit::Unavailable {
        last: Some(last),
        tokens: Some(u64::MAX),
    };
    let account = Account {
        headline,
        ..Account::default()
    };
    assert_eq!(account.for_usage_caps(true, true).headline, headline);
    assert_eq!(
        account.for_usage_caps(true, false).headline,
        Limit::Stale {
            left: 35,
            valid_ms: 45
        }
    );
    assert_eq!(
        headline.at(45),
        Limit::Unavailable {
            last: None,
            tokens: Some(u64::MAX)
        }
    );
    let usage = Usage {
        accounts: [account; 12],
        count: 12,
        session: u32::MAX,
    };
    let mut wire = Vec::<u8, MAX_WIRE>::new();
    let mut decoded = Vec::<u8, MAX_FRAME>::new();
    let frame = Message::BobberUsage(usage);
    encode_message(&frame, ProtocolVersion::new(0, 11), 7, &mut wire).unwrap();
    assert_eq!(
        decode_message(&wire[..wire.len() - 1], &mut decoded, &[0])
            .unwrap()
            .1,
        frame
    );
}

#[test]
fn old_and_new_bobber_peers_keep_the_old_display_capabilities_both_ways() {
    let old = Capabilities::BOBBER_LINK_V1
        .union(Capabilities::BOBBER_DISPLAYS_V1)
        .union(Capabilities::USAGE_SCREEN_V1);
    let new = old.union(Capabilities::USAGE_MEDIA_V1);
    assert_eq!(negotiate(9, 8, new, old), (8, old));
    assert_eq!(negotiate(8, 9, old, new), (8, old));
    assert_eq!(negotiate(9, 8, new, new), (8, old));
    assert_eq!(negotiate(9, 9, new, old), (9, old));
    assert_eq!(negotiate(9, 9, new, new), (9, new));
    assert_eq!(
        ControlStatus::MediaPaused.for_legacy_media(),
        ControlStatus::MediaDispatched
    );
}

#[test]
fn part_two_frames_fit_and_follow_the_existing_tags() {
    let session = u32::MAX;
    let label = MediaText::from_ascii(&"W".repeat(64));
    assert_eq!(label.text().len(), 64);
    let messages = [
        Message::BobberSettings(Preferences {
            session,
            settings: DisplaySettings::default(),
            twelve_hour: true,
        }),
        Message::BobberUsageDetails(UsageDetails {
            session,
            usage_seq: u16::MAX,
            accounts: [UsageDetail {
                reset_minute: Some(1439),
                reset_weekday: Some(7),
                forecast: Forecast::MayRunOut(1439),
                forecast_weekday: Some(7),
                ..UsageDetail::default()
            }; 12],
        }),
        Message::BobberMedia(Media {
            session,
            state: MediaState::Playing,
            title: label,
            artist: label,
        }),
        Message::BobberLoad(Load {
            session,
            cpu: Some(100),
            memory: Some(100),
            high: true,
        }),
        Message::BobberWelcome(Welcome {
            session,
            id: u32::MAX,
            finished: u16::MAX,
            needs_you: u16::MAX,
            minutes: u16::MAX,
        }),
        Message::BobberControl(Control {
            session,
            id: u32::MAX,
            kind: ControlKind::Lock,
        }),
        Message::BobberControlResult(ControlResult {
            session,
            id: u32::MAX,
            status: ControlStatus::Locked,
        }),
    ];
    let version = ProtocolVersion::new(0, 7);
    for (index, message) in messages.into_iter().enumerate() {
        let mut wire = Vec::<u8, MAX_WIRE>::new();
        encode_message(&message, version, u16::MAX, &mut wire).unwrap();
        let mut decoded = Vec::<u8, MAX_FRAME>::new();
        let (header, round_trip) =
            decode_message(&wire[..wire.len() - 1], &mut decoded, &[0]).unwrap();
        assert_eq!(round_trip, message);
        assert!(header.payload_len <= 144);
        assert_eq!(decoded[solmarin_protocol::HEADER_LEN], 35 + index as u8);
    }
}

#[test]
fn settings_require_all_displays_once_and_at_least_one_enabled() {
    let mut settings = DisplaySettings::default();
    assert!(settings.valid());
    assert_eq!(settings.order, Display::ALL);
    assert!(settings.enabled.iter().all(|&enabled| enabled));
    settings.enabled = [false; 6];
    assert!(!settings.valid());
    settings.enabled[Display::Focus as usize] = true;
    assert!(settings.valid());
    settings.order[0] = Display::Focus;
    assert!(!settings.valid());
}
