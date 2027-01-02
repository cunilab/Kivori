//! Asa on the sea: where she is, how she holds her arms and what colour she has at a moment, and
//! the drawing of her body. Everything is a pure function of the time and of how much of each
//! step she shows, so the board and the desktop draw the same.

use crate::canvas::{Canvas, Color, Rect, SIZE, U};
use crate::face;
use crate::life::{Moment, Step, ONE};
use crate::sea::{motion, orientation, rotate, sine};
use crate::shape::{ellipse, Paint, Point, Shape};

/// The pixels from her middle to the top of her top tip, and that length in the drawing's units.
const RADIUS: i32 = 59;
const TOP: i32 = 97;
/// A full turn, and the sine's unit.
const TURN: i32 = 65_536;
const SCALE: i32 = 16_384;

/// Tips and the notches between them, clockwise from the top, with her arms out.
const UP: [(i32, i32); 10] = [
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
/// The same with everything hanging.
const HANGING: [(i32, i32); 10] = [
    (38, -66),
    (30, -24),
    (88, 12),
    (46, 20),
    (76, 62),
    (2, 44),
    (-74, 66),
    (-46, 20),
    (-86, 22),
    (-22, -30),
];
/// How far each point beats while she swims, in quarters. A negative one beats the other way.
const BEAT: [i32; 10] = [0, 0, 4, 0, 2, 0, -2, 0, -4, 0];

/// The round edge of her body, and how far her side shows under her, in the drawing's units.
const ROUND: i32 = 15;
const DEPTH: i32 = 9;
const FACE_RADIUS: i32 = 40;

/// What each step does to her body, in parts of [`ONE`]; the tilt in degrees. The lift, in pixels,
/// is how much higher she is than in the drawing, so that she never reaches into the number.
struct Body {
    droop: i32,
    grey: i32,
    squash: i32,
    tilt: i32,
    crack: i32,
    lift: i32,
}

const fn body(droop: i32, grey: i32, squash: i32, tilt: i32, crack: i32, lift: i32) -> Body {
    Body {
        droop,
        grey,
        squash,
        tilt,
        crack,
        lift,
    }
}

/// In the order of the steps.
const BODIES: [Body; 7] = [
    body(-31, 0, 0, 0, 0, 5),
    body(0, 0, 0, 0, 0, 0),
    body(20, 10, 0, 0, 0, 0),
    body(-15, 41, -8, 0, 0, 4),
    body(159, 108, 10, 3, 0, 2),
    body(230, 192, 26, -6, 192, 3),
    body(256, 256, 51, -16, 256, 8),
];

/// Each colour with its life in it and dried out, above the water and below.
const FRONT: [(u32, u32); 2] = [(0x55_B4E4, 0x8B_959D), (0x44_A9C4, 0x4F_7077)];
const SIDE: [(u32, u32); 2] = [(0x2F_7FB5, 0x5F_6870), (0x20_758C, 0x35_515A)];
const DISC: [(u32, u32); 2] = [(0x86_D0F4, 0xB9_C1C7), (0x93_DBE6, 0x8F_A5A8)];
const CRACK: Color = Color::rgb(0x39_434D);
/// The cracks in her skin.
const CRACKS: [&[(i32, i32)]; 3] = [
    &[(92, 2), (76, 8), (80, 16), (62, 16)],
    &[(-62, 70), (-60, 56), (-50, 54), (-46, 42)],
    &[(30, -74), (28, -60), (18, -56)],
];

fn mix((alive, dry): (u32, u32), grey: i32) -> Color {
    let channel = |shift: u32| {
        let (a, b) = (
            ((alive >> shift) & 0xFF) as i32,
            ((dry >> shift) & 0xFF) as i32,
        );
        ((a * (ONE - grey) + b * grey + ONE / 2) / ONE) as u32
    };
    Color::rgb(channel(16) << 16 | channel(8) << 8 | channel(0))
}

/// `sine` of a turn that takes `period_ms`, `ahead` of the clock by that much of a turn.
pub(crate) fn wave(time_ms: u64, period_ms: u64, ahead: i32) -> i32 {
    let turn = (time_ms % period_ms) as i64 * i64::from(TURN) / period_ms as i64;
    sine(turn as i32 + ahead)
}

/// `amplitude` times [`wave`].
fn swing(amplitude: i32, time_ms: u64, period_ms: u64, ahead: i32) -> i32 {
    (amplitude * wave(time_ms, period_ms, ahead) + SCALE / 2) >> 14
}

/// A quarter of a degree in 1/65,536 of a turn, times `quarters`.
const fn degrees(quarters: i32) -> i32 {
    quarters * TURN / (360 * 4)
}

/// Where Asa is and how she is, ready to be drawn.
pub(crate) struct Pose {
    /// Her middle, in sub-pixels.
    pub x: i32,
    pub y: i32,
    /// Her lean.
    turn: (i32, i32),
    /// Sub-pixels for sixteen of the drawing's units, across and down, times 16,384.
    scale: (i32, i32),
    droop: i32,
    grey: i32,
    crack: i32,
    /// How much of the swimming beat of her arms she does.
    swim: i32,
    /// Today's calm face, for a sea without a known number.
    pub face: Option<Step>,
    pub time_ms: u64,
}

impl Pose {
    /// Asa as she is while the number is not known: afloat, calm and as ever.
    pub(crate) fn plain(time_ms: u64) -> Self {
        Self {
            x: 120 * U,
            y: 80 * U + motion(time_ms).0,
            turn: orientation(0),
            scale: scale(0),
            droop: 0,
            grey: 0,
            crack: 0,
            swim: 0,
            face: None,
            time_ms,
        }
    }

    pub(crate) fn living(moment: &Moment, time_ms: u64) -> Self {
        let w = |step| moment.weight(step);
        let mix_of = |value: fn(&Body) -> i32| {
            BODIES
                .iter()
                .zip(moment.weights)
                .map(|(body, weight)| value(body) * weight)
                .sum::<i32>()
                / ONE
        };
        let t = time_ms;
        let (float, lean) = motion(t);
        let (life, panic, weak, last, gone) = (
            w(Step::Life),
            w(Step::Panic),
            w(Step::Weak),
            w(Step::Last),
            w(Step::Gone),
        );
        // Floating and hopping on the water, shaking out of it, sinking as she weakens.
        let y = 80 * U
            + ((float - 3 * U / 2) * (ONE - gone)
                + life * swing(4 * U, t, 2_600, 0)
                + panic * swing(13, t, 110, 0)
                + weak * 2 * U
                + last * (4 * U - swing(13, t, 2_600, 0) - 13)
                + gone * 9 * U)
                / ONE;
        let x = 120 * U + (life * swing(9 * U, t, 5_200, 0) + panic * swing(27, t, 85, 0)) / ONE;
        let tilt = BODIES
            .iter()
            .zip(moment.weights)
            .map(|(body, weight)| degrees(4 * body.tilt) * weight)
            .sum::<i32>();
        let turn = (lean * (ONE - life - gone).max(0)
            + life * swing(degrees(36), t, 5_200, TURN / 4)
            + panic * swing(degrees(32) / 5, t, 170, 0)
            + weak * swing(degrees(16), t, 3_800, 0)
            + tilt)
            / ONE;
        let lowest = 83 * U + gone * 8 * U / ONE;
        Self {
            x,
            y: y.min(lowest) - mix_of(|body| body.lift * U),
            turn: orientation(turn),
            scale: scale(mix_of(|body| body.squash)),
            droop: mix_of(|body| body.droop),
            grey: mix_of(|body| body.grey),
            crack: mix_of(|body| body.crack),
            swim: life,
            face: Some(moment.face()),
            time_ms,
        }
    }

    /// Sub-pixels for sixteen of the drawing's units where her shape does not matter, as in the
    /// width of a line, times 16,384.
    pub(crate) fn unit(&self) -> i32 {
        (self.scale.0 + self.scale.1) / 2
    }

    /// A point of the drawing, given in sixteenths of its units, on the screen in sub-pixels.
    pub(crate) fn at(&self, (x, y): Point) -> Point {
        let across = (x * self.scale.0 + (1 << 13)) >> 14;
        let down = (y * self.scale.1 + (1 << 13)) >> 14;
        let (x, y) = rotate(across, down, self.turn);
        (self.x + x, self.y + y)
    }

    /// Her ten corners, in sixteenths of the drawing's units.
    fn corners(&self) -> [Point; 10] {
        core::array::from_fn(|at| {
            let (up, hanging) = (UP[at], HANGING[at]);
            let mix = |a: i32, b: i32| a * U + (b - a) * U * self.droop / ONE;
            let (mut x, mut y) = (mix(up.0, hanging.0), mix(up.1, hanging.1));
            let beat = BEAT[at];
            if beat != 0 && self.swim != 0 {
                let ahead = if beat < 0 { TURN / 2 } else { 0 };
                let lift = (SCALE + wave(self.time_ms, 450, ahead)) / 2;
                y -= ((9 * U * beat.abs() / 4 * lift) >> 14) * self.swim / ONE;
            }
            if at == 0 {
                x += swing(5 * U, self.time_ms, 900, 0) * self.swim / ONE;
            }
            (x, y)
        })
    }
}

/// The squash makes her wider and shorter.
fn scale(squash: i32) -> (i32, i32) {
    let unit = RADIUS * SCALE / TOP;
    (
        unit * (ONE * ONE + squash * 115) / (ONE * ONE),
        unit * (ONE - squash) / ONE,
    )
}

/// The most corners the rounded outline can have.
const OUTLINE: usize = 56;

#[derive(Clone, Copy)]
struct Outline {
    points: [Point; OUTLINE],
    len: usize,
}

impl Outline {
    fn push(&mut self, point: Point) {
        if self.len < OUTLINE {
            self.points[self.len] = point;
            self.len += 1;
        }
    }

    fn points(&self) -> &[Point] {
        &self.points[..self.len]
    }

    /// The outline `radius` outside the corners: round at each tip, sharp in each notch.
    fn around(corners: &[Point; 10], radius: i32) -> Self {
        let mut outline = Self {
            points: [(0, 0); OUTLINE],
            len: 0,
        };
        // A direction as long as the radius.
        let long = |(x, y): Point| {
            let length = (x * x + y * y).unsigned_abs().isqrt().max(1) as i32;
            (x * radius / length, y * radius / length)
        };
        let normal = |from: Point, to: Point| long((to.1 - from.1, from.0 - to.0));
        let mut before = normal(corners[9], corners[0]);
        for (at, &corner) in corners.iter().enumerate() {
            let after = normal(corner, corners[(at + 1) % 10]);
            let moved = |(x, y): Point| (corner.0 + x, corner.1 + y);
            if before.0 * after.1 - before.1 * after.0 > 0 {
                let halfway = long((before.0 + after.0, before.1 + after.1));
                let first = long((before.0 + halfway.0, before.1 + halfway.1));
                let last = long((halfway.0 + after.0, halfway.1 + after.1));
                for end in [
                    before,
                    long((before.0 + first.0, before.1 + first.1)),
                    first,
                    long((first.0 + halfway.0, first.1 + halfway.1)),
                    halfway,
                    long((halfway.0 + last.0, halfway.1 + last.1)),
                    last,
                    long((last.0 + after.0, last.1 + after.1)),
                    after,
                ] {
                    outline.push(moved(end));
                }
            } else {
                // Where the two sides' outlines cross.
                let square = radius * radius;
                let reach = square + before.0 * after.0 + before.1 * after.1;
                let miter = |sum: i32| {
                    (i64::from(sum) * i64::from(square) / i64::from(reach.max(1))) as i32
                };
                outline.push(moved((
                    miter(before.0 + after.0),
                    miter(before.1 + after.1),
                )));
            }
            before = after;
        }
        outline
    }
}

/// One pose's body, worked out once and painted into each part of the picture that needs it.
pub(crate) struct Figure {
    pub pose: Pose,
    side: Outline,
    front: Outline,
}

impl Figure {
    pub(crate) fn new(pose: Pose) -> Self {
        let mut outline = Outline::around(&pose.corners(), ROUND * U);
        let mut side = outline;
        for (front, below) in outline.points[..outline.len]
            .iter_mut()
            .zip(&mut side.points)
        {
            *front = pose.at(*front);
            *below = pose.at((below.0, below.1 + DEPTH * U));
        }
        Self {
            pose,
            side,
            front: outline,
        }
    }

    /// The pixels her body can touch; her face and her cracks are inside it.
    pub(crate) fn bounds(&self) -> Rect {
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        // A crack can end outside her while she is still drying out.
        let cracks = CRACKS
            .iter()
            .flat_map(|line| line.iter())
            .filter(|_| self.pose.crack > 0)
            .map(|&(x, y)| self.pose.at((x * U, y * U)));
        let outlines = self.side.points().iter().chain(self.front.points());
        for (x, y) in outlines.copied().chain(cracks) {
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x), bottom.max(y));
        }
        // A crack is a little wider than the points it runs through.
        let margin = if self.pose.crack > 0 { 2 * U } else { 0 };
        Rect {
            x0: ((left - margin).div_euclid(U)).max(0),
            y0: ((top - margin).div_euclid(U)).max(0),
            x1: ((right + margin).div_euclid(U)).min(SIZE - 1),
            y1: ((bottom + margin).div_euclid(U)).min(SIZE - 1),
        }
    }

    /// Her body, its cracks and the disc of her face, in the water's colours where it covers her.
    pub(crate) fn body(
        &self,
        canvas: &mut Canvas<'_>,
        shape: &mut Shape,
        surface: Option<&[i16; SIZE as usize]>,
    ) {
        let bounds = self.bounds();
        canvas.figure(bounds);
        let clip = canvas.clip();
        if bounds.x1 < clip.x0 || bounds.x0 > clip.x1 || bounds.y1 < clip.y0 || bounds.y0 > clip.y1
        {
            return;
        }
        let pose = &self.pose;
        let paint = |colours: [(u32, u32); 2]| Paint {
            dry: mix(colours[0], pose.grey),
            wet: mix(colours[1], pose.grey),
            alpha: U,
            surface,
        };
        shape.clear();
        shape.contour(self.side.points());
        shape.fill(canvas, paint(SIDE));
        shape.clear();
        shape.contour(self.front.points());
        shape.fill(canvas, paint(FRONT));
        let alpha = (pose.crack * U + ONE / 2) / ONE;
        if alpha > 0 {
            shape.clear();
            for line in CRACKS {
                let point = |at: usize| (line[at].0 * U, line[at].1 * U);
                for at in 1..line.len() {
                    face::stroke(shape, pose, point(at - 1), point(at), 36 * U / 10);
                }
            }
            shape.fill(
                canvas,
                Paint {
                    alpha,
                    ..Paint::plain(CRACK)
                },
            );
        }
        let disc = ellipse::<32>((0, 0), (FACE_RADIUS * U, FACE_RADIUS * U)).map(|p| pose.at(p));
        shape.clear();
        shape.contour(&disc);
        shape.fill(canvas, paint(DISC));
    }

    /// Her eyes, mouth and cheeks, which go over the water's line.
    pub(crate) fn face(&self, canvas: &mut Canvas<'_>, shape: &mut Shape) {
        face::draw(canvas, shape, &self.pose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::life::STEPS;

    fn moment(step: Step) -> Moment {
        let mut weights = [0; 7];
        weights[step as usize] = ONE;
        Moment { weights, water: 0 }
    }

    #[test]
    fn gone_asa_does_not_move_at_all() {
        let figure = |time| Figure::new(Pose::living(&moment(Step::Gone), time));
        let first = figure(0);
        for time in (0..60_000).step_by(137) {
            let now = figure(time);
            assert_eq!(now.front.points(), first.front.points(), "{time}");
        }
    }

    #[test]
    fn every_other_step_moves() {
        for step in &STEPS[..6] {
            let figure = |time| Figure::new(Pose::living(&moment(*step), time));
            assert!(
                (0..6_000)
                    .step_by(37)
                    .any(|time| figure(time).front.points() != figure(0).front.points()),
                "{step:?}"
            );
        }
    }

    #[test]
    fn a_change_of_step_is_a_movement_and_not_a_jump() {
        use crate::life::Life;
        use solmarin_protocol::bobber::Name;

        let corners = |moment: &Moment, time| {
            let pose = Pose::living(moment, time);
            pose.corners().map(|corner| pose.at(corner))
        };
        let levels = [100, 70, 50, 30, 15, 5, 0];
        let mut furthest = 0;
        for from in levels {
            for to in levels {
                let mut life = Life::new();
                life.observe(Name::from_text("Claude"), from, None, 0);
                let mut last = corners(&life.moment(9_967).unwrap(), 9_967);
                life.observe(Name::from_text("Claude"), to, None, 10_000);
                for time in (10_000..11_200).step_by(33) {
                    let now = corners(&life.moment(time).unwrap(), time);
                    for (a, b) in last.iter().zip(&now) {
                        let step = (a.0 - b.0).abs().max((a.1 - b.1).abs());
                        furthest = furthest.max(step);
                    }
                    last = now;
                }
            }
        }
        // No point of her outline moves further than this from one picture to the next.
        assert!(furthest <= 16 * U, "{} pixels", furthest / U);
    }

    #[test]
    fn the_rounded_outline_follows_each_corner() {
        let pose = Pose::living(&moment(Step::Happy), 0);
        let outline = Outline::around(&pose.corners(), ROUND * U);
        assert_eq!(outline.len, 5 * 9 + 5);
        // The top tip's round end is the radius above its corner.
        let top = outline.points().iter().map(|p| p.1).min().unwrap();
        assert!((top - (-82 - ROUND) * U).abs() <= 2, "{top}");
    }
}
