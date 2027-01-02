#![cfg(feature = "usage-display")]

use solmarin_model::{Capabilities, ProtocolVersion};
use solmarin_protocol::bobber::displays::{Forecast, UsageDetail, UsageFace};
use solmarin_protocol::bobber::screen::{Face, Motion, Report, Surface};
use solmarin_protocol::bobber::{Account, Limit, Name, Usage, ACCOUNTS};
use solmarin_protocol::{decode_message, encode_message, negotiate, Message, MAX_FRAME, MAX_WIRE};

#[test]
fn the_largest_screen_report_round_trips_and_is_optional_on_revision_seven() {
    let feature = Capabilities::USAGE_SCREEN_V1;
    assert_eq!(negotiate(8, 7, feature, feature), (7, Capabilities::NONE));
    assert_eq!(negotiate(8, 8, feature, feature), (8, feature));
    let reading = Limit::Fresh {
        left: 100,
        valid_ms: u16::MAX,
    };
    let account = Account {
        name: Name::from_text("Sixteen byte abc"),
        week: reading,
        five_hours: reading,
        headline: reading,
    };
    let report = Message::UsageScreen(Report {
        session: u32::MAX,
        taps: u32::MAX,
        drawn_ms: u32::MAX,
        face: Face::Usage(UsageFace::AllAccounts),
        motion: Motion::default(),
        surface: Surface::UsageStep {
            readings: Some(Usage {
                session: 0,
                count: ACCOUNTS as u8,
                accounts: [account; ACCOUNTS],
            }),
            account: 11,
            page: 3,
            detail: UsageDetail {
                reset_minute: Some(1439),
                reset_weekday: Some(7),
                forecast: Forecast::MayRunOut(1439),
                forecast_weekday: Some(7),
                ..UsageDetail::default()
            },
            local: None,
            twelve_hour: true,
            step: 6,
        },
    });
    let mut wire = heapless::Vec::<u8, MAX_WIRE>::new();
    encode_message(&report, ProtocolVersion::new(0, 8), u16::MAX, &mut wire).unwrap();
    assert!(wire.len() < 512);
    assert_eq!(
        decode_message(
            &wire[..wire.len() - 1],
            &mut heapless::Vec::<u8, MAX_FRAME>::new(),
            &[0]
        )
        .unwrap()
        .1,
        report,
    );
}

/// A screen report on the sea as Bobber 0.1.5 puts it on the wire, encoded by the protocol of
/// commit c278cc32, which had no step.
const REPORT_0_1_5: [u8; 286] = [
    3, 86, 75, 1, 2, 11, 2, 7, 13, 14, 1, 42, 248, 172, 209, 145, 1, 2, 132, 195, 5, 1, 1, 15, 3,
    1, 248, 172, 209, 145, 1, 1, 67, 108, 97, 117, 100, 101, 1, 1, 1, 1, 1, 1, 1, 1, 1, 16, 3, 73,
    224, 212, 3, 3, 40, 224, 212, 3, 3, 40, 224, 212, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 2, 3, 1, 1, 1, 1, 1, 5, 41, 180, 149, 159, 0,
];

#[test]
fn a_0_1_5_report_is_read_and_is_still_what_goes_to_an_app_without_the_step() {
    let fresh = |left| Limit::Fresh {
        left,
        valid_ms: 60_000,
    };
    let mut accounts = [Account::default(); ACCOUNTS];
    accounts[0] = Account {
        name: Name::from_text("Claude"),
        week: fresh(73),
        five_hours: fresh(40),
        headline: fresh(40),
    };
    let report = Message::UsageScreen(Report {
        session: 0x1234_5678,
        taps: 2,
        drawn_ms: 90_500,
        face: Face::Usage(UsageFace::LivingSeaB),
        motion: Motion::Still,
        surface: Surface::Usage {
            readings: Some(Usage {
                session: 0x1234_5678,
                count: 1,
                accounts,
            }),
            account: 0,
            page: 0,
            detail: UsageDetail::default(),
            local: None,
            twelve_hour: false,
        },
    });

    let (header, read) = decode_message(
        &REPORT_0_1_5[..REPORT_0_1_5.len() - 1],
        &mut heapless::Vec::<u8, MAX_FRAME>::new(),
        &[0],
    )
    .unwrap();
    assert_eq!((header.version.minor, read), (11, report));

    // The published app has this shape, so these bytes are what it reads.
    let mut wire = heapless::Vec::<u8, MAX_WIRE>::new();
    encode_message(&report, ProtocolVersion::new(0, 11), 7, &mut wire).unwrap();
    assert_eq!(wire[..], REPORT_0_1_5[..]);
}

#[test]
fn the_step_is_sent_only_between_peers_that_both_have_it() {
    let both = Capabilities::USAGE_SCREEN_V1.union(Capabilities::USAGE_STEP_V1);
    assert_eq!(negotiate(12, 12, both, both), (12, both));
    assert_eq!(
        negotiate(12, 11, both, both),
        (11, Capabilities::USAGE_SCREEN_V1)
    );
    assert_eq!(
        negotiate(12, 12, both, Capabilities::USAGE_SCREEN_V1),
        (12, Capabilities::USAGE_SCREEN_V1)
    );
}
