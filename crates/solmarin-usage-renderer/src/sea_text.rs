//! The stationary words in the sea, cached as what they do to whatever is under them.

use crate::canvas::{Canvas, Color, Style, SIZE};
use crate::life::Life;
use crate::sea::Scene;
use heapless::String;

const LEFT: usize = 32;
const TOP: usize = 116;
const WIDTH: usize = 176;
const HEIGHT: usize = SIZE as usize - TOP;
const PLANE: usize = WIDTH * HEIGHT;
/// Words of one row's bits.
const ROW_BITS: usize = WIDTH.div_ceil(32);

/// Mixes the soft edges of the words can need, two values each.
const MIXES: usize = 2048;

/// Sufficient storage for one display's words.
pub const STORAGE_PIXELS: usize = PLANE + 2 * MIXES;

pub(crate) type Labels<'a> = [(&'a str, i32, Style); 3];

#[derive(PartialEq, Eq)]
struct Label {
    text: String<32>,
    baseline: i32,
    style: Style,
}

/// What became of the cached words in [`SeaText::prepare`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prepared {
    /// They are the ones already cached, and the canvas was left alone.
    Kept,
    /// They are new and now cached. The canvas was used to draw them.
    Drawn,
    /// They do not fit the cache, and have to be drawn directly.
    No,
}

/// What one display keeps between pictures: the sea's words, what its last picture showed and the
/// reading Asa was last drawn for.
/// Pixel storage is supplied by the device or the desktop.
pub struct SeaText {
    labels: Option<[Label; 3]>,
    spans: [[u8; 2]; HEIGHT],
    /// A bit for each pixel the words cover whole, whatever is under them.
    solid: [[u32; ROW_BITS]; HEIGHT],
    /// The mixes of row `y` are the ones from `rows[y]` to `rows[y + 1]`.
    rows: [u16; HEIGHT + 1],
    /// Set when the last picture drawn with this was a sea with these words.
    pub(crate) shown: Option<Scene>,
    pub(crate) life: Life,
}

impl Default for SeaText {
    fn default() -> Self {
        Self::new()
    }
}

impl SeaText {
    pub const fn new() -> Self {
        Self {
            labels: None,
            spans: [[0; 2]; HEIGHT],
            solid: [[0; ROW_BITS]; HEIGHT],
            rows: [0; HEIGHT + 1],
            shown: None,
            life: Life::new(),
        }
    }

    pub(crate) fn prepare(
        &mut self,
        canvas: &mut Canvas<'_>,
        storage: &mut [u16],
        labels: &Labels<'_>,
        draw: impl Fn(&mut Canvas<'_>, &Labels<'_>),
    ) -> Prepared {
        if storage.len() != STORAGE_PIXELS {
            return Prepared::No;
        }
        if self.labels.as_ref().is_some_and(|known| {
            known
                .iter()
                .zip(labels)
                .all(|(cached, &(text, baseline, style))| {
                    cached.text.as_str() == text
                        && cached.baseline == baseline
                        && cached.style == style
                })
        }) {
            return Prepared::Kept;
        }
        self.labels = None;
        if labels.iter().any(|(text, _, _)| text.len() > 32) {
            return Prepared::No;
        }
        let (plane, mixes) = storage.split_at_mut(PLANE);
        // Mixing only ever brightens with a brighter colour under it. So a pixel that comes out
        // the same over black as over white does so over every colour: the words cover it whole.
        canvas.clear(Color(0xFFFF));
        draw(canvas, labels);
        let outside = canvas.text_boxes().iter().any(|ink| {
            ink.x0 <= LEFT as i32 + 2
                || ink.x1 >= (LEFT + WIDTH) as i32 - 3
                || ink.y0 <= TOP as i32 + 2
        });
        canvas.clear_tracking();
        if outside {
            return Prepared::No;
        }
        for (y, row) in plane.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
            let start = (y + TOP) * SIZE as usize + LEFT;
            row.copy_from_slice(&canvas.pixels()[start..start + WIDTH]);
        }
        canvas.clear(Color(0));
        draw(canvas, labels);
        canvas.clear_tracking();
        for (y, white) in plane.as_chunks::<WIDTH>().0.iter().enumerate() {
            let start = (y + TOP) * SIZE as usize + LEFT;
            let black = &canvas.pixels()[start..start + WIDTH];
            let mut bits = [0; ROW_BITS];
            let mut span = [WIDTH, 0];
            for (x, (&white, &black)) in white.iter().zip(black).enumerate() {
                bits[x / 32] |= u32::from(white == black) << (x % 32);
                if white != 0xFFFF || black != 0 {
                    span = [span[0].min(x), x + 1];
                }
            }
            self.solid[y] = bits;
            self.spans[y] = [span[0].min(span[1]) as u8, span[1] as u8];
        }
        // Every other pixel of the words depends on what is under it. Keep what is mixed into
        // each of those, row by row and in drawing order: first count, then place.
        let solid = &self.solid;
        let soft = |index: usize| {
            let (x, y) = (index % SIZE as usize, index / SIZE as usize);
            let (x, y) = (x.checked_sub(LEFT)?, y.checked_sub(TOP)?);
            (x < WIDTH && solid[y][x / 32] >> (x % 32) & 1 == 0).then_some((x, y))
        };
        let mut count = [0_u16; HEIGHT];
        let mut tally = |index: usize, _: Color, _: i32| {
            if let Some((_, y)) = soft(index) {
                count[y] = count[y].saturating_add(1);
            }
        };
        draw(&mut canvas.logging(&mut tally), labels);
        let mut end = 0_usize;
        for (y, &count) in count.iter().enumerate() {
            self.rows[y] = end as u16;
            end += usize::from(count);
        }
        self.rows[HEIGHT] = end as u16;
        if end > MIXES {
            return Prepared::No;
        }
        let mut next: [u16; HEIGHT] = core::array::from_fn(|y| self.rows[y]);
        let mut place = |index: usize, color: Color, alpha: i32| {
            if let Some((x, y)) = soft(index) {
                let at = usize::from(next[y]);
                mixes[2 * at] = color.0;
                mixes[2 * at + 1] = (x << 8) as u16 | alpha as u16;
                next[y] += 1;
            }
        };
        draw(&mut canvas.logging(&mut place), labels);
        self.labels = Some(labels.map(|(text, baseline, style)| Label {
            text: String::try_from(text).expect("text fits the cache key"),
            baseline,
            style,
        }));
        Prepared::Drawn
    }

    /// Puts the cached words over whatever the canvas holds, inside its clip.
    pub(crate) fn paint(&self, canvas: &mut Canvas<'_>, storage: &[u16]) {
        let (plane, mixes) = storage.split_at(PLANE);
        let clip = canvas.clip();
        let first_row = (clip.y0 - TOP as i32).max(0) as usize;
        let end_row = (clip.y1 + 1 - TOP as i32).clamp(0, HEIGHT as i32) as usize;
        let left = (clip.x0 - LEFT as i32).clamp(0, WIDTH as i32) as usize;
        let right = (clip.x1 + 1 - LEFT as i32).clamp(0, WIDTH as i32) as usize;
        for y in first_row..end_row {
            canvas.run_checkpoint(y as i32);
            let [from, to] = self.spans[y];
            let from = usize::from(from).max(left);
            let to = usize::from(to).min(right);
            if from >= to {
                continue;
            }
            let frame = (TOP + y) * SIZE as usize + LEFT;
            let pixels = &mut canvas.pixels_mut()[frame..frame + WIDTH];
            let cached = &plane[y * WIDTH..(y + 1) * WIDTH];
            let solid = &self.solid[y];
            for x in from..to {
                if solid[x / 32] >> (x % 32) & 1 != 0 {
                    pixels[x] = cached[x];
                }
            }
            let row = 2 * usize::from(self.rows[y])..2 * usize::from(self.rows[y + 1]);
            for &[color, at] in mixes[row].as_chunks::<2>().0 {
                let x = usize::from(at >> 8);
                if x >= left && x < right {
                    pixels[x] = Color(color).over(Color(pixels[x]), i32::from(at & 0xFF)).0;
                }
            }
        }
    }
}
