//! T035 — golden protocol vectors: deterministic encoding + committed canonical postcard payload
//! byte sequences (CRC/COBS validated by successful decode).

use heapless::Vec;
use solmarin_model::input::Direction;
use solmarin_model::presentation::{PrimaryState, ValueConfidence, ValueDisplay, ValueKind};
use solmarin_model::{CompanionState, ProtocolVersion, SendableState};
use solmarin_protocol::{
    decode_frame, encode_message, ControlId, InputEvent, InputKind, Message, Ping, Presentation,
    SetState, StateReport, MAGIC, MAX_FRAME, MAX_PAYLOAD, MAX_WIRE,
};

fn encode(msg: &Message, seq: u16) -> Vec<u8, MAX_WIRE> {
    let mut w: Vec<u8, MAX_WIRE> = Vec::new();
    encode_message(msg, ProtocolVersion::new(1, 0), seq, &mut w).unwrap();
    w
}

#[test]
fn encoding_is_deterministic() {
    let msg = Message::Ping(Ping { t_ms: 1 });
    assert_eq!(encode(&msg, 1), encode(&msg, 1));
}

#[test]
fn magic_wire_bytes_are_stable() {
    assert_eq!(MAGIC.to_le_bytes(), [0x56, 0x4B]);
}

#[test]
fn message_tags_are_stable_with_or_without_the_usage_display_feature() {
    let names = [
        "Hello",
        "HelloAck",
        "Ready",
        "Bye",
        "SetState",
        "StateReport",
        "Ping",
        "Pong",
        "Health",
        "Diagnostic",
        "Error",
        "PlayMascotAction",
        "MascotActionApplied",
        "InputEvent",
        "Presentation",
        "Status",
        "Feedback",
        "MediaInfo",
        "ControlLabels",
        "InternalsRequest",
        "Internals",
        "AsaSettings",
        "MicState",
        "Identity",
        "BuildInfo",
        "ProfileChoices",
        "ProfilePick",
        "HoldActions",
        "HeldTurnMode",
        "BobberUsage",
        "BobberAgents",
        "BobberTime",
        "BobberAlert",
        "BobberAction",
        "BobberResult",
        "BobberSettings",
        "BobberUsageDetails",
        "BobberMedia",
        "BobberLoad",
        "BobberWelcome",
        "BobberControl",
        "BobberControlResult",
    ];
    let mut payload = [0; MAX_PAYLOAD];
    for (tag, name) in (0_u8..).zip(names) {
        // Zero bytes encode the first enum value, a zero number or an absent optional field.
        payload[0] = tag;
        let decoded = postcard::from_bytes::<Message>(&payload);
        if tag >= 29 && !cfg!(feature = "usage-display") {
            assert!(decoded.is_err(), "tag {tag} must be unknown");
            continue;
        }
        let message = decoded.unwrap_or_else(|error| panic!("tag {tag} ({name}): {error:?}"));
        assert_eq!(format!("{message:?}").split('(').next(), Some(name));
        let wire = encode(&message, 3);
        let mut scratch = Vec::new();
        let (_, encoded) = decode_frame(&wire[..wire.len() - 1], &mut scratch).unwrap();
        assert_eq!(encoded[0], tag, "canonical tag for {name}");
    }
}

#[test]
fn canonical_postcard_payload_vectors() {
    // The payload bytes are the canonical postcard encoding (variant index varints + fields).
    let cases: [(Message, &[u8]); 5] = [
        // Message::Ping (variant 6) { t_ms: 1 } -> [0x06, 0x01]
        (Message::Ping(Ping { t_ms: 1 }), &[0x06, 0x01]),
        // Message::SetState (variant 4) { Idle (0), None (0) } -> [0x04, 0x00, 0x00]
        (
            Message::SetState(SetState {
                desired: SendableState::Idle,
                at_ms: None,
            }),
            &[0x04, 0x00, 0x00],
        ),
        // Message::StateReport (variant 5) { Booting (0), elapsed_ms 0 } -> [0x05, 0x00, 0x00]
        (
            Message::StateReport(StateReport {
                reported: CompanionState::Booting,
                elapsed_ms: 0,
            }),
            &[0x05, 0x00, 0x00],
        ),
        // Message::InputEvent (variant 13) { session: 1, gesture_id: 2, control: Rotary (0),
        // kind: Detent (1) -> Direction::Ccw (1), device_ms: 3 }
        // -> [0x0D, 0x01, 0x02, 0x00, 0x01, 0x01, 0x03]
        (
            Message::InputEvent(InputEvent {
                session: 1,
                gesture_id: 2,
                control: ControlId::Rotary,
                kind: InputKind::Detent(Direction::Ccw),
                device_ms: 3,
            }),
            &[0x0D, 0x01, 0x02, 0x00, 0x01, 0x01, 0x03],
        ),
        // Message::Presentation (variant 14) { session: 9, revision: 6, primary: Active (1),
        // value: Some -> { kind: Volume (0), current_percent: 64, confidence: Confirmed (1),
        // at_boundary: true }, transient_ms: 7 }
        // -> [0x0E, 0x09, 0x06, 0x01, 0x01, 0x00, 0x40, 0x01, 0x01, 0x07]
        (
            Message::Presentation(Presentation {
                session: 9,
                revision: 6,
                primary: PrimaryState::Active,
                value: Some(ValueDisplay {
                    kind: ValueKind::Volume,
                    current_percent: 64,
                    confidence: ValueConfidence::Confirmed,
                    at_boundary: true,
                }),
                transient_ms: 7,
            }),
            &[0x0E, 0x09, 0x06, 0x01, 0x01, 0x00, 0x40, 0x01, 0x01, 0x07],
        ),
    ];
    for (msg, expected_payload) in cases {
        let wire = encode(&msg, 3);
        assert_eq!(*wire.last().unwrap(), 0);
        let packet = &wire[..wire.len() - 1];
        let mut scratch: Vec<u8, MAX_FRAME> = Vec::new();
        let (header, payload) = decode_frame(packet, &mut scratch).unwrap();
        assert_eq!(header.version, ProtocolVersion::new(1, 0));
        assert_eq!(header.seq, 3);
        assert_eq!(payload, expected_payload, "canonical payload for {msg:?}");
    }
}
