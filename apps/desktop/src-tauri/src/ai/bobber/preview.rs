//! One screen of the window's preview, as the picture a Bobber would draw from the data it is sent.

use serde::Deserialize;
use solmarin_protocol::bobber::{Agents, Alert, AlertKind, LocalTime, Usage};
use solmarin_usage_renderer::picture::{LinkState, Picture, Screen};

use super::displays::UsageHistory;
use super::{account_row, agent_row, agent_rows, display_name, Snapshot};
use crate::ai::clock::Now;
use crate::ai::model::SessionState;

/// The words beside Bobber's figure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewScreen {
    Level,
    Detail,
    All,
    Agents,
    Need,
    Done,
    Stopped,
    Next,
}

/// Rows on one page of the device's account and agent lists.
const PAGE: usize = 3;

/// What a connected Bobber would draw for `screen`. `account` is the one the window has chosen for
/// it. Where there is nothing to show, the picture is the device's own screen for that.
///
/// The device has no screen of its own for stopped work or for the next account to use: stopped
/// work is on its agent list, and the next account is shown as its sea.
pub fn picture(
    screen: PreviewScreen,
    account: Option<&str>,
    snapshot: &Snapshot,
    now: Now,
    local: Option<LocalTime>,
    local_at: impl Fn(u64) -> Option<LocalTime>,
) -> Picture {
    let chosen = account.and_then(|id| {
        snapshot
            .accounts
            .iter()
            .position(|reading| reading.id == id)
    });
    let mut picture = Picture {
        link: LinkState::Connected(1),
        has_usage: true,
        time: local,
        ..Picture::default()
    };
    match screen {
        PreviewScreen::Level | PreviewScreen::Detail => {
            picture.screen = if screen == PreviewScreen::Level {
                Screen::SeaA
            } else {
                Screen::Rings
            };
            one_account(&mut picture, account, chosen, snapshot, now, local_at);
        }
        PreviewScreen::Next if account.is_some() => {
            picture.screen = Screen::SeaA;
            one_account(&mut picture, account, chosen, snapshot, now, local_at);
        }
        PreviewScreen::Next | PreviewScreen::All => {
            picture.screen = Screen::AllAccounts;
            picture.usage = Usage {
                session: 1,
                ..Usage::default()
            };
            for (row, reading) in picture.usage.accounts.iter_mut().zip(&snapshot.accounts) {
                *row = account_row(reading, &snapshot.accounts, now.wall);
                picture.usage.count += 1;
            }
            let last = usize::from(picture.usage.count).saturating_sub(1);
            picture.page = chosen.unwrap_or(0).min(last) / PAGE;
        }
        PreviewScreen::Need | PreviewScreen::Done => match chosen {
            Some(index) => {
                picture.alert = Some(Alert {
                    session: 1,
                    id: 1,
                    kind: if screen == PreviewScreen::Need {
                        AlertKind::NeedsYou
                    } else {
                        AlertKind::Finished
                    },
                    name: display_name(&snapshot.accounts[index], &snapshot.accounts),
                });
            }
            None => agent_list(&mut picture, snapshot, now, None),
        },
        PreviewScreen::Agents => agent_list(&mut picture, snapshot, now, None),
        PreviewScreen::Stopped => {
            agent_list(&mut picture, snapshot, now, Some(SessionState::Failed));
        }
    }
    picture
}

/// The account's own screen. An account that is not there leaves the device waiting for readings.
fn one_account(
    picture: &mut Picture,
    account: Option<&str>,
    chosen: Option<usize>,
    snapshot: &Snapshot,
    now: Now,
    local_at: impl Fn(u64) -> Option<LocalTime>,
) {
    if account.is_some() && chosen.is_none() {
        picture.has_usage = false;
        return;
    }
    let index = chosen.unwrap_or(0);
    let Some(reading) = snapshot.accounts.get(index) else {
        return;
    };
    picture.usage.session = 1;
    picture.usage.count = 1;
    picture.usage.accounts[0] = account_row(reading, &snapshot.accounts, now.wall);
    // A history of its own: looking at a preview must not feed the device's forecast.
    let details = UsageHistory::default().details(1, 0, snapshot, now, local_at);
    picture.extras.detail = details.accounts.get(index).copied().unwrap_or_default();
}

/// The agent list, on the page with the first session in state `show`.
fn agent_list(picture: &mut Picture, snapshot: &Snapshot, now: Now, show: Option<SessionState>) {
    let rows = agent_rows(snapshot);
    let mut agents = Agents {
        session: 1,
        total: rows.len().min(usize::from(u16::MAX)) as u16,
        ..Agents::default()
    };
    for (row, &(agent, name)) in agents.agents.iter_mut().zip(&rows) {
        *row = agent_row(agent, name, 0, now.up);
        agents.count += 1;
    }
    picture.screen = Screen::Agents;
    picture.page = rows
        .iter()
        .take(usize::from(agents.count))
        .position(|(agent, _)| Some(agent.state) == show)
        .map_or(0, |at| at / PAGE);
    picture.agents = Some(agents);
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{BufReader, BufWriter};
    use std::path::PathBuf;

    use solmarin_model::desk::ClockTime;
    use solmarin_protocol::bobber::displays::{Forecast, Load, Media, MediaState, MediaText};
    use solmarin_protocol::bobber::AgentState;
    use solmarin_usage_renderer::picture::{Layer, Sign};

    use super::*;
    use crate::ai::bobber::{AgentKey, AgentReading, Reading};
    use crate::ai::model::{Provider, UsageWindow, WindowKind};
    use crate::ai::service::UsageDto;
    use crate::ipc::usage_screen::draw_rgba;

    const HOUR: u64 = 60 * 60_000;
    const NOW: Now = Now {
        up: 100 * HOUR,
        wall: 1_800_000_000_000,
    };

    fn local() -> LocalTime {
        LocalTime {
            time: ClockTime {
                hour: 10,
                minute: 15,
                second: 1,
            },
            month: 1,
            day: 4,
            weekday: 1,
        }
    }

    fn window(kind: WindowKind, used_percent: f64, resets_in: u64) -> UsageWindow {
        UsageWindow {
            kind,
            label: None,
            used_percent,
            resets_at: Some(NOW.wall + resets_in),
            window_minutes: None,
        }
    }

    fn reading(id: &str, name: &str, provider: Provider, windows: Vec<UsageWindow>) -> Reading {
        Reading {
            id: id.into(),
            name: name.into(),
            provider,
            enabled: true,
            usage: UsageDto {
                windows,
                read_at: Some(NOW.wall),
                ..UsageDto::default()
            },
        }
    }

    fn session(account: &str, state: SessionState, ago: u64) -> AgentReading {
        AgentReading {
            key: AgentKey {
                account: account.into(),
                session: format!("{account}-{ago}"),
            },
            state,
            since: NOW.up - ago,
            started_at: Some(NOW.up - ago - 12 * 60_000),
        }
    }

    /// The accounts and sessions of the example pictures.
    fn example() -> Snapshot {
        Snapshot {
            accounts: vec![
                reading(
                    "work",
                    "Work",
                    Provider::Claude,
                    vec![
                        window(WindowKind::Weekly, 38.0, 50 * HOUR),
                        window(WindowKind::FiveHour, 22.0, 3 * HOUR),
                    ],
                ),
                reading(
                    "home",
                    "Home",
                    Provider::Claude,
                    vec![window(WindowKind::FiveHour, 86.0, HOUR)],
                ),
                reading(
                    "codex",
                    "Solo",
                    Provider::Codex,
                    vec![window(WindowKind::Weekly, 9.0, 90 * HOUR)],
                ),
            ],
            sessions: vec![
                session("home", SessionState::NeedsYou, 3 * 60_000),
                session("codex", SessionState::Finished, 60_000),
                session("work", SessionState::Failed, 2 * 60_000),
            ],
            test: None,
        }
    }

    fn draw(screen: PreviewScreen, account: Option<&str>, snapshot: &Snapshot) -> Picture {
        picture(screen, account, snapshot, NOW, Some(local()), |_| {
            Some(local())
        })
    }

    #[test]
    fn a_one_account_screen_shows_the_chosen_account() {
        let snapshot = example();
        let level = draw(PreviewScreen::Level, Some("home"), &snapshot);
        assert_eq!(level.screen, Screen::SeaA);
        assert_eq!(level.usage.count, 1);
        assert_eq!(level.usage.accounts[0].name.text(), "Claude Home");
        assert_eq!(level.usage.accounts[0].headline.left(), Some(14));

        let both = draw(PreviewScreen::Detail, Some("work"), &snapshot);
        assert_eq!(both.screen, Screen::Rings);
        assert_eq!(both.usage.accounts[0].week.left(), Some(62));
        assert_eq!(both.usage.accounts[0].five_hours.left(), Some(78));
        assert_eq!(both.extras.detail.reset_weekday, Some(1));

        let next = draw(PreviewScreen::Next, Some("codex"), &snapshot);
        assert_eq!(next.screen, Screen::SeaA);
        assert_eq!(next.usage.accounts[0].name.text(), "Codex");
    }

    #[test]
    fn a_window_that_has_ended_has_no_number() {
        let mut snapshot = example();
        for window in &mut snapshot.accounts[0].usage.windows {
            window.resets_at = Some(NOW.wall - HOUR);
        }
        let level = draw(PreviewScreen::Level, Some("work"), &snapshot);
        assert_eq!(level.usage.accounts[0].headline.left(), None);
        assert_eq!(
            level.usage.accounts[0].week,
            solmarin_protocol::bobber::Limit::Passed
        );
    }

    #[test]
    fn nothing_to_show_draws_the_screen_the_device_has_for_that() {
        let none = Snapshot::default();
        let level = draw(PreviewScreen::Level, None, &none);
        assert!(level.has_usage);
        assert_eq!(level.usage.count, 0);

        let gone = draw(PreviewScreen::Level, Some("removed"), &example());
        assert!(!gone.has_usage);

        let next = draw(PreviewScreen::Next, None, &example());
        assert_eq!(next.screen, Screen::AllAccounts);

        let nobody = draw(PreviewScreen::Need, None, &none);
        assert_eq!(nobody.layer(), Layer::Display(Screen::Agents));
        assert_eq!(nobody.agents.map(|agents| agents.count), Some(0));
    }

    #[test]
    fn all_accounts_opens_on_the_page_of_the_chosen_one() {
        let mut snapshot = example();
        snapshot.accounts.push(reading(
            "more",
            "More",
            Provider::Codex,
            vec![window(WindowKind::Weekly, 50.0, HOUR)],
        ));
        let first = draw(PreviewScreen::All, None, &snapshot);
        assert_eq!((first.usage.count, first.page), (4, 0));
        assert_eq!(draw(PreviewScreen::All, Some("more"), &snapshot).page, 1);
    }

    #[test]
    fn needs_you_and_finished_are_the_device_alerts() {
        let snapshot = example();
        let need = draw(PreviewScreen::Need, Some("home"), &snapshot);
        let done = draw(PreviewScreen::Done, Some("codex"), &snapshot);
        let alert = |picture: Picture| picture.alert.map(|alert| (alert.kind, alert.name));
        assert_eq!(
            alert(need).map(|(kind, name)| (kind, name.text().to_owned())),
            Some((AlertKind::NeedsYou, "Claude Home".into()))
        );
        assert_eq!(alert(done).map(|(kind, _)| kind), Some(AlertKind::Finished));
    }

    #[test]
    fn agents_are_listed_as_the_device_is_sent_them() {
        let mut snapshot = example();
        let listed = draw(PreviewScreen::Agents, None, &snapshot)
            .agents
            .expect("agents");
        assert_eq!(listed.count, 3);
        assert_eq!(listed.agents[0].state, AgentState::NeedsYou);
        assert_eq!(listed.agents[1].state, AgentState::Failed);

        // Three waiting sessions push the stopped one to the second page.
        for ago in [4, 5] {
            snapshot
                .sessions
                .push(session("home", SessionState::NeedsYou, ago * 60_000));
        }
        assert_eq!(draw(PreviewScreen::Stopped, None, &snapshot).page, 1);
        assert_eq!(draw(PreviewScreen::Agents, None, &snapshot).page, 0);
    }

    // The browser mock cannot run the renderer, so it shows pictures drawn here. Their accounts and
    // sessions are the mock's own sample (`src/lib/ipc/mock-ai.ts`), so a picture names what the
    // window beside it names.

    const MOCK_IDS: [&str; 4] = ["a1", "a2", "a3", "a4"];

    fn mock() -> Snapshot {
        let account = |id, name, provider, five_hour, weekly| {
            reading(
                id,
                name,
                provider,
                vec![
                    window(WindowKind::FiveHour, five_hour, 2 * HOUR),
                    window(WindowKind::Weekly, weekly, 3 * 24 * HOUR),
                ],
            )
        };
        // Minutes since each began, as in the mock; the session waited or worked for the last of them.
        let began = |account, state, ago: u64, started: u64| AgentReading {
            started_at: Some(NOW.up - started * 60_000),
            ..session(account, state, ago * 60_000)
        };
        Snapshot {
            accounts: vec![
                account("a1", "Work", Provider::Claude, 29.0, 44.0),
                account("a2", "Home", Provider::Claude, 35.0, 80.0),
                account("a3", "Personal", Provider::Codex, 10.0, 95.0),
                account("a4", "Side", Provider::Codex, 40.0, 100.0),
            ],
            sessions: vec![
                began("a1", SessionState::NeedsYou, 3, 9),
                began("a3", SessionState::Working, 8, 8),
                began("a2", SessionState::Finished, 1, 13),
                began("a4", SessionState::Failed, 1, 2),
            ],
            test: None,
        }
    }

    /// Where an example goes, under `src/`, and what it shows.
    fn examples() -> Vec<(String, Picture)> {
        // Every weekly limit of the sample resets on Monday 10:15 (`local`), here as in the mock.
        let mock_of = |screen, account| draw(screen, account, &mock());
        let screen_file =
            |name: String, picture| (format!("lib/ipc/mock-screens/{name}.png"), picture);
        let mut all = vec![
            // For an account with no picture of its own: nothing to show, and no other one's name.
            screen_file("level".into(), mock_of(PreviewScreen::Level, Some("none"))),
            screen_file(
                "detail".into(),
                mock_of(PreviewScreen::Detail, Some("none")),
            ),
            screen_file("need".into(), mock_of(PreviewScreen::Agents, None)),
            screen_file("done".into(), mock_of(PreviewScreen::Agents, None)),
            screen_file("all".into(), mock_of(PreviewScreen::All, None)),
            screen_file("all-a4".into(), mock_of(PreviewScreen::All, Some("a4"))),
            screen_file("agents".into(), mock_of(PreviewScreen::Agents, None)),
            screen_file("stopped".into(), mock_of(PreviewScreen::Stopped, None)),
            screen_file("done-a2".into(), mock_of(PreviewScreen::Done, Some("a2"))),
        ];
        for id in MOCK_IDS {
            let mut waiting = mock();
            waiting.sessions = vec![session(id, SessionState::NeedsYou, 60_000)];
            all.extend([
                screen_file(
                    format!("level-{id}"),
                    mock_of(PreviewScreen::Level, Some(id)),
                ),
                screen_file(
                    format!("detail-{id}"),
                    mock_of(PreviewScreen::Detail, Some(id)),
                ),
                screen_file(
                    format!("need-{id}"),
                    draw(PreviewScreen::Need, Some(id), &waiting),
                ),
            ]);
        }

        // What the simulated device shows: like a real one, the first account of the list.
        let mut shown = mock_of(PreviewScreen::All, None);
        shown.extras = mock_of(PreviewScreen::Detail, Some("a1")).extras;
        shown.extras.detail.forecast = Forecast::Lasts;
        for (name, screen) in [
            ("living-sea-b", Screen::LivingSea),
            ("living-sea-a", Screen::SeaA),
            ("rings", Screen::Rings),
            ("fuel-dial", Screen::FuelDial),
            ("all-accounts", Screen::AllAccounts),
            ("will-it-last", Screen::Forecast),
            ("clock-with-usage", Screen::ClockWithUsage),
        ] {
            all.push(screen_file(
                format!("live-{name}"),
                Picture { screen, ..shown },
            ));
        }
        let demo =
            |name: &str, picture| (format!("features/usage-display/demo/{name}.png"), picture);
        let mut agents = mock_of(PreviewScreen::Agents, None);
        agents.screen = Screen::Agents;
        let mut focus = Picture {
            screen: Screen::Focus,
            ..shown
        };
        focus.extras.focus.seconds = 25 * 60;
        let mut load = Picture {
            screen: Screen::Load,
            ..shown
        };
        load.extras.load = Some(Load {
            session: 1,
            cpu: Some(41),
            memory: Some(68),
            high: false,
        });
        let mut music = Picture {
            screen: Screen::Music,
            ..shown
        };
        music.extras.music = Some(Media {
            session: 1,
            state: MediaState::Paused,
            title: MediaText::from_ascii("Harbour Lights"),
            artist: MediaText::from_ascii("Example Band"),
        });
        all.extend([
            demo("agents", agents),
            demo("focus", focus),
            demo("load", load),
            demo("music", music),
        ]);
        all
    }

    fn rgba(picture: &Picture) -> Vec<u8> {
        let mut bytes = Vec::new();
        draw_rgba(picture, 0, &mut bytes);
        bytes
    }

    fn example_file(path: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../src")
            .join(path)
    }

    fn write_png(path: PathBuf, bytes: &[u8]) {
        let file = File::create(path).expect("create");
        let mut encoder = png::Encoder::new(BufWriter::new(file), 240, 240);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(bytes))
            .expect("write");
    }

    /// The product picture: the device renderer's happy face on its round screen, moved to the
    /// middle, with nothing outside the circle.
    fn product_art() -> Vec<u8> {
        const DOWN: usize = 33;
        let drawn = rgba(&Picture {
            link: LinkState::Connected(1),
            sign: Some(Sign::Tickle),
            ..Picture::default()
        });
        let mut art = vec![0; drawn.len()];
        for (at, pixel) in art.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (at % 240, at / 240);
            let (dx, dy) = (2 * x as i32 - 239, 2 * y as i32 - 239);
            if dx * dx + dy * dy <= 238 * 238 {
                // The rows above the picture are the same plain colour as its corner.
                let from = y.checked_sub(DOWN).map_or(0, |row| (row * 240 + x) * 4);
                pixel.copy_from_slice(&drawn[from..from + 4]);
            }
        }
        art
    }

    /// Run after the device screens change:
    /// `cargo test -p solmarin-desktop write_example_pictures -- --ignored --nocapture`
    #[test]
    #[ignore = "writes files into the source tree"]
    fn write_example_pictures() {
        for (path, picture) in examples() {
            let started = std::time::Instant::now();
            let bytes = rgba(&picture);
            println!("{path}: drawn in {:?}", started.elapsed());
            write_png(example_file(&path), &bytes);
        }
        // Not compared below: a change to it counts as a change to the firmware's release inputs.
        write_png(
            example_file("../../../products/bobber/recognition.png"),
            &product_art(),
        );
    }

    #[test]
    fn example_pictures_are_the_ones_the_renderer_draws_now() {
        for (path, picture) in examples() {
            let file = File::open(example_file(&path)).expect("an example picture");
            let mut reader = png::Decoder::new(BufReader::new(file))
                .read_info()
                .expect("png");
            let mut pixels = vec![0; reader.output_buffer_size().expect("size")];
            reader.next_frame(&mut pixels).expect("frame");
            assert!(
                pixels == rgba(&picture),
                "{path} is old: run write_example_pictures"
            );
        }
    }
}
