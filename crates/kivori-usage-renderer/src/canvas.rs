//! A small anti-aliased rasterizer over a full RGB565 frame: just the shapes the screens need.
//!
//! Shapes are placed in whole pixels; paths, strokes and text work in sixteenths of a pixel
//! ([`U`]). No floating point: the RP2040 has no FPU.

use crate::font;

/// Width and height of the panel.
pub const SIZE: i32 = 240;
pub const PIXELS: usize = (SIZE * SIZE) as usize;
/// Sub-pixel units per pixel.
pub const U: i32 = 16;

/// An RGB565 colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u16);

impl Color {
    /// From `0xRRGGBB`.
    pub const fn rgb(hex: u32) -> Self {
        let r = (hex >> 19) & 0x1F;
        let g = (hex >> 10) & 0x3F;
        let b = (hex >> 3) & 0x1F;
        Self(((r << 11) | (g << 5) | b) as u16)
    }

    /// `self` over `under`, `alpha` sixteenths opaque.
    pub fn over(self, under: Color, alpha: i32) -> Color {
        let lerp = |shift: u16, mask: i32| {
            let top = i32::from(self.0 >> shift) & mask;
            let low = i32::from(under.0 >> shift) & mask;
            (((top * alpha + low * (16 - alpha) + 8) >> 4) as u16) << shift
        };
        Color(lerp(11, 0x1F) | lerp(5, 0x3F) | lerp(0, 0x1F))
    }
}

/// A pixel rectangle, inclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// A straight piece of a stroke, in sub-pixels.
#[derive(Clone, Copy, Default)]
struct Segment {
    ax: i32,
    ay: i32,
    bx: i32,
    by: i32,
    len: i32,
}

/// The segments of one path.
const MAX_SEGMENTS: usize = 96;
/// Straight pieces per curve.
const CURVE_STEPS: i32 = 6;

struct Path {
    segments: [Segment; MAX_SEGMENTS],
    len: usize,
}

impl Path {
    fn new() -> Self {
        Self {
            segments: [Segment::default(); MAX_SEGMENTS],
            len: 0,
        }
    }

    fn line(&mut self, (ax, ay): (i32, i32), (bx, by): (i32, i32)) {
        if self.len < MAX_SEGMENTS {
            let len = ((bx - ax).pow(2) + (by - ay).pow(2)).unsigned_abs().isqrt() as i32;
            self.segments[self.len] = Segment {
                ax,
                ay,
                bx,
                by,
                len,
            };
            self.len += 1;
        }
    }

    /// Reads `M x y`, `L x y` and `Q cx cy x y` with whole numbers, mapping each point with `map`.
    fn parse(&mut self, data: &str, map: impl Fn(i32, i32) -> (i32, i32)) {
        let mut bytes = data.bytes().peekable();
        let mut command = b'M';
        let mut pen = (0, 0);
        let mut numbers = [0_i32; 4];
        let mut count = 0;
        while let Some(byte) = bytes.next() {
            if byte.is_ascii_uppercase() {
                command = byte;
                count = 0;
                continue;
            }
            if !byte.is_ascii_digit() {
                continue;
            }
            let mut value = i32::from(byte - b'0');
            while let Some(digit) = bytes.next_if(u8::is_ascii_digit) {
                value = value * 10 + i32::from(digit - b'0');
            }
            numbers[count] = value;
            count += 1;
            let needed = if command == b'Q' { 4 } else { 2 };
            if count < needed {
                continue;
            }
            count = 0;
            let end = map(numbers[needed - 2], numbers[needed - 1]);
            match command {
                b'L' => self.line(pen, end),
                b'Q' => {
                    let control = map(numbers[0], numbers[1]);
                    let mut from = pen;
                    for step in 1..=CURVE_STEPS {
                        let (t, s) = (step, CURVE_STEPS - step);
                        let at = |p: i32, c: i32, e: i32| {
                            (p * s * s + 2 * c * s * t + e * t * t) / (CURVE_STEPS * CURVE_STEPS)
                        };
                        let to = (at(pen.0, control.0, end.0), at(pen.1, control.1, end.1));
                        self.line(from, to);
                        from = to;
                    }
                }
                _ => {}
            }
            pen = end;
        }
    }

    fn segments(&self) -> &[Segment] {
        &self.segments[..self.len]
    }
}

/// How much of a pixel is inside, in sixteenths, from its centre's signed distance to the edge.
fn coverage(distance: i32) -> i32 {
    (U / 2 - distance).clamp(0, U)
}

fn length(x: i32, y: i32) -> i32 {
    (x * x + y * y).unsigned_abs().isqrt() as i32
}

/// Angle clockwise from 12 o'clock, in 1/65536 of a turn, within a quarter degree.
fn angle(dx: i32, dy: i32) -> i32 {
    let (x, y) = (dx.abs(), dy.abs());
    if x == 0 && y == 0 {
        return 0;
    }
    let z = x.min(y) * 4096 / x.max(y);
    let octant = z * 2 + ((2848 * ((z * (4096 - z)) >> 12)) >> 12);
    // The angle from the vertical axis within the quadrant.
    let from_vertical = if x <= y { octant } else { 16384 - octant };
    match (dx >= 0, dy < 0) {
        (true, true) => from_vertical,
        (true, false) => 32768 - from_vertical,
        (false, false) => 32768 + from_vertical,
        (false, true) => 65536 - from_vertical,
    }
}

/// Text rows kept for the layout tests.
const MAX_BOXES: usize = 12;

/// A frame being drawn.
pub struct Canvas<'a> {
    pixels: &'a mut [u16],
    boxes: [Rect; MAX_BOXES],
    box_count: usize,
    missing: bool,
    checkpoint: Option<&'a mut dyn FnMut()>,
}

impl<'a> Canvas<'a> {
    /// `pixels` must hold [`PIXELS`] values.
    pub fn new(pixels: &'a mut [u16]) -> Self {
        assert!(pixels.len() == PIXELS);
        Self {
            pixels,
            boxes: [Rect::default(); MAX_BOXES],
            box_count: 0,
            missing: false,
            checkpoint: None,
        }
    }

    /// Lets the board service a small, urgent transfer between chunks of drawing.
    pub fn with_checkpoint(mut self, checkpoint: &'a mut dyn FnMut()) -> Self {
        self.checkpoint = Some(checkpoint);
        self
    }

    fn checkpoint(&mut self, index: i32) {
        if index % 4 == 0 {
            if let Some(checkpoint) = self.checkpoint.as_deref_mut() {
                checkpoint();
            }
        }
    }

    pub fn pixels(&self) -> &[u16] {
        self.pixels
    }

    /// The ink of every text drawn so far.
    pub fn text_boxes(&self) -> &[Rect] {
        &self.boxes[..self.box_count]
    }

    /// Whether a text asked for a character the font does not have.
    pub fn lacked_a_glyph(&self) -> bool {
        self.missing
    }

    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color.0);
    }

    /// Moves the picture in place, filling the strip revealed at the edge.
    pub fn shift_x(&mut self, pixels: i32, background: Color) {
        let offset = pixels.unsigned_abs() as usize;
        if offset == 0 || offset >= SIZE as usize {
            return;
        }
        for row in self.pixels.as_chunks_mut::<{ SIZE as usize }>().0 {
            let last = row.len() - offset;
            if pixels > 0 {
                row.copy_within(..last, offset);
                row[..offset].fill(background.0);
            } else {
                row.copy_within(offset.., 0);
                row[last..].fill(background.0);
            }
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Color, alpha: i32) {
        if alpha <= 0 || !(0..SIZE).contains(&x) || !(0..SIZE).contains(&y) {
            return;
        }
        let pixel = &mut self.pixels[(y * SIZE + x) as usize];
        *pixel = if alpha >= U {
            color.0
        } else {
            color.over(Color(*pixel), alpha).0
        };
    }

    /// Fills every pixel of `area` (pixels) by the signed distance of its centre (sub-pixels).
    fn shade(&mut self, area: Rect, color: Color, distance: impl Fn(i32, i32) -> i32) {
        for y in area.y0.max(0)..=area.y1.min(SIZE - 1) {
            self.checkpoint(y);
            for x in area.x0.max(0)..=area.x1.min(SIZE - 1) {
                let alpha = coverage(distance(x * U + U / 2, y * U + U / 2));
                self.blend(x, y, color, alpha);
            }
        }
    }

    pub fn disc(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        let area = Rect {
            x0: cx - r - 1,
            y0: cy - r - 1,
            x1: cx + r + 1,
            y1: cy + r + 1,
        };
        self.shade(area, color, |x, y| length(x - cx * U, y - cy * U) - r * U);
    }

    /// The circle of radius `r`, `width` pixels thick.
    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, width: i32, color: Color) {
        self.arc(cx, cy, r, width, 65536, color);
    }

    /// The part of a ring from 12 o'clock clockwise over `sweep` 1/65536 turns, with flat ends.
    pub fn arc(&mut self, cx: i32, cy: i32, r: i32, width: i32, sweep: i32, color: Color) {
        let half = width * U / 2;
        let (inner, outer) = (r * U - half, r * U + half);
        let reach = r + width / 2 + 1;
        let near = (inner - U).max(0).pow(2);
        let far = (outer + U).pow(2);
        for y in (cy - reach).max(0)..=(cy + reach).min(SIZE - 1) {
            self.checkpoint(y);
            for x in (cx - reach).max(0)..=(cx + reach).min(SIZE - 1) {
                let (dx, dy) = (x * U + U / 2 - cx * U, y * U + U / 2 - cy * U);
                let square = dx * dx + dy * dy;
                if square < near || square > far || (sweep < 65536 && angle(dx, dy) >= sweep) {
                    continue;
                }
                let distance = (length(dx, dy) - r * U).abs() - half;
                self.blend(x, y, color, coverage(distance));
            }
        }
    }

    /// Distance to a box of half size `(hx, hy)` with corners of radius `r`, all in sub-pixels.
    fn box_distance(dx: i32, dy: i32, hx: i32, hy: i32, r: i32) -> i32 {
        let (qx, qy) = (dx.abs() - hx + r, dy.abs() - hy + r);
        length(qx.max(0), qy.max(0)) + qx.max(qy).min(0) - r
    }

    /// A filled box with rounded corners.
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: Color) {
        let (cx, cy) = (x * U + w * U / 2, y * U + h * U / 2);
        let area = Rect {
            x0: x - 1,
            y0: y - 1,
            x1: x + w,
            y1: y + h,
        };
        self.shade(area, color, |px, py| {
            Self::box_distance(px - cx, py - cy, w * U / 2, h * U / 2, r * U)
        });
    }

    /// The outline of a rounded box, `width` pixels thick.
    #[allow(clippy::too_many_arguments)]
    pub fn round_frame(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        width: i32,
        color: Color,
    ) {
        let (cx, cy) = (x * U + w * U / 2, y * U + h * U / 2);
        let m = width / 2 + 1;
        let area = Rect {
            x0: x - m,
            y0: y - m,
            x1: x + w + m,
            y1: y + h + m,
        };
        self.shade(area, color, |px, py| {
            Self::box_distance(px - cx, py - cy, w * U / 2, h * U / 2, r * U).abs() - width * U / 2
        });
    }

    /// The disc `(ax, ay, ar)` without the disc `(bx, by, br)`, in sub-pixels: a moon.
    pub fn crescent(&mut self, a: (i32, i32, i32), b: (i32, i32, i32), color: Color) {
        let area = Rect {
            x0: (a.0 - a.2) / U - 1,
            y0: (a.1 - a.2) / U - 1,
            x1: (a.0 + a.2) / U + 1,
            y1: (a.1 + a.2) / U + 1,
        };
        self.shade(area, color, |x, y| {
            (length(x - a.0, y - a.1) - a.2).max(b.2 - length(x - b.0, y - b.1))
        });
    }

    /// Draws all segments as one shape, so joints are not darkened twice. `half` is half the
    /// stroke width in sub-pixels; ends are round.
    fn stroke(&mut self, path: &Path, half: i32, color: Color) -> Rect {
        let reach = half + U / 2;
        let mut ink = Rect {
            x0: i32::MAX,
            y0: i32::MAX,
            x1: i32::MIN,
            y1: i32::MIN,
        };
        for s in path.segments() {
            ink.x0 = ink.x0.min(s.ax.min(s.bx));
            ink.y0 = ink.y0.min(s.ay.min(s.by));
            ink.x1 = ink.x1.max(s.ax.max(s.bx));
            ink.y1 = ink.y1.max(s.ay.max(s.by));
        }
        if path.len == 0 {
            return Rect::default();
        }
        let ink = Rect {
            x0: (ink.x0 - half).div_euclid(U),
            y0: (ink.y0 - half).div_euclid(U),
            x1: (ink.x1 + half - 1).div_euclid(U),
            y1: (ink.y1 + half - 1).div_euclid(U),
        };
        self.shade(ink, color, |x, y| {
            let mut best = reach;
            for s in path.segments() {
                if x < s.ax.min(s.bx) - best
                    || x > s.ax.max(s.bx) + best
                    || y < s.ay.min(s.by) - best
                    || y > s.ay.max(s.by) + best
                {
                    continue;
                }
                let (dx, dy, vx, vy) = (x - s.ax, y - s.ay, s.bx - s.ax, s.by - s.ay);
                let dot = dx * vx + dy * vy;
                let distance = if dot <= 0 || s.len == 0 {
                    length(dx, dy)
                } else if dot >= vx * vx + vy * vy {
                    length(x - s.bx, y - s.by)
                } else {
                    (dx * vy - dy * vx).abs() / s.len
                };
                best = best.min(distance);
                if best <= half - U / 2 {
                    break;
                }
            }
            best - half
        });
        ink
    }

    /// A path in the drafts' pixel coordinates (`M`, `L`, `Q`), `width` pixels thick.
    pub fn path(&mut self, data: &str, width: i32, color: Color) {
        self.path_at(data, width, color, 100, 100);
    }

    /// Scales a draft path around (120, 100), then moves that point to (120, y).
    pub fn path_at(&mut self, data: &str, width: i32, color: Color, y: i32, scale: i32) {
        let mut path = Path::new();
        path.parse(data, |x, py| {
            (
                120 * U + (x - 120) * U * scale / 100,
                y * U + (py - 100) * U * scale / 100,
            )
        });
        self.stroke(&path, width * U * scale / 200, color);
    }

    /// A straight line with round ends between two points in sub-pixels.
    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), width: i32, color: Color) {
        let mut path = Path::new();
        path.line(from, to);
        self.stroke(&path, width * U / 2, color);
    }

    /// A straight line between two whole-pixel coordinates.
    pub fn pixel_line(&mut self, from: (i32, i32), to: (i32, i32), width: i32, color: Color) {
        self.line((from.0 * U, from.1 * U), (to.0 * U, to.1 * U), width, color);
    }

    /// Water from the wave line down, inside a circle of radius `clip` around the middle, with a
    /// line of `width` pixels on top. `surface` gives the line's height in sub-pixels per column.
    pub fn water(
        &mut self,
        clip: i32,
        width: i32,
        fill: Color,
        line: Color,
        surface: impl Fn(i32) -> i32,
    ) {
        let half = width * U / 2;
        for x in 0..SIZE {
            self.checkpoint(x);
            // Twice the distance from the middle, so that pixel centres stay whole numbers.
            let dx = 2 * x + 1 - SIZE;
            let square = 4 * clip * clip - dx * dx;
            if square < 0 {
                continue;
            }
            let reach = square.unsigned_abs().isqrt() as i32 / 2;
            let top = surface(x * U + U / 2);
            for y in (SIZE / 2 - reach).max((top - half) / U - 1)..(SIZE / 2 + reach).min(SIZE) {
                let below = y * U + U / 2 - top;
                self.blend(x, y, fill, coverage(-below));
                self.blend(x, y, line, coverage(below.abs() - half));
            }
        }
    }

    fn remember(&mut self, ink: Rect) {
        if self.box_count < MAX_BOXES {
            self.boxes[self.box_count] = ink;
            self.box_count += 1;
        }
    }

    /// Draws `text` with its baseline at `y`; `x` is its left end, middle or right end.
    pub fn text(&mut self, text: &str, x: i32, y: i32, style: Style) {
        let width = font::width(text, style.size, style.bold);
        let mut left = match style.align {
            Align::Left => x * U,
            Align::Middle => x * U - width / 2,
            Align::Right => x * U - width,
        };
        let half = style.half_width();
        let mut ink: Option<Rect> = None;
        for c in text.chars() {
            let glyph = font::glyph(c);
            self.missing |= glyph.path == font::MISSING.path;
            let mut path = Path::new();
            // Font units: cap top at 0, baseline at 14.
            path.parse(glyph.path, |gx, gy| {
                (
                    left + font::across(gx, style.size),
                    y * U + font::down(gy - font::BASELINE, style.size),
                )
            });
            if path.len > 0 {
                let b = self.stroke(&path, half, style.color);
                ink = Some(ink.map_or(b, |a| Rect {
                    x0: a.x0.min(b.x0),
                    y0: a.y0.min(b.y0),
                    x1: a.x1.max(b.x1),
                    y1: a.y1.max(b.y1),
                }));
            }
            left += font::advance(glyph, style.size, style.bold);
        }
        // An outline is drawn under the same text, so only the text itself counts.
        if let Some(ink) = ink.filter(|_| style.grow == 0) {
            self.remember(ink);
        }
    }
}

/// Where a text's `x` is.
#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// How a text looks. `size` is the font size in pixels, as in the drafts.
#[derive(Clone, Copy)]
pub struct Style {
    pub size: i32,
    pub bold: bool,
    pub color: Color,
    pub align: Align,
    /// Extra stroke width in pixels, for an outline drawn behind the same text.
    pub grow: i32,
}

impl Style {
    pub const fn new(size: i32, color: Color) -> Self {
        Self {
            size,
            bold: false,
            color,
            align: Align::Middle,
            grow: 0,
        }
    }

    /// The drafts' weight 600.
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub const fn aligned(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    fn half_width(self) -> i32 {
        let weight = if self.bold { 68 } else { 50 };
        self.size * U * weight / 1000 + self.grow * U / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_convert_and_mix() {
        assert_eq!(Color::rgb(0xFF_0000).0, 0xF800);
        assert_eq!(Color::rgb(0x00_FF00).0, 0x07E0);
        assert_eq!(Color::rgb(0x00_00FF).0, 0x001F);
        let (white, black) = (Color::rgb(0xFF_FFFF), Color(0));
        assert_eq!(white.over(black, 16), white);
        assert_eq!(white.over(black, 0), black);
        assert_eq!(white.over(black, 8), Color::rgb(0x84_8284));
    }

    #[test]
    fn angles_run_clockwise_from_the_top() {
        for degrees in 0..360 {
            let radians = f64::from(degrees) * core::f64::consts::PI / 180.0;
            let (dx, dy) = (1600.0 * radians.sin(), -1600.0 * radians.cos());
            let got = f64::from(angle(dx.round() as i32, dy.round() as i32)) * 360.0 / 65536.0;
            let error = (got - f64::from(degrees) + 540.0) % 360.0 - 180.0;
            assert!(error.abs() < 0.4, "{degrees} gave {got}");
        }
    }

    #[test]
    fn shapes_cover_what_they_should_and_clip_at_the_edges() {
        let mut pixels = vec![0_u16; PIXELS];
        let mut canvas = Canvas::new(&mut pixels);
        let white = Color(0xFFFF);
        canvas.disc(0, 0, 10, white);
        canvas.disc(300, 120, 10, white);
        canvas.arc(120, 120, 100, 10, 16384, white);
        let at = |x: usize, y: usize| canvas.pixels()[y * 240 + x];
        assert_eq!(at(0, 0), 0xFFFF);
        assert_eq!(at(20, 0), 0);
        // A quarter turn: from the top to the right, not to the left.
        assert_eq!(at(121, 20), 0xFFFF);
        assert_eq!(at(220, 119), 0xFFFF);
        assert_eq!(at(20, 119), 0);
        assert_eq!(at(120, 220), 0);
    }
}
