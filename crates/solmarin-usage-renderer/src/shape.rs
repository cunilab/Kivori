//! Smooth filling of closed outlines: four samples down each pixel, exact across it.
//!
//! Every contour winds the same way, so contours that overlap make one shape, painted once.
//! A contour that winds the other way cuts a hole. Coordinates are in sixteenths of a pixel.

use crate::canvas::{Canvas, Color, Rect, SIZE, U};

/// Samples down each pixel, and how far apart they are.
const SAMPLES: i32 = 4;
const APART: i32 = U / SAMPLES;
/// A pixel all four samples cover whole.
const FULL: i32 = SAMPLES * U;
/// The sides of one shape.
const MAX_EDGES: usize = 144;
/// No side: the end of a row's list.
const NONE: u8 = u8::MAX;
/// The most sides one row of pixels can hold.
const MAX_OPEN: usize = 56;
/// Bits for the columns of a row and the one after it.
const MARK_WORDS: usize = (SIZE as usize + 2).div_ceil(32);

pub(crate) type Point = (i32, i32);

#[derive(Clone, Copy, Default)]
struct Edge {
    top: i32,
    bottom: i32,
    /// Where it is at `top`, and how far it moves for each sub-pixel down, both times 65,536.
    x: i32,
    slope: i32,
    wind: i8,
}

/// A side while the rows it reaches are filled.
#[derive(Clone, Copy, Default)]
struct Side {
    /// Where it is at the next sample, times 65,536, and how far it moves to the one after.
    x: i32,
    step: i32,
    top: i32,
    bottom: i32,
    wind: i32,
}

/// What a shape is painted with. Below the water's surface it is `wet`.
#[derive(Clone, Copy)]
pub(crate) struct Paint<'a> {
    pub dry: Color,
    pub wet: Color,
    /// Sixteenths.
    pub alpha: i32,
    /// The water's height at each column, or `None` for a shape that does not change in it.
    pub surface: Option<&'a [i16; SIZE as usize]>,
}

impl Paint<'_> {
    pub(crate) const fn plain(color: Color) -> Self {
        Self {
            dry: color,
            wet: color,
            alpha: U,
            surface: None,
        }
    }
}

pub(crate) struct Shape {
    edges: [Edge; MAX_EDGES],
    len: usize,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Shape {
    pub(crate) const fn new() -> Self {
        Self {
            edges: [Edge {
                top: 0,
                bottom: 0,
                x: 0,
                slope: 0,
                wind: 0,
            }; MAX_EDGES],
            len: 0,
            left: i32::MAX,
            top: i32::MAX,
            right: i32::MIN,
            bottom: i32::MIN,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
        (self.left, self.top, self.right, self.bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    }

    /// The pixels the shape can touch.
    pub(crate) fn bounds(&self) -> Option<Rect> {
        (self.left <= self.right).then(|| Rect {
            x0: self.left.div_euclid(U),
            y0: self.top.div_euclid(U),
            x1: (self.right - 1).div_euclid(U),
            y1: (self.bottom - 1).div_euclid(U),
        })
    }

    fn side(&mut self, from: Point, to: Point) {
        (self.left, self.right) = (self.left.min(from.0), self.right.max(from.0));
        (self.top, self.bottom) = (self.top.min(from.1), self.bottom.max(from.1));
        if from.1 == to.1 || self.len == MAX_EDGES {
            debug_assert!(self.len < MAX_EDGES, "a shape with too many sides");
            return;
        }
        let (high, low, wind) = if from.1 < to.1 {
            (from, to, 1)
        } else {
            (to, from, -1)
        };
        self.edges[self.len] = Edge {
            top: high.1,
            bottom: low.1,
            x: high.0 << 16,
            slope: ((low.0 - high.0) << 16) / (low.1 - high.1),
            wind,
        };
        self.len += 1;
    }

    /// Adds a closed contour through `points`.
    pub(crate) fn contour(&mut self, points: &[Point]) {
        let Some(&last) = points.last() else {
            return;
        };
        let mut from = last;
        for &to in points {
            self.side(from, to);
            from = to;
        }
    }

    /// Paints the shape inside the canvas's clip.
    // On the board it runs from RAM: Asa is most of the time a picture takes, and reading this
    // loop from flash again and again would add a sixth to it.
    #[cfg_attr(target_os = "none", link_section = ".data.shape_fill")]
    #[inline(never)]
    pub(crate) fn fill(&self, canvas: &mut Canvas<'_>, paint: Paint<'_>) {
        let Some(bounds) = self.bounds() else {
            return;
        };
        let clip = canvas.clip();
        let (left, right) = (bounds.x0.max(clip.x0), bounds.x1.min(clip.x1));
        let (top, bottom) = (bounds.y0.max(clip.y0), bounds.y1.min(clip.y1));
        if left > right || top > bottom || paint.alpha <= 0 {
            return;
        }
        // The water's highest and lowest point over these columns.
        let (highest, lowest) = paint.surface.map_or((i32::MAX, i32::MAX), |surface| {
            surface[left as usize..=right as usize]
                .iter()
                .fold((i32::MAX, i32::MIN), |(high, low), &y| {
                    (high.min(i32::from(y)), low.max(i32::from(y)))
                })
        });
        // The sides by the row they begin in, so that each row only has to take up its own.
        let mut first = [NONE; SIZE as usize];
        let mut after = [NONE; MAX_EDGES];
        for (at, edge) in self.edges[..self.len].iter().enumerate() {
            let row = edge.top.div_euclid(U).max(top);
            // A short side between two samples is never read.
            let reads = (edge.top + APART / 2 - 1).div_euclid(APART) * APART + APART / 2;
            if row <= bottom && reads.max(top * U + APART / 2) < edge.bottom {
                after[at] = first[row as usize];
                first[row as usize] = at as u8;
            }
        }
        // The sides that reach into the row, kept from left to right.
        let mut open = [Side::default(); MAX_OPEN];
        let mut open_len = 0;
        // What each pixel of a row adds to the cover of the one before it, and a bit for every
        // pixel that adds something: between two of those the cover stays the same.
        let mut change = [0_i16; SIZE as usize + 2];
        let mut marked = [0_u32; MARK_WORDS];
        let (from_x, to_x) = (left * U, (right + 1) * U);
        for py in top..=bottom {
            canvas.run_checkpoint(py);
            let start = py * U + APART / 2;
            let mut kept = 0;
            for at in 0..open_len {
                if open[at].bottom > start {
                    open[kept] = open[at];
                    kept += 1;
                }
            }
            open_len = kept;
            let mut at = first[py as usize];
            while at != NONE && open_len < MAX_OPEN {
                let edge = &self.edges[usize::from(at)];
                // Before the side begins the place means nothing and may wrap; it is not read.
                open[open_len] = Side {
                    x: edge
                        .x
                        .wrapping_add(edge.slope.wrapping_mul(start - edge.top)),
                    step: edge.slope.wrapping_mul(APART),
                    top: edge.top,
                    bottom: edge.bottom,
                    wind: i32::from(edge.wind),
                };
                open_len += 1;
                at = after[usize::from(at)];
            }
            debug_assert!(at == NONE, "a row with too many sides");
            for sample in 0..SAMPLES {
                let y = start + sample * APART;
                // Almost sorted already, from the sample before.
                for at in 1..open_len {
                    // By swaps: shifting them along would become a call for each one.
                    let mut to = at;
                    while to > 0 && open[to - 1].x > open[to].x {
                        open.swap(to - 1, to);
                        to -= 1;
                    }
                }
                let (mut winding, mut begin) = (0_i32, 0);
                for side in &mut open[..open_len] {
                    let place = side.x;
                    side.x = side.x.wrapping_add(side.step);
                    if y < side.top || y >= side.bottom {
                        continue;
                    }
                    let x = (place + (1 << 15)) >> 16;
                    if winding == 0 {
                        begin = x;
                    }
                    winding += side.wind;
                    if winding != 0 {
                        continue;
                    }
                    let (a, b) = (begin.max(from_x), x.min(to_x));
                    if a >= b {
                        continue;
                    }
                    let (pa, fa) = (a.div_euclid(U), a.rem_euclid(U) as i16);
                    let (pb, fb) = (b.div_euclid(U), b.rem_euclid(U) as i16);
                    for (x, add) in [
                        (pa, U as i16 - fa),
                        (pa + 1, fa),
                        (pb, fb - U as i16),
                        (pb + 1, -fb),
                    ] {
                        let x = x as usize;
                        change[x] += add;
                        marked[x / 32] |= 1 << (x % 32);
                    }
                }
            }
            // The row's centre is above the water, below it, or the surface crosses the row.
            let centre = py * U + U / 2;
            let all = if centre < highest {
                Some(paint.dry)
            } else if centre >= lowest {
                Some(paint.wet)
            } else {
                None
            };
            let row = (py * SIZE) as usize;
            let pixels = &mut canvas.pixels_mut()[row..row + SIZE as usize];
            let (mut cover, mut from) = (0_i32, 0);
            for (word, bits) in marked.iter_mut().enumerate() {
                while *bits != 0 {
                    let x = word * 32 + bits.trailing_zeros() as usize;
                    *bits &= *bits - 1;
                    // The stretch up to here has the cover the marks before it add up to.
                    if cover != 0 {
                        let alpha = (cover * paint.alpha + FULL / 2) / FULL;
                        let stretch = from..x.min(right as usize + 1);
                        match all {
                            Some(color) if alpha >= U => {
                                if stretch.start < stretch.end {
                                    pixels[stretch].fill(color.0);
                                }
                            }
                            _ => {
                                for at in stretch {
                                    let color = all.unwrap_or_else(|| {
                                        let line = paint
                                            .surface
                                            .map_or(i32::MAX, |line| i32::from(line[at]));
                                        if centre < line {
                                            paint.dry
                                        } else {
                                            paint.wet
                                        }
                                    });
                                    let pixel = &mut pixels[at];
                                    if alpha >= U {
                                        *pixel = color.0;
                                    } else if alpha > 0 {
                                        *pixel = color.over(Color(*pixel), alpha).0;
                                    }
                                }
                            }
                        }
                    }
                    cover += i32::from(change[x]);
                    change[x] = 0;
                    from = x;
                }
            }
        }
    }
}

/// The points of an ellipse, as many as its size needs, winding as every contour does here.
/// `from` and `sweep` are in 1/65,536 of a turn, clockwise on the screen from three o'clock.
pub(crate) fn arc<const N: usize>(
    (cx, cy): Point,
    (rx, ry): (i32, i32),
    from: i32,
    sweep: i32,
) -> [Point; N] {
    core::array::from_fn(|at| {
        let turn = from + sweep * at as i32 / (N as i32 - 1).max(1);
        let (cos, sin) = crate::sea::orientation(turn);
        (
            cx + (rx * cos + (1 << 13)) / (1 << 14),
            cy + (ry * sin + (1 << 13)) / (1 << 14),
        )
    })
}

/// A whole ellipse of `N` sides.
pub(crate) fn ellipse<const N: usize>(centre: Point, radii: (i32, i32)) -> [Point; N] {
    let n = N as i32;
    arc(centre, radii, 0, 65_536 * (n - 1) / n)
}

/// The outline of a straight line `radius` thick on each side, with round ends.
pub(crate) fn capsule(from: Point, to: Point, radius: i32) -> [Point; 12] {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).unsigned_abs().isqrt() as i32;
    // The side normal, `radius` long.
    let (nx, ny) = if len == 0 {
        (0, -radius)
    } else {
        (dy * radius / len, -dx * radius / len)
    };
    // Half a turn in five steps: the normal turned, in 1/16,384.
    const STEPS: [(i32, i32); 6] = [
        (16_384, 0),
        (13_255, 9_630),
        (5_063, 15_582),
        (-5_063, 15_582),
        (-13_255, 9_630),
        (-16_384, 0),
    ];
    core::array::from_fn(|at| {
        let ((cos, sin), end, sign) = if at < 6 {
            (STEPS[at], to, 1)
        } else {
            (STEPS[at - 6], from, -1)
        };
        let x = (nx * cos - ny * sin) / 16_384;
        let y = (nx * sin + ny * cos) / 16_384;
        (end.0 + sign * x, end.1 + sign * y)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::PIXELS;

    const WHITE: Color = Color::rgb(0xFF_FFFF);

    fn filled(shape: &Shape) -> std::vec::Vec<u16> {
        let mut pixels = std::vec![0; PIXELS];
        shape.fill(&mut Canvas::new(&mut pixels), Paint::plain(WHITE));
        pixels
    }

    #[test]
    fn a_square_is_filled_to_its_edges_and_half_a_pixel_is_half_painted() {
        let mut shape = Shape::new();
        shape.contour(&[(160, 168), (320, 168), (320, 320), (160, 320)]);
        let pixels = filled(&shape);
        let at = |x: usize, y: usize| pixels[y * 240 + x];
        assert_eq!(at(10, 11), WHITE.0);
        assert_eq!(at(19, 19), WHITE.0);
        assert_eq!(at(20, 15), 0);
        assert_eq!(at(9, 15), 0);
        assert_eq!(at(15, 10), WHITE.over(Color(0), 8).0);
    }

    #[test]
    fn overlapping_contours_are_painted_once_and_a_reversed_one_cuts_a_hole() {
        let mut shape = Shape::new();
        shape.contour(&ellipse::<24>((60 * U, 60 * U), (20 * U, 20 * U)));
        shape.contour(&ellipse::<24>((70 * U, 60 * U), (20 * U, 20 * U)));
        let mut pixels = std::vec![0; PIXELS];
        let half = Paint {
            alpha: 8,
            ..Paint::plain(WHITE)
        };
        shape.fill(&mut Canvas::new(&mut pixels), half);
        assert_eq!(pixels[60 * 240 + 65], WHITE.over(Color(0), 8).0);

        let mut ring = Shape::new();
        ring.contour(&ellipse::<24>((60 * U, 60 * U), (20 * U, 20 * U)));
        let mut hole = ellipse::<24>((60 * U, 60 * U), (10 * U, 10 * U));
        hole.reverse();
        ring.contour(&hole);
        let pixels = filled(&ring);
        assert_eq!(pixels[60 * 240 + 60], 0);
        assert_eq!(pixels[60 * 240 + 45], WHITE.0);
    }

    #[test]
    fn a_line_has_round_ends_and_its_wet_part_takes_the_wet_colour() {
        let mut shape = Shape::new();
        shape.contour(&capsule((40 * U, 40 * U), (80 * U, 40 * U), 8 * U));
        let surface = [40 * U as i16; SIZE as usize];
        let wet = Color::rgb(0x44_A9C4);
        let mut pixels = std::vec![0; PIXELS];
        shape.fill(
            &mut Canvas::new(&mut pixels),
            Paint {
                wet,
                surface: Some(&surface),
                ..Paint::plain(WHITE)
            },
        );
        let at = |x: usize, y: usize| pixels[y * 240 + x];
        assert_eq!(at(60, 34), WHITE.0);
        assert_eq!(at(60, 45), wet.0);
        assert_eq!(at(33, 38), WHITE.0);
        assert_eq!(at(33, 33), 0, "the end is round");
    }

    #[test]
    fn a_clip_paints_the_same_pixels_as_the_whole_picture() {
        let mut shape = Shape::new();
        shape.contour(&[(300, 210), (1900, 700), (900, 2200), (500, 1000)]);
        let whole = filled(&shape);
        let area = Rect {
            x0: 40,
            y0: 30,
            x1: 70,
            y1: 90,
        };
        let mut part = std::vec![0; PIXELS];
        let mut canvas = Canvas::new(&mut part);
        canvas.set_clip(area);
        shape.fill(&mut canvas, Paint::plain(WHITE));
        for y in 0..240 {
            for x in 0..240 {
                let inside = (area.x0..=area.x1).contains(&x) && (area.y0..=area.y1).contains(&y);
                let at = (y * 240 + x) as usize;
                assert_eq!(part[at], if inside { whole[at] } else { 0 }, "{x},{y}");
            }
        }
    }
}
