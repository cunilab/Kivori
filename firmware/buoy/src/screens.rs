//! The board and PNG example draw the same 240×240 framebuffer.

use crate::app::{Layer, LinkState, Picture, Screen, Sign, TouchMotion};
use crate::canvas::{Align, Canvas, Color, Style, U};
use core::fmt::Write as _;
use heapless::String;
use kivori_protocol::buoy::displays::{
    AgentHost, ControlStatus, Forecast, LimitKind, MediaState, Welcome,
};
use kivori_protocol::buoy::{Account, AgentState, Alert, AlertKind, Limit, LocalTime, ResultKind};

const BG: Color = Color::rgb(0x05_0506);
const WHITE: Color = Color::rgb(0xFF_FFFF);
const DIM: Color = Color::rgb(0xA7_A7B0);
const AMBER: Color = Color::rgb(0xFF_C14D);
const RED: Color = Color::rgb(0xFF_7B80);
const GREEN: Color = Color::rgb(0x5F_D38D);
const BLUE: Color = Color::rgb(0x7D_B4FF);
const TRACK: Color = Color::rgb(0x2A_2A30);
const LIMITS_UNAVAILABLE: &str = "Limits unavailable";

#[must_use]
pub fn is_animated(picture: &Picture) -> bool {
    matches!(picture.link, LinkState::Connected(_))
        && match picture.layer() {
            Layer::Sign(sign) => sign == Sign::Tickle,
            Layer::Display(Screen::LivingSea | Screen::SeaA) => {
                picture.usage.count != 0
                    && !matches!(
                        active_account(picture).headline,
                        Limit::NoLimit { .. } | Limit::Unavailable { .. }
                    )
            }
            Layer::Display(Screen::Music) => picture.extras.music.is_some_and(|music| {
                crate::font::width(music.title.text(), 23, true) > 191 * U
                    || crate::font::width(music.artist.text(), 17, false) > 175 * U
            }),
            _ => false,
        }
}

pub fn draw(canvas: &mut Canvas<'_>, picture: &Picture, time_ms: u64) {
    draw_picture(canvas, picture, time_ms);
    match picture.motion {
        TouchMotion::Still => {}
        TouchMotion::Nudge => canvas.shift_x(-3, BG),
        TouchMotion::Slide(pixels) => canvas.shift_x(pixels, BG),
    }
}

fn draw_picture(canvas: &mut Canvas<'_>, picture: &Picture, time_ms: u64) {
    canvas.clear(BG);
    match picture.layer() {
        Layer::Sign(sign) => draw_sign(canvas, sign, time_ms),
        Layer::Offline => draw_offline(canvas, picture.link),
        Layer::Welcome(welcome) => draw_welcome(canvas, welcome),
        Layer::Alert(alert) => draw_alert(canvas, alert),
        Layer::Display(screen) => draw_display(canvas, picture, screen, time_ms),
    }
}

fn draw_offline(canvas: &mut Canvas<'_>, link: LinkState) {
    match link {
        LinkState::Connected(_) => {}
        LinkState::Waiting => card(
            canvas,
            "Waiting for Kivori",
            "Open Kivori on your PC",
            "",
            BLUE,
        ),
        LinkState::Closed => card(canvas, "Kivori is closed", "Open it on your PC", "", BLUE),
        LinkState::Sleeping => face_card(canvas, ("PC is asleep", "", ""), Face::Sleep),
        LinkState::UpdateApp => card(canvas, "Update Kivori", "On your PC", "", AMBER),
        LinkState::UpdateBuoy => card(canvas, "Update Buoy", "In Kivori on your PC", "", AMBER),
        LinkState::Updating => card(canvas, "Updating Buoy", "", "", BLUE),
    }
}

fn draw_display(canvas: &mut Canvas<'_>, picture: &Picture, screen: Screen, time_ms: u64) {
    match screen {
        Screen::LivingSea
        | Screen::AllAccounts
        | Screen::SeaA
        | Screen::Rings
        | Screen::FuelDial
        | Screen::Forecast
            if picture.usage.count == 0 =>
        {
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
        Screen::LivingSea | Screen::SeaA | Screen::Rings | Screen::FuelDial | Screen::Forecast
            if matches!(active_account(picture).headline, Limit::NoLimit { .. }) =>
        {
            let account = active_account(picture);
            if let Limit::NoLimit { tokens } = account.headline {
                label(
                    canvas,
                    &fit_name(account.name.text(), Style::new(17, DIM), 155),
                    79,
                    17,
                    DIM,
                );
                label(canvas, "No limit", 129, 30, WHITE);
                label(canvas, &tokens_today(tokens), 157, 16, DIM);
            }
        }
        Screen::LivingSea | Screen::SeaA | Screen::Rings | Screen::FuelDial | Screen::Forecast
            if matches!(active_account(picture).headline, Limit::Unavailable { .. }) =>
        {
            let account = active_account(picture);
            if let Limit::Unavailable { last, tokens } = account.headline {
                label(
                    canvas,
                    &fit_name(account.name.text(), Style::new(17, DIM), 155),
                    75,
                    17,
                    DIM,
                );
                label(canvas, LIMITS_UNAVAILABLE, 119, 20, WHITE);
                if let Some(last) = last {
                    let mut previous = String::<24>::new();
                    let _ = write!(previous, "Last reading: {}%", last.left);
                    label(canvas, &previous, 146, 15, DIM);
                }
                if let Some(tokens) = tokens {
                    label(canvas, &tokens_today(tokens), 168, 15, DIM);
                }
            }
        }
        Screen::LivingSea | Screen::SeaA => living_sea(canvas, picture, time_ms),
        Screen::AllAccounts => accounts(canvas, picture),
        Screen::Clock => clock(
            canvas,
            picture.time,
            picture.show_date,
            picture.extras.twelve_hour,
        ),
        Screen::Agents => agents(canvas, picture),
        Screen::Rings => rings(canvas, picture),
        Screen::FuelDial => fuel(canvas, picture),
        Screen::Forecast => forecast(canvas, picture),
        Screen::Hands | Screen::ClockWithUsage => extra_clock(canvas, picture),
        Screen::Focus => focus(canvas, picture),
        Screen::Music => music(canvas, picture, time_ms),
        Screen::Load => load(canvas, picture),
    }
}

fn label(c: &mut Canvas<'_>, text: &str, y: i32, size: i32, color: Color) {
    c.text(text, 120, y, Style::new(size, color));
}

fn sea_label(c: &mut Canvas<'_>, text: &str, y: i32, style: Style) {
    c.text(
        text,
        120,
        y,
        Style {
            grow: 6,
            color: BG,
            ..style
        },
    );
    c.text(text, 120, y, style);
}

fn fit_name(text: &str, style: Style, pixels: i32) -> String<17> {
    let mut name = String::new();
    for ch in text.chars() {
        if name.push(ch).is_err() {
            break;
        }
    }
    let width = |text: &str| crate::font::width(text, style.size, style.bold);
    if name.len() < text.len() || width(text) > pixels * U {
        let max = pixels * U - width("~ ");
        while !name.is_empty() && (name.len() == name.capacity() || width(&name) > max) {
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
    card_text(c, (title, sub, second));
}

enum Face {
    Happy,
    Sleep,
    Wide,
}

fn expression(c: &mut Canvas<'_>, face: Face, y: i32, scale: i32) {
    match face {
        Face::Happy => c.path_at(
            "M68 110Q86 78 104 110M136 110Q154 78 172 110",
            9,
            WHITE,
            y,
            scale,
        ),
        Face::Sleep => c.path_at(
            "M68 100Q86 112 104 100M136 100Q154 112 172 100",
            8,
            WHITE,
            y,
            scale,
        ),
        Face::Wide => {
            for x in [86, 154] {
                c.disc(x, y, 25, WHITE);
                c.disc(x, y - 12, 9, BG);
            }
        }
    }
}

fn face_card(c: &mut Canvas<'_>, text: (&str, &str, &str), face: Face) {
    expression(c, face, 90, 100);
    card_text(c, text);
}

fn card_text(c: &mut Canvas<'_>, (title, sub, second): (&str, &str, &str)) {
    c.text(title, 120, 141, Style::new(21, WHITE).bold());
    label(c, sub, 169, 15, DIM);
    label(c, second, 189, 14, DIM);
}

fn bob(time: u64, period: u64, height: i32) -> i32 {
    const SINE: [i32; 16] = [0, 4, 7, 9, 10, 9, 7, 4, 0, -4, -7, -9, -10, -9, -7, -4];
    let index = ((time % period) * SINE.len() as u64 / period) as usize;
    SINE[index] * height / 10
}

fn draw_sign(c: &mut Canvas<'_>, sign: Sign, time: u64) {
    match sign {
        Sign::Quiet => {
            face_card(c, ("Quiet mode", "Hold to wake", ""), Face::Sleep);
            c.disc(176, 59, 20, AMBER);
            c.disc(187, 53, 17, BG);
        }
        Sign::Awake => face_card(c, ("I'm awake", "", ""), Face::Happy),
        Sign::Tickle => {
            expression(c, Face::Happy, 94 + bob(time, 404, 5), 115);
            // Fill the quadratic smile, from the corners to the bottom of the arc.
            for row in 0..19_u32 {
                let half = (28 * 28 * (19 - row) / 19).isqrt() as i32;
                c.round_rect(120 - half, 146 + row as i32, 2 * half, 1, 0, WHITE);
            }
        }
        Sign::Pending => card(c, "One moment", "", "", BLUE),
        Sign::NotConfirmed => card(c, "Not confirmed", "Check Kivori on your PC", "", AMBER),
        Sign::FocusDone => face_card(c, ("Focus complete", "Well done!", ""), Face::Happy),
        Sign::FocusReset => card(c, "Timer reset", "25:00", "", BLUE),
        Sign::Control(status) => control(c, status),
        Sign::Result(result) => match result {
            ResultKind::AgentOpened => {
                face_card(c, ("Agent opened", "On your PC", ""), Face::Happy)
            }
            ResultKind::KivoriOpened => {
                face_card(c, ("Kivori opened", "On your PC", ""), Face::Happy)
            }
            ResultKind::KivoriWaiting => card(c, "Kivori is waiting", "Look on your PC", "", AMBER),
            ResultKind::RemindLater => {
                face_card(c, ("OK, later", "Back in 10 min", ""), Face::Sleep)
            }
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
    let width = if alert.kind == AlertKind::NeedsYou {
        14
    } else {
        10
    };
    c.ring(120, 120, 112, width, color);
    match alert.kind {
        AlertKind::NeedsYou => expression(c, Face::Wide, 88, 100),
        AlertKind::Finished | AlertKind::LimitReset => expression(c, Face::Happy, 88, 100),
        _ => eyes(c, 88, true, WHITE),
    }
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
    } else if matches!(limit, Limit::NoLimit { .. }) {
        let _ = text.push_str("No limit");
    } else {
        let _ = text.push_str("--");
    }
    text
}

fn tokens_today(tokens: u64) -> String<32> {
    let mut text = String::new();
    if tokens < 1_000_000 {
        let _ = write!(text, "{tokens} tokens today");
    } else if tokens < 1_000_000_000 {
        let _ = write!(
            text,
            "{}.{}M tokens today",
            tokens / 1_000_000,
            tokens / 100_000 % 10
        );
    } else {
        let _ = write!(text, "{}B tokens today", tokens / 1_000_000_000);
    }
    text
}

fn notice(account: &Account, limit: Limit) -> &'static str {
    if matches!(limit, Limit::Unavailable { .. }) {
        LIMITS_UNAVAILABLE
    } else if limit == Limit::Passed
        || (limit.left().is_none() && [account.week, account.five_hours].contains(&Limit::Passed))
    {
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
    let account = active_account(picture);
    let sea_a = picture.screen == Screen::SeaA;
    let primary = if sea_a {
        account.headline
    } else {
        account.week
    };
    if let Some(local) = picture.time {
        let hour = i32::from(local.time.hour);
        let day = (6..18).contains(&hour);
        let span = (hour + 6) % 12 * 60 + i32::from(local.time.minute);
        let x = 52 + span * 136 / 720;
        let y = 50 + (x - 120).pow(2) / 190;
        c.disc(x, y, 9, if day { AMBER } else { Color::rgb(0xDF_E6FF) });
    }
    let mut eye_y = 83;
    if let Some(left) = primary.left() {
        let surface = 240 - i32::from(left) * 24 / 10;
        eye_y = (surface - 20).clamp(66, 100);
        let fill = match left {
            ..=5 => Color::rgb(0xB4_232A),
            6..=20 => Color::rgb(0xA0_6000),
            _ => Color::rgb(0x15_7A4A),
        };
        c.water(119, 4, fill, color(left), |x| wave(surface, time, x));
    }
    if let Some(five) = account.five_hours.left().filter(|_| !sea_a) {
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
    let eye_y = eye_y + bob(time, 3_390, 4);
    eyes(c, eye_y, worried, WHITE);
    let readout = number(primary);
    let style = Style::new(18, WHITE).bold();
    let mut text = String::<28>::new();
    if sea_a {
        let kind = kind_label(picture.extras.detail.headline);
        let budget = 148 - crate::font::width(kind, style.size, style.bold).div_euclid(U);
        let name = fit_name(account.name.text(), style, budget);
        let _ = write!(text, "{name}, {kind}");
    } else {
        let name = fit_name(account.name.text(), style, 152);
        let _ = text.push_str(&name);
    }
    for (text, y, size) in [(&*readout, eye_y + 66, 42), (&*text, eye_y + 88, 18)] {
        sea_label(c, text, y, Style::new(size, WHITE).bold());
    }
    let note = notice(account, primary);
    let mut other = String::<20>::new();
    if sea_a && note.is_empty() {
        let other_limit = match picture.extras.detail.headline {
            LimitKind::Week => Some(("5h", account.five_hours)),
            LimitKind::FiveHours => Some(("week", account.week)),
            _ => None,
        };
        if let Some((name, limit)) = other_limit.filter(|(_, limit)| limit.left().is_some()) {
            let _ = write!(other, "{name} {}", number(limit));
        }
    }
    let baseline = (eye_y + 108).min(208);
    if sea_a {
        sea_label(
            c,
            if other.is_empty() { note } else { &other },
            baseline,
            Style::new(13, WHITE),
        );
    } else {
        label(c, note, baseline, 13, WHITE);
    }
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
        if let Limit::NoLimit { tokens } = account.headline {
            c.text(
                &tokens_today(tokens),
                44,
                y + 22,
                Style::new(12, DIM).aligned(Align::Left),
            );
            continue;
        }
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

fn clock(c: &mut Canvas<'_>, time: Option<LocalTime>, expanded: bool, twelve_hour: bool) {
    let Some(local) = time else {
        card(c, "Clock", "Waiting for PC time", "", BLUE);
        return;
    };
    if local.time.second.is_multiple_of(6) {
        expression(c, Face::Sleep, 62, 60);
    } else {
        for x in [101, 139] {
            c.round_rect(x - 8, 51, 16, 23, 8, WHITE);
        }
    }
    let (clock, period) = time_text(
        u16::from(local.time.hour) * 60 + u16::from(local.time.minute),
        twelve_hour,
    );
    let mut text = String::<24>::new();
    c.text(&clock, 120, 148, Style::new(52, WHITE).bold());
    label(c, period, 162, 12, DIM);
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

fn active_account(picture: &Picture) -> &Account {
    &picture.usage.accounts[picture.account.min(picture.usage.accounts.len() - 1)]
}

fn kind_label(kind: LimitKind) -> &'static str {
    match kind {
        LimitKind::Week => "week",
        LimitKind::FiveHours => "5h",
        LimitKind::Other => "limit",
        LimitKind::Unknown => "usage",
    }
}

fn progress_ring(c: &mut Canvas<'_>, radius: i32, width: i32, left: Option<u8>, tint: Color) {
    c.ring(120, 120, radius, width, TRACK);
    if let Some(value) = left.filter(|&value| value <= 100) {
        c.arc(
            120,
            120,
            radius,
            width,
            i32::from(value) * 65536 / 100,
            tint,
        );
    }
}

fn time_text(total_minute: u16, twelve: bool) -> (String<8>, &'static str) {
    let hour = total_minute / 60 % 24;
    let minute = total_minute % 60;
    let mut text = String::new();
    if twelve {
        let hour12 = (hour + 11) % 12 + 1;
        let _ = write!(text, "{hour12}:{minute:02}");
        (text, if hour < 12 { "AM" } else { "PM" })
    } else {
        let _ = write!(text, "{hour:02}:{minute:02}");
        (text, "")
    }
}

fn time_context(minute: u16, weekday: Option<u8>, twelve: bool) -> String<24> {
    let (time, period) = time_text(minute, twelve);
    let mut text = String::new();
    if let Some(day) = weekday.and_then(weekday_name) {
        let _ = write!(text, "{day} ");
    }
    let _ = text.push_str(&time);
    if !period.is_empty() {
        let _ = write!(text, " {period}");
    }
    text
}

fn weekday_name(day: u8) -> Option<&'static str> {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        .get(usize::from(day).wrapping_sub(1))
        .copied()
}

fn rings(c: &mut Canvas<'_>, picture: &Picture) {
    let account = active_account(picture);
    progress_ring(
        c,
        106,
        16,
        account.week.left(),
        account.week.left().map_or(DIM, color),
    );
    if account.five_hours != Limit::Absent {
        progress_ring(c, 87, 7, account.five_hours.left(), BLUE);
    }
    label(
        c,
        &fit_name(account.name.text(), Style::new(19, DIM), 145),
        84,
        19,
        DIM,
    );
    label(c, &number(account.headline), 135, 47, WHITE);
    let note = notice(account, account.headline);
    let mut header = String::<20>::new();
    let _ = write!(
        header,
        "{} left",
        kind_label(picture.extras.detail.headline)
    );
    label(
        c,
        if note.is_empty() { &header } else { note },
        158,
        15,
        DIM,
    );
    if note.is_empty() {
        let detail = picture.extras.detail;
        if let Some(minute) = detail.reset_minute {
            label(
                c,
                &time_context(minute, detail.reset_weekday, picture.extras.twelve_hour),
                178,
                14,
                DIM,
            );
        } else {
            label(c, "Reset unknown", 178, 14, DIM);
        }
    }
}

/// Points on a watch face in 6-degree steps. Quarter-turn reduction keeps the table small.
fn point(step: i32, radius: i32) -> (i32, i32) {
    const SIN: [i32; 16] = [
        0, 105, 208, 309, 407, 500, 588, 669, 743, 809, 866, 914, 951, 978, 995, 1000,
    ];
    let sin = |angle: i32| {
        let angle = angle.rem_euclid(60) as usize;
        match angle {
            0..=15 => SIN[angle],
            16..=30 => SIN[30 - angle],
            31..=45 => -SIN[angle - 30],
            _ => -SIN[60 - angle],
        }
    };
    (
        120 + sin(step) * radius / 1000,
        120 - sin(step + 15) * radius / 1000,
    )
}

fn fuel(c: &mut Canvas<'_>, picture: &Picture) {
    let account = active_account(picture);
    for step in 0..=10 {
        let major = step % 5 == 0;
        let angle = -20 + step * 4;
        c.pixel_line(
            point(angle, 108),
            point(angle, if major { 90 } else { 98 }),
            if major { 5 } else { 3 },
            if step <= 2 { RED } else { WHITE },
        );
    }
    if let Some(left) = account.headline.left() {
        c.pixel_line(
            (120, 120),
            point(-20 + (i32::from(left) * 40 + 50) / 100, 81),
            7,
            AMBER,
        );
        c.disc(120, 120, 10, AMBER);
    } else {
        label(c, notice(account, account.headline), 122, 17, DIM);
    }
    label(c, &number(account.headline), 176, 34, WHITE);
    let name = fit_name(account.name.text(), Style::new(17, DIM), 140);
    label(c, &name, 199, 17, DIM);
    if matches!(account.headline, Limit::Stale { .. }) {
        label(c, "Last reading", 218, 12, AMBER);
    }
}

fn forecast(c: &mut Canvas<'_>, picture: &Picture) {
    let account = active_account(picture);
    let detail = picture.extras.detail;
    let valid = matches!(account.headline, Limit::Fresh { .. });
    let result = if valid {
        detail.forecast
    } else {
        Forecast::Unavailable
    };
    if valid && account.headline.left() == Some(0) {
        eyes(c, 66, true, WHITE);
        label(c, "Limit used", 150, 26, AMBER);
        if let Some(minute) = detail.reset_minute {
            let reset = time_context(minute, detail.reset_weekday, picture.extras.twelve_hour);
            let mut caption = String::<32>::new();
            let _ = write!(caption, "Resets {reset}");
            label(c, &caption, 184, 15, DIM);
        }
        label(
            c,
            &fit_name(account.name.text(), Style::new(18, DIM), 160),
            111,
            18,
            DIM,
        );
        return;
    }
    match result {
        Forecast::MayRunOut(minute) => {
            eyes(c, 66, true, WHITE);
            label(
                c,
                &time_context(minute, detail.forecast_weekday, picture.extras.twelve_hour),
                148,
                27,
                AMBER,
            );
            label(c, "May run out", 173, 18, WHITE);
        }
        Forecast::Lasts => {
            expression(c, Face::Happy, 66, 65);
            label(c, "Likely lasts", 148, 28, GREEN);
            label(c, "At this pace", 173, 18, WHITE);
        }
        Forecast::Learning => {
            expression(c, Face::Wide, 66, 55);
            label(c, "Too early to tell", 147, 22, WHITE);
            let mut caption = String::<28>::new();
            let hint = match (detail.headline, detail.forecast_weekday) {
                (_, Some(0)) => "Waiting for a new reading",
                (LimitKind::Week, weekday) => {
                    if let Some(day) = weekday.and_then(weekday_name) {
                        let _ = write!(caption, "Check from {day}");
                        &caption
                    } else {
                        "After the first day"
                    }
                }
                (LimitKind::FiveHours, _) => "Needs about 20 min of use",
                _ => "Waiting for more readings",
            };
            label(c, hint, 173, 14, DIM);
        }
        Forecast::Unavailable => {
            expression(c, Face::Sleep, 66, 65);
            label(c, "No estimate", 148, 26, WHITE);
            let note = if valid {
                "Reset or window unknown"
            } else {
                notice(account, account.headline)
            };
            label(c, note, 173, 14, DIM);
        }
    }
    label(
        c,
        &fit_name(account.name.text(), Style::new(18, DIM), 160),
        111,
        18,
        DIM,
    );
    if valid {
        if let Some(minute) = detail.reset_minute {
            let reset = time_context(minute, detail.reset_weekday, picture.extras.twelve_hour);
            let mut caption = String::<32>::new();
            let _ = write!(caption, "Resets {reset}");
            label(c, &caption, 197, 14, DIM);
        }
    }
}

fn extra_clock(c: &mut Canvas<'_>, picture: &Picture) {
    let Some(local) = picture.time else {
        card(c, "Clock", "Waiting for PC time", "", BLUE);
        return;
    };
    if picture.screen == Screen::Hands {
        for step in 0..12 {
            let major = step % 3 == 0;
            let angle = step * 5;
            c.pixel_line(
                point(angle, 109),
                point(angle, if major { 92 } else { 100 }),
                if major { 5 } else { 3 },
                WHITE,
            );
        }
        let minute = i32::from(local.time.minute);
        c.pixel_line(
            (120, 120),
            point(i32::from(local.time.hour) * 5 + minute / 12, 54),
            9,
            WHITE,
        );
        c.pixel_line((120, 120), point(minute, 83), 6, WHITE);
        c.pixel_line(
            (120, 120),
            point(i32::from(local.time.second), 90),
            3,
            AMBER,
        );
        c.disc(120, 120, 7, AMBER);
    } else {
        let limit = active_account(picture).headline;
        progress_ring(c, 109, 12, limit.left(), limit.left().map_or(DIM, color));
        let total = u16::from(local.time.hour) * 60 + u16::from(local.time.minute);
        let (text, period) = time_text(total, picture.extras.twelve_hour);
        label(c, &text, 134, 51, WHITE);
        label(c, period, 151, 14, DIM);
        if !picture.show_date {
            if let Limit::NoLimit { tokens } = limit {
                label(c, &tokens_today(tokens), 175, 14, DIM);
            } else if matches!(limit, Limit::Unavailable { .. }) {
                label(c, LIMITS_UNAVAILABLE, 177, 15, DIM);
            } else if picture.usage.count == 0 || limit.left().is_none() {
                label(c, "Usage unknown", 177, 16, DIM);
            } else if matches!(limit, Limit::Stale { .. }) {
                label(c, "Last reading", 177, 16, AMBER);
            } else {
                let mut text = String::<28>::new();
                let readout = number(limit);
                let style = Style::new(16, DIM);
                let budget = 184 - crate::font::width(&readout, style.size, style.bold) / U;
                let name = fit_name(active_account(picture).name.text(), style, budget);
                let _ = write!(text, "{name} {readout}");
                label(c, &text, 177, 16, DIM);
            }
        }
    }
    if picture.show_date {
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        if let Some(month) = months.get(usize::from(local.month).wrapping_sub(1)) {
            let mut text = String::<12>::new();
            let _ = write!(text, "{} {month}", local.day);
            c.round_rect(81, 158, 78, 22, 7, BG);
            label(c, &text, 176, 17, AMBER);
        }
    }
}

fn focus(c: &mut Canvas<'_>, picture: &Picture) {
    let focus = picture.extras.focus;
    progress_ring(c, 108, 12, Some((focus.seconds / 15).min(100) as u8), BLUE);
    if focus.running {
        eyes(c, 72, false, WHITE);
    } else {
        expression(c, Face::Sleep, 72, 55);
    }
    let mut time = String::<8>::new();
    let _ = write!(time, "{:02}:{:02}", focus.seconds / 60, focus.seconds % 60);
    label(c, &time, 143, 42, WHITE);
    label(
        c,
        if focus.running {
            "Double tap to pause"
        } else if focus.seconds == 0 || !focus.started {
            "Double tap to start"
        } else {
            "Double tap to resume"
        },
        172,
        16,
        DIM,
    );
    if focus.started {
        label(c, "Hold to reset", 192, 14, DIM);
    }
}

fn moving_text(c: &mut Canvas<'_>, text: &str, (y, width): (i32, i32), style: Style, time: u64) {
    let width = width * U;
    if crate::font::width(text, style.size, style.bold) <= width {
        c.text(text, 120, y, style);
        return;
    }
    let mut end = text.len();
    while crate::font::width(&text[..end], style.size, style.bold) > width {
        end -= 1;
    }
    let travel = text.len() - end;
    let step = (time / 175) as usize % (travel + 16);
    let start = step.saturating_sub(8).min(travel);
    let mut end = start + 1;
    while end < text.len()
        && crate::font::width(&text[start..=end], style.size, style.bold) <= width
    {
        end += 1;
    }
    c.text(&text[start..end], 120, y, style);
}

fn music(c: &mut Canvas<'_>, picture: &Picture, time: u64) {
    let Some(media) = picture.extras.music else {
        card(c, "Music", "Waiting for your PC", "", BLUE);
        return;
    };
    let message = match media.state {
        MediaState::Unknown => "Music unavailable",
        MediaState::Stopped => "Nothing playing",
        MediaState::Playing => "Song playing",
        MediaState::Paused => "Song paused",
    };
    let level = if media.state == MediaState::Playing {
        i32::from(picture.extras.music_level.min(63))
    } else {
        0
    };
    for (i, weight) in [25, 46, 69, 87, 100, 87, 69, 46, 25]
        .into_iter()
        .enumerate()
    {
        let x = 55 + i as i32 * 15;
        let height = 6 + level * weight * 44 / 6_300;
        c.round_rect(
            x,
            78 - height / 2,
            10,
            height,
            3,
            if level == 0 { TRACK } else { BLUE },
        );
    }
    let title = media.title.text();
    moving_text(
        c,
        if title.is_empty() { message } else { title },
        (137, 191),
        Style::new(23, WHITE).bold(),
        time,
    );
    moving_text(
        c,
        media.artist.text(),
        (162, 175),
        Style::new(17, DIM),
        time,
    );
    match media.state {
        MediaState::Playing => {
            for x in [109, 129] {
                c.round_rect(x - 4, 180, 8, 25, 4, WHITE);
            }
        }
        MediaState::Paused => {
            for height in 0..=14 {
                c.pixel_line(
                    (110 + height * 24 / 14, 192 - (14 - height)),
                    (110 + height * 24 / 14, 192 + (14 - height)),
                    2,
                    WHITE,
                );
            }
        }
        _ => {}
    }
}

fn load(c: &mut Canvas<'_>, picture: &Picture) {
    let load = picture.extras.load.unwrap_or_default();
    let value = if picture.extras.memory {
        load.memory
    } else {
        load.cpu
    }
    .filter(|&v| v <= 100);
    progress_ring(c, 108, 12, value, BLUE);
    label(
        c,
        if picture.extras.memory {
            "Memory"
        } else {
            "Processor"
        },
        94,
        21,
        DIM,
    );
    if let Some(value) = value {
        let mut text = String::<8>::new();
        let _ = write!(text, "{value}%");
        label(c, &text, 148, 48, WHITE);
        if !picture.extras.memory {
            label(
                c,
                if load.high {
                    "Computer is busy"
                } else {
                    "Computer is fine"
                },
                176,
                17,
                if load.high { AMBER } else { GREEN },
            );
        }
    } else {
        label(c, "--", 144, 44, WHITE);
        label(c, "Reading unavailable", 177, 16, DIM);
    }
}

fn draw_welcome(c: &mut Canvas<'_>, welcome: Welcome) {
    expression(c, Face::Happy, 57, 60);
    label(c, "Welcome back", 100, 21, DIM);
    let mut text = String::<24>::new();
    if welcome.finished != 0 {
        let _ = write!(text, "{} finished", welcome.finished);
        label(c, &text, 132, 23, GREEN);
        text.clear();
    }
    if welcome.needs_you != 0 {
        let _ = write!(
            text,
            "{} need{} you",
            welcome.needs_you,
            if welcome.needs_you == 1 { "s" } else { "" }
        );
        label(c, &text, 161, 23, AMBER);
        text.clear();
    }
    if welcome.minutes == 0 {
        let _ = text.push_str("Away under a minute");
    } else {
        let _ = write!(text, "Away {} min", welcome.minutes);
    }
    label(c, &text, 192, 16, DIM);
}

fn control(c: &mut Canvas<'_>, status: ControlStatus) {
    match status {
        ControlStatus::MediaDispatched => card(c, "Media key sent", "", "", BLUE),
        ControlStatus::MediaPlaying => card(c, "Playing", "", "", BLUE),
        ControlStatus::MediaPaused => card(c, "Paused", "", "", BLUE),
        ControlStatus::MediaNoChange => card(c, "Media key sent", "No change seen", "", BLUE),
        ControlStatus::MediaNoPlayback => {
            card(c, "Media key sent", "No playback reported", "", BLUE)
        }
        ControlStatus::MediaNoReply => card(c, "No reply from PC", "", "", AMBER),
        ControlStatus::Unconfirmed => {
            card(c, "Not confirmed", "Check your PC", "", AMBER);
        }
        ControlStatus::Unavailable => card(c, "Unavailable", "On this computer", "", AMBER),
        ControlStatus::Locked => face_card(c, ("PC locked", "See you soon", ""), Face::Sleep),
        ControlStatus::AgentAttention => card(c, "Look at the taskbar", "", "", AMBER),
        ControlStatus::AgentOpened(host) => {
            let title = match host {
                AgentHost::Agent => "Agent opened",
                AgentHost::Orca => "Orca opened",
                AgentHost::WindowsTerminal => "Windows Terminal",
                AgentHost::VsCode => "VS Code opened",
                AgentHost::Claude => "Claude opened",
                AgentHost::Codex => "Codex opened",
            };
            let subtitle = if host == AgentHost::WindowsTerminal {
                "Opened on your PC"
            } else {
                "On your PC"
            };
            face_card(c, (title, subtitle, ""), Face::Happy);
        }
        ControlStatus::MicrophoneOn | ControlStatus::MicrophoneMuted => {
            let muted = status == ControlStatus::MicrophoneMuted;
            let tint = if muted { WHITE } else { GREEN };
            c.round_frame(102, 48, 36, 65, 17, 6, tint);
            c.path(
                "M86 92Q86 128 120 128Q154 128 154 92M120 128L120 148",
                7,
                tint,
            );
            if muted {
                c.pixel_line((78, 46), (162, 148), 9, RED);
            }
            label(
                c,
                if muted { "Mic muted" } else { "Mic on" },
                187,
                23,
                if muted { RED } else { GREEN },
            );
        }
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
    fn token_count_refresh_only_sends_the_changed_text_tiles() {
        let mut picture = Picture {
            link: LinkState::Connected(1),
            has_usage: true,
            screen: Screen::SeaA,
            usage: kivori_protocol::buoy::Usage {
                count: 1,
                ..Default::default()
            },
            ..Picture::default()
        };
        picture.usage.accounts[0].name = kivori_protocol::buoy::Name::from_text("OpenCode");
        picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 29_448 };
        assert!(!is_animated(&picture));
        let mut pixels = vec![0; crate::canvas::PIXELS];
        let mut tiles = crate::tiles::Tiles::new();
        let mut measure = |pixels: &[u16]| {
            let mut bytes = 0;
            tiles.changed(pixels, |block| {
                let width = usize::from(block.x1 - block.x0 + 1);
                let height = usize::from(block.y1 - block.y0 + 1);
                bytes += 2 * width * height;
                true
            });
            bytes
        };
        draw(&mut Canvas::new(&mut pixels), &picture, 0);
        assert_eq!(measure(&pixels), 115_200);
        draw(&mut Canvas::new(&mut pixels), &picture, 1_000);
        assert_eq!(measure(&pixels), 0);
        picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 29_992 };
        draw(&mut Canvas::new(&mut pixels), &picture, 2_000);
        let bytes = measure(&pixels);
        assert!((1..=4096).contains(&bytes));
        println!("Changed token count transmits {bytes} RGB565 bytes");
    }

    #[test]
    fn sea_a_secondary_limit_has_a_dark_outline_at_high_middle_and_low_water() {
        use kivori_protocol::buoy::{Name, Usage};

        let reading = |left| Limit::Fresh {
            left,
            valid_ms: 1000,
        };
        let mut picture = Picture {
            link: LinkState::Connected(1),
            has_usage: true,
            screen: Screen::SeaA,
            usage: Usage {
                count: 1,
                ..Usage::default()
            },
            ..Picture::default()
        };
        picture.extras.detail.headline = LimitKind::FiveHours;
        let mut pixels = vec![0; crate::canvas::PIXELS];
        let mut background = pixels.clone();
        let mut label_only = pixels.clone();
        for (level, baseline) in [(85, 174), (50, 208), (12, 208)] {
            picture.usage.accounts[0] = Account {
                name: Name::from_text("Claude"),
                headline: reading(level),
                five_hours: reading(level),
                week: Limit::Absent,
            };
            draw(&mut Canvas::new(&mut background), &picture, 0);
            picture.usage.accounts[0].week = reading(62);
            draw(&mut Canvas::new(&mut pixels), &picture, 0);

            // A plain label over the same water has no dark pixels outside the white strokes.
            label_only.copy_from_slice(&background);
            label(
                &mut Canvas::new(&mut label_only),
                "week 62%",
                baseline as i32,
                13,
                WHITE,
            );
            let area = (baseline - 16) * 240..(baseline + 4) * 240;
            assert!(
                pixels[area.clone()]
                    .iter()
                    .zip(&label_only[area])
                    .any(|(&actual, &plain)| actual == BG.0 && plain != BG.0),
                "outline missing at {level}% water"
            );
        }
    }

    #[test]
    fn dial_and_watch_draw_in_pixel_coordinates_and_music_labels_fit() {
        let mut pixels = vec![0; crate::canvas::PIXELS];
        let mut canvas = Canvas::new(&mut pixels);
        let dial = Picture {
            link: LinkState::Connected(1),
            screen: Screen::FuelDial,
            usage: kivori_protocol::buoy::Usage {
                count: 1,
                accounts: [Account {
                    headline: Limit::Fresh {
                        left: 50,
                        valid_ms: 1000,
                    },
                    ..Account::default()
                }; 12],
                ..Default::default()
            },
            ..Picture::default()
        };
        draw(&mut canvas, &dial, 0);
        assert_eq!(
            canvas.pixels()[60 * 240 + 120],
            AMBER.0,
            "needle above the hub"
        );
        assert_eq!(canvas.pixels()[17 * 240 + 120], WHITE.0, "dial tick");
        canvas = Canvas::new(&mut pixels);
        moving_text(
            &mut canvas,
            "Harbour Lights",
            (137, 191),
            Style::new(23, WHITE).bold(),
            0,
        );
        let label = canvas.text_boxes()[0];
        assert!(label.x1 - label.x0 > 80, "the entire title fits");
        assert!(label.x0 >= 22 && label.x1 <= 218);
        assert!(!canvas.lacked_a_glyph());
    }

    #[test]
    fn the_laugh_bounces_and_the_clock_blinks_on_the_sixth_second() {
        let pixels = |picture, time_ms| {
            let mut pixels = vec![0; crate::canvas::PIXELS];
            draw(&mut Canvas::new(&mut pixels), &picture, time_ms);
            pixels
        };
        let connected = Picture {
            link: LinkState::Connected(1),
            ..Picture::default()
        };
        let laugh = Picture {
            sign: Some(Sign::Tickle),
            ..connected
        };
        assert!(is_animated(&laugh));
        assert!(pixels(laugh, 0) != pixels(laugh, 132));
        let digital = |second| Picture {
            screen: Screen::Clock,
            time: Some(LocalTime {
                time: kivori_model::desk::ClockTime {
                    hour: 12,
                    minute: 34,
                    second,
                },
                month: 1,
                day: 1,
                weekday: 1,
            }),
            ..connected
        };
        assert!(pixels(digital(0), 0) != pixels(digital(1), 0));
        assert!(pixels(digital(1), 0) == pixels(digital(2), 0));
        assert!(pixels(digital(0), 0) == pixels(digital(6), 0));
    }

    #[test]
    fn a_sent_media_key_and_a_failed_key_show_different_results() {
        let render = |status| {
            let mut pixels = vec![0; crate::canvas::PIXELS];
            let mut canvas = Canvas::new(&mut pixels);
            control(&mut canvas, status);
            pixels
        };
        assert!(render(ControlStatus::MediaDispatched) != render(ControlStatus::Unconfirmed));
    }

    #[test]
    fn music_bars_only_change_tiles_above_the_track_title() {
        use crate::tiles::Tiles;
        use kivori_protocol::buoy::displays::Media;

        let mut pixels = vec![0; crate::canvas::PIXELS];
        let mut tiles = Tiles::new();
        let mut playing = Picture {
            screen: Screen::Music,
            link: LinkState::Connected(1),
            ..Picture::default()
        };
        playing.extras.music = Some(Media {
            state: MediaState::Playing,
            ..Media::default()
        });
        draw(&mut Canvas::new(&mut pixels), &playing, 0);
        tiles.changed(&pixels, |_| true);
        playing.extras.music_level = 63;
        draw(&mut Canvas::new(&mut pixels), &playing, 0);
        let mut bytes = 0;
        tiles.changed(&pixels, |block| {
            assert!(block.y1 < 128);
            bytes += 2 * u32::from(block.x1 - block.x0 + 1) * u32::from(block.y1 - block.y0 + 1);
            true
        });
        assert!(bytes > 0 && bytes <= 20_480, "{bytes} bytes");
    }

    #[test]
    fn alert_and_quiet_faces_have_the_draft_shapes() {
        let mut pixels = vec![0; crate::canvas::PIXELS];
        let mut canvas = Canvas::new(&mut pixels);
        let at = |c: &Canvas<'_>, x: usize, y: usize| c.pixels()[y * 240 + x];
        let connected = Picture {
            link: LinkState::Connected(1),
            ..Picture::default()
        };
        let quiet = Picture {
            sign: Some(Sign::Quiet),
            ..connected
        };
        draw(&mut canvas, &quiet, 0);
        assert_eq!(at(&canvas, 162, 54), AMBER.0, "crescent");
        let need = Alert {
            session: 1,
            id: 1,
            kind: AlertKind::NeedsYou,
            name: kivori_protocol::buoy::Name::from_text("Claude"),
        };
        draw(
            &mut canvas,
            &Picture {
                alert: Some(need),
                ..connected
            },
            0,
        );
        assert_eq!(at(&canvas, 86, 76), BG.0, "pupil");
        assert_eq!(at(&canvas, 86, 100), WHITE.0, "wide eye");
        assert_eq!(at(&canvas, 120, 14), AMBER.0, "14-pixel ring");
    }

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
