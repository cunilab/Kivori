//! The latest device-owned frame, scoped to the active connection and never persisted.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use solmarin_model::Rgb565;
use solmarin_protocol::bobber::displays::{ClockFace, UsageFace};
use solmarin_protocol::usage_screen::{Face, Notice, Report, Surface};
use solmarin_usage_renderer::canvas::{Canvas, PIXELS};
use solmarin_usage_renderer::picture::Picture;
use solmarin_usage_renderer::sea_text::{SeaText, STORAGE_PIXELS};
use solmarin_usage_renderer::{report, screens};
use tauri::{ipc::Response, State, WebviewWindow};

use crate::ai::bobber::preview::{self, PreviewScreen};
use crate::ai::service::AiService;
use crate::platform;
use crate::runtime::state::AppState;

const FRESH_FOR: Duration = Duration::from_secs(2);
const HEADER_BYTES: usize = 11;

#[derive(Clone, Copy)]
struct ScreenClock {
    anchor: Instant,
    device_ms: u64,
    correction_ms: i64,
}

impl ScreenClock {
    fn at(self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.anchor).as_millis() as u64;
        // Slew at up to one fifth of the normal clock rate. The phase always moves forward.
        let limit = (elapsed / 5) as i64;
        self.device_ms + elapsed.saturating_add_signed(self.correction_ms.clamp(-limit, limit))
    }

    fn guide(&mut self, seen: Instant, clock_ms: u32) {
        let predicted = self.at(seen);
        self.anchor = seen;
        self.device_ms = predicted;
        self.correction_ms = i64::from(clock_ms.wrapping_sub(predicted as u32) as i32);
    }
}

#[derive(Clone, Copy)]
struct Sample {
    generation: u32,
    seen: Instant,
    report: Report,
    revision: u32,
    clock: ScreenClock,
}

impl Sample {
    /// The device's time when it took this report, never ahead of the clock the pictures are
    /// drawn by. A change it shows starts then, here as on the device.
    fn reported(&self) -> u64 {
        let seen = self.clock.at(self.seen);
        let since = (seen as u32).wrapping_sub(self.report.drawn_ms) as i32;
        seen.saturating_sub(since.max(0) as u64)
    }
}

#[derive(Default)]
struct RenderCache {
    sea: SeaText,
    storage: Vec<u16>,
    /// The newest still picture: the revision of the report it shows, and how it looks.
    still: Option<(u32, u32)>,
}

#[derive(Default)]
pub struct ScreenReports {
    latest: Mutex<Option<Sample>>,
    render: Mutex<RenderCache>,
}

impl ScreenReports {
    pub fn update(&self, generation: u32, seen: Instant, report: Report, clock_ms: Option<u32>) {
        let mut latest = self.latest.lock().expect("screen report lock");
        let previous = latest.filter(|sample| {
            sample.generation == generation
                && seen.saturating_duration_since(sample.seen) < FRESH_FOR
        });
        let (mut clock, revision) = match previous {
            Some(sample) => {
                let unchanged = sample.report
                    == Report {
                        drawn_ms: sample.report.drawn_ms,
                        ..report
                    };
                (
                    sample.clock,
                    sample.revision.wrapping_add(u32::from(!unchanged)),
                )
            }
            None => (
                ScreenClock {
                    anchor: seen,
                    device_ms: u64::from(clock_ms.unwrap_or(report.drawn_ms)),
                    correction_ms: 0,
                },
                latest.map_or(0, |sample| sample.revision.wrapping_add(1)),
            ),
        };
        if let Some(clock_ms) = clock_ms {
            clock.guide(seen, clock_ms);
        }
        *latest = Some(Sample {
            generation,
            seen,
            report,
            revision,
            clock,
        });
    }

    fn read_at(&self, generation: u32, now: Instant) -> Option<Sample> {
        self.latest
            .lock()
            .expect("screen report lock")
            .filter(|sample| {
                sample.generation == generation
                    && now.saturating_duration_since(sample.seen) < FRESH_FOR
            })
    }
}

/// An empty response when no live frame is available. Otherwise, four little-endian tap bytes,
/// the face, layer and animation flags, four revision bytes, and optionally a 240 by 240 RGBA frame.
///
/// `still` asks for a picture that does not move, for reduced motion. Its revision says how it
/// looks, so it is sent again only when the screen shows something else.
#[tauri::command(async)]
pub fn get_usage_screen(
    app: State<'_, AppState>,
    window: WebviewWindow,
    generation: u32,
    include_pixels: bool,
    previous_revision: Option<u32>,
    still: Option<bool>,
) -> Response {
    let current = {
        let status = app.status.lock().expect("status lock");
        status.connection == "connected"
            && status.connection_generation == generation
            && status.capabilities.contains(&"usageScreenV1")
    };
    let now = Instant::now();
    let sample = current
        .then(|| app.usage_screen.read_at(generation, now))
        .flatten();
    Response::new(sample.map_or_else(Vec::new, |sample| {
        let draw = include_pixels
            && window.is_visible().unwrap_or(false)
            && !window.is_minimized().unwrap_or(true);
        encode(
            sample,
            now,
            draw,
            previous_revision,
            still.unwrap_or(false),
            &app.usage_screen.render,
        )
    }))
}

fn encode(
    sample: Sample,
    now: Instant,
    include_pixels: bool,
    previous_revision: Option<u32>,
    still: bool,
    render: &Mutex<RenderCache>,
) -> Vec<u8> {
    let report = sample.report;
    let Some(mut picture) = report::picture(&report) else {
        return Vec::new();
    };
    if still {
        // The meter's bars are motion, too.
        picture.extras.music_level = 0;
    }
    let mut cache = render.lock().expect("screen render lock");
    let RenderCache {
        sea,
        storage,
        still: drawn_still,
    } = &mut *cache;
    screens::observe(&picture, sample.reported(), sea);
    // Asa moves on to a new step even where nothing else moves.
    let animated = !still && screens::is_moving(&picture, sea);
    let mut draw =
        include_pixels && (still || animated || previous_revision != Some(sample.revision));
    let mut revision = sample.revision;
    // The still picture of an unchanged report is the one the window has: no need to draw it.
    let known = drawn_still
        .filter(|&(of, looks)| still && of == sample.revision && previous_revision == Some(looks));
    if let Some((_, looks)) = known.filter(|_| draw) {
        (draw, revision) = (false, looks);
    }
    let mut pixels = Vec::new();
    if draw {
        pixels = vec![0; PIXELS];
        storage.resize(STORAGE_PIXELS, 0);
        screens::draw_cached(
            &mut Canvas::new(&mut pixels),
            &picture,
            // A still picture is always of the same moment.
            if still { 0 } else { sample.clock.at(now) },
            sea,
            storage,
        );
        if still {
            revision = fingerprint(&pixels);
            *drawn_still = Some((sample.revision, revision));
            draw = previous_revision != Some(revision);
        }
    }
    let mut bytes = Vec::with_capacity(HEADER_BYTES + if draw { PIXELS * 4 } else { 0 });
    bytes.extend_from_slice(&report.taps.to_le_bytes());
    let face = match report.face {
        Face::Usage(UsageFace::LivingSeaB) => 0,
        Face::Usage(UsageFace::LivingSeaA) => 1,
        Face::Usage(UsageFace::Rings) => 2,
        Face::Usage(UsageFace::FuelDial) => 3,
        Face::Usage(UsageFace::AllAccounts) => 4,
        Face::Usage(UsageFace::WillItLast) => 5,
        Face::Clock(ClockFace::Digital) => 6,
        Face::Clock(ClockFace::Hands) => 7,
        Face::Clock(ClockFace::ClockWithUsage) => 8,
        Face::Agents => 9,
        Face::Focus => 10,
        Face::Music => 11,
        Face::Load => 12,
    };
    let layer = match report.surface {
        Surface::Notice(Notice::Quiet) => 1,
        Surface::Notice(_) => 2,
        Surface::Alert(_) => 3,
        Surface::Welcome(_) => 4,
        _ => 0,
    };
    bytes.extend_from_slice(&[face, layer, u8::from(animated)]);
    bytes.extend_from_slice(&revision.to_le_bytes());
    if draw {
        for px in pixels {
            let (r, g, b) = Rgb565::from_raw(px).to_rgb888();
            bytes.extend_from_slice(&[r, g, b, 255]);
        }
    }
    bytes
}

/// FNV-1a over a picture's pixels.
fn fingerprint(pixels: &[u16]) -> u32 {
    pixels.iter().fold(0x811C_9DC5, |hash, &pixel| {
        (hash ^ u32::from(pixel)).wrapping_mul(0x0100_0193)
    })
}

/// Appends the 240 by 240 RGBA frame of `picture`.
pub(crate) fn draw_rgba(picture: &Picture, time_ms: u64, bytes: &mut Vec<u8>) {
    let mut pixels = vec![0; PIXELS];
    screens::draw(&mut Canvas::new(&mut pixels), picture, time_ms);
    for px in pixels {
        let (r, g, b) = Rgb565::from_raw(px).to_rgb888();
        bytes.extend_from_slice(&[r, g, b, 255]);
    }
}

/// A 240 by 240 RGBA picture of what a Bobber shows for one screen of the window's preview, drawn
/// by the device's renderer from the data a Bobber is sent. It reads only: nothing is sent, no
/// usage is read, and no Bobber has to be connected.
#[tauri::command(async)]
pub fn get_preview_screen(
    app: State<'_, AppState>,
    ai: State<'_, AiService>,
    screen: PreviewScreen,
    account: Option<String>,
) -> Response {
    use solmarin_protocol::bobber::displays::ClockFormat;

    let clock = app
        .config
        .lock()
        .expect("config lock")
        .usage_display()
        .clock_format;
    let twelve_hour = match clock {
        ClockFormat::System => platform::bobber::twelve_hour().unwrap_or(false),
        ClockFormat::TwelveHour => true,
        ClockFormat::TwentyFourHour => false,
    };
    let (data, now) = ai.preview_data();
    let mut picture = preview::picture(
        screen,
        account.as_deref(),
        &data,
        now,
        platform::local_date_time(),
        platform::bobber::local_at,
    );
    picture.extras.twelve_hour = twelve_hour;
    let mut bytes = Vec::with_capacity(PIXELS * 4);
    draw_rgba(&picture, 0, &mut bytes);
    Response::new(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solmarin_usage_renderer::picture::{LinkState, Picture, Screen};

    #[test]
    fn only_a_recent_report_from_the_active_generation_can_be_read() {
        let now = Instant::now();
        let screen = ScreenReports::default();
        let report = Report {
            session: 123,
            taps: 2,
            drawn_ms: 56,
            face: Face::Focus,
            motion: Default::default(),
            surface: Surface::Focus {
                seconds: 87,
                running: true,
                started: true,
            },
        };
        screen.update(7, now, report, None);
        let sample = screen.read_at(7, now).unwrap();
        assert_eq!(sample.report, report);
        assert!(screen.read_at(8, now).is_none());
        assert!(screen.read_at(7, now + FRESH_FOR).is_none());
        assert_eq!(
            encode(sample, now, false, None, false, &screen.render),
            [2, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            encode(sample, now, true, None, false, &screen.render).len(),
            HEADER_BYTES + PIXELS * 4
        );
        assert_eq!(
            encode(
                sample,
                now,
                true,
                Some(sample.revision),
                false,
                &screen.render
            )
            .len(),
            HEADER_BYTES
        );
    }

    #[test]
    fn a_still_picture_is_sent_again_only_when_the_screen_shows_something_else() {
        use solmarin_protocol::bobber::{Limit, Name, Usage};

        let start = Instant::now();
        let screen = ScreenReports::default();
        let sea = |week, valid_ms| {
            let mut usage = Usage {
                count: 1,
                ..Usage::default()
            };
            usage.accounts[0].name = Name::from_text("Claude");
            usage.accounts[0].week = Limit::Fresh {
                left: week,
                valid_ms,
            };
            usage.accounts[0].headline = usage.accounts[0].week;
            Report {
                session: 123,
                taps: 0,
                drawn_ms: 56,
                face: Face::Usage(UsageFace::LivingSeaB),
                motion: Default::default(),
                surface: Surface::Usage {
                    readings: Some(usage),
                    account: 0,
                    page: 0,
                    detail: Default::default(),
                    local: None,
                    twelve_hour: false,
                },
            }
        };
        let read = |report, after: u64, previous| {
            let at = start + Duration::from_millis(after);
            screen.update(7, at, report, Some(after as u32));
            let sample = screen.read_at(7, at).unwrap();
            let bytes = encode(sample, at, true, previous, true, &screen.render);
            assert_eq!(
                bytes[6], 0,
                "a still picture does not ask to be polled as moving"
            );
            let revision = u32::from_le_bytes(bytes[7..11].try_into().unwrap());
            (bytes.len() > HEADER_BYTES, revision)
        };

        let drawn = || !screen.render.lock().unwrap().storage.is_empty();
        let (sent, first) = read(sea(62, 60_000), 0, None);
        assert!(sent && drawn());
        // The same report again is not even drawn.
        {
            let mut cache = screen.render.lock().unwrap();
            (cache.sea, cache.storage) = (SeaText::default(), Vec::new());
        }
        assert_eq!(read(sea(62, 60_000), 700, Some(first)), (false, first));
        assert!(!drawn());
        // A window that has no picture yet still gets one.
        assert_eq!(read(sea(62, 60_000), 900, None), (true, first));
        // Later in the water's movement, and with less of the reading's lease left.
        assert_eq!(read(sea(62, 59_000), 1_300, Some(first)), (false, first));
        let (sent, second) = read(sea(61, 58_000), 1_800, Some(first));
        assert!(sent);
        assert_ne!(second, first);
        assert_eq!(read(sea(61, 57_000), 2_300, Some(second)), (false, second));
    }

    /// The living sea of one account with `week` left, as the board would draw and report it.
    fn board_sea(week: u8) -> Picture {
        use solmarin_protocol::bobber::{Limit, Name, Usage};

        let mut picture = Picture {
            link: LinkState::Connected(123),
            screen: Screen::LivingSea,
            has_usage: true,
            usage: Usage {
                count: 1,
                ..Usage::default()
            },
            ..Picture::default()
        };
        picture.usage.accounts[0].name = Name::from_text("Claude");
        picture.usage.accounts[0].week = Limit::Fresh {
            left: week,
            valid_ms: 60_000,
        };
        picture.usage.accounts[0].headline = picture.usage.accounts[0].week;
        picture
    }

    /// A board: what it remembers, and the pictures it draws.
    #[derive(Default)]
    struct Board(RenderCache);

    impl Board {
        /// Draws at `time` and returns the pixels as the mirror sends them, and its report.
        fn draw(&mut self, picture: Picture, time: u32) -> (Vec<u8>, Report) {
            self.0.storage.resize(STORAGE_PIXELS, 0);
            let mut pixels = vec![0; PIXELS];
            screens::draw_cached(
                &mut Canvas::new(&mut pixels),
                &picture,
                u64::from(time),
                &mut self.0.sea,
                &mut self.0.storage,
            );
            let mut told = picture;
            told.extras.sea_step = screens::SeaMemory::of(&self.0.sea).step(&told);
            let report = report::capture(&told, time, 0, true, true).unwrap();
            let rgba = pixels
                .iter()
                .flat_map(|&px| {
                    let (r, g, b) = Rgb565::from_raw(px).to_rgb888();
                    [r, g, b, 255]
                })
                .collect();
            (rgba, report)
        }
    }

    /// The mirror's picture at the board's time `time`, and whether it asks to be polled on.
    fn mirror(
        screen: &ScreenReports,
        start: Instant,
        report: Option<Report>,
        time: u32,
    ) -> (Vec<u8>, bool) {
        let at = start + Duration::from_millis(u64::from(time));
        if let Some(report) = report {
            screen.update(7, at, report, Some(time));
        }
        let sample = screen.read_at(7, at).unwrap();
        let mut bytes = encode(sample, at, true, None, false, &screen.render);
        let animated = bytes[6] == 1;
        (bytes.split_off(HEADER_BYTES), animated)
    }

    #[test]
    fn the_mirror_draws_the_boards_picture_through_a_change_of_step() {
        let start = Instant::now();
        let (screen, mut board) = (ScreenReports::default(), Board::default());
        let (pixels, report) = board.draw(board_sea(81), 1_000);
        assert!(mirror(&screen, start, Some(report), 1_000).0 == pixels);
        // Into the next step, whose change starts when the board reports it. The report arrives a
        // little later, and the window draws later still.
        let (_, report) = board.draw(board_sea(70), 3_000);
        screen.update(7, start + Duration::from_millis(3_030), report, Some(3_030));
        for time in [3_200, 3_400, 3_600, 4_000] {
            let (pixels, _) = board.draw(board_sea(70), time);
            assert!(mirror(&screen, start, None, time).0 == pixels, "{time} ms");
        }
    }

    #[test]
    fn a_mirror_that_starts_later_shows_the_step_the_board_holds() {
        let start = Instant::now();
        let mut board = Board::default();
        // One point up at a border: the board stays Happy, while 81 alone says Full of life.
        board.draw(board_sea(80), 1_000);
        board.draw(board_sea(81), 3_000);
        let (pixels, report) = board.draw(board_sea(81), 9_000);
        assert!(
            Board::default().draw(board_sea(81), 9_000).0 != pixels,
            "the two steps differ"
        );
        let screen = ScreenReports::default();
        assert!(mirror(&screen, start, Some(report), 9_000).0 == pixels);
    }

    #[test]
    fn a_change_into_gone_is_mirrored_to_its_end() {
        let start = Instant::now();
        let (screen, mut board) = (ScreenReports::default(), Board::default());
        let (_, report) = board.draw(board_sea(5), 1_000);
        assert!(mirror(&screen, start, Some(report), 1_000).1, "she gasps");
        let (_, report) = board.draw(board_sea(0), 3_000);
        assert!(mirror(&screen, start, Some(report), 3_000).1);
        for time in [3_200, 3_400] {
            let (pixels, _) = board.draw(board_sea(0), time);
            assert_eq!(mirror(&screen, start, None, time), (pixels, true));
        }
        let (pixels, _) = board.draw(board_sea(0), 4_100);
        assert!(mirror(&screen, start, None, 4_100).0 == pixels);
        assert!(!mirror(&screen, start, None, 4_200).1, "nothing moves now");
    }

    #[test]
    fn the_screen_clock_runs_between_reports_and_corrects_without_jumping() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut clock = ScreenClock {
            anchor: start,
            device_ms: 10_000,
            correction_ms: 0,
        };
        assert_eq!(clock.at(after(34)), 10_034);
        assert_eq!(clock.at(after(67)), 10_067);
        let phase = clock.at(after(500));
        clock.guide(after(500), 10_350);
        assert_eq!(clock.at(after(500)), phase);
        assert_eq!(clock.at(after(550)), phase + 40);
        assert_eq!(clock.at(after(1_250)), 11_100);
        clock.guide(after(1_250), 11_200);
        assert_eq!(clock.at(after(1_250)), 11_100);
        assert_eq!(clock.at(after(1_750)), 11_700);
    }

    #[test]
    fn the_screen_clock_extends_the_device_counter_through_wrap() {
        let at = Instant::now();
        let mut clock = ScreenClock {
            anchor: at,
            device_ms: u64::from(u32::MAX) - 19,
            correction_ms: 0,
        };
        let seen = at + Duration::from_millis(40);
        clock.guide(seen, 20);
        assert_eq!(clock.at(seen), u64::from(u32::MAX) + 21);
        assert_eq!(
            clock.at(seen + Duration::from_millis(33)),
            u64::from(u32::MAX) + 54
        );
    }
}
