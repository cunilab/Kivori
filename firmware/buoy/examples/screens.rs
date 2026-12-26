//! Renders every picture to PNG files with the same drawing code as the board:
//! `cargo run --example screens --target <this PC's target> -- <folder>`.
//!
//! Outside the round screen is painted grey, so anything the panel would cut off shows.

use kivori_buoy::app::{LinkState, Picture, Screen, Sign};
use kivori_buoy::canvas::{Canvas, PIXELS};
use kivori_buoy::screens::draw;
use kivori_model::desk::ClockTime;
use kivori_protocol::buoy::{
    Account, Agent, AgentState, Agents, Alert, AlertKind, Limit, LocalTime, Name, ResultKind, Usage,
};
use std::path::Path;

const SIDE: usize = 240;
const COLUMNS: usize = 4;
const MARGIN: usize = 8;
const OUTSIDE: [u8; 3] = [0x77, 0x77, 0x7F];

/// One picture as RGB bytes, with the outside of the circle painted over.
fn render(picture: Picture, time_ms: u64) -> Vec<u8> {
    let mut pixels = vec![0; PIXELS];
    let mut canvas = Canvas::new(&mut pixels);
    draw(&mut canvas, &picture, time_ms);
    let mut rgb = Vec::with_capacity(PIXELS * 3);
    for (i, &p) in pixels.iter().enumerate() {
        let (dx, dy) = (2 * (i % SIDE) as i32 - 239, 2 * (i / SIDE) as i32 - 239);
        if dx * dx + dy * dy > 240 * 240 {
            rgb.extend_from_slice(&OUTSIDE);
        } else {
            let (r, g, b) = ((p >> 11) as u8, ((p >> 5) & 0x3F) as u8, (p & 0x1F) as u8);
            rgb.extend_from_slice(&[r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]);
        }
    }
    rgb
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
    for (name, link) in [
        ("waiting", LinkState::Waiting),
        ("app-closed", LinkState::Closed),
        ("pc-asleep", LinkState::Sleeping),
        ("app-too-old", LinkState::UpdateApp),
        ("firmware-too-old", LinkState::UpdateBuoy),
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
        ("opened-kivori", Sign::Result(ResultKind::KivoriOpened)),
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
        "kivori-waiting",
        Picture {
            sign: Some(Sign::Result(ResultKind::KivoriWaiting)),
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
    shots
}

fn main() -> std::io::Result<()> {
    let folder = std::env::args().nth(1).expect("usage: screens <folder>");
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    let shots: Vec<(&str, Vec<u8>)> = pictures()
        .into_iter()
        .map(|(name, picture)| {
            let time_ms = if name == "tickle-bounce" { 132 } else { 420 };
            (name, render(picture, time_ms))
        })
        .collect();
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
