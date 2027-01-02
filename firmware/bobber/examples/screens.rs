//! Renders every picture to PNG files with the same drawing code as the board:
//! `cargo run --example screens --target <this PC's target> -- <folder>`.
//!
//! Outside the round screen is painted grey, so anything the panel would cut off shows.

use solmarin_bobber::app::{Focus, LinkState, Picture, Screen, Sign, TouchMotion};
use solmarin_bobber::brightness::Brightness;
use solmarin_bobber::canvas::{Canvas, PIXELS};
use solmarin_bobber::screens::{draw, draw_cached};
use solmarin_model::desk::ClockTime;
use solmarin_protocol::bobber::displays::{
    AgentHost, ControlStatus, Forecast, LimitKind, Load, Media, MediaState, MediaText, UsageDetail,
    Welcome,
};
use solmarin_protocol::bobber::{
    Account, Agent, AgentState, Agents, Alert, AlertKind, Limit, LocalTime, Name, ResultKind, Usage,
};
use solmarin_usage_renderer::sea_text::{SeaText, STORAGE_PIXELS};
use std::path::Path;

const SIDE: usize = 240;
const COLUMNS: usize = 4;
const MARGIN: usize = 8;
const OUTSIDE: [u8; 3] = [0x77, 0x77, 0x7F];

/// One picture as RGB bytes, with the outside of the circle painted over.
fn render(picture: Picture, time_ms: u64) -> Vec<u8> {
    render_at_brightness(picture, time_ms, 5)
}

fn render_at_brightness(picture: Picture, time_ms: u64, step: u8) -> Vec<u8> {
    let mut pixels = vec![0; PIXELS];
    let mut canvas = Canvas::new(&mut pixels);
    draw(&mut canvas, &picture, time_ms);
    let brightness = Brightness::new(step);
    let mut rgb = Vec::with_capacity(PIXELS * 3);
    for (i, &p) in pixels.iter().enumerate() {
        let (dx, dy) = (2 * (i % SIDE) as i32 - 239, 2 * (i / SIDE) as i32 - 239);
        if dx * dx + dy * dy > 240 * 240 {
            rgb.extend_from_slice(&OUTSIDE);
        } else {
            let p = brightness.pixel(p, i % SIDE, i / SIDE);
            let (r, g, b) = ((p >> 11) as u8, ((p >> 5) & 0x3F) as u8, (p & 0x1F) as u8);
            rgb.extend_from_slice(&[r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]);
        }
    }
    rgb
}

#[test]
fn screen_reports_render_the_same_pixels_as_the_firmware() {
    for (name, picture) in pictures() {
        if matches!(picture.link, LinkState::Connected(_)) {
            let report = solmarin_bobber::report::capture(&picture, 420, 1, true, true).unwrap();
            let mirror = solmarin_bobber::report::picture(&report).unwrap();
            assert!(render(picture, 420) == render(mirror, 420), "{name}");
        }
    }
}

#[test]
fn cached_sea_matches_the_direct_renderer_at_each_water_level() {
    let mut direct = vec![0; PIXELS];
    let mut cached = vec![0; PIXELS];
    let mut storage = vec![0; STORAGE_PIXELS];
    for (name, picture) in pictures() {
        if matches!(picture.screen, Screen::LivingSea | Screen::SeaA) {
            // A display of its own, so that no picture is on its way from the one before.
            let mut cache = SeaText::new();
            for at in [0, 420, 2_033, 7_700, 59_999, 60_000] {
                draw(&mut Canvas::new(&mut direct), &picture, at);
                draw_cached(
                    &mut Canvas::new(&mut cached),
                    &picture,
                    at,
                    &mut cache,
                    &mut storage,
                );
                assert!(cached == direct, "{name} at {at} ms");
            }
        }
    }
}

#[test]
fn no_picture_puts_words_on_asa() {
    let mut pixels = vec![0; PIXELS];
    let mut wrong = Vec::new();
    for (name, picture) in pictures() {
        // A few moments, so that an animation cannot drift into the words.
        for time_ms in [0, 420, 848, 1695, 2543, 3000] {
            let mut canvas = Canvas::new(&mut pixels);
            draw(&mut canvas, &picture, time_ms);
            let Some(asa) = canvas.figure_box() else {
                continue;
            };
            if canvas.text_boxes().iter().any(|text| {
                asa.x0 <= text.x1 && text.x0 <= asa.x1 && asa.y0 <= text.y1 && text.y0 <= asa.y1
            }) {
                wrong.push(name);
                break;
            }
        }
    }
    assert!(wrong.is_empty(), "words on Asa: {wrong:?}");
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// An uncompressed PNG: enough for a picture that is only looked at.
fn png(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for line in rgb.chunks(width * 3) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut zlib = vec![0x78, 0x01];
    let count = raw.len().div_ceil(0xFFFF);
    for (i, block) in raw.chunks(0xFFFF).enumerate() {
        let len = block.len() as u16;
        zlib.push(u8::from(i + 1 == count));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&(b << 16 | a).to_be_bytes());

    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", &header), (b"IDAT", &zlib), (b"IEND", &Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut chunk = kind.to_vec();
        chunk.extend_from_slice(data);
        out.extend_from_slice(&chunk);
        out.extend_from_slice(&crc32(&chunk).to_be_bytes());
    }
    out
}

fn pictures() -> Vec<(&'static str, Picture)> {
    let connected = Picture {
        link: LinkState::Connected(1),
        has_usage: true,
        ..Picture::default()
    };
    let reading = |left| Limit::Fresh {
        left,
        valid_ms: u16::MAX,
    };
    let claude = Name::from_text("Claude");
    let codex = Name::from_text("Codex");
    let mut usage = Usage {
        count: 2,
        ..Usage::default()
    };
    usage.accounts[0] = Account {
        name: claude,
        week: reading(62),
        five_hours: reading(12),
        headline: reading(12),
    };
    usage.accounts[1] = Account {
        name: codex,
        week: reading(34),
        five_hours: Limit::Absent,
        headline: reading(34),
    };
    let now = LocalTime {
        time: ClockTime {
            hour: 5,
            minute: 8,
            second: 1,
        },
        month: 12,
        day: 26,
        weekday: 6,
    };
    let main = Picture {
        usage,
        time: Some(now),
        ..connected
    };
    let mut agents = Agents {
        total: 3,
        count: 3,
        ..Agents::default()
    };
    agents.agents[..3].copy_from_slice(&[
        Agent {
            name: claude,
            id: 1,
            state: AgentState::NeedsYou,
            minutes: 2,
        },
        Agent {
            name: codex,
            id: 2,
            state: AgentState::Working,
            minutes: 8,
        },
        Agent {
            name: Name::from_text("Claude Studio"),
            id: 3,
            state: AgentState::Finished,
            minutes: 1,
        },
    ]);
    let mut shots = vec![
        ("setup", connected),
        ("living-sea-b", main),
        ("living-sea-weekly-only", Picture { account: 1, ..main }),
        (
            "all-accounts",
            Picture {
                screen: Screen::AllAccounts,
                ..main
            },
        ),
        (
            "clock",
            Picture {
                screen: Screen::Clock,
                ..main
            },
        ),
        (
            "clock-date",
            Picture {
                screen: Screen::Clock,
                show_date: true,
                ..main
            },
        ),
        (
            "clock-no-time",
            Picture {
                screen: Screen::Clock,
                ..connected
            },
        ),
        (
            "agents",
            Picture {
                screen: Screen::Agents,
                agents: Some(agents),
                ..main
            },
        ),
        (
            "agents-empty",
            Picture {
                screen: Screen::Agents,
                agents: Some(Agents::default()),
                ..main
            },
        ),
    ];
    let mut all_providers = main;
    all_providers.usage.count = 4;
    let antigravity = Name::from_text("Antigravity");
    let opencode = Name::from_text("OpenCode");
    all_providers.usage.accounts[2] = Account {
        name: antigravity,
        week: reading(31),
        five_hours: reading(18),
        headline: reading(18),
    };
    all_providers.usage.accounts[3] = Account {
        name: opencode,
        headline: Limit::NoLimit { tokens: 29_448 },
        ..Account::default()
    };
    let mut unavailable = all_providers;
    unavailable.usage.accounts[3].headline = Limit::Unavailable {
        last: reading(35).last(),
        tokens: Some(29_448),
    };
    let mut all_agents = agents;
    all_agents.agents[2] = Agent {
        name: antigravity,
        id: 3,
        state: AgentState::Finished,
        minutes: 1,
    };
    all_agents.agents[3] = Agent {
        name: opencode,
        id: 4,
        state: AgentState::Failed,
        minutes: 1,
    };
    all_agents.count = 4;
    all_agents.total = 4;
    shots.extend([
        (
            "providers-usage-1",
            Picture {
                screen: Screen::AllAccounts,
                ..all_providers
            },
        ),
        (
            "providers-usage-2",
            Picture {
                screen: Screen::AllAccounts,
                page: 1,
                ..all_providers
            },
        ),
        (
            "opencode-tokens",
            Picture {
                screen: Screen::Rings,
                account: 3,
                ..all_providers
            },
        ),
        (
            "opencode-limits-unavailable",
            Picture {
                screen: Screen::Rings,
                account: 3,
                ..unavailable
            },
        ),
        (
            "opencode-limits-unavailable-list",
            Picture {
                screen: Screen::AllAccounts,
                page: 1,
                ..unavailable
            },
        ),
        (
            "antigravity-forecast",
            Picture {
                screen: Screen::Forecast,
                account: 2,
                ..all_providers
            },
        ),
        (
            "providers-agents-1",
            Picture {
                screen: Screen::Agents,
                agents: Some(all_agents),
                ..all_providers
            },
        ),
        (
            "providers-agents-2",
            Picture {
                screen: Screen::Agents,
                agents: Some(all_agents),
                page: 1,
                ..all_providers
            },
        ),
    ]);
    for (name, link) in [
        ("waiting", LinkState::Waiting),
        ("app-closed", LinkState::Closed),
        ("pc-asleep", LinkState::Sleeping),
        ("app-too-old", LinkState::UpdateApp),
        ("firmware-too-old", LinkState::UpdateBobber),
        ("updating", LinkState::Updating),
    ] {
        shots.push((
            name,
            Picture {
                link,
                ..Picture::default()
            },
        ));
    }
    for (name, kind) in [
        ("needs-you", AlertKind::NeedsYou),
        ("finished", AlertKind::Finished),
        ("usage-low", AlertKind::UsageLow),
        ("limit-reset", AlertKind::LimitReset),
    ] {
        let alert = Alert {
            session: 1,
            id: 1,
            kind,
            name: claude,
        };
        shots.push((
            name,
            Picture {
                alert: Some(alert),
                ..main
            },
        ));
    }
    for (name, sign) in [
        ("quiet", Sign::Quiet),
        ("awake", Sign::Awake),
        ("tickle", Sign::Tickle),
        ("pending", Sign::Pending),
        ("not-confirmed", Sign::NotConfirmed),
        ("opened-solmarin", Sign::Result(ResultKind::SolmarinOpened)),
        ("later", Sign::Result(ResultKind::RemindLater)),
        ("unavailable", Sign::Result(ResultKind::Unavailable)),
    ] {
        shots.push((
            name,
            Picture {
                sign: Some(sign),
                ..main
            },
        ));
    }
    let mut old = main;
    old.usage.accounts[0].week = Limit::Stale {
        left: 62,
        valid_ms: 10_000,
    };
    shots.push(("last-reading", old));
    old.usage.accounts[0].week = Limit::Passed;
    shots.push(("window-passed", old));
    let mut blink = now;
    blink.time.second = 6;
    shots.push((
        "clock-blink",
        Picture {
            screen: Screen::Clock,
            time: Some(blink),
            ..main
        },
    ));
    shots.push((
        "solmarin-waiting",
        Picture {
            sign: Some(Sign::Result(ResultKind::SolmarinWaiting)),
            ..main
        },
    ));
    shots.push((
        "tickle-bounce",
        Picture {
            sign: Some(Sign::Tickle),
            ..main
        },
    ));
    shots.extend(part_two(main));
    shots
}

fn part_two(mut main: Picture) -> Vec<(&'static str, Picture)> {
    main.extras.detail = UsageDetail {
        headline: LimitKind::FiveHours,
        reset_minute: Some(17 * 60),
        forecast: Forecast::MayRunOut(15 * 60 + 40),
        ..UsageDetail::default()
    };
    let mut shots = vec![
        (
            "sea-a",
            Picture {
                screen: Screen::SeaA,
                ..main
            },
        ),
        (
            "rings",
            Picture {
                screen: Screen::Rings,
                ..main
            },
        ),
        (
            "fuel-dial",
            Picture {
                screen: Screen::FuelDial,
                ..main
            },
        ),
        (
            "estimate-exhaustion",
            Picture {
                screen: Screen::Forecast,
                ..main
            },
        ),
        (
            "clock-hands",
            Picture {
                screen: Screen::Hands,
                ..main
            },
        ),
        (
            "clock-hands-date",
            Picture {
                screen: Screen::Hands,
                show_date: true,
                ..main
            },
        ),
        (
            "clock-with-usage",
            Picture {
                screen: Screen::ClockWithUsage,
                ..main
            },
        ),
        (
            "clock-with-usage-date",
            Picture {
                screen: Screen::ClockWithUsage,
                show_date: true,
                ..main
            },
        ),
        (
            "clock-unavailable",
            Picture {
                screen: Screen::Hands,
                time: None,
                ..main
            },
        ),
        (
            "touch-nudge",
            Picture {
                motion: TouchMotion::Nudge,
                ..main
            },
        ),
        (
            "touch-slide",
            Picture {
                screen: Screen::Clock,
                motion: TouchMotion::Slide(7),
                ..main
            },
        ),
    ];
    let mut twelve = main;
    twelve.extras.twelve_hour = true;
    shots.push((
        "clock-twelve-hour",
        Picture {
            screen: Screen::Clock,
            ..twelve
        },
    ));
    for (name, forecast) in [
        ("estimate-lasts", Forecast::Lasts),
        ("estimate-learning", Forecast::Learning),
        ("estimate-unavailable", Forecast::Unavailable),
    ] {
        let mut picture = Picture {
            screen: Screen::Forecast,
            ..main
        };
        picture.extras.detail.forecast = forecast;
        if forecast == Forecast::Unavailable {
            picture.extras.detail.reset_minute = None;
        }
        if forecast == Forecast::Learning {
            shots.push(("estimate-learning-five-hours", picture));
            let mut recovering = picture;
            recovering.extras.detail.forecast_weekday = Some(0);
            shots.push(("estimate-learning-new-reading", recovering));
            let mut other = picture;
            other.extras.detail.headline = LimitKind::Other;
            shots.push(("estimate-learning-more-readings", other));
            picture.extras.detail.headline = LimitKind::Week;
            picture.usage.accounts[0].headline = picture.usage.accounts[0].week;
            shots.push(("estimate-learning-first-day", picture));
            picture.extras.detail.forecast_weekday = Some(4);
        }
        shots.push((name, picture));
    }
    for (name, focus, link) in [
        (
            "focus-ready",
            Focus {
                seconds: 1500,
                started: false,
                running: false,
            },
            main.link,
        ),
        (
            "focus-running",
            Focus {
                seconds: 1142,
                started: true,
                running: true,
            },
            main.link,
        ),
        (
            "focus-paused",
            Focus {
                seconds: 1000,
                started: true,
                running: false,
            },
            main.link,
        ),
        (
            "focus-offline",
            Focus {
                seconds: 615,
                started: true,
                running: true,
            },
            LinkState::Closed,
        ),
    ] {
        let mut picture = Picture {
            screen: Screen::Focus,
            link,
            ..main
        };
        picture.extras.focus = focus;
        shots.push((name, picture));
    }
    shots.push((
        "focus-reset",
        Picture {
            screen: Screen::Focus,
            sign: Some(Sign::FocusReset),
            ..main
        },
    ));
    shots.push((
        "focus-complete",
        Picture {
            screen: Screen::Focus,
            sign: Some(Sign::FocusDone),
            ..main
        },
    ));
    for (name, state, title, artist, level) in [
        (
            "music-playing",
            MediaState::Playing,
            "Harbour Lights",
            "Example Band",
            32,
        ),
        (
            "music-quiet",
            MediaState::Playing,
            "Harbour Lights",
            "Example Band",
            9,
        ),
        (
            "music-loud",
            MediaState::Playing,
            "Harbour Lights",
            "Example Band",
            63,
        ),
        (
            "music-paused",
            MediaState::Paused,
            "Harbour Lights",
            "Example Band",
            0,
        ),
        (
            "music-long",
            MediaState::Playing,
            "Harbour Lights by Bjork with a very long subtitle",
            "A very long name with example words",
            0,
        ),
        ("music-fallback", MediaState::Playing, "", "Bona", 0),
        ("music-empty", MediaState::Stopped, "", "", 0),
        ("music-unknown", MediaState::Unknown, "", "", 0),
    ] {
        let mut picture = Picture {
            screen: Screen::Music,
            ..main
        };
        picture.extras.music = Some(Media {
            session: 1,
            state,
            title: MediaText::from_ascii(title),
            artist: MediaText::from_ascii(artist),
        });
        picture.extras.music_level = level;
        shots.push((name, picture));
    }
    for (name, status) in [
        ("music-key-sent", ControlStatus::MediaDispatched),
        ("music-result-playing", ControlStatus::MediaPlaying),
        ("music-result-paused", ControlStatus::MediaPaused),
        ("music-no-change", ControlStatus::MediaNoChange),
        ("music-no-playback", ControlStatus::MediaNoPlayback),
        ("music-no-reply", ControlStatus::MediaNoReply),
        ("music-unconfirmed", ControlStatus::Unconfirmed),
        ("music-unavailable", ControlStatus::Unavailable),
    ] {
        shots.push((
            name,
            Picture {
                screen: Screen::Music,
                sign: Some(Sign::Control(status)),
                ..main
            },
        ));
    }
    for (name, memory, cpu, ram, high) in [
        ("processor", false, Some(41), Some(68), false),
        ("processor-busy", false, Some(97), Some(77), true),
        ("processor-unknown", false, None, Some(68), false),
        ("memory", true, Some(41), Some(68), false),
        ("memory-unknown", true, Some(41), None, false),
    ] {
        let mut picture = Picture {
            screen: Screen::Load,
            ..main
        };
        picture.extras.load = Some(Load {
            session: 1,
            cpu,
            memory: ram,
            high,
        });
        picture.extras.memory = memory;
        shots.push((name, picture));
    }
    let mut welcome = main;
    welcome.extras.welcome = Some(Welcome {
        session: 1,
        id: 1,
        finished: 2,
        needs_you: 1,
        minutes: 42,
    });
    shots.push(("welcome", welcome));
    for (name, status) in [
        ("mic-muted", ControlStatus::MicrophoneMuted),
        ("mic-on", ControlStatus::MicrophoneOn),
        ("pc-locked", ControlStatus::Locked),
        ("pc-action-uncertain", ControlStatus::Unconfirmed),
        ("pc-action-unavailable", ControlStatus::Unavailable),
        ("looking-at-taskbar", ControlStatus::AgentAttention),
        ("orca-opened", ControlStatus::AgentOpened(AgentHost::Orca)),
        (
            "claude-opened",
            ControlStatus::AgentOpened(AgentHost::Claude),
        ),
        ("codex-opened", ControlStatus::AgentOpened(AgentHost::Codex)),
        (
            "terminal-opened",
            ControlStatus::AgentOpened(AgentHost::WindowsTerminal),
        ),
        (
            "vs-code-opened",
            ControlStatus::AgentOpened(AgentHost::VsCode),
        ),
    ] {
        shots.push((
            name,
            Picture {
                sign: Some(Sign::Control(status)),
                ..main
            },
        ));
    }
    let mut exhausted = Picture {
        screen: Screen::Forecast,
        ..main
    };
    exhausted.usage.accounts[exhausted.account].headline = Limit::Fresh {
        left: 0,
        valid_ms: 500,
    };
    shots.push(("estimate-limit-used", exhausted));
    for (name, left) in [("sea-a-high", 85), ("sea-a-middle", 50)] {
        let mut sea = Picture {
            screen: Screen::SeaA,
            ..main
        };
        let limit = Limit::Fresh {
            left,
            valid_ms: u16::MAX,
        };
        sea.usage.accounts[sea.account].headline = limit;
        sea.usage.accounts[sea.account].five_hours = limit;
        shots.push((name, sea));
    }
    // The states of the approved pictures.
    let approved = |week: u8, five: Option<u8>| {
        let reading = |left| Limit::Fresh {
            left,
            valid_ms: u16::MAX,
        };
        let mut picture = Picture { account: 0, ..main };
        picture.usage.accounts[0].week = reading(week);
        picture.usage.accounts[0].five_hours = five.map_or(Limit::Absent, reading);
        picture.usage.accounts[0].headline = reading(five.map_or(week, |five| five.min(week)));
        picture
    };
    for (name, week) in [
        ("week-100", 100),
        ("week-60", 60),
        ("week-50", 50),
        ("week-30", 30),
        ("week-10", 10),
        ("week-0", 0),
    ] {
        shots.push((name, approved(week, None)));
    }
    shots.push(("two-60-18", approved(18, Some(60))));
    shots.push(("two-12-55", approved(55, Some(12))));
    shots.push(("week-only", approved(30, None)));
    let mut unlimited = approved(30, None);
    unlimited.usage.accounts[0].headline = Limit::NoLimit { tokens: 1_200_000 };
    shots.push(("no-limit", unlimited));
    shots.push((
        "reset",
        Picture {
            alert: Some(Alert {
                session: 1,
                id: 1,
                kind: AlertKind::LimitReset,
                name: Name::from_text("Claude"),
            }),
            ..main
        },
    ));
    shots
}

fn main() -> std::io::Result<()> {
    let folder = std::env::args().nth(1).expect("usage: screens <folder>");
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    if std::env::args().any(|arg| arg == "--timing") {
        let mut pixels = vec![0; PIXELS];
        let mut storage = vec![0; STORAGE_PIXELS];
        let mut cache = SeaText::new();
        let mut timings = Vec::new();
        for (name, picture) in pictures() {
            let start = std::time::Instant::now();
            let mut canvas = Canvas::new(&mut pixels);
            for update in 0..100 {
                draw_cached(&mut canvas, &picture, update * 33, &mut cache, &mut storage);
                std::hint::black_box(canvas.pixels());
            }
            let micros = start.elapsed().as_micros() / 100;
            if matches!(
                name,
                "living-sea-b" | "week-100" | "week-50" | "week-10" | "week-0"
            ) {
                println!("{name}: {micros} us per host draw");
            }
            timings.push((micros, name));
        }
        timings.sort_unstable_by(|a, b| b.cmp(a));
        for (micros, name) in timings.into_iter().take(5) {
            println!("{name}: {micros} us per host draw");
        }
    }
    let mut shots: Vec<(&str, Vec<u8>)> = pictures()
        .into_iter()
        .map(|(name, picture)| {
            let time_ms = if name == "tickle-bounce" { 132 } else { 420 };
            (name, render(picture, time_ms))
        })
        .collect();
    let steady = pictures()
        .into_iter()
        .find(|(_, picture)| picture.screen == Screen::Focus && picture.extras.focus.running)
        .expect("focus example")
        .1;
    for (name, step) in [
        ("brightness-1", 1),
        ("brightness-2", 2),
        ("brightness-3", 3),
        ("brightness-4", 4),
        ("brightness-5", 5),
    ] {
        shots.push((name, render_at_brightness(steady, 420, step)));
    }
    for (i, (label, rgb)) in shots.iter().enumerate() {
        let file = format!("{:02}-{label}.png", i + 1);
        std::fs::write(folder.join(file), png(SIDE, SIDE, rgb))?;
    }
    // All of them on one sheet, in the same order, left to right.
    let rows = shots.len().div_ceil(COLUMNS);
    let width = COLUMNS * (SIDE + MARGIN) + MARGIN;
    let height = rows * (SIDE + MARGIN) + MARGIN;
    let mut sheet = vec![0xFF; width * height * 3];
    for (i, (_, rgb)) in shots.iter().enumerate() {
        let x = MARGIN + (i % COLUMNS) * (SIDE + MARGIN);
        let y = MARGIN + (i / COLUMNS) * (SIDE + MARGIN);
        for (row, line) in rgb.chunks(SIDE * 3).enumerate() {
            let at = ((y + row) * width + x) * 3;
            sheet[at..at + line.len()].copy_from_slice(line);
        }
    }
    std::fs::write(folder.join("sheet.png"), png(width, height, &sheet))?;
    println!(
        "{} pictures and sheet.png in {}",
        shots.len(),
        folder.display()
    );
    Ok(())
}
