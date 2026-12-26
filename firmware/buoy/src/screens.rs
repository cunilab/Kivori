//! The part 1 pictures. The board and PNG example draw the same 240×240 framebuffer.

use crate::app::{LinkState, Picture, Screen, Sign};
use crate::canvas::{Align, Canvas, Color, Style, U};
use core::fmt::Write as _;
use heapless::String;
use kivori_protocol::buoy::{Account, AgentState, Alert, AlertKind, Limit, LocalTime, ResultKind};

const BG: Color = Color::rgb(0x05_0506);
const WHITE: Color = Color::rgb(0xFF_FFFF);
const DIM: Color = Color::rgb(0xA7_A7B0);
const AMBER: Color = Color::rgb(0xFF_C14D);
const RED: Color = Color::rgb(0xFF_7B80);
const GREEN: Color = Color::rgb(0x5F_D38D);
const BLUE: Color = Color::rgb(0x7D_B4FF);
const TRACK: Color = Color::rgb(0x2A_2A30);

#[must_use]
pub fn is_animated(picture: &Picture) -> bool {
    matches!(picture.link, LinkState::Connected(_))
        && picture.sign.is_none()
        && picture.alert.is_none()
        && picture.screen == Screen::LivingSea
        && picture.usage.count != 0
}

pub fn draw(canvas: &mut Canvas<'_>, picture: &Picture, time_ms: u64) {
    canvas.clear(BG);
    match picture.link {
        LinkState::Waiting => card(
            canvas,
            "Waiting for Kivori",
            "Open Kivori on your PC",
            "",
            BLUE,
        ),
        LinkState::Closed => card(canvas, "Kivori is closed", "Open it on your PC", "", BLUE),
        LinkState::Sleeping => card(canvas, "PC is asleep", "", "", DIM),
        LinkState::UpdateApp => card(canvas, "Update Kivori", "On your PC", "", AMBER),
        LinkState::UpdateBuoy => card(canvas, "Update Buoy", "In Kivori on your PC", "", AMBER),
        LinkState::Updating => card(canvas, "Updating Buoy", "", "", BLUE),
        LinkState::Connected(_) => {
            if let Some(sign) = picture.sign {
                draw_sign(canvas, sign);
            } else if let Some(alert) = picture.alert {
                draw_alert(canvas, alert);
            } else {
                match picture.screen {
                    Screen::LivingSea | Screen::AllAccounts if picture.usage.count == 0 => {
                        if picture.has_usage {
                            card(
                                canvas,
                                "Hello!",
                                "Open AI accounts",
                                "in Kivori on your PC",
                                BLUE,
                            );
                        } else {
                            card(canvas, "AI usage", "Waiting for readings", "", BLUE);
                        }
                    }
                    Screen::LivingSea => living_sea(canvas, picture, time_ms),
                    Screen::AllAccounts => accounts(canvas, picture),
                    Screen::Clock => clock(canvas, picture.time, picture.show_date),
                    Screen::Agents => agents(canvas, picture),
                }
            }
        }
    }
}

fn label(c: &mut Canvas<'_>, text: &str, y: i32, size: i32, color: Color) {
    c.text(text, 120, y, Style::new(size, color));
}

fn fit_name(text: &str, style: Style, pixels: i32) -> String<17> {
    let mut name = String::new();
    let _ = name.push_str(text);
    let width = |text: &str| crate::font::width(text, style.size, style.bold);
    if width(text) > pixels * U {
        let max = pixels * U - width("~ ");
        while !name.is_empty() && width(&name) > max {
            name.pop();
        }
        let _ = name.push('~');
    }
    name
}

fn eyes(c: &mut Canvas<'_>, y: i32, worried: bool, color: Color) {
    let height = if worried { 33 } else { 41 };
    c.round_rect(84, y - height / 2, 20, height, 10, color);
    c.round_rect(136, y - height / 2, 20, height, 10, color);
    if worried {
        let offset = (y - 80) * U;
        c.line(
            (82 * U, 59 * U + offset),
            (105 * U, 50 * U + offset),
            4,
            color,
        );
        c.line(
            (158 * U, 59 * U + offset),
            (135 * U, 50 * U + offset),
            4,
            color,
        );
    }
}

fn card(c: &mut Canvas<'_>, title: &str, sub: &str, second: &str, color: Color) {
    eyes(c, 83, false, color);
    c.text(title, 120, 141, Style::new(21, WHITE).bold());
    label(c, sub, 169, 15, DIM);
    label(c, second, 189, 14, DIM);
}

fn draw_sign(c: &mut Canvas<'_>, sign: Sign) {
    match sign {
        Sign::Quiet => card(c, "Quiet mode", "Hold to wake", "", AMBER),
        Sign::Awake => card(c, "I'm awake", "", "", BLUE),
        Sign::Tickle => {
            c.path("M68 100Q88 66 108 100M132 100Q152 66 172 100", 10, WHITE);
            label(c, "Hee hee!", 159, 24, BLUE);
        }
        Sign::Pending => card(c, "One moment", "", "", BLUE),
        Sign::NotConfirmed => card(c, "Not confirmed", "Check Kivori on your PC", "", AMBER),
        Sign::Result(result) => match result {
            ResultKind::AgentOpened => card(c, "Agent opened", "On your PC", "", GREEN),
            ResultKind::KivoriOpened => card(c, "Kivori opened", "On your PC", "", GREEN),
            ResultKind::RemindLater => card(c, "OK, later", "Back in 10 min", "", BLUE),
            ResultKind::Unavailable => {
                card(c, "Not confirmed", "Check Kivori on your PC", "", AMBER)
            }
        },
    }
}

fn draw_alert(c: &mut Canvas<'_>, alert: Alert) {
    let (title, hint, color) = match alert.kind {
        AlertKind::NeedsYou => ("needs you", "Tap to open", AMBER),
        AlertKind::Finished => ("finished", "", GREEN),
        AlertKind::UsageLow => ("usage low", "", AMBER),
        AlertKind::LimitReset => ("limit reset", "", BLUE),
        AlertKind::Cleared => return,
    };
    c.ring(120, 120, 112, 10, color);
    eyes(c, 88, alert.kind == AlertKind::UsageLow, WHITE);
    let style = Style::new(23, WHITE).bold();
    c.text(&fit_name(alert.name.text(), style, 190), 120, 150, style);
    label(c, title, 176, 20, color);
    label(c, hint, 198, 16, DIM);
}

fn color(left: u8) -> Color {
    match left {
        ..=5 => RED,
        6..=20 => AMBER,
        _ => GREEN,
    }
}

fn number(limit: Limit) -> String<15> {
    let mut text = String::new();
    if let Some(left) = limit.left() {
        let _ = write!(text, "{left}%");
    } else {
        let _ = text.push_str("--");
    }
    text
}

fn notice(account: &Account, limit: Limit) -> &'static str {
    if matches!(limit, Limit::Passed) {
        "Reading expired"
    } else if matches!(account.week, Limit::Stale { .. })
        || matches!(account.five_hours, Limit::Stale { .. })
        || matches!(limit, Limit::Stale { .. })
    {
        "Last reading"
    } else if limit.left().is_none() {
        "Usage unknown"
    } else {
        ""
    }
}

fn living_sea(c: &mut Canvas<'_>, picture: &Picture, time: u64) {
    let account = &picture.usage.accounts[picture.account.min(picture.usage.accounts.len() - 1)];
    if let Some(local) = picture.time {
        let hour = i32::from(local.time.hour);
        let day = (6..18).contains(&hour);
        let span = (hour + 6) % 12 * 60 + i32::from(local.time.minute);
        let x = 52 + span * 136 / 720;
        let y = 50 + (x - 120).pow(2) / 190;
        c.disc(x, y, 9, if day { AMBER } else { Color::rgb(0xDF_E6FF) });
    }
    let mut eye_y = 83;
    if let Some(left) = account.week.left() {
        let surface = 240 - i32::from(left) * 24 / 10;
        eye_y = (surface - 20).clamp(66, 100);
        let fill = match left {
            ..=5 => Color::rgb(0xB4_232A),
            6..=20 => Color::rgb(0xA0_6000),
            _ => Color::rgb(0x15_7A4A),
        };
        c.water(119, 4, fill, color(left), |x| wave(surface, time, x));
    }
    if let Some(five) = account.five_hours.left() {
        c.ring(120, 120, 114, 9, TRACK);
        c.arc(
            120,
            120,
            114,
            9,
            i32::from(five) * 65536 / 100,
            if five <= 20 { AMBER } else { BLUE },
        );
    }
    let worried = [account.week, account.five_hours]
        .iter()
        .any(|limit| limit.left().is_some_and(|left| left <= 20));
    eyes(c, eye_y, worried, WHITE);
    let readout = number(account.week);
    let name = fit_name(account.name.text(), Style::new(18, WHITE).bold(), 152);
    for (text, y, size) in [(&*readout, eye_y + 66, 42), (&*name, eye_y + 88, 18)] {
        c.text(
            text,
            120,
            y,
            Style {
                grow: 6,
                ..Style::new(size, BG).bold()
            },
        );
        c.text(text, 120, y, Style::new(size, WHITE).bold());
    }
    label(
        c,
        notice(account, account.week),
        (eye_y + 108).min(208),
        13,
        WHITE,
    );
}

fn wave(surface: i32, time: u64, x: i32) -> i32 {
    const HALF: i32 = 60 * U;
    let along = (x + (time % 5000) as i32 * (2 * HALF) / 5000) % (2 * HALF);
    let phase = along % HALF;
    let sign = if along < HALF { -1 } else { 1 };
    surface * U + sign * (11 * U) * phase * (HALF - phase) / (HALF * HALF / 2)
}

fn accounts(c: &mut Canvas<'_>, picture: &Picture) {
    label(c, "All accounts", 48, 18, DIM);
    let accounts = &picture.usage.accounts
        [..usize::from(picture.usage.count).min(picture.usage.accounts.len())];
    for (row, account) in accounts.iter().skip(picture.page * 3).take(3).enumerate() {
        let y = 77 + row as i32 * 47;
        let mut text = Style::new(16, WHITE);
        text.align = Align::Left;
        c.text(&fit_name(account.name.text(), text, 102), 44, y, text);
        text.align = Align::Right;
        c.text(&number(account.headline), 195, y, text.bold());
        c.round_rect(44, y + 6, 151, 8, 4, TRACK);
        if let Some(left) = account.headline.left() {
            c.round_rect(44, y + 6, i32::from(left) * 151 / 100, 8, 4, color(left));
        }
        text.align = Align::Left;
        c.text(
            notice(account, account.headline),
            44,
            y + 28,
            Style::new(12, DIM).aligned(text.align),
        );
    }
    if accounts.len() > 3 {
        let mut page = String::<12>::new();
        let _ = write!(
            page,
            "{} / {}",
            picture.page + 1,
            accounts.len().div_ceil(3)
        );
        label(c, &page, 215, 13, DIM);
    }
}

fn clock(c: &mut Canvas<'_>, time: Option<LocalTime>, expanded: bool) {
    let Some(local) = time else {
        card(c, "Clock", "Waiting for PC time", "", BLUE);
        return;
    };
    eyes(c, 62, false, WHITE);
    let mut text = String::<24>::new();
    let _ = write!(text, "{:02}:{:02}", local.time.hour, local.time.minute);
    c.text(&text, 120, 148, Style::new(52, WHITE).bold());
    let day = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let long = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Some(month) = month.get(usize::from(local.month).wrapping_sub(1)) else {
        return;
    };
    let weekday = usize::from(local.weekday).wrapping_sub(1);
    text.clear();
    if expanded {
        label(c, long.get(weekday).copied().unwrap_or(""), 182, 20, AMBER);
        let _ = write!(text, "{} {month}", local.day);
        label(c, &text, 204, 16, DIM);
    } else {
        let _ = write!(
            text,
            "{} {} {month}",
            day.get(weekday).copied().unwrap_or(""),
            local.day
        );
        label(c, &text, 183, 19, DIM);
    }
}

fn agents(c: &mut Canvas<'_>, picture: &Picture) {
    let Some(agents) = picture.agents else {
        card(c, "Agents", "Waiting for Kivori", "", BLUE);
        return;
    };
    if agents.count == 0 {
        card(c, "Agents", "No active agents", "", BLUE);
        return;
    }
    let mut heading = String::<24>::new();
    let _ = write!(
        heading,
        "{} {}",
        agents.total,
        if agents.total == 1 { "agent" } else { "agents" }
    );
    label(c, &heading, 48, 18, DIM);
    let rows = &agents.agents[..usize::from(agents.count).min(agents.agents.len())];
    for (row, agent) in rows.iter().skip(picture.page * 3).take(3).enumerate() {
        let y = 79 + row as i32 * 46;
        let (state, color) = match agent.state {
            AgentState::NeedsYou => ("needs you", AMBER),
            AgentState::Working => ("working", BLUE),
            AgentState::Finished => ("done", GREEN),
            AgentState::Failed => ("stopped", RED),
            AgentState::Idle => ("idle", DIM),
        };
        c.disc(48, y - 4, 5, color);
        let style = Style::new(18, WHITE).bold().aligned(Align::Left);
        c.text(&fit_name(agent.name.text(), style, 130), 64, y, style);
        let mut status = String::<24>::new();
        let _ = status.push_str(state);
        if agent.state == AgentState::Working && agent.minutes != 0 {
            let _ = write!(status, " {}m", agent.minutes);
            if agent.minutes == u8::MAX {
                let _ = status.push('+');
            }
        }
        c.text(
            &status,
            64,
            y + 21,
            Style::new(16, color).aligned(Align::Left),
        );
    }
    if usize::from(agents.total) > (picture.page + 1) * 3 {
        heading.clear();
        let more = usize::from(agents.total) - (picture.page + 1) * 3;
        let _ = write!(heading, "+{more} more");
        label(c, &heading, 213, 14, DIM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_account_name_stays_inside_the_list_label_area() {
        let style = Style::new(16, WHITE);
        let label = fit_name("WWWWWWWWWWWWWWWW", style, 102);
        assert!(label.ends_with('~'));
        assert!(crate::font::width(&label, style.size, style.bold) <= 102 * U);
        assert_eq!(
            fit_name("Claude Studio", style, 152).as_str(),
            "Claude Studio"
        );
    }
}
