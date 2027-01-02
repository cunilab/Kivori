//! What drifts round Asa: bubbles while she is in the water, sweat while she panics.

use crate::asa::{wave, Pose};
use crate::canvas::{Canvas, Color, Rect, U};
use crate::life::{Moment, Step, ONE};
use crate::shape::{ellipse, Paint, Point, Shape};

const BUBBLE: Color = Color::rgb(0x8F_E0DE);
const SWEAT: Color = Color::rgb(0xBF_E9FF);
/// Where each bubble rises, and how wide it is, in sub-pixels.
const BUBBLES: [(i32, i32); 5] = [(58, 38), (70, 54), (176, 70), (184, 38), (164, 54)];
/// Where the two drops of sweat start beside her, and how far apart in time they are.
const SWEATS: [(i32, i32); 2] = [(50, 0), (-51, 32_768)];

/// One bubble or drop: its middle in sub-pixels, its size and how solid it is.
#[derive(Clone, Copy, Default)]
struct Drop {
    middle: Point,
    radius: i32,
    alpha: i32,
}

/// The bubbles and drops of one picture.
#[derive(Clone, Copy)]
pub(crate) struct Drops {
    bubbles: [Drop; 5],
    sweat: [Drop; 2],
}

/// How far one round of `period_ms` has got, in 1/65,536.
fn phase(time_ms: u64, period_ms: u64, ahead: i32) -> i32 {
    (((time_ms % period_ms) * 65_536 / period_ms) as i32 + ahead) & 0xFFFF
}

impl Drops {
    /// `line` is the water's level in sub-pixels, where there is water.
    pub(crate) fn new(pose: &Pose, moment: &Moment, line: Option<i32>) -> Self {
        let time = pose.time_ms;
        let wet = moment.weight(Step::Life) + moment.weight(Step::Happy);
        let bubbles = core::array::from_fn(|at| {
            let Some(line) = line.filter(|_| wet > 0) else {
                return Drop::default();
            };
            let (x, radius) = BUBBLES[at];
            let ahead = at as i32 * 65_536 / 5;
            let k = phase(time, 3_400, ahead);
            // From beside the number up to just under the surface.
            let rise = i64::from(150 * U - line - 8 * U) * i64::from(k);
            let y = 150 * U - (rise >> 16) as i32;
            if y <= line + 6 * U {
                return Drop::default();
            }
            let sway = (3 * U * wave(time, 1_700, ahead) + 8_192) >> 14;
            // Fades in over the first sixth of its way.
            let fade = (6 * k).min(65_536);
            Drop {
                middle: (x * U + sway, y),
                radius,
                alpha: ((i64::from(fade) * 14 * i64::from(wet) / i64::from(ONE) + 32_768) >> 16)
                    as i32,
            }
        });
        let panic = moment.weight(Step::Panic);
        let sweat = core::array::from_fn(|at| {
            if panic == 0 {
                return Drop::default();
            }
            let (aside, ahead) = SWEATS[at];
            let k = phase(time, 1_100, ahead);
            let k = i64::from(k);
            let x = 120 * U + ((i64::from(aside * U) * (65_536 + k * 16 / 100)) >> 16) as i32;
            let y = 48 * U + ((i64::from(26 * U) * k) >> 16) as i32;
            let solid = 65_536 - ((k * k) >> 16);
            Drop {
                middle: (x, y),
                radius: 0,
                alpha: ((solid * 16 * i64::from(panic) / i64::from(ONE) + 32_768) >> 16) as i32,
            }
        });
        Self { bubbles, sweat }
    }

    /// The pixels each one can touch; an empty box for one that is not there.
    pub(crate) fn bounds(&self) -> [Rect; 7] {
        const NONE: Rect = Rect {
            x0: 0,
            y0: 1,
            x1: 0,
            y1: 0,
        };
        let around = |drop: &Drop, across: i32, above: i32, below: i32| {
            if drop.alpha == 0 {
                return NONE;
            }
            let (x, y) = drop.middle;
            Rect {
                x0: (x - across).div_euclid(U),
                y0: (y - above).div_euclid(U),
                x1: (x + across).div_euclid(U),
                y1: (y + below).div_euclid(U),
            }
        };
        core::array::from_fn(|at| match self.bubbles.get(at) {
            Some(bubble) => {
                let reach = bubble.radius + U;
                around(bubble, reach, reach, reach)
            }
            None => around(&self.sweat[at - 5], 5 * U, 7 * U, 5 * U),
        })
    }

    pub(crate) fn draw(&self, canvas: &mut Canvas<'_>, shape: &mut Shape) {
        for (drop, bounds) in self.bubbles.iter().chain(&self.sweat).zip(self.bounds()) {
            let clip = canvas.clip();
            if drop.alpha == 0
                || bounds.x1 < clip.x0
                || bounds.x0 > clip.x1
                || bounds.y1 < clip.y0
                || bounds.y0 > clip.y1
            {
                continue;
            }
            shape.clear();
            let paint = |color| Paint {
                alpha: drop.alpha,
                ..Paint::plain(color)
            };
            if drop.radius > 0 {
                let rim = |radius| ellipse::<16>(drop.middle, (radius, radius));
                shape.contour(&rim(drop.radius + U));
                let mut inner = rim(drop.radius - U);
                inner.reverse();
                shape.contour(&inner);
                shape.fill(canvas, paint(BUBBLE));
            } else {
                shape.contour(&tear(drop.middle));
                shape.fill(canvas, paint(SWEAT));
            }
        }
    }
}

/// A drop of sweat: a point on top and a round bottom, as two curves.
fn tear((x, y): Point) -> [Point; 12] {
    const STEPS: i32 = 6;
    let curve = |from: (i32, i32), by: (i32, i32), to: (i32, i32), step: i32| {
        let (t, s) = (step, STEPS - step);
        let mix =
            |a: i32, b: i32, c: i32| (a * s * s + 2 * b * s * t + c * t * t) * U / (STEPS * STEPS);
        (x + mix(from.0, by.0, to.0), y + mix(from.1, by.1, to.1))
    };
    core::array::from_fn(|at| {
        let at = at as i32;
        if at < STEPS {
            curve((0, -7), (6, 2), (0, 5), at)
        } else {
            curve((0, 5), (-6, 2), (0, -7), at - STEPS)
        }
    })
}
