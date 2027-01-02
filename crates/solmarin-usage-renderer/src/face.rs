//! Asa's face on the sea, one for each step. Coordinates are tenths of the drawing's units around
//! her middle, and they move, lean and squash with her.

use crate::asa::{wave, Pose};
use crate::canvas::{Canvas, Color, U};
use crate::life::Step;
use crate::shape::{arc, capsule, ellipse, Paint, Point, Shape};

const INK: Color = Color::rgb(0x10_131A);
const WHITE: Color = Color::rgb(0xFF_FFFF);
const PINK: Color = Color::rgb(0xFF_8F86);
const PALE_PINK: Color = Color::rgb(0xC9_8F8C);
/// The two eyes' places.
const EYES: [i32; 2] = [-170, 170];
const EYE_X: i32 = 170;

/// Sixteenths of a unit from tenths.
const fn unit(tenths: i32) -> i32 {
    tenths * U / 10
}

const fn at(x: i32, y: i32) -> Point {
    (unit(x), unit(y))
}

/// Adds the straight line from one point of the drawing to another, `width` sixteenths of a unit
/// wide, to the shape.
pub(crate) fn stroke(shape: &mut Shape, pose: &Pose, from: Point, to: Point, width: i32) {
    let (from, to) = (pose.at(from), pose.at(to));
    let radius = (width / 2 * pose.unit() + (1 << 13)) >> 14;
    shape.contour(&capsule(from, to, radius));
}

struct Pen<'a, 'c> {
    canvas: &'a mut Canvas<'c>,
    shape: &'a mut Shape,
    pose: &'a Pose,
}

impl Pen<'_, '_> {
    fn paint(&mut self, color: Color, alpha: i32) {
        self.shape.fill(
            self.canvas,
            Paint {
                alpha,
                ..Paint::plain(color)
            },
        );
        self.shape.clear();
    }

    fn add(&mut self, points: &[Point]) {
        let mut moved = [(0, 0); 24];
        for (to, &from) in moved.iter_mut().zip(points) {
            *to = self.pose.at(from);
        }
        self.shape.contour(&moved[..points.len().min(24)]);
    }

    fn polygon(&mut self, points: &[Point], color: Color) {
        self.add(points);
        self.paint(color, U);
    }

    /// An ellipse at `centre` with these radii, all in tenths.
    fn oval(&mut self, centre: (i32, i32), radii: (i32, i32), color: Color) {
        let points = ellipse::<20>(at(centre.0, centre.1), at(radii.0, radii.1));
        self.polygon(&points, color);
    }

    /// Lines through `points`, `width` tenths wide, painted as one.
    fn lines(&mut self, points: &[Point], width: i32) {
        for pair in points.windows(2) {
            stroke(self.shape, self.pose, pair[0], pair[1], unit(width));
        }
        self.paint(INK, U);
    }

    fn line(&mut self, from: (i32, i32), to: (i32, i32), width: i32) {
        self.lines(&[at(from.0, from.1), at(to.0, to.1)], width);
    }

    /// Part of a circle's rim; `from` and `sweep` in thousandths of a turn.
    fn rim(&mut self, centre: (i32, i32), radius: i32, from: i32, sweep: i32, width: i32) {
        let points: [Point; 9] = arc(
            at(centre.0, centre.1),
            (unit(radius), unit(radius)),
            from * 65_536 / 1_000,
            sweep * 65_536 / 1_000,
        );
        self.lines(&points, width);
    }

    /// Two open eyes, `dx` aside and with a light in them when `light` is set.
    fn eyes(&mut self, y: i32, radii: (i32, i32), light: Option<((i32, i32), (i32, i32))>) {
        for x in EYES {
            self.oval((x, y), radii, INK);
            if let Some(((dx, dy), size)) = light {
                self.oval((x + dx, y + dy), size, WHITE);
            }
        }
    }

    fn shut(&mut self, y: i32) {
        for x in EYES {
            self.line((x - 60, y), (x + 60, y), 70);
        }
    }

    fn laughing(&mut self) {
        if self.pose.time_ms % 3_200 < 2_100 {
            for x in EYES {
                self.rim((x, -40), 90, 550, 400, 70);
            }
        } else {
            self.eyes(-70, (80, 110), Some(((30, -40), (30, 35))));
        }
        let mouth: [Point; 13] = arc(at(0, 90), at(120, 120), 0, 32_768);
        self.polygon(&mouth, INK);
        self.oval((0, 170), (70, 40), PINK);
        for x in [-290, 290] {
            let cheek = ellipse::<16>(at(x, 80), at(50, 32));
            self.add(&cheek);
            // A little over half solid.
            self.paint(PINK, 9);
        }
    }

    fn smiling(&mut self) {
        if self.pose.time_ms % 4_000 > 3_860 {
            self.shut(-50);
        } else {
            self.eyes(-60, (75, 110), Some(((26, -40), (28, 32))));
        }
        self.rim((0, 60), 100, 75, 350, 60);
    }

    fn calm(&mut self) {
        let turn = self.pose.time_ms % 5_000;
        if turn > 4_500 && turn < 4_660 {
            self.shut(-40);
        } else {
            // Now and then she looks down at the water.
            let look = if turn > 2_400 && turn < 4_200 { 40 } else { 0 };
            self.eyes(-60 + look, (70, 100), None);
        }
        self.line((-60, 160), (60, 160), 60);
    }

    fn panic(&mut self) {
        let glance = [-40, -40, 40, 40, 0][(self.pose.time_ms / 320 % 5) as usize];
        for x in EYES {
            // The rim is what shows of a dark eye round the white one.
            self.oval((x, -60), (145, 160), INK);
            self.oval((x, -60), (115, 130), WHITE);
            self.oval((x + glance, -40), (46, 54), INK);
        }
        self.line((-340, -270), (-150, -330), 55);
        self.line((340, -270), (150, -330), 55);
        let z = 16 * wave(self.pose.time_ms, 180, 0) / 16_384;
        self.lines(
            &[
                at(-130, 210 + z),
                at(-65, 160 - z),
                at(0, 210 + z),
                at(65, 160 - z),
                at(130, 210 + z),
            ],
            55,
        );
    }

    fn weak(&mut self) {
        for x in EYES {
            // The lower part of an eye under its heavy lid.
            let eye: [Point; 13] = arc(at(x, -40), at(75, 100), -1_045, 34_858);
            self.polygon(&eye, INK);
            let slant = if x < 0 { 30 } else { -30 };
            self.line((x - 100, -50 + slant), (x + 100, -50 - slant), 60);
        }
        self.lines(&[at(-90, 190), at(-30, 170), at(40, 185), at(90, 205)], 55);
    }

    fn last_breath(&mut self) {
        let time = self.pose.time_ms;
        let gasp = (16_384 + wave(time, 2_600, 0)) / 2;
        self.line((-EYE_X - 80, -30), (-EYE_X + 80, -10), 65);
        // One eye opens now and then.
        if time % 5_200 < 500 {
            self.oval((EYE_X, -30), (65, 50), INK);
        } else {
            self.line((EYE_X - 80, -10), (EYE_X + 80, -30), 65);
        }
        self.oval(
            (0, 170),
            (60 + 15 * gasp / 16_384, 35 + 55 * gasp / 16_384),
            INK,
        );
    }

    fn gone(&mut self) {
        for x in EYES {
            self.line((x - 70, -120), (x + 70, 20), 70);
            self.line((x + 70, -120), (x - 70, 20), 70);
        }
        self.line((-90, 180), (90, 180), 60);
        let mut tongue = [(0, 0); 14];
        tongue[..3].copy_from_slice(&[at(10, 190), at(100, 190), at(100, 240)]);
        let round: [Point; 11] = arc(at(55, 240), at(45, 45), 0, 32_768);
        tongue[3..].copy_from_slice(&round);
        self.polygon(&tongue, PALE_PINK);
    }

    /// Today's calm face, for a sea without a known number.
    fn plain(&mut self) {
        for x in [-160, 160] {
            self.line((x, -100), (x, 20), 140);
        }
    }
}

pub(crate) fn draw(canvas: &mut Canvas<'_>, shape: &mut Shape, pose: &Pose) {
    shape.clear();
    let mut pen = Pen {
        canvas,
        shape,
        pose,
    };
    match pose.face {
        None => pen.plain(),
        Some(Step::Life) => pen.laughing(),
        Some(Step::Happy) => pen.smiling(),
        Some(Step::Calm) => pen.calm(),
        Some(Step::Panic) => pen.panic(),
        Some(Step::Weak) => pen.weak(),
        Some(Step::Last) => pen.last_breath(),
        Some(Step::Gone) => pen.gone(),
    }
}
