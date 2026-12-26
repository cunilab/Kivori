use heapless::Vec;
use kivori_model::{Capabilities, ProtocolVersion};
use kivori_protocol::buoy::{Account, Agent, AgentState, Agents, Limit, Name, Usage};
use kivori_protocol::{decode_message, encode_message, negotiate, Message, MAX_FRAME, MAX_WIRE};

#[test]
fn buoy_lists_fit_a_complete_frame_at_their_maximum_sizes() {
    let limit = Limit::Fresh {
        left: 100,
        valid_ms: u16::MAX,
    };
    let name = Name::from_text("abcdefghijklmnopq");
    let usage = Message::BuoyUsage(Usage {
        session: u32::MAX,
        count: 12,
        accounts: [Account {
            name,
            week: limit,
            five_hours: limit,
            headline: limit,
        }; 12],
    });
    let agents = Message::BuoyAgents(Agents {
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
        assert_eq!(decoded[kivori_protocol::HEADER_LEN], tag);
    }
}

#[test]
fn pip_keeps_the_same_negotiated_features_at_both_minors() {
    let pip = Capabilities::MASCOT_INTERACTION
        .union(Capabilities::PRODUCT_IDENTITY_V1)
        .union(Capabilities::HOST_TAKEOVERS_V1);
    assert_eq!(kivori_protocol::PROTOCOL_MINOR, 6);
    for minor in [5, 6] {
        assert_eq!(
            negotiate(6, minor, pip.union(Capabilities::BUOY_LINK_V1), pip),
            (minor, pip)
        );
    }
}
