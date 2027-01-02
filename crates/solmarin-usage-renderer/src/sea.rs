//! Fixed-point motion for the Living sea.

use crate::canvas::{Rect, SIZE, U};
use crate::life::ONE;

const CYCLE_MS: u64 = 60_000;
const TURN: i32 = 65_536;
const SCALE: i32 = 16_384;
/// The furthest the water line gets from its level, in sub-pixels.
const SWING: i32 = 85;
const QUARTER: [i32; 65] = [
    0, 402, 804, 1205, 1606, 2006, 2404, 2801, 3196, 3590, 3981, 4370, 4756, 5139, 5520, 5897,
    6270, 6639, 7005, 7366, 7723, 8076, 8423, 8765, 9102, 9434, 9760, 10080, 10394, 10702, 11003,
    11297, 11585, 11866, 12140, 12406, 12665, 12916, 13160, 13395, 13623, 13842, 14053, 14256,
    14449, 14635, 14811, 14978, 15137, 15286, 15426, 15557, 15679, 15791, 15893, 15986, 16069,
    16143, 16207, 16261, 16305, 16340, 16364, 16379, 16384,
];

/// Sine in units of `SCALE`, with a full turn expressed as `TURN`.
pub(crate) fn sine(turn: i32) -> i32 {
    let phase = (turn & 0xffff) as usize;
    let quadrant = phase >> 14;
    let within = phase & 0x3fff;
    let position = if quadrant & 1 == 0 {
        within
    } else {
        0x4000 - within
    };
    let index = position >> 8;
    let low = QUARTER[index];
    let high = QUARTER[(index + 1).min(64)];
    let value = low + ((high - low) * (position & 0xff) as i32 + 128) / 256;
    if quadrant < 2 {
        value
    } else {
        -value
    }
}

#[derive(Clone, Copy)]
struct Wave {
    rise: i32,
    long: i32,
    short: i32,
}

impl Wave {
    fn at(time_ms: u64) -> Self {
        let time = (time_ms % CYCLE_MS) as i32;
        Self {
            rise: 180 * sine((time % 6_000) * TURN / 6_000),
            long: (time % 7_500) * TURN / 7_500,
            short: (time % 5_000) * TURN / 5_000,
        }
    }

    fn height(self, x: i32) -> i32 {
        let sum = self.rise
            + 240 * sine(x * TURN / (210 * U) + self.long)
            + 110 * sine(x * TURN / (84 * U) - self.short);
        let divisor = SCALE * 100;
        (sum * U + sum.signum() * (divisor / 2)) / divisor
    }
}

/// The water's level in sub-pixels for a height of `water` 256ths of a percent: at 100% there is
/// a twentieth of air above it, inside the ring where there is one. Zero is dry, and the last
/// percent is still above the ring's lower edge.
pub(crate) fn level(water: i32, ring: bool) -> Option<i32> {
    // The bottom in pixels, and hundredths of a sub-pixel for one percent: 2 pixels from 223
    // inside the ring, whose edge the waves would otherwise carry the last percent under, and 2.2
    // from 232 without.
    let (bottom, fall) = if ring { (223, 3_200) } else { (232, 3_520) };
    (water > 0).then(|| bottom * U - (water.min(100 * ONE) * fall + 50 * ONE) / (100 * ONE))
}

/// Heights at each pixel centre, in sixteenths of a pixel.
pub(crate) fn columns(level: i32, time_ms: u64) -> [i16; SIZE as usize] {
    let wave = Wave::at(time_ms);
    core::array::from_fn(|x| (level + wave.height(x as i32 * U + U / 2)) as i16)
}

/// Asa follows the water a quarter second later. The angle is in units of a full turn.
pub(crate) fn motion(time_ms: u64) -> (i32, i32) {
    let earlier = (time_ms % CYCLE_MS + CYCLE_MS - 250) % CYCLE_MS;
    let wave = Wave::at(earlier);
    let float = (wave.height(120 * U) * 3 / 4).clamp(-3 * U, 3 * U);
    let slope = wave.height(150 * U) - wave.height(90 * U);
    let tilt = (slope * 115 * TURN / (100 * U * 360)).clamp(-TURN * 5 / 360, TURN * 5 / 360);
    (float, tilt)
}

pub(crate) fn orientation(tilt: i32) -> (i32, i32) {
    (sine(tilt + TURN / 4), sine(tilt))
}

/// Rotates a point in subpixels around Asa's centre.
pub(crate) fn rotate(x: i32, y: i32, (cos, sin): (i32, i32)) -> (i32, i32) {
    ((cos * x - sin * y) / SCALE, (sin * x + cos * y) / SCALE)
}

/// What a sea picture shows that moves, and what of the rest can differ from the last one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scene {
    /// The water's level, `None` without water.
    pub level: Option<i32>,
    /// Where Asa is.
    pub asa: Rect,
    /// The bubbles and drops round her.
    pub drops: [Rect; 7],
    /// What the ring of five hours shows.
    pub ring: Option<u8>,
}

/// An area without a pixel.
const NONE: Rect = Rect {
    x0: 0,
    y0: 1,
    x1: 0,
    y1: 0,
};

/// The most areas one picture is drawn again in: the water's band, and each moving thing above
/// and below it.
pub(crate) const AREAS: usize = 1 + 2 * 8;

fn empty(area: Rect) -> bool {
    area.x0 > area.x1 || area.y0 > area.y1
}

fn hull(a: Rect, b: Rect) -> Rect {
    if empty(a) {
        b
    } else if empty(b) {
        a
    } else {
        Rect {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        }
    }
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

/// The rows the water line can cross at `level`, or the bottom of the screen without water.
fn band(level: Option<i32>) -> (i32, i32) {
    // The line is three pixels wide and soft for one more.
    let reach = SWING + 3 * U;
    level.map_or((SIZE - 1, SIZE - 1), |level| {
        (
            ((level - reach) / U).max(0),
            ((level + reach) / U).min(SIZE - 1),
        )
    })
}

impl Scene {
    /// Everything in which this picture can differ from `before`, whose ring was the same: the
    /// band from the old water line to the new one, and where each moving thing was and is. The
    /// areas that are not needed are empty.
    pub(crate) fn changed(&self, before: &Self) -> [Rect; AREAS] {
        let water = (before.level.is_some() || self.level.is_some()).then(|| {
            let (old, new) = (band(before.level), band(self.level));
            Rect {
                x0: 0,
                y0: old.0.min(new.0),
                x1: SIZE - 1,
                y1: old.1.max(new.1),
            }
        });
        let mut areas = [NONE; AREAS];
        let mut len = 1;
        let moving = core::iter::once(hull(before.asa, self.asa)).chain(
            before
                .drops
                .iter()
                .zip(&self.drops)
                .map(|(&a, &b)| hull(a, b)),
        );
        for area in moving {
            // What the band already covers is not drawn twice.
            let (above, below) = match water {
                Some(water) => (
                    Rect {
                        y1: area.y1.min(water.y0 - 1),
                        ..area
                    },
                    Rect {
                        y0: area.y0.max(water.y1 + 1),
                        ..area
                    },
                ),
                None => (area, NONE),
            };
            for part in [above, below] {
                if empty(part) {
                    continue;
                }
                // One area for things that touch, so that no pixel is worked out twice.
                let mut joined = part;
                let mut at = 1;
                while at < len {
                    if overlap(areas[at], joined) {
                        joined = hull(areas[at], joined);
                        len -= 1;
                        areas[at] = areas[len];
                        areas[len] = NONE;
                        at = 1;
                    } else {
                        at += 1;
                    }
                }
                areas[len] = joined;
                len += 1;
            }
        }
        areas[0] = water.unwrap_or(NONE);
        areas
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_water_falls_in_a_straight_line_from_a_twentieth_of_air_to_nothing() {
        for (left, open, ringed) in [
            (100, 12 * U, 23 * U),
            (50, 122 * U, 123 * U),
            (1, 230 * U - 3, 221 * U),
        ] {
            assert_eq!(level(left * ONE, false), Some(open), "{left}%");
            assert_eq!(
                level(left * ONE, true),
                Some(ringed),
                "{left}% with the ring"
            );
        }
        assert_eq!(level(0, false), None);
        assert_eq!(level(0, true), None);
    }

    #[test]
    fn the_areas_of_a_change_cover_the_old_and_the_new_and_not_each_other() {
        let scene = |level, y| Scene {
            level,
            asa: Rect {
                x0: 60,
                y0: y,
                x1: 180,
                y1: y + 120,
            },
            drops: [NONE; 7],
            ring: None,
        };
        let areas = scene(Some(100 * U), 30).changed(&scene(Some(60 * U), 20));
        assert!(areas[0].y0 < 60 && areas[0].y1 > 100);
        let covers = |x, y| {
            areas
                .iter()
                .filter(|a| !empty(**a) && (a.x0..=a.x1).contains(&x) && (a.y0..=a.y1).contains(&y))
                .count()
        };
        for y in 0..240 {
            assert!(covers(120, y) <= 1, "row {y} twice");
            if (20..=150).contains(&y) {
                assert_eq!(covers(120, y), 1, "row {y}");
            }
        }
        // Water that goes leaves nothing behind down to the bottom.
        let areas = scene(None, 20).changed(&scene(Some(200 * U), 20));
        assert_eq!(areas[0].y1, 239);
        assert!(areas[0].y0 < 200);
    }

    #[test]
    fn the_columns_follow_the_level() {
        let line = level(50 * ONE, false).unwrap();
        for y in columns(line, 1_234) {
            assert!((i32::from(y) - line).abs() <= SWING);
        }
    }

    #[test]
    fn the_wave_is_bounded_and_loops_with_subpixel_motion() {
        let mut fractional = false;
        let mut lean = false;
        for time in (0..CYCLE_MS).step_by(37) {
            let wave = Wave::at(time);
            assert_eq!(
                wave.height(120 * U),
                Wave::at(time + CYCLE_MS).height(120 * U)
            );
            let (float, tilt) = motion(time);
            assert!(float.abs() <= 3 * U);
            assert!(tilt.abs() <= TURN * 5 / 360);
            assert_eq!(motion(time + CYCLE_MS), (float, tilt));
            fractional |= float % U != 0;
            lean |= tilt != 0;
            for x in (0..SIZE * U).step_by(11) {
                assert!(wave.height(x).abs() <= SWING);
            }
        }
        assert!(fractional && lean);
        for x in (0..SIZE * U).step_by(11) {
            assert!((Wave::at(59_999).height(x) - Wave::at(60_000).height(x)).abs() <= 1);
        }
        assert_eq!(columns(64 * U, 0), columns(64 * U, 60_000));
    }
}
