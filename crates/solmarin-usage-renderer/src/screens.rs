//! The board and PNG example draw the same 240×240 framebuffer.

use crate::asa::{Figure, Pose};
use crate::canvas::{Align, Canvas, Color, Part, Rect, Style, Tide, SCREEN, SIZE, U};
use crate::drops::Drops;
use crate::life::{Life, Moment, Step, Who};
use crate::picture::{Layer, LinkState, Picture, Screen, Sign, TouchMotion};
use crate::sea::Scene;
use crate::sea_text::{Prepared, SeaText};
use crate::shape::Shape;
use core::fmt::Write as _;
use heapless::String;
use solmarin_protocol::bobber::displays::{
    AgentHost, ControlStatus, Forecast, LimitKind, MediaState, Welcome,
};
use solmarin_protocol::bobber::{
    Account, AgentState, Alert, AlertKind, Limit, LocalTime, ResultKind,
};

// The brand's colours (navy sky, deep sea, Asa's blues).
const BG: Color = Color::rgb(0x0B_1220);
const ASA: Color = Color::rgb(0x55_B4E4);
const ASA_SIDE: Color = Color::rgb(0x2F_7FB5);
const ASA_FACE: Color = Color::rgb(0x86_D0F4);
const EYE: Color = Color::rgb(0x10_131A);
// Asa under water, and what moves in it.
const DEEP_ASA: Color = Color::rgb(0x35_8B98);
const DEEP_SIDE: Color = Color::rgb(0x1C_6774);
const DEEP_FACE: Color = Color::rgb(0x83_C4C7);
const SPLASH: Color = Color::rgb(0x96_E0DD);
const SEA: Color = Color::rgb(0x04_383D);
const SEA_EDGE: Color = Color::rgb(0x47_B9B5);
const WHITE: Color = Color::rgb(0xFF_FFFF);
const DIM: Color = Color::rgb(0xA7_A7B0);
const AMBER: Color = Color::rgb(0xFF_B547);
const RED: Color = Color::rgb(0xFF_6B6B);
const GREEN: Color = Color::rgb(0x5F_D38D);
const BLUE: Color = Color::rgb(0x86_D0F4);
const TRACK: Color = Color::rgb(0x26_3D56);
const LIMITS_UNAVAILABLE: &str = "Limits unavailable";

#[must_use]
pub fn is_animated(picture: &Picture) -> bool {
    matches!(picture.link, LinkState::Connected(_))
        && match picture.layer() {
            Layer::Sign(sign) => sign == Sign::Tickle,
            Layer::Display(Screen::LivingSea | Screen::SeaA) => {
                shows_sea(picture) && sea_water(picture) != Some(0)
            }
            Layer::Display(Screen::Music) => picture.extras.music.is_some_and(|music| {
                crate::font::width(music.title.text(), 23, true) > 191 * U
                    || crate::font::width(music.artist.text(), 17, false) > 175 * U
            }),
            _ => false,
        }
}

/// Whether the picture is the living sea of a limit, the one that moves with the water.
fn shows_sea(picture: &Picture) -> bool {
    matches!(
        picture.layer(),
        Layer::Display(Screen::LivingSea | Screen::SeaA)
    ) && picture.usage.count != 0
        && !matches!(
            active_account(picture).headline,
            Limit::NoLimit { .. } | Limit::Unavailable { .. }
        )
}

/// Whether there is a reason to draw this picture again soon: it moves, or Asa is still on her way
/// to the step of a new reading.
#[must_use]
pub fn is_moving(picture: &Picture, cache: &SeaText) -> bool {
    is_animated(picture) || (shows_sea(picture) && cache.life.changing())
}

/// Takes in a reading a display was told of before it draws it, so that a change starts at the
/// reading's own time.
pub fn observe(picture: &Picture, time_ms: u64, cache: &mut SeaText) {
    if shows_sea(picture) {
        if let Some(left) = sea_water(picture) {
            let told = picture.extras.sea_step.and_then(Step::from_code);
            cache.life.observe(sea_of(picture), left, told, time_ms);
        }
    }
}

/// What a display remembers of its sea, to be read while it draws the next picture.
#[derive(Clone, Copy)]
pub struct SeaMemory(Life);

impl SeaMemory {
    #[must_use]
    pub fn of(cache: &SeaText) -> Self {
        Self(cache.life)
    }

    /// The step this display shows Asa in on `picture`. Its report carries it: two points past a
    /// border count, so a display that started later cannot tell it from the reading.
    #[must_use]
    pub fn step(&self, picture: &Picture) -> Option<u8> {
        let left = sea_water(picture).filter(|_| shows_sea(picture))?;
        Some(self.0.step_for(sea_of(picture), left).code())
    }
}

/// How full the sea is: the week, or the only limit there is. A week whose reading has expired
/// may well be full again, so nothing stands in for it: the sea is then as without a number.
#[must_use]
pub fn sea_water(picture: &Picture) -> Option<u8> {
    match active_account(picture).week {
        Limit::Passed => None,
        week => week.left().or_else(|| sea_readout(picture).0.left()),
    }
}

/// Who the sea is of. Two accounts can be shown under one name, so it also counts which of them.
fn sea_of(picture: &Picture) -> Who {
    let at = picture.account.min(picture.usage.accounts.len() - 1);
    let name = picture.usage.accounts[at].name;
    let twin = picture.usage.accounts[..at]
        .iter()
        .filter(|other| other.name == name)
        .count() as u8;
    Who { name, twin }
}

pub fn draw(canvas: &mut Canvas<'_>, picture: &Picture, time_ms: u64) {
    draw_frame(canvas, picture, time_ms, None, false);
}

/// Draws the same picture, keeping the sea's stationary text between frames.
pub fn draw_cached(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    time_ms: u64,
    cache: &mut SeaText,
    storage: &mut [u16],
) {
    draw_frame(canvas, picture, time_ms, Some((cache, storage)), false);
}

/// Like [`draw_cached`], for a canvas that still holds what the last call with this cache left
/// there: on the sea only what moves is drawn again. The pixels are the same either way.
pub fn draw_next(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    time_ms: u64,
    cache: &mut SeaText,
    storage: &mut [u16],
) {
    draw_frame(canvas, picture, time_ms, Some((cache, storage)), true);
}

/// A display's word cache and the pixels it keeps them in.
type Kept<'a> = Option<(&'a mut SeaText, &'a mut [u16])>;

fn draw_frame(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    time_ms: u64,
    mut cache: Kept<'_>,
    keeps_picture: bool,
) {
    // Only the sea sets this again, so any other picture makes the next sea a whole one.
    let previous = cache
        .as_mut()
        .and_then(|(cache, _)| cache.shown.take())
        .filter(|_| keeps_picture && picture.motion == TouchMotion::Still);
    let lent = cache
        .as_mut()
        .map(|(cache, pixels)| (&mut **cache, &mut **pixels));
    draw_picture(canvas, picture, time_ms, lent, previous);
    match picture.motion {
        TouchMotion::Still => return,
        TouchMotion::Nudge => canvas.shift_x(-3, BG),
        TouchMotion::Slide(pixels) => canvas.shift_x(pixels, BG),
    }
    // A shifted picture is nothing to draw the next one over.
    if let Some((cache, _)) = cache {
        cache.shown = None;
    }
}

fn draw_picture(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    time_ms: u64,
    cache: Kept<'_>,
    previous: Option<Scene>,
) {
    // The sea clears just the parts it draws again.
    if !shows_sea(picture) {
        canvas.clear(BG);
    }
    match picture.layer() {
        Layer::Sign(sign) => draw_sign(canvas, sign, time_ms),
        Layer::Offline => draw_offline(canvas, picture.link),
        Layer::Welcome(welcome) => draw_welcome(canvas, welcome),
        Layer::Alert(alert) => draw_alert(canvas, alert),
        Layer::Display(screen) => {
            draw_display(canvas, picture, screen, time_ms, cache, previous);
        }
    }
}

fn draw_offline(canvas: &mut Canvas<'_>, link: LinkState) {
    match link {
        LinkState::Connected(_) => {}
        LinkState::Waiting => card(
            canvas,
            "Waiting for Solmarin",
            "Open Solmarin on your PC",
            "",
            BLUE,
        ),
        LinkState::Closed => card(canvas, "Solmarin is closed", "Open it on your PC", "", BLUE),
        LinkState::Sleeping => face_card(canvas, ("PC is asleep", "", ""), Face::Sleep),
        LinkState::UpdateApp => card(canvas, "Update Solmarin", "On your PC", "", AMBER),
        LinkState::UpdateBobber => {
            card(canvas, "Update Bobber", "In Solmarin on your PC", "", AMBER)
        }
        LinkState::Updating => card(canvas, "Updating Bobber", "", "", BLUE),
    }
}

fn draw_display(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    screen: Screen,
    time_ms: u64,
    cache: Kept<'_>,
    previous: Option<Scene>,
) {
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
                    "in Solmarin on your PC",
                    BLUE,
                );
            } else {
                card(canvas, "AI usage", "Waiting for readings", "", BLUE);
            }
        }
        Screen::LivingSea | Screen::SeaA
            if matches!(active_account(picture).headline, Limit::NoLimit { .. }) =>
        {
            no_limit_sea(canvas, active_account(picture));
        }
        Screen::Rings | Screen::FuelDial | Screen::Forecast
            if matches!(active_account(picture).headline, Limit::NoLimit { .. }) =>
        {
            let account = active_account(picture);
            if let Limit::NoLimit { tokens } = account.headline {
                let name_style = Style::new(17, DIM);
                let (name, name_style) = fit_name_at(account.name.text(), name_style, 155);
                label(canvas, &name, 79, name_style.size, DIM);
                label(canvas, "No limit", 129, 30, WHITE);
                label(canvas, &tokens_today(tokens), 157, 16, DIM);
            }
        }
        Screen::LivingSea | Screen::SeaA | Screen::Rings | Screen::FuelDial | Screen::Forecast
            if matches!(active_account(picture).headline, Limit::Unavailable { .. }) =>
        {
            let account = active_account(picture);
            if let Limit::Unavailable { last, tokens } = account.headline {
                let name_style = Style::new(17, DIM);
                let (name, name_style) = fit_name_at(account.name.text(), name_style, 155);
                label(canvas, &name, 75, name_style.size, DIM);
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
        Screen::LivingSea | Screen::SeaA => living_sea(canvas, picture, time_ms, cache, previous),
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

fn fit_name_at(text: &str, style: Style, pixels: i32) -> (String<17>, Style) {
    if crate::font::width(text, style.size, style.bold) <= pixels * U {
        return (fit_name(text, style, pixels), style);
    }
    for size in (11..style.size).rev() {
        if crate::font::width(text, size, style.bold) <= pixels * U {
            let smaller = Style { size, ..style };
            return (fit_name(text, smaller, pixels), smaller);
        }
    }
    (fit_name(text, style, pixels), style)
}

/// Asa's face: the dark parts on the pale disc in the middle of the starfish.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mood {
    Calm,
    Content,
    Worried,
    Happy,
    Asleep,
    Surprised,
}

/// The approved starfish's corners around its middle, in the drawing's units: tips and the
/// notches between them, clockwise from the top.
const STAR: [(i32, i32); 10] = [
    (0, -82),
    (26, -28),
    (80, -24),
    (44, 10),
    (64, 68),
    (0, 42),
    (-64, 68),
    (-44, 10),
    (-80, -24),
    (-26, -28),
];
/// From the middle to the top of the top tip, its round edge included, in those units.
const STAR_TOP: i32 = 97;

/// A length of the drawing in sub-pixels, for an Asa whose top tip is `radius` pixels up.
fn units(value: i32, radius: i32) -> i32 {
    value * radius * U / STAR_TOP
}

/// The same in whole pixels, for a positive length.
fn length(value: i32, radius: i32) -> i32 {
    (value * radius + STAR_TOP / 2) / STAR_TOP
}

/// A filled star with rounded corners around (120, `middle` sub-pixels).
fn star(c: &mut Canvas<'_>, middle: i32, radius: i32, depth: i32, tilt: (i32, i32), color: Color) {
    let round = length(30, radius);
    let points = STAR.map(|(x, y)| {
        let (x, y) = crate::sea::rotate(
            units(x, radius),
            units(y, radius) + units(depth, radius),
            tilt,
        );
        (120 * U + x, middle + y)
    });
    let edge = round * U / 2;
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (x, y) in points {
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x), bottom.max(y));
    }
    c.figure(Rect {
        x0: (left - edge) / U,
        y0: (top - edge) / U,
        x1: (right + edge - 1) / U,
        y1: (bottom + edge - 1) / U,
    });
    for row in (top / U)..=(bottom / U) {
        let line = row * U + U / 2;
        let mut crossings = [0_i32; 10];
        let mut count = 0;
        for (at, &(ax, ay)) in points.iter().enumerate() {
            let (bx, by) = points[(at + 1) % points.len()];
            if (ay <= line) != (by <= line) {
                crossings[count] = ax + (bx - ax) * (line - ay) / (by - ay);
                count += 1;
            }
        }
        crossings[..count].sort_unstable();
        for &[from, to] in crossings[..count].as_chunks::<2>().0 {
            c.row(row, from / U, to / U, color);
        }
    }
    // The outline rounds the tips and smooths the edges.
    for (at, &from) in points.iter().enumerate() {
        c.line(from, points[(at + 1) % points.len()], round, color);
    }
}

/// Asa, the starfish, with her middle at (120, `cy`) and her top tip `radius` pixels up.
fn asa(c: &mut Canvas<'_>, cy: i32, radius: i32, mood: Mood) {
    posed_asa(c, cy * U, radius, mood, 0);
}

fn posed_asa(c: &mut Canvas<'_>, middle: i32, radius: i32, mood: Mood, turn: i32) {
    let tilt = crate::sea::orientation(turn);
    star(c, middle, radius, 9, tilt, ASA_SIDE);
    star(c, middle, radius, 0, tilt, ASA);
    c.disc_subpixel(120 * U, middle, length(40, radius) * U, ASA_FACE);
    let at = |x: i32, y: i32| {
        let (x, y) = crate::sea::rotate(units(x, radius), units(y, radius), tilt);
        (120 * U + x, middle + y)
    };
    let thick = |value: i32| length(value, radius).max(2);
    for side in [-1, 1] {
        let x = side * 16;
        match mood {
            Mood::Asleep => c.line(at(side * 9, -5), at(side * 23, -5), thick(7), EYE),
            Mood::Happy => {
                c.line(at(x - 7, -1), at(x, -9), thick(7), EYE);
                c.line(at(x, -9), at(x + 7, -1), thick(7), EYE);
            }
            // A capsule: a short line with round ends.
            _ => {
                let half = if mood == Mood::Surprised { 8 } else { 6 };
                c.line(at(x, -4 - half), at(x, -4 + half), thick(14), EYE);
            }
        }
        if mood == Mood::Worried {
            c.line(at(side * 24, -23), at(side * 10, -27), thick(5), EYE);
        }
    }
    match mood {
        Mood::Content | Mood::Happy => {
            let smile = [(-9, 18), (-5, 21), (0, 22), (5, 21), (9, 18)];
            for pair in smile.windows(2) {
                c.line(
                    at(pair[0].0, pair[0].1),
                    at(pair[1].0, pair[1].1),
                    thick(5),
                    EYE,
                );
            }
        }
        Mood::Surprised => {
            let (x, y) = crate::sea::rotate(0, length(21, radius) * U, tilt);
            c.disc_subpixel(120 * U + x, middle + y, length(8, radius) * U, EYE);
            c.disc_subpixel(120 * U + x, middle + y, length(4, radius) * U, ASA_FACE);
        }
        _ => {}
    }
}

/// Asa on a card: her lower tips end above the title.
const CARD_Y: i32 = 74;
const CARD_RADIUS: i32 = 46;

/// Asa above a forecast, clear of the account name under her.
const FORECAST_Y: i32 = 56;
const FORECAST_RADIUS: i32 = 34;

fn card(c: &mut Canvas<'_>, title: &str, sub: &str, second: &str, color: Color) {
    // A card in the warning colour is one Asa is worried about.
    let mood = if color == AMBER {
        Mood::Worried
    } else {
        Mood::Calm
    };
    asa(c, CARD_Y, CARD_RADIUS, mood);
    card_text(c, (title, sub, second));
}

enum Face {
    Happy,
    Sleep,
    Wide,
}

fn expression(c: &mut Canvas<'_>, face: Face, y: i32, scale: i32) {
    let mood = match face {
        Face::Happy => Mood::Happy,
        Face::Sleep => Mood::Asleep,
        Face::Wide => Mood::Surprised,
    };
    let radius = (50 * scale / 100).min(54);
    asa(c, y - 4, radius, mood);
}

fn face_card(c: &mut Canvas<'_>, text: (&str, &str, &str), face: Face) {
    expression(c, face, CARD_Y + 4, CARD_RADIUS * 2);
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
            let y = 92 + bob(time, 404, 5);
            expression(c, Face::Happy, y, 108);
        }
        Sign::Pending => card(c, "One moment", "", "", BLUE),
        Sign::NotConfirmed => card(c, "Not confirmed", "Check Solmarin on your PC", "", AMBER),
        Sign::FocusDone => face_card(c, ("Focus complete", "Well done!", ""), Face::Happy),
        Sign::FocusReset => card(c, "Timer reset", "25:00", "", BLUE),
        Sign::Control(status) => control(c, status),
        Sign::Result(result) => match result {
            ResultKind::AgentOpened => {
                face_card(c, ("Agent opened", "On your PC", ""), Face::Happy)
            }
            ResultKind::SolmarinOpened => {
                face_card(c, ("Solmarin opened", "On your PC", ""), Face::Happy)
            }
            ResultKind::SolmarinWaiting => {
                card(c, "Solmarin is waiting", "Look on your PC", "", AMBER)
            }
            ResultKind::RemindLater => {
                face_card(c, ("OK, later", "Back in 10 min", ""), Face::Sleep)
            }
            ResultKind::Unavailable => {
                card(c, "Not confirmed", "Check Solmarin on your PC", "", AMBER)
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
    if alert.kind == AlertKind::LimitReset {
        reset_sea(c, alert);
        return;
    }
    c.ring(120, 120, 112, width, color);
    match alert.kind {
        AlertKind::NeedsYou => expression(c, Face::Wide, 88, 100),
        AlertKind::Finished => expression(c, Face::Happy, 88, 100),
        _ => asa(c, 84, 50, Mood::Worried),
    }
    let style = Style::new(23, WHITE).bold();
    let (name, name_style) = fit_name_at(alert.name.text(), style, 190);
    c.text(&name, 120, 150, name_style);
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

const SEA_ASA: i32 = 59;

/// The size of the big figure on the sea.
const NUMBER: i32 = 50;
const RING_NUMBER: i32 = 46;

/// Motion of the water in the static reset and unlimited-token scenes.
const WAVE_SWING: i32 = 5;

fn wave(level: i32, time: u64, x: i32) -> i32 {
    const HALF: i32 = 60 * U;
    let along = (x + (time % 5000) as i32 * (2 * HALF) / 5000) % (2 * HALF);
    let phase = along % HALF;
    let sign = if along < HALF { -1 } else { 1 };
    level * U + sign * (2 * WAVE_SWING - 2) * U * phase * (HALF - phase) / (HALF * HALF / 2)
}

/// Asa is dry above the sampled water line and sea-coloured below it.
fn asa_in_sea(
    c: &mut Canvas<'_>,
    water: Option<[i16; SIZE as usize]>,
    cy: i32,
    mood: Mood,
    tilt: i32,
) {
    let height = |x: i32| i32::from(water.as_ref().expect("water height")[x as usize / U as usize]);
    if let Some(surface) = water {
        c.water(119, SEA, height);
        c.set_tide(Some(Tide {
            surface,
            under: [
                (ASA, DEEP_ASA),
                (ASA_SIDE, DEEP_SIDE),
                (ASA_FACE, DEEP_FACE),
            ],
        }));
    }
    posed_asa(c, cy, SEA_ASA, mood, tilt);
    c.set_tide(None);
    if water.is_some() {
        c.water_line(119, 3, SEA_EDGE, height);
    }
}

const SEA_TEXT_OUTLINE: i32 = 4;
/// The box of something that is not there.
const NO_AREA: Rect = Rect {
    x0: 0,
    y0: 1,
    x1: 0,
    y1: 0,
};

/// The number and its labels under Asa, each with a dark edge. The edges go down first, so that
/// none of them cuts into the line above.
fn sea_words(c: &mut Canvas<'_>, lines: &crate::sea_text::Labels<'_>) {
    for &(text, y, style) in lines {
        let edge = Style {
            grow: SEA_TEXT_OUTLINE,
            color: BG,
            ..style
        };
        c.text(text, 120, y, edge);
    }
    for &(text, y, style) in lines {
        c.text(text, 120, y, style);
    }
}

/// Fits the name to the chord at the lowest possible ink, including stroke and antialiasing.
fn sea_name(text: &str, y: i32, style: Style, radius: i32) -> (String<17>, Style) {
    let outlined = Style {
        grow: SEA_TEXT_OUTLINE,
        ..style
    };
    let budget = |size| {
        let edge = Style { size, ..outlined }.half_width() + U / 2;
        let bottom = (y - 120) * U + crate::font::down(18 - crate::font::BASELINE, size) + edge;
        let half = ((radius * U).pow(2) - bottom.pow(2))
            .max(0)
            .unsigned_abs()
            .isqrt() as i32;
        (2 * (half - edge) / U).clamp(0, 140)
    };
    for size in (11..=style.size).rev() {
        if crate::font::width(text, size, style.bold) <= budget(size) * U {
            let fitted = Style { size, ..style };
            return (fit_name(text, fitted, budget(size)), fitted);
        }
    }
    (fit_name(text, style, budget(style.size)), style)
}

fn sea_readout(picture: &Picture) -> (Limit, &'static str) {
    let account = active_account(picture);
    let (week, five) = (account.week.left(), account.five_hours.left());
    if picture.screen == Screen::SeaA
        || (week.is_none() && five.is_none() && account.headline.left().is_some())
    {
        (account.headline, kind_label(picture.extras.detail.headline))
    } else if five.is_some_and(|five| week.is_none_or(|week| five < week)) {
        (account.five_hours, "5h")
    } else {
        (account.week, "week")
    }
}

fn living_sea(
    c: &mut Canvas<'_>,
    picture: &Picture,
    time: u64,
    mut cache: Kept<'_>,
    previous: Option<Scene>,
) {
    let account = active_account(picture);
    let labels = picture.screen == Screen::SeaA;
    let five = account.five_hours.left();
    let (shown, kind) = sea_readout(picture);
    let level = sea_water(picture);
    let left = shown.left();
    let note = notice(account, shown);
    let other = sea_limit_line(kind, account);
    let third = if note.is_empty() { &other } else { note };
    // A third line moves the number up; a note needs the most room inside the round screen.
    let has_ring = !labels && five.is_some();
    let (number_y, label_y, third_y) = if !note.is_empty() || has_ring {
        if has_ring {
            (176, 193, 209)
        } else {
            (180, 199, 217)
        }
    } else if !third.is_empty() {
        (188, 207, 224)
    } else {
        (196, 216, 224)
    };

    // The figure itself turns amber when low and coral when used up.
    let tint = match left {
        Some(0) => RED,
        Some(..=20) => AMBER,
        _ => WHITE,
    };
    let style = if has_ring {
        Style::new(14, WHITE).bold()
    } else {
        Style::new(16, WHITE).bold()
    };
    let (name, name_style) = sea_name(
        account.name.text(),
        label_y,
        style,
        if has_ring { 108 } else { 120 },
    );
    let shown_value = number(shown);
    let lines = [
        (
            shown_value.as_str(),
            number_y,
            Style::new(if has_ring { RING_NUMBER } else { NUMBER }, tint).bold(),
        ),
        (name.as_str(), label_y, name_style),
        (third, third_y, Style::new(13, WHITE).bold()),
    ];
    let prepared = cache.as_mut().map_or(Prepared::No, |(cache, pixels)| {
        cache.prepare(c, pixels, &lines, sea_words)
    });
    // With a number Asa is in the step of the water; without one she is as ever.
    let ring = five.filter(|_| !labels);
    let moment: Option<Moment> = level.map(|level| {
        let mut fresh = Life::new();
        let life = cache
            .as_mut()
            .map_or(&mut fresh, |(cache, _)| &mut cache.life);
        let told = picture.extras.sea_step.and_then(Step::from_code);
        life.observe(sea_of(picture), level, told, time);
        life.moment(time).unwrap_or(Moment::settled_at(level))
    });
    let line = moment.and_then(|moment| crate::sea::level(moment.water, ring.is_some()));
    let water = line.map(|line| crate::sea::columns(line, time));
    let pose = moment.map_or_else(|| Pose::plain(time), |moment| Pose::living(&moment, time));
    let drops = moment.map(|moment| Drops::new(&pose, &moment, line));
    let figure = Figure::new(pose);
    let scene = Scene {
        level: line,
        asa: figure.bounds(),
        drops: drops.as_ref().map_or([NO_AREA; 7], Drops::bounds),
        ring,
    };
    let (parts, whole);
    let areas: &[Rect] =
        match previous.filter(|before| prepared == Prepared::Kept && before.ring == scene.ring) {
            Some(before) => {
                parts = scene.changed(&before);
                &parts
            }
            None => {
                whole = [SCREEN];
                &whole
            }
        };
    let mut shape = Shape::new();
    c.finished(Part::Setup);
    for &area in areas.iter().filter(|area| area.y0 <= area.y1) {
        c.set_clip(area);
        c.clear(BG);
        c.finished(Part::Clear);
        if let Some(water) = &water {
            c.water(119, SEA, |x| i32::from(water[x as usize / U as usize]));
        }
        c.finished(Part::Water);
        figure.body(c, &mut shape, water.as_ref());
        c.finished(Part::Asa);
        if let Some(water) = &water {
            c.water_line(119, 3, SEA_EDGE, |x| {
                i32::from(water[x as usize / U as usize])
            });
        }
        c.finished(Part::Line);
        // Her face goes over the line, and what drifts round her over both.
        figure.face(c, &mut shape);
        if let Some(drops) = &drops {
            drops.draw(c, &mut shape);
        }
        c.finished(Part::Asa);
        if let Some(five) = scene.ring {
            c.gauge(
                120,
                120,
                112,
                8,
                i32::from(five) * 65536 / 100,
                if five <= 20 { AMBER } else { BLUE },
                TRACK,
            );
        }
        c.finished(Part::Ring);
        match &cache {
            Some((cache, pixels)) if prepared != Prepared::No => {
                cache.paint(c, pixels);
            }
            _ => sea_words(c, &lines),
        }
        c.finished(Part::Words);
    }
    c.set_clip(SCREEN);
    if let Some((cache, _)) = cache {
        cache.shown = (prepared != Prepared::No).then_some(scene);
    }
}

/// An account without a limit: calm water, and the tokens used today.
fn no_limit_sea(c: &mut Canvas<'_>, account: &Account) {
    let Limit::NoLimit { tokens } = account.headline else {
        return;
    };
    let water = core::array::from_fn(|x| wave(138, 0, x as i32 * U + U / 2) as i16);
    asa_in_sea(c, Some(water), 82 * U, Mood::Content, 0);
    let small = Style::new(13, WHITE).bold();
    let (name, name_style) = sea_name(account.name.text(), 221, small, 120);
    sea_words(
        c,
        &[
            (&compact(tokens), 188, Style::new(NUMBER, WHITE).bold()),
            ("tokens today", 207, Style::new(16, WHITE).bold()),
            (&name, 221, name_style),
        ],
    );
}

/// A limit that just came back: low water, a splash, and Asa above it.
fn reset_sea(c: &mut Canvas<'_>, alert: Alert) {
    let water = core::array::from_fn(|x| wave(138, 0, x as i32 * U + U / 2) as i16);
    asa_in_sea(c, Some(water), 72 * U, Mood::Content, 0);
    for (x, y, radius) in [(63, 130, 4), (74, 118, 3), (164, 120, 3), (177, 131, 4)] {
        c.disc(x, y, radius, SPLASH);
    }
    let name = Style::new(14, WHITE).bold();
    let (name, name_style) = fit_name_at(alert.name.text(), name, 140);
    sea_words(
        c,
        &[
            ("100%", 188, Style::new(NUMBER, WHITE).bold()),
            (&name, 207, name_style),
            ("limit reset", 224, Style::new(13, BLUE).bold()),
        ],
    );
}

fn compact(tokens: u64) -> String<15> {
    let mut text = String::new();
    let (unit, letter) = match tokens {
        0..=999 => (1, ""),
        1_000..=999_999 => (1_000, "K"),
        1_000_000..=999_999_999 => (1_000_000, "M"),
        _ => (1_000_000_000, "B"),
    };
    if unit == 1 || tokens / unit >= 100 {
        let _ = write!(text, "{}{letter}", tokens / unit);
    } else {
        let _ = write!(
            text,
            "{}.{}{letter}",
            tokens / unit,
            tokens % unit * 10 / unit
        );
    }
    text
}

fn accounts(c: &mut Canvas<'_>, picture: &Picture) {
    label(c, "All accounts", 48, 18, DIM);
    let accounts = &picture.usage.accounts
        [..usize::from(picture.usage.count).min(picture.usage.accounts.len())];
    for (row, account) in accounts.iter().skip(picture.page * 3).take(3).enumerate() {
        let y = 77 + row as i32 * 47;
        let mut text = Style::new(16, WHITE);
        text.align = Align::Left;
        let (name, name_style) = fit_name_at(account.name.text(), text, 102);
        c.text(&name, 44, y, name_style);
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
    let mood = if local.time.second.is_multiple_of(6) {
        Mood::Asleep
    } else {
        Mood::Calm
    };
    asa(c, 62, 34, mood);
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

fn sea_limit_line(kind: &str, account: &Account) -> String<28> {
    let mut line = String::new();
    let (main, other) = match kind {
        "5h" => (kind, account.week),
        "week" => (kind, account.five_hours),
        _ => (kind, Limit::Absent),
    };
    let _ = line.push_str(main);
    if other.left().is_some() {
        let _ = write!(
            line,
            ", {} {}",
            if main == "5h" { "week" } else { "5h" },
            number(other)
        );
    }
    line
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
    let outer = account.week.left().or_else(|| {
        (account.five_hours == Limit::Absent)
            .then(|| account.headline.left())
            .flatten()
    });
    progress_ring(c, 106, 16, outer, outer.map_or(DIM, color));
    if account.five_hours != Limit::Absent {
        progress_ring(c, 87, 7, account.five_hours.left(), BLUE);
    }
    let name_style = Style::new(19, DIM);
    let (name, name_style) = fit_name_at(account.name.text(), name_style, 145);
    label(c, &name, 84, name_style.size, DIM);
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
    let name_style = Style::new(17, DIM);
    let (name, name_style) = fit_name_at(account.name.text(), name_style, 140);
    label(c, &name, 199, name_style.size, DIM);
    if account.headline.left().is_some() && picture.extras.detail.headline == LimitKind::Other {
        let stale = matches!(account.headline, Limit::Stale { .. });
        label(
            c,
            if stale {
                "limit, last reading"
            } else {
                "limit"
            },
            218,
            12,
            if stale { AMBER } else { DIM },
        );
    } else if matches!(account.headline, Limit::Stale { .. }) {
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
        asa(c, FORECAST_Y, FORECAST_RADIUS, Mood::Worried);
        label(c, "Limit used", 150, 26, AMBER);
        if let Some(minute) = detail.reset_minute {
            let reset = time_context(minute, detail.reset_weekday, picture.extras.twelve_hour);
            let mut caption = String::<32>::new();
            let _ = write!(caption, "Resets {reset}");
            label(c, &caption, 184, 15, DIM);
        }
        let name_style = Style::new(18, DIM);
        let (name, name_style) = fit_name_at(account.name.text(), name_style, 160);
        label(c, &name, 111, name_style.size, DIM);
        return;
    }
    match result {
        Forecast::MayRunOut(minute) => {
            asa(c, FORECAST_Y, FORECAST_RADIUS, Mood::Worried);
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
            asa(c, FORECAST_Y, FORECAST_RADIUS, Mood::Happy);
            label(c, "Likely lasts", 148, 28, GREEN);
            label(c, "At this pace", 173, 18, WHITE);
        }
        Forecast::Learning => {
            asa(c, FORECAST_Y, FORECAST_RADIUS, Mood::Surprised);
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
            asa(c, FORECAST_Y, FORECAST_RADIUS, Mood::Asleep);
            label(c, "No estimate", 148, 26, WHITE);
            let note = if valid {
                "Reset or window unknown"
            } else {
                notice(account, account.headline)
            };
            label(c, note, 173, 14, DIM);
        }
    }
    let name_style = Style::new(18, DIM);
    let (name, name_style) = fit_name_at(account.name.text(), name_style, 160);
    label(c, &name, 111, name_style.size, DIM);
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
        // Under the hands, as on a watch dial.
        if picture.show_date {
            date_box(c, local);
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
                let (name, name_style) =
                    fit_name_at(active_account(picture).name.text(), style, budget);
                let _ = write!(text, "{name} {readout}");
                label(c, &text, 177, name_style.size, DIM);
            }
        }
        if picture.show_date {
            date_box(c, local);
        }
    }
}

fn date_box(c: &mut Canvas<'_>, local: LocalTime) {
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

fn focus(c: &mut Canvas<'_>, picture: &Picture) {
    let focus = picture.extras.focus;
    progress_ring(c, 108, 12, Some((focus.seconds / 15).min(100) as u8), BLUE);
    if focus.running {
        asa(c, 70, 36, Mood::Calm);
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
        card(c, "Agents", "Waiting for Solmarin", "", BLUE);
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
    fn sea_a_secondary_limit_has_a_dark_outline_at_high_middle_and_low_water() {
        use solmarin_protocol::bobber::{Name, Usage};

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
        let baseline = 224;
        for level in [85, 50, 12] {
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
            Canvas::new(&mut label_only).text(
                "week 62%",
                120,
                baseline as i32,
                Style::new(13, WHITE).bold(),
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
            usage: solmarin_protocol::bobber::Usage {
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
                time: solmarin_model::desk::ClockTime {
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
            name: solmarin_protocol::bobber::Name::from_text("Claude"),
        };
        draw(
            &mut canvas,
            &Picture {
                alert: Some(need),
                ..connected
            },
            0,
        );
        assert_eq!(at(&canvas, 112, 82), EYE.0, "wide eye");
        assert_eq!(at(&canvas, 112, 73), ASA_FACE.0, "face above the eye");
        assert_eq!(at(&canvas, 120, 95), ASA_FACE.0, "the open mouth is a ring");
        assert_eq!(at(&canvas, 120, 14), AMBER.0, "14-pixel ring");
    }

    /// A sea face with these readings, the headline being the tighter of the two.
    fn sea(screen: Screen, week: Option<u8>, five: Option<u8>) -> Picture {
        use solmarin_protocol::bobber::{Name, Usage};

        let reading = |left: u8| Limit::Fresh {
            left,
            valid_ms: 1000,
        };
        let week_limit = week.map_or(Limit::Passed, reading);
        let five_limit = five.map_or(Limit::Absent, reading);
        let five_is_tighter = five.is_some_and(|five| week.is_some_and(|week| five < week));
        let mut picture = Picture {
            link: LinkState::Connected(1),
            has_usage: true,
            screen,
            usage: Usage {
                count: 1,
                ..Usage::default()
            },
            ..Picture::default()
        };
        picture.usage.accounts[0] = Account {
            name: Name::from_text("Claude"),
            headline: if five_is_tighter {
                five_limit
            } else {
                week_limit
            },
            five_hours: five_limit,
            week: week_limit,
        };
        picture.extras.detail.headline = if five_is_tighter {
            LimitKind::FiveHours
        } else {
            LimitKind::Week
        };
        picture
    }

    /// The first row with much solid water in it.
    fn water_line(picture: Picture) -> Option<usize> {
        let mut pixels = vec![0; crate::canvas::PIXELS];
        draw(&mut Canvas::new(&mut pixels), &picture, 0);
        pixels
            .chunks(240)
            .position(|row| row.iter().filter(|&&pixel| pixel == SEA.0).count() > 20)
    }

    #[test]
    fn the_water_falls_as_the_limit_runs_down_and_zero_is_dry() {
        for screen in [Screen::LivingSea, Screen::SeaA] {
            let mut last = 0;
            for (left, line) in [
                (100, 12),
                (75, 67),
                (50, 122),
                (40, 144),
                (30, 166),
                (20, 188),
                (10, 210),
                (5, 221),
                (1, 229),
            ] {
                let found = water_line(sea(screen, Some(left), None)).expect("water");
                assert!(
                    found.abs_diff(line) <= 7,
                    "{screen:?} {left}%: water at {found}, not {line}"
                );
                assert!(found > last, "{screen:?} {left}%: the water did not fall");
                last = found;
            }
            let empty = sea(screen, Some(0), None);
            let mut pixels = vec![0; crate::canvas::PIXELS];
            draw(&mut Canvas::new(&mut pixels), &empty, 0);
            assert!(!pixels
                .iter()
                .any(|&pixel| pixel == SEA.0 || pixel == SEA_EDGE.0));
            assert!(!is_animated(&empty));
            let mut unknown = empty;
            unknown.usage.accounts[0].week = Limit::Unknown;
            unknown.usage.accounts[0].headline = Limit::Unknown;
            let mut other = vec![0; crate::canvas::PIXELS];
            draw(&mut Canvas::new(&mut other), &unknown, 0);
            assert!(
                pixels != other,
                "unknown and zero have different appearances"
            );
            assert!(is_animated(&unknown));
            draw(&mut Canvas::new(&mut pixels), &unknown, 2_400);
            assert!(
                pixels != other,
                "Asa still floats while the reading is unknown"
            );
        }
        // The water is the week, also when five hours are tighter.
        let found = water_line(sea(Screen::LivingSea, Some(55), Some(12))).expect("water");
        assert!(found.abs_diff(117) <= 8, "week 55%: water at {found}");
    }

    #[test]
    fn a_single_credit_limit_draws_the_same_number_label_and_water_on_both_seas() {
        let mut credits = sea(Screen::SeaA, None, None);
        credits.usage.accounts[0].name = solmarin_protocol::bobber::Name::from_text("Copilot");
        credits.usage.accounts[0].week = Limit::Unknown;
        credits.usage.accounts[0].headline = Limit::Fresh {
            left: 3,
            valid_ms: u16::MAX,
        };
        credits.extras.detail.headline = LimitKind::Other;
        let mut labels = vec![0; crate::canvas::PIXELS];
        draw(&mut Canvas::new(&mut labels), &credits, 0);
        credits.screen = Screen::LivingSea;
        let mut ring = vec![0; crate::canvas::PIXELS];
        draw(&mut Canvas::new(&mut ring), &credits, 0);
        assert!(
            ring == labels,
            "the ring face should show the same single limit as the labels face"
        );
        assert!(water_line(credits).is_some_and(|y| y.abs_diff(225) <= 7));
    }

    #[test]
    fn living_sea_draws_the_only_five_hour_limit_including_zero() {
        for (left, text, tint) in [(0, "0%", RED), (52, "52%", WHITE)] {
            let mut picture = sea(Screen::LivingSea, None, Some(left));
            picture.usage.accounts[0].headline = picture.usage.accounts[0].five_hours;
            picture.extras.detail.headline = LimitKind::FiveHours;
            let mut pixels = vec![0; crate::canvas::PIXELS];
            let mut expected = pixels.clone();
            draw(&mut Canvas::new(&mut pixels), &picture, 0);
            Canvas::new(&mut expected).text(text, 120, 176, Style::new(RING_NUMBER, tint).bold());
            let mut ink = 0;
            for (pixel, expected) in pixels.into_iter().zip(expected) {
                if expected == tint.0 {
                    assert_eq!(pixel, tint.0, "the solid ink of {text}");
                    ink += 1;
                }
            }
            assert!(ink > 0);
        }
    }

    #[test]
    fn the_last_percent_is_always_seen_and_zero_has_no_water() {
        let water = |pixels: &[u16], ring: bool| {
            pixels.iter().enumerate().any(|(at, &pixel)| {
                let (dx, dy) = (2 * (at % 240) as i32 - 239, 2 * (at / 240) as i32 - 239);
                // Inside the ring where there is one, whose inner edge is 108 pixels out.
                let reach = if ring { 2 * 107 } else { 2 * 119 };
                dx * dx + dy * dy < reach * reach && (pixel == SEA.0 || pixel == SEA_EDGE.0)
            })
        };
        let mut pixels = vec![0; crate::canvas::PIXELS];
        for (five, ring) in [(Some(80), true), (None, false)] {
            let one = sea(Screen::LivingSea, Some(1), five);
            let none = sea(Screen::LivingSea, Some(0), five);
            for time in (0..60_000).step_by(83) {
                draw(&mut Canvas::new(&mut pixels), &one, time);
                assert!(water(&pixels, ring), "1% at {time} ms, ring {ring}");
                draw(&mut Canvas::new(&mut pixels), &none, time);
                assert!(!water(&pixels, ring), "0% at {time} ms, ring {ring}");
            }
        }
    }

    #[test]
    fn drawing_only_what_moves_leaves_the_same_picture_as_drawing_it_all() {
        use crate::sea_text::STORAGE_PIXELS;

        let mut pictures = std::vec::Vec::new();
        for screen in [Screen::LivingSea, Screen::SeaA] {
            for (week, five) in [
                (Some(100), Some(40)),
                (Some(62), Some(40)),
                (Some(62), Some(39)),
                (Some(50), None),
                (Some(26), Some(72)),
                (Some(10), Some(5)),
                (Some(1), None),
                (Some(0), Some(5)),
                (None, None),
            ] {
                pictures.push(sea(screen, week, five));
            }
        }
        let mut unknown = sea(Screen::LivingSea, None, None);
        unknown.usage.accounts[0].week = Limit::Unknown;
        unknown.usage.accounts[0].headline = Limit::Unknown;
        pictures.push(unknown);
        // Other pictures in between: a screen without a sea, and a sea pushed aside by a touch.
        let mut clock = unknown;
        clock.screen = Screen::Clock;
        let mut nudged = sea(Screen::LivingSea, Some(62), Some(40));
        nudged.motion = TouchMotion::Nudge;
        pictures.extend([unknown, clock, unknown, nudged]);
        pictures.push(sea(Screen::LivingSea, Some(62), Some(40)));

        let mut storage = vec![0; STORAGE_PIXELS];
        let mut cache = SeaText::new();
        let mut kept = vec![0; crate::canvas::PIXELS];
        // The app draws every picture into an empty buffer, with a cache of its own.
        let mut app_storage = vec![0; STORAGE_PIXELS];
        let mut app_cache = SeaText::new();
        for (at, picture) in pictures.iter().enumerate() {
            for time in [0, 33, 900, 2_500, 4_100, 59_990, 60_020] {
                draw_next(
                    &mut Canvas::new(&mut kept),
                    picture,
                    time,
                    &mut cache,
                    &mut storage,
                );
                let mut app = vec![0; crate::canvas::PIXELS];
                draw_cached(
                    &mut Canvas::new(&mut app),
                    picture,
                    time,
                    &mut app_cache,
                    &mut app_storage,
                );
                let wrong = kept.iter().zip(&app).position(|(a, b)| a != b);
                assert_eq!(
                    wrong.map(|at| (at % 240, at / 240)),
                    None,
                    "picture {at} at {time} ms"
                );
            }
        }

        // A still pixel far from Asa and the water is not drawn again.
        let picture = sea(Screen::LivingSea, Some(62), Some(40));
        for time in [100_000, 102_000] {
            draw_next(
                &mut Canvas::new(&mut kept),
                &picture,
                time,
                &mut cache,
                &mut storage,
            );
        }
        kept[30 * 240 + 20] = 0x1234;
        draw_next(
            &mut Canvas::new(&mut kept),
            &picture,
            102_500,
            &mut cache,
            &mut storage,
        );
        assert_eq!(kept[30 * 240 + 20], 0x1234);
    }

    #[test]
    fn the_partial_picture_stays_right_through_the_whole_cycle_and_at_every_height() {
        use crate::sea_text::STORAGE_PIXELS;

        let mut storage = vec![0; STORAGE_PIXELS];
        let mut cache = SeaText::new();
        let mut kept = vec![0; crate::canvas::PIXELS];
        let mut whole = kept.clone();
        let mut other_storage = storage.clone();
        let mut other = SeaText::new();
        let mut check = |picture: &Picture, time: u64| {
            draw_next(
                &mut Canvas::new(&mut kept),
                picture,
                time,
                &mut cache,
                &mut storage,
            );
            whole.fill(0);
            draw_cached(
                &mut Canvas::new(&mut whole),
                picture,
                time,
                &mut other,
                &mut other_storage,
            );
            let wrong = kept.iter().zip(&whole).position(|(a, b)| a != b);
            assert_eq!(
                wrong.map(|at| (at % 240, at / 240)),
                None,
                "{:?} at {time} ms",
                picture.usage.accounts[0]
            );
        };
        // Every float and lean Asa takes in one turn of the clock.
        let low = sea(Screen::LivingSea, Some(40), Some(62));
        for time in (0..60_000).step_by(83) {
            check(&low, time);
        }
        // Every change of step, followed until it is over.
        let mut time = 100_000;
        for left in [100, 70, 50, 30, 15, 5, 0, 100, 0, 5, 82, 12] {
            for five in [Some(40), None] {
                let picture = sea(Screen::LivingSea, Some(left), five);
                for _ in 0..36 {
                    time += 37;
                    check(&picture, time);
                }
            }
        }
        // Every step through one turn of its own movements.
        for left in [90, 70, 50, 30, 15, 5, 0] {
            let picture = sea(Screen::LivingSea, Some(left), Some(40));
            for _ in 0..200 {
                time += 41;
                check(&picture, time);
            }
        }
        // Every height, with the water line crossing the words on its way down.
        for screen in [Screen::LivingSea, Screen::SeaA] {
            for left in 1..=100 {
                let picture = sea(screen, Some(left), Some(100 - left / 2));
                for ahead in [600, 1_300, 2_900, 4_600, 6_100] {
                    time += ahead;
                    check(&picture, time);
                }
            }
        }
    }

    #[test]
    fn the_words_of_every_sea_fit_the_cache() {
        use crate::sea_text::STORAGE_PIXELS;
        use solmarin_protocol::bobber::Name;

        let mut storage = vec![0; STORAGE_PIXELS];
        let mut pixels = vec![0; crate::canvas::PIXELS];
        for name in [
            "Claude",
            "IWWWWWWWWwwwqg",
            "Claude WWWWWWWWqgggggggX",
            "@@@@@@@@@@@@@@@@",
        ] {
            for screen in [Screen::LivingSea, Screen::SeaA] {
                for (week, five) in [
                    (Some(100), Some(100)),
                    (Some(88), Some(88)),
                    (Some(88), None),
                    (Some(0), Some(0)),
                    (None, Some(88)),
                    (None, None),
                ] {
                    for stale in [false, true] {
                        let mut picture = sea(screen, week, five);
                        let account = &mut picture.usage.accounts[0];
                        account.name = Name::from_text(name);
                        if let Some(left) = week.filter(|_| stale) {
                            account.week = Limit::Stale {
                                left,
                                valid_ms: 100,
                            };
                            account.headline = account.week;
                        }
                        let mut cache = SeaText::new();
                        let mut canvas = Canvas::new(&mut pixels);
                        draw_next(&mut canvas, &picture, 0, &mut cache, &mut storage);
                        assert!(
                            cache.shown.is_some(),
                            "{name} {screen:?} {week:?} {five:?} {stale}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn asa_and_the_words_never_overlap_on_the_sea() {
        let levels = [
            Some(100),
            Some(99),
            Some(75),
            Some(60),
            Some(50),
            Some(40),
            Some(30),
            Some(20),
            Some(18),
            Some(10),
            Some(5),
            Some(1),
            Some(0),
            None,
        ];
        let mut pixels = vec![0; crate::canvas::PIXELS];
        for screen in [Screen::LivingSea, Screen::SeaA] {
            for week in levels {
                for five in [None, Some(100), Some(60), Some(12), Some(0)] {
                    let mut stale = sea(screen, week, five);
                    stale.usage.accounts[0].name =
                        solmarin_protocol::bobber::Name::from_text("Long account label");
                    if let Some(left) = week {
                        stale.usage.accounts[0].week = Limit::Stale {
                            left,
                            valid_ms: 1000,
                        };
                    }
                    for picture in [sea(screen, week, five), stale] {
                        for time_ms in [0, 848, 1695, 2543] {
                            let mut canvas = Canvas::new(&mut pixels);
                            draw(&mut canvas, &picture, time_ms);
                            let asa = canvas.figure_box().expect("Asa is on every sea");
                            for pair in canvas.text_boxes().windows(2) {
                                assert!(
                                    pair[0].y1 + 2 < pair[1].y0,
                                    "{screen:?} week {week:?} five {five:?}: lines touch {pair:?}"
                                );
                            }
                            for text in canvas.text_boxes() {
                                assert!(
                                    asa.y1 < text.y0 || text.y1 < asa.y0,
                                    "{screen:?} week {week:?} five {five:?}: {asa:?} {text:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// A reading at each end of each step.
    const STEP_ENDS: [u8; 13] = [100, 81, 80, 61, 60, 41, 40, 21, 20, 11, 10, 1, 0];

    #[test]
    fn asa_never_touches_the_words_at_any_moment_of_any_step() {
        use solmarin_protocol::bobber::Name;

        let mut pixels = vec![0; crate::canvas::PIXELS];
        for screen in [Screen::LivingSea, Screen::SeaA] {
            for five in [None, Some(60), Some(0)] {
                // The rows of the words follow the reading, not the moment.
                let rows = STEP_ENDS.map(|left| {
                    let mut canvas = Canvas::new(&mut pixels);
                    draw(&mut canvas, &sea(screen, Some(left), five), 0);
                    canvas.text_boxes().to_vec()
                });
                let mut ground = vec![0; crate::canvas::PIXELS];
                let mut clear = |moment: &Moment, time: u64, texts: &[Rect], what: &str| {
                    let figure = Figure::new(Pose::living(moment, time));
                    let asa = figure.bounds();
                    let near = |text: &Rect| asa.y1 >= text.y0 && text.y1 >= asa.y0;
                    if !texts.iter().any(near) {
                        return;
                    }
                    // Her box is a little wider than she is where cracks can be: look at what she
                    // paints.
                    const GROUND: u16 = 0x1234;
                    ground.fill(GROUND);
                    let mut canvas = Canvas::new(&mut ground);
                    let mut shape = Shape::new();
                    figure.body(&mut canvas, &mut shape, None);
                    figure.face(&mut canvas, &mut shape);
                    for text in texts.iter().filter(|text| near(text)) {
                        let rows = &ground[text.y0 as usize * 240..(text.y1 as usize + 1) * 240];
                        assert!(
                            rows.iter().all(|&pixel| pixel == GROUND),
                            "{screen:?} five {five:?} {what} at {time}: {asa:?} {text:?}"
                        );
                    }
                };
                for (left, texts) in STEP_ENDS.into_iter().zip(&rows) {
                    // Every movement comes round within a minute.
                    for time in (0..60_000).step_by(40) {
                        clear(&Moment::settled_at(left), time, texts, "at rest");
                    }
                }
                let name = Name::from_text("Claude");
                for from in STEP_ENDS {
                    for (to, texts) in STEP_ENDS.into_iter().zip(&rows) {
                        for start in (0..60_000).step_by(2_900) {
                            let mut life = Life::new();
                            life.observe(name, from, None, start);
                            life.observe(name, to, None, start + 10);
                            for time in (start + 10..start + 1_100).step_by(40) {
                                let moment = life.moment(time).unwrap();
                                clear(&moment, time, texts, "in a change");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_week_that_has_expired_is_not_a_dying_asa_whatever_the_five_hours_are() {
        use crate::sea_text::STORAGE_PIXELS;

        for five in [0, 90] {
            let (mut cache, mut storage) = (SeaText::default(), vec![0; STORAGE_PIXELS]);
            let mut pixels = vec![0; crate::canvas::PIXELS];
            let before = sea(Screen::LivingSea, Some(3), Some(five));
            draw_cached(
                &mut Canvas::new(&mut pixels),
                &before,
                0,
                &mut cache,
                &mut storage,
            );

            let mut expired = sea(Screen::LivingSea, None, Some(five));
            expired.usage.accounts[0].headline = expired.usage.accounts[0].five_hours;
            assert_eq!(expired.usage.accounts[0].week, Limit::Passed);
            assert_eq!(sea_water(&expired), None, "5h at {five}%");
            assert_eq!(SeaMemory::of(&cache).step(&expired), None);
            assert_eq!(sea_readout(&expired).0.left(), Some(five), "the number");
            assert!(is_animated(&expired), "she floats");
            for time in (1_000..4_000).step_by(500) {
                let mut canvas = Canvas::new(&mut pixels);
                draw_cached(&mut canvas, &expired, time, &mut cache, &mut storage);
                let asa = canvas.figure_box().unwrap();
                assert_eq!(asa, Figure::new(Pose::plain(time)).bounds(), "{time}");
                assert!(pixels
                    .iter()
                    .all(|&pixel| pixel != SEA.0 && pixel != SEA_EDGE.0));
            }

            let new = sea(Screen::LivingSea, Some(100), Some(five));
            observe(&new, 5_000, &mut cache);
            assert_eq!(sea_water(&new), Some(100));
            assert_eq!(SeaMemory::of(&cache).step(&new), Some(0), "full of life");
            let settled = cache.life.moment(7_000).unwrap();
            assert_eq!(settled, Moment::settled_at(100));
        }

        // An account that only has five hours has no week to expire: it keeps its water.
        let mut only = sea(Screen::LivingSea, None, Some(52));
        only.usage.accounts[0].week = Limit::Unknown;
        only.usage.accounts[0].headline = only.usage.accounts[0].five_hours;
        assert_eq!(sea_water(&only), Some(52));
        assert_eq!(SeaMemory::of(&SeaText::default()).step(&only), Some(2));
    }

    #[test]
    fn two_accounts_under_one_name_share_no_step_and_no_movement() {
        // Both are shown as the same cut name, such as "Claude Work acc~".
        let mut picture = sea(Screen::LivingSea, Some(80), None);
        picture.usage.count = 2;
        picture.usage.accounts[1] = sea(Screen::LivingSea, Some(81), None).usage.accounts[0];
        let mut cache = SeaText::default();
        observe(&picture, 0, &mut cache);

        picture.account = 1;
        observe(&picture, 1_000, &mut cache);
        // One point past the border would hold the other one's step.
        assert_eq!(SeaMemory::of(&cache).step(&picture), Some(0));
        assert!(!cache.life.changing(), "no glide from the other account");
        assert_eq!(cache.life.moment(1_000).unwrap(), Moment::settled_at(81));
    }

    #[test]
    fn an_unknown_number_has_no_water_and_asa_as_ever() {
        use crate::sea_text::STORAGE_PIXELS;

        let (mut cache, mut storage) = (SeaText::default(), vec![0; STORAGE_PIXELS]);
        let mut pixels = vec![0; crate::canvas::PIXELS];
        // The same display saw her gone before the number was lost.
        let gone = sea(Screen::LivingSea, Some(0), None);
        let unknown = sea(Screen::LivingSea, None, None);
        draw_cached(
            &mut Canvas::new(&mut pixels),
            &gone,
            0,
            &mut cache,
            &mut storage,
        );
        for time in (1_000..4_000).step_by(500) {
            let mut canvas = Canvas::new(&mut pixels);
            draw_cached(&mut canvas, &unknown, time, &mut cache, &mut storage);
            let asa = canvas.figure_box().unwrap();
            assert_eq!(asa, Figure::new(Pose::plain(time)).bounds(), "{time}");
            assert!(pixels
                .iter()
                .all(|&pixel| pixel != SEA.0 && pixel != SEA_EDGE.0));
        }
        assert_eq!(sea_water(&unknown), None);
        assert_eq!(SeaMemory::of(&cache).step(&unknown), None);
    }

    #[test]
    fn the_water_line_goes_behind_the_words_and_her_face() {
        use solmarin_protocol::bobber::Name;

        let mut full = vec![0; crate::canvas::PIXELS];
        let mut words = full.clone();
        let mut grounds = [full.clone(), full.clone()];
        let (mut crossed_face, mut crossed_words) = (0, 0);
        // With five hours that are never the tighter limit, the number is the week's, and the
        // ring's rows are where the line crosses the words.
        for week in 1..=99_u8 {
            let picture = sea(Screen::LivingSea, Some(week), Some(100));
            words.fill(0);
            let mut canvas = Canvas::new(&mut words);
            let tint = if week <= 20 { AMBER } else { WHITE };
            let mut text = String::<8>::new();
            write!(text, "{week}%").unwrap();
            canvas.text(&text, 120, 176, Style::new(RING_NUMBER, tint).bold());
            let label = Style::new(14, WHITE).bold();
            let (name, style) = sea_name(Name::from_text("Claude").text(), 193, label, 108);
            canvas.text(&name, 120, 193, style);
            let level = crate::sea::level(i32::from(week) * crate::life::ONE, true).unwrap();
            for time in [0, 1_700, 3_400] {
                draw(&mut Canvas::new(&mut full), &picture, time);
                let water = crate::sea::columns(level, time);
                // Whether the line runs through a pixel.
                let crosses =
                    |at: usize| (i32::from(water[at % 240]) / U - (at / 240) as i32).abs() <= 1;
                let ink = |at: &usize| words[*at] == WHITE.0 || words[*at] == tint.0;
                for at in (0..crate::canvas::PIXELS).filter(ink) {
                    assert_eq!(full[at], words[at], "words at {week}%, {time} ms");
                    crossed_words += usize::from(crosses(at));
                }
                // Her face and what drifts round her, alone on two grounds: what is the same on
                // both is solid, and nothing of the water may show through it.
                let moment = Moment::settled_at(week);
                for (ground, buffer) in [0, 0xffff].into_iter().zip(&mut grounds) {
                    buffer.fill(ground);
                    let mut canvas = Canvas::new(buffer);
                    let mut shape = Shape::new();
                    let pose = Pose::living(&moment, time);
                    let drops = Drops::new(&pose, &moment, Some(level));
                    Figure::new(pose).face(&mut canvas, &mut shape);
                    drops.draw(&mut canvas, &mut shape);
                }
                let [dark, light] = &grounds;
                for at in (0..crate::canvas::PIXELS).filter(|&at| dark[at] == light[at]) {
                    assert_eq!(full[at], dark[at], "her face at {week}%, {time} ms");
                    crossed_face += usize::from(crosses(at));
                }
            }
        }
        assert!(
            crossed_words > 100 && crossed_face > 100,
            "the line was not in the way: {crossed_words} {crossed_face}"
        );
    }

    #[test]
    fn the_clock_has_asa_and_no_bare_eyes() {
        use solmarin_model::desk::ClockTime;

        let mut pixels = vec![0; crate::canvas::PIXELS];
        for second in 0..12 {
            let picture = Picture {
                link: LinkState::Connected(1),
                screen: Screen::Clock,
                time: Some(LocalTime {
                    time: ClockTime {
                        hour: 12,
                        minute: 34,
                        second,
                    },
                    month: 1,
                    day: 1,
                    weekday: 1,
                }),
                ..Picture::default()
            };
            let mut canvas = Canvas::new(&mut pixels);
            draw(&mut canvas, &picture, 0);
            assert!(canvas.figure_box().is_some(), "second {second}: no Asa");
            for x in [101, 139] {
                assert_ne!(
                    canvas.pixels()[62 * 240 + x],
                    WHITE.0,
                    "second {second}: an old eye"
                );
            }
        }
    }

    #[test]
    fn the_date_does_not_cut_the_hour_hand() {
        use solmarin_model::desk::ClockTime;

        let mut pixels = vec![0; crate::canvas::PIXELS];
        for show_date in [false, true] {
            let picture = Picture {
                link: LinkState::Connected(1),
                screen: Screen::Hands,
                show_date,
                time: Some(LocalTime {
                    time: ClockTime {
                        hour: 5,
                        minute: 0,
                        second: 0,
                    },
                    month: 12,
                    day: 26,
                    weekday: 6,
                }),
                ..Picture::default()
            };
            draw(&mut Canvas::new(&mut pixels), &picture, 0);
            assert_eq!(pixels[160 * 240 + 143], WHITE.0, "date shown: {show_date}");
        }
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

    #[test]
    fn ordinary_account_names_fit_before_cutting_at_sea_and_other_screen_budgets() {
        for name in ["123456", "12345678901", "Codex Personal"] {
            for (style, budget) in [
                (Style::new(16, WHITE).bold(), 140),
                (Style::new(19, DIM), 145),
                (Style::new(17, DIM), 140),
                (Style::new(16, WHITE), 102),
            ] {
                let (fitted, fitted_style) = fit_name_at(name, style, budget);
                assert_eq!(fitted.as_str(), name);
                assert!(
                    crate::font::width(fitted.as_str(), fitted_style.size, fitted_style.bold)
                        <= budget * U
                );
            }
        }

        let style = Style::new(16, WHITE).bold();
        let (long, _) = fit_name_at("WWWWWWWWWWWWWWWWWWWWWWWW", style, 140);
        assert!(long.ends_with('~'));
    }

    #[test]
    fn sea_limit_lines_start_with_the_big_number_limit() {
        let reading = |left| Limit::Fresh {
            left,
            valid_ms: 1000,
        };
        let account = |week, five| Account {
            name: solmarin_protocol::bobber::Name::from_text("Claude Work"),
            headline: reading(40),
            week: reading(week),
            five_hours: reading(five),
        };
        assert_eq!(
            sea_limit_line("5h", &account(62, 40)).as_str(),
            "5h, week 62%"
        );
        assert_eq!(
            sea_limit_line("week", &account(56, 72)).as_str(),
            "week, 5h 72%"
        );
        assert_eq!(
            sea_limit_line(
                "week",
                &Account {
                    week: reading(56),
                    five_hours: Limit::Absent,
                    ..Account::default()
                }
            )
            .as_str(),
            "week"
        );
        assert_eq!(
            sea_limit_line(
                "5h",
                &Account {
                    week: Limit::Absent,
                    five_hours: reading(40),
                    ..Account::default()
                }
            )
            .as_str(),
            "5h"
        );
    }

    #[test]
    fn sea_name_lengths_and_special_lines_do_not_overlap_asa() {
        use solmarin_protocol::bobber::{Name, Usage};

        let reading = |left| Limit::Fresh {
            left,
            valid_ms: 1000,
        };
        for name in [
            "123456",
            "12345678901",
            "Codex Personal",
            "WWWWWWWWWWWWWWWWWWWWWWWW",
        ] {
            for screen in [Screen::LivingSea, Screen::SeaA] {
                let mut picture = Picture {
                    link: LinkState::Connected(1),
                    has_usage: true,
                    screen,
                    usage: Usage {
                        count: 1,
                        ..Usage::default()
                    },
                    ..Picture::default()
                };
                picture.usage.accounts[0] = Account {
                    name: Name::from_text(name),
                    headline: reading(40),
                    week: reading(62),
                    five_hours: reading(40),
                };
                picture.extras.detail.headline = LimitKind::FiveHours;
                let mut pixels = vec![0; crate::canvas::PIXELS];
                let mut canvas = Canvas::new(&mut pixels);
                draw(&mut canvas, &picture, 0);
                let asa = canvas.figure_box().expect("Asa is on the sea");
                for text in canvas.text_boxes() {
                    assert!(
                        asa.y1 < text.y0 || text.y1 < asa.y0,
                        "{name}: {screen:?}: Asa and text overlap"
                    );
                }

                picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 1_200_000 };
                pixels.fill(0);
                let mut canvas = Canvas::new(&mut pixels);
                draw(&mut canvas, &picture, 0);
                let asa = canvas.figure_box().expect("Asa is on no-limit sea");
                for text in canvas.text_boxes() {
                    assert!(asa.y1 < text.y0 || text.y1 < asa.y0);
                }
            }

            let reset = Alert {
                session: 1,
                id: 1,
                kind: AlertKind::LimitReset,
                name: Name::from_text(name),
            };
            let mut pixels = vec![0; crate::canvas::PIXELS];
            let mut canvas = Canvas::new(&mut pixels);
            draw(
                &mut canvas,
                &Picture {
                    link: LinkState::Connected(1),
                    alert: Some(reset),
                    ..Picture::default()
                },
                0,
            );
            let asa = canvas.figure_box().expect("Asa is on reset sea");
            for text in canvas.text_boxes() {
                assert!(asa.y1 < text.y0 || text.y1 < asa.y0);
            }
        }
    }

    #[test]
    fn sea_words_stay_inside_the_ring_or_circle_for_long_names() {
        use solmarin_protocol::bobber::Name;

        fn ink_inside(picture: Picture, radius: i32, input: &str) {
            let mut pixels = vec![0; crate::canvas::PIXELS];
            let mut canvas = Canvas::new(&mut pixels);
            draw(&mut canvas, &picture, 0);
            assert!(canvas.text_boxes().len() >= 3);
            assert!(canvas.text_with_outlines().count() >= 6);
            // Each stroke is rasterized within its ink bounds. Check all four corners of
            // every bound, including the outline, before clipping by the physical display.
            for text in canvas.text_with_outlines() {
                for x in [text.x0, text.x1] {
                    for y in [text.y0, text.y1] {
                        assert!(
                            (2 * x + 1 - 240).pow(2) + (2 * y + 1 - 240).pow(2)
                                <= (2 * radius).pow(2),
                            "{input}: {:?}: text reaches {x},{y}, outside radius {radius}",
                            picture.screen
                        );
                    }
                }
            }
        }

        for input in [
            "Claude",
            "Codex Workg",
            "IWWWWWWWWwwwqg",
            "Claude WWWWWWWWqgggggggX",
            "Claude WWWWWWWWq",
        ] {
            let name = Name::from_text(input);
            if input.len() == 24 {
                assert_eq!(name.text().len(), 16);
                assert!(name.text().ends_with('~'));
            }
            for screen in [Screen::LivingSea, Screen::SeaA] {
                for (kind, week, five) in [
                    (LimitKind::FiveHours, Some(100), Some(26)),
                    (LimitKind::Week, Some(26), Some(100)),
                    (LimitKind::Week, Some(100), None),
                    (LimitKind::FiveHours, None, Some(0)),
                ] {
                    let mut picture = sea(screen, week, five);
                    picture.extras.detail.headline = kind;
                    let account = &mut picture.usage.accounts[0];
                    account.name = name;
                    account.headline = if kind == LimitKind::FiveHours {
                        account.five_hours
                    } else {
                        account.week
                    };
                    let radius = if screen == Screen::LivingSea && five.is_some() {
                        108
                    } else {
                        120
                    };
                    ink_inside(picture, radius, input);
                }

                for headline in [
                    Limit::Stale {
                        left: 42,
                        valid_ms: 100,
                    },
                    Limit::Passed,
                    Limit::Unknown,
                ] {
                    let mut picture = sea(screen, None, None);
                    let account = &mut picture.usage.accounts[0];
                    account.name = name;
                    account.headline = headline;
                    account.week = headline;
                    ink_inside(picture, 120, input);
                }
            }

            let mut picture = sea(Screen::LivingSea, None, None);
            picture.usage.accounts[0].name = name;
            picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 1_200_000 };
            ink_inside(picture, 120, input);
            picture.alert = Some(Alert {
                session: 1,
                id: 1,
                kind: AlertKind::LimitReset,
                name,
            });
            ink_inside(picture, 120, input);
        }
    }
}
