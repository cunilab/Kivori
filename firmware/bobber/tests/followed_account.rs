use solmarin_bobber::account::followed;
use solmarin_bobber::app::{App, Screen};
use solmarin_bobber::link::Event;
use solmarin_protocol::bobber::displays::{
    DisplaySettings, Forecast, LimitKind, Preferences, UsageDetail, UsageDetails, UsageFace,
};
use solmarin_protocol::bobber::{Account, LastLimit, Limit, Name, Usage};
use solmarin_protocol::Message;

fn limit(text: &str) -> Limit {
    let number = |text: &str| text.parse::<u8>().unwrap();
    let valid_ms = 60_000;
    match text.split(' ').collect::<Vec<_>>()[..] {
        ["unlimited"] => Limit::NoLimit { tokens: 7 },
        ["unknown" | "off"] => Limit::Unknown,
        ["unavailable"] => Limit::Unavailable {
            last: None,
            tokens: None,
        },
        ["unavailable", left] => Limit::Unavailable {
            last: Some(LastLimit {
                left: number(left),
                valid_ms,
                stale: false,
            }),
            tokens: None,
        },
        [left] => Limit::Fresh {
            left: number(left),
            valid_ms,
        },
        [left, "old"] => Limit::Stale {
            left: number(left),
            valid_ms,
        },
        _ => panic!("unknown account: {text}"),
    }
}

#[test]
fn the_shared_cases_pick_the_account() {
    let mut cases = 0;
    for line in include_str!("followed-account.txt").lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('|').map(str::trim).collect();
        let accounts: Vec<_> = fields[1]
            .split(", ")
            .map(|text| Account {
                headline: limit(text),
                ..Account::default()
            })
            .collect();
        let shown = fields[2].parse::<usize>().unwrap();
        assert_eq!(followed(&accounts) + 1, shown, "{}", fields[0]);
        cases += 1;
    }
    assert!(cases > 10);
}

fn usage(accounts: &[(&str, u8)]) -> Usage {
    let mut usage = Usage {
        session: 1,
        count: accounts.len() as u8,
        ..Usage::default()
    };
    for (slot, &(name, left)) in usage.accounts.iter_mut().zip(accounts) {
        slot.name = Name::from_text(name);
        slot.headline = Limit::Fresh {
            left,
            valid_ms: 60_000,
        };
    }
    usage
}

fn receive(app: &mut App, accounts: &[(&str, u8)], now: u64) {
    app.receive(Event::Data(Message::BobberUsage(usage(accounts))), now);
}

/// The name on the screen.
fn shown(app: &App, now: u64) -> String {
    let picture = app.picture(now);
    picture.usage.accounts[picture.account]
        .name
        .text()
        .to_owned()
}

/// Two taps on the usage display; returns the time once they have settled.
fn double_tap(app: &mut App, start: u64) -> u64 {
    for at in start..start + 900 {
        let since = at - start;
        app.sample((100..310).contains(&since) && (since - 100) % 150 < 60, at);
    }
    start + 900
}

fn connected() -> App {
    let mut app = App::new();
    app.receive(
        Event::State(solmarin_bobber::app::LinkState::Connected(1)),
        0,
    );
    assert_eq!(app.picture(0).screen, Screen::LivingSea);
    app
}

#[test]
fn the_screen_follows_the_account_closest_to_running_out() {
    let mut app = connected();
    receive(&mut app, &[("Claude", 60), ("Codex", 20)], 0);
    assert_eq!(shown(&app, 0), "Codex");
    receive(&mut app, &[("Claude", 10), ("Codex", 20)], 10);
    assert_eq!(shown(&app, 10), "Claude");
    receive(&mut app, &[("Codex", 20), ("Claude", 10)], 20);
    assert_eq!(shown(&app, 20), "Claude");
}

#[test]
fn a_reading_that_runs_out_of_time_is_no_longer_followed() {
    let mut app = connected();
    let mut list = usage(&[("Claude", 60), ("Codex", 20)]);
    list.accounts[1].headline = Limit::Fresh {
        left: 20,
        valid_ms: 100,
    };
    app.receive(Event::Data(Message::BobberUsage(list)), 0);
    assert_eq!(shown(&app, 99), "Codex");
    assert_eq!(shown(&app, 100), "Claude");
}

#[test]
fn the_detail_screen_uses_the_followed_accounts_details() {
    let mut app = connected();
    app.receive(
        Event::Data(Message::BobberSettings(Preferences {
            session: 1,
            settings: DisplaySettings {
                usage_face: UsageFace::WillItLast,
                ..DisplaySettings::default()
            },
            twelve_hour: false,
        })),
        0,
    );
    let first = UsageDetail {
        headline: LimitKind::Week,
        forecast: Forecast::Lasts,
        ..UsageDetail::default()
    };
    let second = UsageDetail {
        headline: LimitKind::FiveHours,
        reset_minute: Some(120),
        forecast: Forecast::MayRunOut(45),
        ..UsageDetail::default()
    };
    for (seq, claude_left, name, expected) in [(1, 60, "Codex", second), (2, 10, "Claude", first)] {
        let now = u64::from(seq);
        app.receive(
            Event::Usage(usage(&[("Claude", claude_left), ("Codex", 20)]), seq),
            now,
        );
        let mut details = UsageDetails {
            session: 1,
            usage_seq: seq,
            ..UsageDetails::default()
        };
        details.accounts[..2].copy_from_slice(&[first, second]);
        app.receive(Event::Data(Message::BobberUsageDetails(details)), now);
        let picture = app.picture(now);
        assert_eq!(picture.screen, Screen::Forecast);
        assert_eq!(shown(&app, now), name);
        assert_eq!(picture.extras.detail, expected);
    }
}

#[test]
fn a_picked_account_stays_when_a_new_account_changes_its_name() {
    let mut app = connected();
    receive(&mut app, &[("Claude", 60), ("Codex", 20)], 0);
    let now = double_tap(&mut app, 10);
    assert_eq!(shown(&app, now), "Claude");

    receive(
        &mut app,
        &[("Claude Work", 60), ("Codex", 20), ("Claude Home", 5)],
        now,
    );
    assert_eq!(shown(&app, now), "Claude Work");

    // Removing the picked account leaves the screen following, even though another Claude stays.
    receive(&mut app, &[("Codex", 20), ("Claude", 5)], now);
    assert_eq!(shown(&app, now), "Claude");
    receive(&mut app, &[("Codex", 1), ("Claude", 5)], now);
    assert_eq!(shown(&app, now), "Codex");
}

#[test]
fn a_double_tap_with_one_account_leaves_lowest_first_on() {
    let mut app = connected();
    receive(&mut app, &[("Claude", 60)], 0);
    let now = double_tap(&mut app, 10);
    assert_eq!(shown(&app, now), "Claude");

    receive(&mut app, &[("Claude", 60), ("Codex", 20)], now);
    assert_eq!(shown(&app, now), "Codex");
}

#[test]
fn removing_an_earlier_account_can_move_a_pick_between_identical_short_names() {
    let mut app = connected();
    let list = [
        ("Codex", 60),
        ("Copilot Work", 5),
        ("Copilot Copilot 2", 20),
        ("Copilot Copilot 3", 90),
    ];
    receive(&mut app, &list, 0);
    let now = double_tap(&mut app, 10);
    let before = app.picture(now);
    assert_eq!(shown(&app, now), "Copilot Copilot~");
    assert_eq!(before.account, 2);
    assert_eq!(
        before.usage.accounts[before.account]
            .headline
            .last()
            .unwrap()
            .left,
        20
    );

    receive(&mut app, &list[1..], now);
    let after = app.picture(now);
    assert_eq!(shown(&app, now), "Copilot Copilot~");
    assert_eq!(after.account, 2);
    assert_eq!(
        after.usage.accounts[after.account]
            .headline
            .last()
            .unwrap()
            .left,
        90
    );
}

#[test]
fn a_picked_account_stays_when_numbers_and_order_change() {
    let mut app = connected();
    let first = [("Claude", 60), ("Codex", 20), ("OpenCode", 90)];
    receive(&mut app, &first, 0);
    // From the followed one, Codex, to the next.
    let now = double_tap(&mut app, 10);
    receive(&mut app, &first, now);
    assert_eq!(shown(&app, now), "OpenCode");

    receive(
        &mut app,
        &[("Claude", 1), ("Codex", 2), ("OpenCode", 99)],
        now,
    );
    assert_eq!(shown(&app, now), "OpenCode");
    receive(
        &mut app,
        &[("OpenCode", 99), ("Claude", 1), ("Codex", 2)],
        now,
    );
    assert_eq!(shown(&app, now), "OpenCode");
    receive(
        &mut app,
        &[("Claude", 1), ("Copilot", 5), ("Codex", 2), ("OpenCode", 9)],
        now,
    );
    assert_eq!(shown(&app, now), "OpenCode");
    // Renamed where it is.
    receive(
        &mut app,
        &[("Claude", 1), ("Copilot", 5), ("Codex", 2), ("Work", 9)],
        now,
    );
    assert_eq!(shown(&app, now), "Work");
}

#[test]
fn a_pick_ends_when_the_account_is_gone_or_the_link_starts_again() {
    let list = [("Claude", 60), ("Codex", 20), ("OpenCode", 90)];
    for end in ["the account is gone", "a new link"] {
        let mut app = connected();
        receive(&mut app, &list, 0);
        let now = double_tap(&mut app, 10);
        receive(&mut app, &list, now);
        assert_eq!(shown(&app, now), "OpenCode", "{end}");
        if end == "a new link" {
            app.receive(
                Event::State(solmarin_bobber::app::LinkState::Connected(2)),
                now,
            );
            receive(&mut app, &list, now);
        } else {
            receive(&mut app, &list[..2], now);
        }
        assert_eq!(shown(&app, now), "Codex", "{end}");
    }
}
