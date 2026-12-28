//! The latest device-owned frame, scoped to the active connection and never persisted.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use kivori_model::Rgb565;
use kivori_protocol::buoy::displays::{ClockFace, UsageFace};
use kivori_protocol::usage_screen::{Face, Notice, Report, Surface};
use tauri::{ipc::Response, State};
use usage_screen_renderer::canvas::{Canvas, PIXELS};
use usage_screen_renderer::{report, screens};

use crate::runtime::state::AppState;

const FRESH_FOR: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct ScreenReports(Mutex<Option<(u32, Instant, Report)>>);

impl ScreenReports {
    pub fn update(&self, generation: u32, seen: Instant, report: Report) {
        *self.0.lock().expect("screen report lock") = Some((generation, seen, report));
    }

    fn read_at(&self, generation: u32, now: Instant) -> Option<Report> {
        let (current, seen, report) = (*self.0.lock().expect("screen report lock"))?;
        (current == generation && now.saturating_duration_since(seen) < FRESH_FOR).then_some(report)
    }
}

/// An empty response when no live frame is available. Otherwise, four little-endian tap bytes,
/// one face byte, one layer byte, and optionally a 240 by 240 RGBA frame.
#[tauri::command]
pub fn get_usage_screen(
    app: State<'_, AppState>,
    generation: u32,
    include_pixels: bool,
) -> Response {
    let current = {
        let status = app.status.lock().expect("status lock");
        status.connection == "connected"
            && status.connection_generation == generation
            && status.capabilities.contains(&"usageScreenV1")
    };
    let report = current
        .then(|| app.usage_screen.read_at(generation, Instant::now()))
        .flatten();
    Response::new(report.map_or_else(Vec::new, |report| encode(report, include_pixels)))
}

fn encode(report: Report, include_pixels: bool) -> Vec<u8> {
    let Some(picture) = report::picture(&report) else {
        return Vec::new();
    };
    let mut bytes = Vec::with_capacity(6 + if include_pixels { PIXELS * 4 } else { 0 });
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
    bytes.extend_from_slice(&[face, layer]);
    if include_pixels {
        let mut pixels = vec![0; PIXELS];
        screens::draw(
            &mut Canvas::new(&mut pixels),
            &picture,
            u64::from(report.drawn_ms),
        );
        for px in pixels {
            let (r, g, b) = Rgb565::from_raw(px).to_rgb888();
            bytes.extend_from_slice(&[r, g, b, 255]);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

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
        screen.update(7, now, report);
        assert_eq!(screen.read_at(7, now), Some(report));
        assert_eq!(screen.read_at(8, now), None);
        assert_eq!(screen.read_at(7, now + FRESH_FOR), None);
        assert_eq!(encode(report, false), [2, 0, 0, 0, 10, 0]);
        assert_eq!(encode(report, true).len(), 6 + PIXELS * 4);
    }
}
