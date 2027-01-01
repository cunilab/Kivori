#![cfg(feature = "usage-display")]

use kivori_model::{Capabilities, ProtocolVersion};
use kivori_protocol::buoy::displays::{Forecast, UsageDetail, UsageFace};
use kivori_protocol::buoy::screen::{Face, Motion, Report, Surface};
use kivori_protocol::buoy::{Account, Limit, Name, Usage, ACCOUNTS};
use kivori_protocol::{decode_message, encode_message, negotiate, Message, MAX_FRAME, MAX_WIRE};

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
        surface: Surface::Usage {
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
