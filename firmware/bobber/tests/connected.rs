use solmarin_bobber::app::{App, Layer, LinkState, Screen, Sign};
use solmarin_bobber::link::Event;
use solmarin_bobber::melody::Buzz;
use solmarin_protocol::bobber::displays::{Display, DisplaySettings, Hold, Preferences, Welcome};
use solmarin_protocol::bobber::{
    Account, ActionKind, Agent, AgentState, Agents, Alert, AlertKind, Limit, Name, Usage,
};
use solmarin_protocol::Message;

fn sample(app: &mut App, touched: bool, start: u64, end: u64) {
    for at in start..end {
        app.sample(touched, at);
    }
}

fn preferences(app: &mut App, session: u32, settings: DisplaySettings, now: u64) {
    app.receive(
        Event::Data(Message::BobberSettings(Preferences {
            session,
            settings,
            twelve_hour: true,
        })),
        now,
    );
}

#[test]
fn only_a_settled_tap_from_this_connection_is_reported() {
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, DisplaySettings::default(), 0);
    sample(&mut app, true, 1, 60);
    sample(&mut app, false, 60, 81);
    assert_eq!(app.settled_taps(), 0);
    sample(&mut app, false, 81, 600);
    assert_eq!(app.settled_taps(), 1);
    app.receive(Event::DisplaysConnected(2), 700);
    preferences(&mut app, 2, DisplaySettings::default(), 700);
    assert_eq!(app.settled_taps(), 0);
}

#[test]
fn changing_volume_sounds_once_and_initial_settings_are_silent() {
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    let mut settings = DisplaySettings {
        volume: 30,
        ..DisplaySettings::default()
    };
    preferences(&mut app, 1, settings, 1);
    assert_eq!(app.sample(false, 1), None);

    settings.volume = 60;
    preferences(&mut app, 1, settings, 10);
    assert!(matches!(app.sample(false, 10), Some(Buzz::Tone(_))));
    assert_eq!(app.buzzer_volume(), 60);
    assert_eq!(app.sample(false, 200), Some(Buzz::Low));
    assert_eq!(app.sample(false, 202), Some(Buzz::Silent));
    preferences(&mut app, 1, settings, 205);
    assert_eq!(app.sample(false, 205), None);

    settings.volume = 0;
    preferences(&mut app, 1, settings, 210);
    assert_eq!(app.sample(false, 210), None);
}

#[test]
fn focus_survives_host_exit_and_reconnect_and_only_requests_interrupt_it() {
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    let mut settings = DisplaySettings::default();
    settings.order.swap(0, Display::Focus as usize);
    preferences(&mut app, 1, settings, 0);
    assert_eq!(app.picture(0).screen, Screen::Focus);
    for at in [1, 151] {
        sample(&mut app, true, at, at + 60);
        sample(&mut app, false, at + 60, at + 149);
    }
    sample(&mut app, false, 300, 600);
    assert!(app.picture(600).extras.focus.running);
    for (at, kind) in [
        (700, AlertKind::Finished),
        (800, AlertKind::UsageLow),
        (900, AlertKind::LimitReset),
        (1_000, AlertKind::NeedsYou),
    ] {
        app.receive(
            Event::Data(Message::BobberAlert(Alert {
                session: 1,
                id: at as u32,
                kind,
                name: Name::from_text("Claude"),
            })),
            at,
        );
        assert_eq!(app.picture(at).alert.is_some(), kind == AlertKind::NeedsYou);
    }
    app.receive(Event::State(LinkState::Closed), 2_000);
    assert!(app.picture(5_000).extras.focus.running);
    app.receive(Event::DisplaysConnected(2), 6_000);
    preferences(&mut app, 2, settings, 6_000);
    assert!(app.picture(10_000).extras.focus.seconds <= 1_491);
    app.sample(false, 1_501_000);
    assert_eq!(app.picture(1_501_000).sign, Some(Sign::FocusDone));
}

#[test]
fn settings_arrive_before_alerts_and_manual_mode_blocks_welcome() {
    let mut app = App::new();
    let alert = Message::BobberAlert(Alert {
        session: 1,
        id: 7,
        kind: AlertKind::NeedsYou,
        name: Name::from_text("Claude"),
    });
    app.receive(Event::DisplaysConnected(1), 0);
    app.receive(Event::Data(alert), 10);
    assert!(app.picture(10).alert.is_none());
    assert!(app.action(10).is_none());
    let settings = DisplaySettings {
        by_itself: false,
        volume: 0,
        brightness: 1,
        ..DisplaySettings::default()
    };
    preferences(&mut app, 1, settings, 30);
    app.receive(
        Event::Data(Message::BobberWelcome(Welcome {
            session: 1,
            id: 1,
            finished: 2,
            needs_you: 1,
            minutes: 10,
        })),
        40,
    );
    assert!(app.picture(40).extras.welcome.is_none());
    app.receive(
        Event::Data(Message::BobberAlert(Alert {
            session: 1,
            id: 6,
            kind: AlertKind::UsageLow,
            name: Name::from_text("Claude"),
        })),
        45,
    );
    assert!(app.picture(45).alert.is_none());
    assert_eq!(app.action(45).unwrap().kind, ActionKind::Seen(6));
    app.receive(Event::Data(alert), 50);
    assert!(app.picture(50).alert.is_some());
    assert!(app.sample(false, 51).is_none());
    assert_eq!(app.brightness(), 1);
}

#[test]
fn a_disconnected_bobber_has_no_numbers_and_returns_to_setup_on_a_new_session() {
    let mut app = App::new();
    assert_eq!(app.picture(0).link, LinkState::Waiting);
    app.receive(Event::State(LinkState::Connected(42)), 1);
    assert_eq!(app.picture(1).usage.count, 0);
    let mut usage = Usage {
        session: 42,
        count: 1,
        ..Usage::default()
    };
    usage.accounts[0] = Account {
        name: Name::from_text("Claude"),
        week: Limit::Fresh {
            left: 34,
            valid_ms: 500,
        },
        ..Account::default()
    };
    app.receive(Event::Data(Message::BobberUsage(usage)), 2);
    assert_eq!(app.picture(501).usage.accounts[0].week.left(), Some(34));
    assert_eq!(app.picture(502).usage.accounts[0].week, Limit::Passed);
    app.receive(Event::State(LinkState::Closed), 600);
    assert_eq!(app.picture(600).usage.count, 0);
    app.receive(Event::State(LinkState::Connected(43)), 601);
    assert_eq!(app.picture(601).screen, Screen::LivingSea);
    assert_eq!(app.picture(601).usage.count, 0);
}

#[test]
fn a_triple_tap_on_needs_you_never_requests_an_open_and_hold_requests_later() {
    let mut app = App::new();
    app.receive(Event::State(LinkState::Connected(42)), 0);
    app.receive(
        Event::Data(Message::BobberAlert(Alert {
            session: 42,
            id: 7,
            kind: AlertKind::NeedsYou,
            name: Name::from_text("Claude"),
        })),
        0,
    );
    assert_eq!(app.action(0).unwrap().kind, ActionKind::Seen(7));

    for (at, end) in [(100, 150), (250, 300), (400, 450)] {
        sample(&mut app, false, at - 50, at);
        sample(&mut app, true, at, end);
        sample(&mut app, false, end, end + 30);
    }
    assert_eq!(app.picture(480).sign, Some(Sign::Tickle));
    sample(&mut app, false, 480, 1000);
    assert!(app.action(1000).is_none());

    // Solmarin repeats a waiting request every second.
    alert(&mut app, 42, 7, AlertKind::NeedsYou, 2_000);
    assert_eq!(app.action(2_000).unwrap().kind, ActionKind::Seen(7));
    sample(&mut app, false, 1000, 2_400);
    assert_eq!(app.picture(2_400).sign, None);
    sample(&mut app, true, 2_400, 3_401);
    assert_eq!(app.action(3_401).unwrap().kind, ActionKind::Later(7));
}

#[test]
fn a_tap_still_goes_to_the_next_display_when_the_account_list_spans_pages() {
    let mut app = App::new();
    app.receive(Event::State(LinkState::Connected(42)), 0);
    app.receive(
        Event::Data(Message::BobberUsage(Usage {
            session: 42,
            count: 6,
            ..Usage::default()
        })),
        0,
    );
    sample(&mut app, true, 1, 71);
    sample(&mut app, false, 71, 450);
    assert_eq!(app.picture(450).screen, Screen::AllAccounts);
    sample(&mut app, true, 450, 520);
    sample(&mut app, false, 520, 562);
    assert_eq!(app.picture(562).screen, Screen::AllAccounts);
    sample(&mut app, false, 562, 771);
    assert_eq!(app.picture(771).screen, Screen::Clock);
}

#[test]
fn agents_double_tap_uses_the_request_seen_on_the_first_tap() {
    let mut app = App::new();
    app.receive(Event::State(LinkState::Connected(42)), 0);
    for start in [1, 450, 900] {
        sample(&mut app, true, start, start + 60);
        sample(&mut app, false, start + 60, start + 440);
    }
    assert_eq!(app.picture(1340).screen, Screen::Agents);
    let mut rows = Agents {
        session: 42,
        count: 1,
        total: 1,
        ..Agents::default()
    };
    rows.agents[0] = Agent {
        name: Name::from_text("Claude"),
        id: 11,
        state: AgentState::NeedsYou,
        minutes: 0,
    };
    app.receive(Event::Data(Message::BobberAgents(rows)), 1340);
    sample(&mut app, true, 1340, 1400);
    sample(&mut app, false, 1400, 1450);
    rows.agents[0].id = 12;
    app.receive(Event::Data(Message::BobberAgents(rows)), 1450);
    sample(&mut app, true, 1450, 1510);
    sample(&mut app, false, 1510, 1950);
    assert_eq!(app.action(1950).unwrap().kind, ActionKind::OpenAgent(11));
}

#[test]
fn only_the_1200_baud_touch_with_dtr_dropped_requests_bootloader() {
    use solmarin_bobber::link::requests_bootloader;

    assert!(requests_bootloader(1200, false));
    assert!(!requests_bootloader(1200, true));
    assert!(!requests_bootloader(115_200, false));
    assert!(!requests_bootloader(9600, false));
}

#[test]
fn touch_nudges_before_the_lift_and_only_a_settled_single_tap_slides() {
    use solmarin_bobber::app::TouchMotion;
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, DisplaySettings::default(), 0);
    for now in 1..450 {
        app.sample(now < 61, now);
        let picture = app.picture(now);
        if now < 311 {
            assert_eq!(picture.screen, Screen::LivingSea, "{now}");
        } else {
            assert_eq!(picture.screen, Screen::Clock, "{now}");
        }
        if (21..311).contains(&now) {
            assert_eq!(picture.motion, TouchMotion::Nudge, "{now}");
        }
    }
    assert_eq!(app.picture(450).motion, TouchMotion::Still);
}

#[test]
fn several_quick_taps_and_a_hold_never_draw_the_next_display() {
    use solmarin_bobber::app::TouchMotion;
    for burst in [2, 3] {
        let mut app = App::new();
        app.receive(Event::DisplaysConnected(1), 0);
        preferences(&mut app, 1, DisplaySettings::default(), 0);
        for now in 0..900 {
            app.sample((now / 140) < burst && now % 140 < 60, now);
            assert_eq!(app.picture(now).screen, Screen::LivingSea, "{burst}, {now}");
        }
        assert_eq!(app.picture(900).motion, TouchMotion::Still);
        assert_eq!(app.picture(900).sign == Some(Sign::Tickle), burst == 3);
    }
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, DisplaySettings::default(), 0);
    for now in 0..1100 {
        app.sample(true, now);
        assert_eq!(app.picture(now).screen, Screen::LivingSea, "{now}");
        if now == 300 {
            assert_eq!(app.picture(now).motion, TouchMotion::Still);
            assert_eq!(app.picture(now).sign, None);
        }
    }
    assert_eq!(app.picture(1100).motion, TouchMotion::Still);
    assert_eq!(app.picture(1100).sign, Some(Sign::Quiet));
}

#[test]
fn another_touch_ends_the_slide_and_still_counts() {
    use solmarin_bobber::app::TouchMotion;
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, DisplaySettings::default(), 0);
    for now in 0..700 {
        app.sample(now < 60 || (320..380).contains(&now), now);
        let picture = app.picture(now);
        if (340..380).contains(&now) {
            assert_eq!(picture.motion, TouchMotion::Nudge);
            assert_eq!(picture.screen, Screen::Clock);
        }
    }
    assert_eq!(app.picture(700).screen, Screen::Agents);
}

fn alert(app: &mut App, session: u32, id: u32, kind: AlertKind, now: u64) {
    app.receive(
        Event::Data(Message::BobberAlert(Alert {
            session,
            id,
            kind,
            name: Name::from_text("Claude"),
        })),
        now,
    );
}

/// A connected board with the given hold choice.
fn holding(hold: Hold) -> App {
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, with_hold(hold), 0);
    app
}

fn with_hold(hold: Hold) -> DisplaySettings {
    DisplaySettings {
        hold,
        ..DisplaySettings::default()
    }
}

/// Nothing was asked of the PC and no quiet mode or result was shown.
fn assert_nothing_done(app: &mut App, now: u64, what: &str) {
    assert_eq!(app.action(now), None, "{what}");
    assert_eq!(app.control(now), None, "{what}");
    assert_eq!(app.picture(now).sign, None, "{what}");
}

const HOLDS: [Hold; 3] = [Hold::Quiet, Hold::Microphone, Hold::Lock];

#[test]
fn a_hold_to_say_later_does_nothing_else_when_the_request_is_resolved_meanwhile() {
    for hold in HOLDS {
        let mut app = holding(hold);
        alert(&mut app, 1, 7, AlertKind::NeedsYou, 10);
        assert_eq!(app.action(10).unwrap().kind, ActionKind::Seen(7));
        sample(&mut app, true, 100, 600);
        alert(&mut app, 1, 7, AlertKind::Cleared, 600);
        sample(&mut app, true, 600, 1_300);
        assert_nothing_done(&mut app, 1_300, &format!("{hold:?}"));
    }
}

#[test]
fn a_request_that_arrives_during_a_hold_is_not_put_off() {
    for hold in HOLDS {
        let mut app = holding(hold);
        sample(&mut app, true, 100, 600);
        alert(&mut app, 1, 7, AlertKind::NeedsYou, 600);
        assert_eq!(app.action(600).unwrap().kind, ActionKind::Seen(7));
        sample(&mut app, true, 600, 1_300);
        assert_nothing_done(&mut app, 1_300, &format!("{hold:?}"));
        assert_eq!(app.picture(1_300).alert.map(|a| a.id), Some(7));
    }
}

#[test]
fn a_hold_does_nothing_after_a_new_session_or_a_new_hold_choice() {
    let mut app = holding(Hold::Lock);
    sample(&mut app, true, 100, 600);
    app.receive(Event::DisplaysConnected(2), 600);
    preferences(&mut app, 2, with_hold(Hold::Lock), 600);
    sample(&mut app, true, 600, 1_300);
    assert_nothing_done(&mut app, 1_300, "another session");

    let mut app = holding(Hold::Quiet);
    sample(&mut app, true, 100, 600);
    preferences(&mut app, 1, with_hold(Hold::Lock), 600);
    sample(&mut app, true, 600, 1_300);
    assert_nothing_done(&mut app, 1_300, "another choice");
    // The next hold is for what is there now.
    sample(&mut app, false, 1_300, 1_400);
    sample(&mut app, true, 1_400, 2_500);
    assert!(app.control(2_500).is_some());
}

/// A connected board whose first display is `first`.
fn showing(first: Display) -> App {
    let mut settings = DisplaySettings::default();
    settings.order.swap(0, first as usize);
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, settings, 0);
    app
}

/// Short taps that start `gap` apart, then time for the last of them to settle.
fn taps(app: &mut App, count: u64, gap: u64, start: u64) -> u64 {
    for tap in 0..count {
        let at = start + tap * gap;
        sample(app, true, at, at + 60);
        sample(app, false, at + 60, at + gap);
    }
    let end = start + count * gap + 400;
    sample(app, false, start + count * gap, end);
    end
}

/// Three quick taps: Bobber laughs for 1.8 seconds, over whatever was there.
fn tickle(app: &mut App, start: u64) -> u64 {
    let end = taps(app, 3, 150, start);
    assert_eq!(app.picture(end).sign, Some(Sign::Tickle));
    end
}

#[test]
fn a_double_tap_on_a_covered_display_does_nothing_to_it() {
    let mut app = showing(Display::Music);
    let laughing = tickle(&mut app, 100);
    let end = taps(&mut app, 2, 150, laughing);
    assert_eq!(app.control(end), None, "music is under the laugh");
    assert_eq!(app.picture(end).screen, Screen::Music);
}

#[test]
fn a_tap_on_a_sign_closes_it_and_leaves_the_display_under_it() {
    let mut app = showing(Display::Music);
    let laughing = tickle(&mut app, 100);
    let end = taps(&mut app, 1, 150, laughing);
    assert_eq!(app.picture(end).sign, None);
    assert_eq!(app.picture(end).screen, Screen::Music);
    let end = taps(&mut app, 1, 150, end);
    assert_eq!(app.picture(end).screen, Screen::Clock);
}

#[test]
fn a_tap_on_the_laugh_does_not_open_the_request_behind_it() {
    let mut app = showing(Display::Music);
    alert(&mut app, 1, 7, AlertKind::NeedsYou, 10);
    assert_eq!(app.action(10).unwrap().kind, ActionKind::Seen(7));
    let laughing = tickle(&mut app, 100);
    let end = taps(&mut app, 1, 150, laughing);
    assert_eq!(app.action(end), None);
    assert_eq!(app.picture(end).alert.map(|a| a.id), Some(7), "now visible");
}

#[test]
fn a_double_tap_needs_both_fingers_to_come_down_on_the_same_thing() {
    let settings = DisplaySettings {
        order: [
            Display::Focus,
            Display::Music,
            Display::Usage,
            Display::Clock,
            Display::Agents,
            Display::Load,
        ],
        ..DisplaySettings::default()
    };
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, settings, 0);
    // Start the timer (it runs from 560, when the double tap settles) and move to Music.
    let started = taps(&mut app, 2, 150, 100);
    assert!(app.picture(started).extras.focus.running);
    let music = taps(&mut app, 1, 150, started);
    assert_eq!(app.picture(music).screen, Screen::Music);
    // The timer ends between the two taps, and "Focus complete" covers the song.
    let ends = 560 + 25 * 60_000;
    sample(&mut app, false, ends - 200, ends - 100);
    sample(&mut app, true, ends - 100, ends - 40);
    sample(&mut app, false, ends - 40, ends + 10);
    assert_eq!(app.picture(ends + 10).sign, Some(Sign::FocusDone));
    sample(&mut app, true, ends + 10, ends + 70);
    sample(&mut app, false, ends + 70, ends + 500);
    assert_eq!(app.control(ends + 500), None);
    assert_eq!(app.picture(ends + 500).screen, Screen::Music);
}

#[test]
fn a_double_tap_changes_a_view_only_once_a_third_tap_is_ruled_out() {
    type View = fn(&mut App, u64) -> usize;
    let account: View = |app, now| app.picture(now).account;
    let date: View = |app, now| usize::from(app.picture(now).show_date);
    let memory: View = |app, now| usize::from(app.picture(now).extras.memory);
    for (display, view) in [
        (Display::Usage, account),
        (Display::Clock, date),
        (Display::Load, memory),
    ] {
        for count in [3, 2] {
            let mut app = showing(display);
            app.receive(
                Event::Data(Message::BobberUsage(Usage {
                    session: 1,
                    count: 2,
                    ..Usage::default()
                })),
                0,
            );
            // The second lift is at 310: nothing may change before 250 ms after it.
            let mut changed_at = None;
            for now in 100..900 {
                let touched = (now - 100) / 150 < count && (now - 100) % 150 < 60;
                app.sample(touched, now);
                if view(&mut app, now) != 0 {
                    changed_at.get_or_insert(now);
                }
            }
            assert_eq!(
                changed_at,
                (count == 2).then_some(560),
                "{display:?}, {count} taps"
            );
        }
    }
}

/// What is on the screen is what a double tap is for.
fn assert_focus_answers_a_double_tap(app: &mut App, now: u64, what: &str) -> u64 {
    // Longer than the minute after which the board goes home by itself.
    let now = now + 90_000;
    app.sample(false, now);
    let picture = app.picture(now);
    assert_eq!(picture.layer(), Layer::Display(Screen::Focus), "{what}");
    assert_eq!(picture.screen, Screen::Focus, "{what}");
    let running = picture.extras.focus.running;
    let end = taps(app, 2, 150, now);
    assert_eq!(app.picture(end).extras.focus.running, !running, "{what}");
    end
}

#[test]
fn a_focus_timer_on_the_screen_answers_a_double_tap_without_the_link_and_after_it() {
    for timer in ["running", "paused", "finished"] {
        // Focus is not the first display, so going home would leave it.
        let mut app = showing(Display::Usage);
        let mut now = 100;
        while app.picture(now).screen != Screen::Focus {
            now = taps(&mut app, 1, 150, now);
        }
        now = taps(&mut app, 2, 150, now);
        assert!(app.picture(now).extras.focus.running);
        if timer == "paused" {
            now = taps(&mut app, 2, 150, now);
        }
        if timer == "finished" {
            // The end, then time for "Focus complete" to pass.
            now += 25 * 60_000;
            app.sample(false, now);
            now += 5_000;
            app.sample(false, now);
            assert_eq!(app.picture(now).extras.focus.seconds, 0);
        }
        app.receive(Event::State(LinkState::Closed), now);
        now = assert_focus_answers_a_double_tap(&mut app, now, timer);
        now = assert_focus_answers_a_double_tap(&mut app, now, timer);
        now = assert_focus_answers_a_double_tap(&mut app, now, timer);

        // The link comes back with the timer on the screen.
        app.receive(Event::DisplaysConnected(2), now);
        preferences(&mut app, 2, DisplaySettings::default(), now);
        assert_eq!(app.picture(now).layer(), Layer::Display(Screen::Focus));
        let running = app.picture(now).extras.focus.running;
        now = taps(&mut app, 2, 150, now);
        assert_eq!(app.picture(now).extras.focus.running, !running, "{timer}");
        // With the link, a timer that does not run is left for the first display after a minute.
        now += 90_000;
        app.sample(false, now);
        let picture = app.picture(now);
        assert_eq!(picture.layer(), Layer::Display(picture.screen), "{timer}");
        assert_eq!(
            picture.screen == Screen::Focus,
            picture.extras.focus.running,
            "{timer}"
        );
    }
}

#[test]
fn holding_focus_resets_a_running_or_paused_timer_online_and_offline() {
    for (paused, offline) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut app = showing(Display::Focus);
        let mut now = taps(&mut app, 2, 150, 100);
        if paused {
            now = taps(&mut app, 2, 150, now + 2_000);
        }
        if offline {
            app.receive(Event::State(LinkState::Closed), now);
        }
        now += 2_000;
        sample(&mut app, true, now, now + 1_100);
        now += 1_100;
        let picture = app.picture(now);
        assert_eq!(picture.extras.focus.seconds, 25 * 60);
        assert!(!picture.extras.focus.running);
        assert!(!picture.extras.focus.started);
        assert_eq!(picture.layer(), Layer::Sign(Sign::FocusReset));
        assert_eq!(app.control(now), None);
    }
}

#[test]
fn a_control_request_is_sent_once_and_given_up_after_three_seconds() {
    let mut app = holding(Hold::Microphone);
    sample(&mut app, true, 100, 1_101);
    assert!(app.control(1_101).is_some());
    // The PC counts a request's time from when it gets it: a later copy could be acted on
    // after this board has said "not confirmed".
    for now in 1_102..4_100 {
        assert_eq!(app.control(now), None, "{now}");
    }
    app.sample(false, 4_100);
    assert_eq!(app.picture(4_100).sign, Some(Sign::NotConfirmed));
}

#[test]
fn usage_stays_on_screen_between_the_apps_rarer_sends() {
    let mut app = App::new();
    app.receive(Event::DisplaysConnected(1), 0);
    preferences(&mut app, 1, DisplaySettings::default(), 0);
    let limit = Limit::Fresh {
        left: 62,
        valid_ms: u16::MAX,
    };
    let mut usage = Usage {
        session: 1,
        count: 1,
        ..Usage::default()
    };
    usage.accounts[0] = Account {
        name: Name::from_text("Claude"),
        week: limit,
        five_hours: limit,
        headline: limit,
    };
    app.receive(Event::Data(Message::BobberUsage(usage)), 0);
    // The app sends unchanged usage again after 30 seconds.
    assert!(app.picture(45_000).has_usage);
    assert!(!app.picture(61_000).has_usage);
}
