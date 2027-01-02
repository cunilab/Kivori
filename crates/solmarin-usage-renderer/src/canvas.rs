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

    /// `self` over `under`, `alpha` sixteenths opaque, each channel rounded on its own.
    pub fn over(self, under: Color, alpha: i32) -> Color {
        // Green moved up out of the way leaves room for all three products in one word, so a
        // pixel costs two multiplications rather than six.
        const FIELDS: u32 = 0x07E0_F81F;
        const HALF: u32 = 8 | 8 << 11 | 8 << 21;
        let spread = |c: Color| (u32::from(c.0) | u32::from(c.0) << 16) & FIELDS;
        let alpha = alpha.clamp(0, U) as u32;
        let mixed = (spread(self) * alpha + spread(under) * (16 - alpha) + HALF) >> 4 & FIELDS;
        Color((mixed | mixed >> 16) as u16)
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

/// The whole panel.
pub(crate) const SCREEN: Rect = Rect {
    x0: 0,
    y0: 0,
    x1: SIZE - 1,
    y1: SIZE - 1,
};

/// Water that changes the colour of what is drawn below its surface.
#[derive(Clone, Copy)]
pub struct Tide {
    /// The water height at each column, in sixteenths of a pixel.
    pub surface: [i16; SIZE as usize],
    /// What each dry colour looks like under water.
    pub under: [(Color, Color); 3],
}

impl Tide {
    fn covers(&self, x: i32, y: i32) -> bool {
        y * U + U / 2 >= i32::from(self.surface[x as usize])
    }

    fn wet(&self, color: Color) -> Color {
        self.under
            .iter()
            .find_map(|&(dry, wet)| (dry == color).then_some(wet))
            .unwrap_or(color)
    }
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

/// The parts of a sea picture, in the order they are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The words' cache and where the water and Asa are at this time.
    Setup,
    Clear,
    Water,
    Asa,
    Line,
    Ring,
    Words,
}

/// A frame being drawn.
pub struct Canvas<'a> {
    pixels: &'a mut [u16],
    /// Nothing outside this is touched.
    clip: Rect,
    boxes: [Rect; MAX_BOXES],
    box_count: usize,
    #[cfg(test)]
    outlines: std::vec::Vec<Rect>,
    figure: Option<Rect>,
    tide: Option<Tide>,
    missing: bool,
    checkpoint: Option<&'a mut dyn FnMut()>,
    /// Told of each partial mix of a colour into a pixel: its index, the colour and the alpha.
    log: Option<&'a mut dyn FnMut(usize, Color, i32)>,
    #[cfg(feature = "part-timing")]
    marker: Option<&'a mut dyn FnMut(Part)>,
}

impl<'a> Canvas<'a> {
    /// `pixels` must hold [`PIXELS`] values.
    pub fn new(pixels: &'a mut [u16]) -> Self {
        assert!(pixels.len() == PIXELS);
        Self {
            pixels,
            clip: SCREEN,
            boxes: [Rect::default(); MAX_BOXES],
            box_count: 0,
            #[cfg(test)]
            outlines: std::vec::Vec::new(),
            figure: None,
            tide: None,
            missing: false,
            checkpoint: None,
            log: None,
            #[cfg(feature = "part-timing")]
            marker: None,
        }
    }

    /// Calls `marker` each time a part of the sea has been drawn, for timing on the board.
    #[cfg(feature = "part-timing")]
    pub fn with_marker(mut self, marker: &'a mut dyn FnMut(Part)) -> Self {
        self.marker = Some(marker);
        self
    }

    /// Says that `part` has been drawn. Nothing unless the board times the parts.
    #[inline(always)]
    pub(crate) fn finished(&mut self, part: Part) {
        #[cfg(feature = "part-timing")]
        if let Some(marker) = self.marker.as_deref_mut() {
            marker(part);
        }
        #[cfg(not(feature = "part-timing"))]
        let _ = part;
    }

    /// Lets the board service a small, urgent transfer between chunks of drawing.
    pub fn with_checkpoint(mut self, checkpoint: &'a mut dyn FnMut()) -> Self {
        self.checkpoint = Some(checkpoint);
        self
    }

    /// A canvas on the same pixels, with the same checkpoint, that tells `log` of each partial
    /// mix into them.
    pub(crate) fn logging<'b>(
        &'b mut self,
        log: &'b mut dyn FnMut(usize, Color, i32),
    ) -> Canvas<'b> {
        let mut canvas = Canvas::new(&mut *self.pixels);
        canvas.checkpoint = match self.checkpoint {
            Some(ref mut checkpoint) => Some(&mut **checkpoint),
            None => None,
        };
        canvas.log = Some(log);
        canvas
    }

    fn checkpoint(&mut self, index: i32) {
        if index % 4 == 0 {
            if let Some(checkpoint) = self.checkpoint.as_deref_mut() {
                checkpoint();
            }
        }
    }

    /// What is drawn from here on is partly under this water, until `None`.
    pub fn set_tide(&mut self, tide: Option<Tide>) {
        self.tide = tide;
    }

    pub fn pixels(&self) -> &[u16] {
        self.pixels
    }

    pub(crate) fn pixels_mut(&mut self) -> &mut [u16] {
        self.pixels
    }

    /// Keeps everything drawn from here on inside `area`, until the next call.
    pub(crate) fn set_clip(&mut self, area: Rect) {
        self.clip = Rect {
            x0: area.x0.max(0),
            y0: area.y0.max(0),
            x1: area.x1.min(SIZE - 1),
            y1: area.y1.min(SIZE - 1),
        };
    }

    pub(crate) fn clip(&self) -> Rect {
        self.clip
    }

    pub(crate) fn run_checkpoint(&mut self, index: i32) {
        self.checkpoint(index);
    }

    pub(crate) fn clear_tracking(&mut self) {
        self.box_count = 0;
        self.missing = false;
    }

    /// The ink of every text drawn so far.
    pub fn text_boxes(&self) -> &[Rect] {
        &self.boxes[..self.box_count]
    }

    #[cfg(test)]
    pub fn text_with_outlines(&self) -> impl Iterator<Item = &Rect> {
        self.text_boxes().iter().chain(&self.outlines)
    }

    /// Where Asa was drawn, if she was: the words have to stay clear of it.
    pub fn figure_box(&self) -> Option<Rect> {
        self.figure
    }

    /// Adds a part of Asa to [`Self::figure_box`].
    pub fn figure(&mut self, part: Rect) {
        self.figure = Some(self.figure.map_or(part, |all| Rect {
            x0: all.x0.min(part.x0),
            y0: all.y0.min(part.y0),
            x1: all.x1.max(part.x1),
            y1: all.y1.max(part.y1),
        }));
    }

    /// Whether a text asked for a character the font does not have.
    pub fn lacked_a_glyph(&self) -> bool {
        self.missing
    }

    pub fn clear(&mut self, color: Color) {
        let Rect { x0, y0, x1, y1 } = self.clip;
        if self.clip == SCREEN {
            self.pixels.fill(color.0);
        } else if x0 <= x1 {
            for y in y0..=y1 {
                let row = (y * SIZE) as usize;
                self.pixels[row + x0 as usize..=row + x1 as usize].fill(color.0);
            }
        }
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
        let clip = self.clip;
        if alpha <= 0 || x < clip.x0 || x > clip.x1 || y < clip.y0 || y > clip.y1 {
            return;
        }
        let color = match &self.tide {
            Some(tide) if tide.covers(x, y) => tide.wet(color),
            _ => color,
        };
        let index = (y * SIZE + x) as usize;
        if alpha >= U {
            self.pixels[index] = color.0;
            return;
        }
        if let Some(log) = self.log.as_deref_mut() {
            log(index, color, alpha);
        }
        let pixel = &mut self.pixels[index];
        *pixel = color.over(Color(*pixel), alpha).0;
    }

    /// Fills every pixel of `area` (pixels) by the signed distance of its centre (sub-pixels).
    fn shade(&mut self, area: Rect, color: Color, distance: impl Fn(i32, i32) -> i32) {
        for y in area.y0.max(self.clip.y0)..=area.y1.min(self.clip.y1) {
            self.checkpoint(y);
            for x in area.x0.max(self.clip.x0)..=area.x1.min(self.clip.x1) {
                let alpha = coverage(distance(x * U + U / 2, y * U + U / 2));
                self.blend(x, y, color, alpha);
            }
        }
    }

    pub fn disc(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        self.disc_subpixel(cx * U, cy * U, r * U, color);
    }

    pub(crate) fn disc_subpixel(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        let area = Rect {
            x0: (cx - radius).div_euclid(U) - 1,
            y0: (cy - radius).div_euclid(U) - 1,
            x1: (cx + radius).div_euclid(U) + 1,
            y1: (cy + radius).div_euclid(U) + 1,
        };
        let solid = (radius - U / 2 + 1).max(0).pow(2);
        let outside = (radius + U / 2).pow(2);
        self.shade(area, color, |x, y| {
            let square = (x - cx).pow(2) + (y - cy).pow(2);
            if square < solid {
                -U / 2
            } else if square >= outside {
                U / 2
            } else {
                square.unsigned_abs().isqrt() as i32 - radius
            }
        });
    }

    /// The circle of radius `r`, `width` pixels thick.
    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, width: i32, color: Color) {
        self.arc(cx, cy, r, width, 65536, color);
    }

    /// The part of a ring from 12 o'clock clockwise over `sweep` 1/65536 turns, with flat ends.
    pub fn arc(&mut self, cx: i32, cy: i32, r: i32, width: i32, sweep: i32, color: Color) {
        self.band_of_ring(cx, cy, r, width, sweep, color, None);
    }

    /// A ring over `track` with its part up to `sweep` in `color`, as drawing the two one after
    /// the other would, in one walk round it.
    #[allow(clippy::too_many_arguments)]
    pub fn gauge(
        &mut self,
        cx: i32,
        cy: i32,
        r: i32,
        width: i32,
        sweep: i32,
        color: Color,
        track: Color,
    ) {
        self.band_of_ring(cx, cy, r, width, sweep, color, Some(track));
    }

    #[allow(clippy::too_many_arguments)]
    fn band_of_ring(
        &mut self,
        cx: i32,
        cy: i32,
        r: i32,
        width: i32,
        sweep: i32,
        color: Color,
        track: Option<Color>,
    ) {
        let half = width * U / 2;
        let (inner, outer) = (r * U - half, r * U + half);
        let reach = r + width / 2 + 1;
        let near = (inner - U).max(0).pow(2);
        let far = (outer + U).pow(2);
        // Only the two soft edges need a square root: by its square, a pixel centre is either
        // fully inside the ring, fully outside it, or on an edge.
        let solid = (inner + U / 2).max(0).pow(2)..(outer - U / 2 + 1).max(0).pow(2);
        let empty_inside = (inner - U / 2 + 1).max(0).pow(2);
        let empty_outside = (outer + U / 2).pow(2);
        let clip = self.clip;
        // A clip that lies in the ring's hole as a whole has nothing of the ring.
        let furthest = |from: i32, to: i32, centre: i32| {
            let away = |at: i32| (at * U + U / 2 - centre * U).abs();
            away(from).max(away(to)).pow(2)
        };
        if furthest(clip.x0, clip.x1, cx) + furthest(clip.y0, clip.y1, cy) < empty_inside {
            return;
        }
        let across = furthest(clip.x0, clip.x1, cx);
        for y in (cy - reach).max(clip.y0)..=(cy + reach).min(clip.y1) {
            self.checkpoint(y);
            let dy = y * U + U / 2 - cy * U;
            let outer_square = far - dy * dy;
            // Nor has a row whose furthest pixel in the clip is still in the hole.
            if outer_square < 0 || across + dy * dy < empty_inside {
                continue;
            }
            let x_center = cx * U - U / 2;
            let outer_reach = (outer_square as u32).isqrt() as i32;
            let first = (x_center - outer_reach + U - 1).div_euclid(U).max(0);
            let last = (x_center + outer_reach).div_euclid(U).min(SIZE - 1);
            let inner_square = near - dy * dy - 1;
            let spans = if inner_square < 0 {
                [(first, last), (1, 0)]
            } else {
                let inner_reach = (inner_square as u32).isqrt() as i32;
                let skip_first = (x_center - inner_reach + U - 1).div_euclid(U);
                let skip_last = (x_center + inner_reach).div_euclid(U);
                [
                    (first, (skip_first - 1).min(last)),
                    ((skip_last + 1).max(first), last),
                ]
            };
            for (first, last) in spans {
                for x in first.max(clip.x0)..=last.min(clip.x1) {
                    let dx = x * U - x_center;
                    let square = dx * dx + dy * dy;
                    if square < empty_inside || square >= empty_outside {
                        continue;
                    }
                    let reached = sweep >= 65_536 || angle(dx, dy) < sweep;
                    if !reached && track.is_none() {
                        continue;
                    }
                    let alpha = if solid.contains(&square) {
                        U
                    } else {
                        coverage((length(dx, dy) - r * U).abs() - half)
                    };
                    // A soft edge keeps a little of the track under the part that is reached.
                    if let Some(track) = track {
                        if !reached || alpha < U {
                            self.blend(x, y, track, alpha);
                        }
                    }
                    if reached {
                        self.blend(x, y, color, alpha);
                    }
                }
            }
        }
    }

    /// Distance to a box of half size `(hx, hy)` with corners of radius `r`, all in sub-pixels.
    fn box_distance(dx: i32, dy: i32, hx: i32, hy: i32, r: i32) -> i32 {
        let (qx, qy) = (dx.abs() - hx + r, dy.abs() - hy + r);
        length(qx.max(0), qy.max(0)) + qx.max(qy).min(0) - r
    }

    /// The pixels `from..to` of row `y`.
    pub fn row(&mut self, y: i32, from: i32, to: i32, color: Color) {
        self.checkpoint(y);
        for x in from.max(self.clip.x0)..to.min(self.clip.x1 + 1) {
            self.blend(x, y, color, U);
        }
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
        let left = ink.x0.max(self.clip.x0);
        let right = ink.x1.min(self.clip.x1);
        if left > right {
            return ink;
        }
        let mut row = [0_u8; SIZE as usize];
        for py in ink.y0.max(self.clip.y0)..=ink.y1.min(self.clip.y1) {
            self.checkpoint(py);
            row[left as usize..=right as usize].fill(0);
            let y = py * U + U / 2;
            for s in path.segments() {
                let lo = s.ay.min(s.by);
                let hi = s.ay.max(s.by);
                if y + reach < lo || y - reach > hi {
                    continue;
                }
                let (vx, vy) = (s.bx - s.ax, s.by - s.ay);
                let span = if vy == 0 {
                    (s.ax, s.bx)
                } else {
                    let at = |sample: i32| s.ax + vx * (sample.clamp(lo, hi) - s.ay) / vy;
                    (at(y - reach), at(y + reach))
                };
                // The segment only influences pixels within reach of this part of the row.
                let from = ((span.0.min(span.1) - reach - U / 2).div_euclid(U)).max(left);
                let to = ((span.0.max(span.1) + reach + 1 - U / 2).div_euclid(U)).min(right);
                let dy = y - s.ay;
                let normal_sq = vx * vx + vy * vy;
                for px in from..=to {
                    let alpha = &mut row[px as usize];
                    if *alpha == U as u8 {
                        continue;
                    }
                    let dx = px * U + U / 2 - s.ax;
                    let dot = dx * vx + dy * vy;
                    let distance = if dot <= 0 || s.len == 0 {
                        length(dx, dy)
                    } else if dot >= normal_sq {
                        length(dx - vx, dy - vy)
                    } else {
                        (dx * vy - dy * vx).abs() / s.len
                    };
                    *alpha = (*alpha).max(coverage(distance - half) as u8);
                }
            }
            for px in left..=right {
                self.blend(px, py, color, i32::from(row[px as usize]));
            }
        }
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

    /// Water from the surface down, inside a circle of radius `clip` around the middle.
    /// `surface` gives its height in sub-pixels per column.
    pub fn water(&mut self, clip: i32, fill: Color, surface: impl Fn(i32) -> i32) {
        if self.tide.is_none() {
            self.water_in_rows(clip, fill, surface);
            return;
        }
        for x in self.clip.x0..=self.clip.x1 {
            self.checkpoint(x);
            let Some(reach) = column(clip, x) else {
                continue;
            };
            let top = surface(x * U + U / 2);
            let first = (SIZE / 2 - reach).max(self.clip.y0);
            let last = (SIZE / 2 + reach).min(self.clip.y1 + 1);
            let edge = top.div_euclid(U);
            if (first..last).contains(&edge) {
                self.blend(x, edge, fill, U - top.rem_euclid(U));
            }
            for y in (edge + 1).max(first)..last {
                self.blend(x, y, fill, U);
            }
        }
    }

    /// [`Self::water`] with nothing lying over it: most of the screen, and a whole row of it at once.
    fn water_in_rows(&mut self, clip: i32, fill: Color, surface: impl Fn(i32) -> i32) {
        let Rect { x0, y0, x1, y1 } = self.clip;
        if x0 > x1 || y0 > y1 {
            return;
        }
        // The row the surface is in, in each column.
        let mut edges = [0_i16; SIZE as usize];
        let (mut highest, mut lowest) = (i32::MAX, i32::MIN);
        for x in x0..=x1 {
            let top = surface(x * U + U / 2);
            let edge = top.div_euclid(U);
            edges[x as usize] = edge as i16;
            (highest, lowest) = (highest.min(edge), lowest.max(edge));
            if in_circle(chord(clip, x), edge) {
                self.blend(x, edge, fill, U - top.rem_euclid(U));
            }
        }
        // Twice the distance from the middle to the last pixel of the circle in the row.
        let mut across = 0;
        for y in (highest + 1).max(y0)..=y1 {
            self.checkpoint(y);
            let away = if y < SIZE / 2 {
                SIZE / 2 - y
            } else {
                y - SIZE / 2 + 1
            };
            let square = 4 * (clip * clip - away * away);
            if square < 0 {
                continue;
            }
            // Next to the row before, so a few steps find it.
            while across * across > square {
                across -= 1;
            }
            while (across + 1) * (across + 1) <= square {
                across += 1;
            }
            let from = ((SIZE - across) / 2).max(x0);
            let to = ((SIZE - 1 + across) / 2).min(x1);
            if from > to {
                continue;
            }
            let row = (y * SIZE) as usize;
            let pixels = &mut self.pixels[row + from as usize..=row + to as usize];
            if y > lowest {
                pixels.fill(fill.0);
            } else {
                for (pixel, &edge) in pixels.iter_mut().zip(&edges[from as usize..]) {
                    if y > i32::from(edge) {
                        *pixel = fill.0;
                    }
                }
            }
        }
    }

    /// The line of `width` pixels along the water's surface, inside the same circle.
    pub fn water_line(
        &mut self,
        clip: i32,
        width: i32,
        color: Color,
        surface: impl Fn(i32) -> i32,
    ) {
        let half = width * U / 2;
        for x in self.clip.x0..=self.clip.x1 {
            self.checkpoint(x);
            let chord = chord(clip, x);
            if chord < 0 {
                continue;
            }
            let top = surface(x * U + U / 2);
            let first = ((top - half) / U - 1).max(self.clip.y0);
            let end = ((top + half) / U + 2).min(self.clip.y1 + 1);
            for y in first..end {
                if !in_circle(chord, y) {
                    continue;
                }
                let off = (y * U + U / 2 - top).abs();
                self.blend(x, y, color, coverage(off - half));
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
        let reach = style.size + style.grow + 2;
        if y + reach < self.clip.y0 || y - 2 * reach > self.clip.y1 {
            return;
        }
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
        #[cfg(test)]
        if let Some(ink) = ink.filter(|_| style.grow != 0) {
            self.outlines.push(ink);
        }
        if let Some(ink) = ink.filter(|_| style.grow == 0) {
            self.remember(ink);
        }
    }
}

/// Where a text's `x` is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// How a text looks. `size` is the font size in pixels, as in the drafts.
#[derive(Clone, Copy, PartialEq, Eq)]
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

    pub(crate) fn half_width(self) -> i32 {
        let weight = if self.bold { 68 } else { 50 };
        self.size * U * weight / 1000 + self.grow * U / 2
    }
}

/// The square of the height of that circle in pixel column `x`, negative beside it.
fn chord(clip: i32, x: i32) -> i32 {
    let dx = 2 * x + 1 - SIZE;
    4 * clip * clip - dx * dx
}

/// Whether row `y` of a column with that chord is in the circle: [`column`] without its root.
fn in_circle(chord: i32, y: i32) -> bool {
    let away = if y < SIZE / 2 {
        SIZE / 2 - y
    } else {
        y - SIZE / 2 + 1
    };
    // Rows further off than the screen is wide would overflow the square.
    away < SIZE && 4 * away * away <= chord
}

/// Half the height of a centred circle of radius `clip` in pixel column `x`.
fn column(clip: i32, x: i32) -> Option<i32> {
    // Twice the distance from the middle, so that pixel centres stay whole numbers.
    let dx = 2 * x + 1 - SIZE;
    let square = 4 * clip * clip - dx * dx;
    (square >= 0).then(|| square.unsigned_abs().isqrt() as i32 / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_painted_by_rows_is_the_water_of_each_column() {
        for (radius, level, clip) in [
            (119, 30, SCREEN),
            (119, 150, SCREEN),
            (
                108,
                12,
                Rect {
                    x0: 3,
                    y0: 9,
                    x1: 61,
                    y1: 40,
                },
            ),
            (
                108,
                118,
                Rect {
                    x0: 180,
                    y0: 100,
                    x1: 239,
                    y1: 239,
                },
            ),
            (
                119,
                225,
                Rect {
                    x0: 20,
                    y0: 200,
                    x1: 219,
                    y1: 239,
                },
            ),
        ] {
            let surface = |x: i32| level * U + (x / 7) % 90;
            let mut pixels = vec![0; PIXELS];
            let mut canvas = Canvas::new(&mut pixels);
            canvas.set_clip(clip);
            canvas.water(radius, Color(0xffff), surface);
            let mut expected = vec![0; PIXELS];
            let mut by_column = Canvas::new(&mut expected);
            by_column.set_clip(clip);
            for x in clip.x0..=clip.x1 {
                let Some(reach) = column(radius, x) else {
                    continue;
                };
                let top = surface(x * U + U / 2);
                let (first, last) = (SIZE / 2 - reach, SIZE / 2 + reach);
                let edge = top.div_euclid(U);
                if (first..last).contains(&edge) {
                    by_column.blend(x, edge, Color(0xffff), U - top.rem_euclid(U));
                }
                for y in (edge + 1).max(first)..last {
                    by_column.blend(x, y, Color(0xffff), U);
                }
            }
            let wrong = pixels.iter().zip(&expected).position(|(a, b)| a != b);
            assert_eq!(
                wrong.map(|at| (at % 240, at / 240)),
                None,
                "{radius} {level}"
            );
        }
    }

    #[test]
    fn a_gauge_is_its_track_and_then_its_part() {
        for sweep in [0, 1_000, 26_000, 50_000, 65_536] {
            let (track, part) = (Color(0x2104), Color(0x87ff));
            let mut pixels = vec![0x0841; PIXELS];
            Canvas::new(&mut pixels).gauge(120, 120, 112, 8, sweep, part, track);
            let mut expected = vec![0x0841; PIXELS];
            let mut canvas = Canvas::new(&mut expected);
            canvas.ring(120, 120, 112, 8, track);
            canvas.arc(120, 120, 112, 8, sweep, part);
            assert!(pixels == expected, "{sweep}");
        }
    }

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
    fn mixing_rounds_each_channel_on_its_own() {
        for alpha in 0..=U {
            for top in 0..64_u16 {
                for low in 0..64_u16 {
                    let channel = |top: u16, low: u16| {
                        let sum = i32::from(top) * alpha + i32::from(low) * (16 - alpha) + 8;
                        (sum >> 4) as u16
                    };
                    let pack = |value: u16| (value & 31) << 11 | value << 5 | (value & 31);
                    let wanted = channel(top & 31, low & 31) << 11
                        | channel(top, low) << 5
                        | channel(top & 31, low & 31);
                    let got = Color(pack(top)).over(Color(pack(low)), alpha);
                    assert_eq!(got.0, wanted, "{top} over {low} at {alpha}");
                }
            }
        }
    }

    #[test]
    fn a_ring_has_the_pixels_of_its_exact_distance() {
        for (r, width) in [(112, 8), (106, 16), (87, 7), (20, 1), (30, 3)] {
            let mut pixels = vec![0_u16; PIXELS];
            Canvas::new(&mut pixels).ring(120, 120, r, width, Color(0xFFFF));
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let (dx, dy) = (x * U + U / 2 - 120 * U, y * U + U / 2 - 120 * U);
                    let alpha = coverage((length(dx, dy) - r * U).abs() - width * U / 2);
                    let wanted = match alpha {
                        0 => 0,
                        U => 0xFFFF,
                        part => Color(0xFFFF).over(Color(0), part).0,
                    };
                    assert_eq!(
                        pixels[(y * SIZE + x) as usize],
                        wanted,
                        "{r} {width} at {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_clip_keeps_every_shape_inside_it() {
        let area = Rect {
            x0: 40,
            y0: 50,
            x1: 99,
            y1: 129,
        };
        let draw = |canvas: &mut Canvas<'_>| {
            canvas.clear(Color(1));
            canvas.disc(60, 60, 30, Color(0xFFFF));
            canvas.ring(120, 120, 70, 9, Color(0xF800));
            canvas.water(119, Color(0x07E0), |_| 100 * U + 5);
            canvas.water_line(119, 3, Color(0x001F), |_| 100 * U + 5);
            canvas.round_rect(30, 90, 120, 20, 5, Color(0x1234));
            canvas.line((0, 0), (200 * U, 200 * U), 5, Color(0x4321));
            canvas.text("Asa 40%", 90, 120, Style::new(30, Color(0xFFFF)).bold());
        };
        let mut whole = vec![0_u16; PIXELS];
        draw(&mut Canvas::new(&mut whole));
        let mut part = vec![7_u16; PIXELS];
        let mut canvas = Canvas::new(&mut part);
        canvas.set_clip(area);
        draw(&mut canvas);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let at = (y * SIZE + x) as usize;
                let inside = (area.x0..=area.x1).contains(&x) && (area.y0..=area.y1).contains(&y);
                assert_eq!(part[at], if inside { whole[at] } else { 7 }, "{x},{y}");
            }
        }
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
