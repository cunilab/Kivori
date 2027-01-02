//! Which parts of the picture changed since it was last sent, so that moving waves cost a few
//! small transfers instead of a full screen each frame.

use crate::canvas::SIZE;

/// Side of a square tile in pixels.
pub(crate) const TILE: usize = 16;
const PER_SIDE: usize = SIZE as usize / TILE;

/// A block of pixels to send: inclusive corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub x0: u16,
    pub y0: u16,
    pub x1: u16,
    pub y1: u16,
}

/// Remembers a hash of every tile that was sent.
pub struct Tiles {
    sent: [u32; PER_SIDE * PER_SIDE],
    valid: [u16; PER_SIDE],
}

impl Default for Tiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tiles {
    pub const fn new() -> Self {
        Self {
            sent: [0; PER_SIDE * PER_SIDE],
            valid: [0; PER_SIDE],
        }
    }

    /// An urgent transfer changed this tile outside the regular frame.
    pub fn invalidate_at(&mut self, x: u16, y: u16) {
        self.valid[usize::from(y) / TILE] &= !(1 << (usize::from(x) / TILE));
    }

    /// The panel transfer changed its brightness even if the source pixels stayed the same.
    pub fn invalidate_all(&mut self) {
        self.valid.fill(0);
    }

    /// Calls `send` with each changed block; neighbours in one row of tiles come as one block.
    /// The first call sends everything. A failed block stays dirty and returns false for the frame.
    pub fn changed(&mut self, pixels: &[u16], mut send: impl FnMut(Block) -> bool) -> bool {
        let mut complete = true;
        for row in 0..PER_SIDE {
            let mut run: Option<usize> = None;
            for column in 0..=PER_SIDE {
                let dirty = column < PER_SIDE && {
                    let hash = hash(pixels, column, row);
                    let slot = &mut self.sent[row * PER_SIDE + column];
                    let dirty = self.valid[row] & (1 << column) == 0 || *slot != hash;
                    *slot = hash;
                    dirty
                };
                match (dirty, run) {
                    (true, None) => run = Some(column),
                    (false, Some(first)) => {
                        let mask = ((1 << column) - 1) ^ ((1 << first) - 1);
                        if send(Block {
                            x0: (first * TILE) as u16,
                            y0: (row * TILE) as u16,
                            x1: (column * TILE - 1) as u16,
                            y1: ((row + 1) * TILE - 1) as u16,
                        }) {
                            self.valid[row] |= mask;
                        } else {
                            self.valid[row] &= !mask;
                            complete = false;
                        }
                        run = None;
                    }
                    _ => {}
                }
            }
        }
        complete
    }
}

/// FNV-1a over the tile's pixels.
fn hash(pixels: &[u16], column: usize, row: usize) -> u32 {
    let mut hash = 0x811C_9DC5_u32;
    for y in row * TILE..(row + 1) * TILE {
        let start = y * SIZE as usize + column * TILE;
        for &pixel in &pixels[start..start + TILE] {
            hash = (hash ^ u32::from(pixel)).wrapping_mul(0x0100_0193);
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{LinkState, Picture, Screen};
    use crate::canvas::{Canvas, PIXELS};
    use crate::screens::{draw, is_animated};
    use solmarin_protocol::bobber::{displays::MediaState, Limit};

    fn blocks(tiles: &mut Tiles, pixels: &[u16]) -> Vec<Block> {
        let mut out = Vec::new();
        tiles.changed(pixels, |block| {
            out.push(block);
            true
        });
        out
    }

    #[test]
    fn a_failed_block_is_sent_again_even_when_the_picture_stays_the_same() {
        let mut tiles = Tiles::new();
        let pixels = vec![0_u16; (SIZE * SIZE) as usize];
        let mut failed = None;
        tiles.changed(&pixels, |block| {
            if block.y0 == 16 {
                failed = Some(block);
                return false;
            }
            true
        });
        assert_eq!(blocks(&mut tiles, &pixels), [failed.unwrap()]);
        assert!(blocks(&mut tiles, &pixels).is_empty());
    }

    #[test]
    fn the_first_picture_is_sent_whole_and_then_only_what_changed() {
        let mut tiles = Tiles::new();
        let mut pixels = vec![0_u16; (SIZE * SIZE) as usize];
        let first = blocks(&mut tiles, &pixels);
        assert_eq!(first.len(), PER_SIDE);
        assert_eq!(
            first[0],
            Block {
                x0: 0,
                y0: 0,
                x1: 239,
                y1: 15
            }
        );
        assert!(blocks(&mut tiles, &pixels).is_empty());
        pixels[17 * 240 + 15] = 1;
        pixels[17 * 240 + 16] = 1;
        pixels[239 * 240 + 239] = 1;
        assert_eq!(
            blocks(&mut tiles, &pixels),
            [
                Block {
                    x0: 0,
                    y0: 16,
                    x1: 31,
                    y1: 31
                },
                Block {
                    x0: 224,
                    y0: 224,
                    x1: 239,
                    y1: 239
                },
            ]
        );
    }

    #[test]
    fn token_count_refresh_only_sends_the_changed_text_tiles() {
        let mut picture = Picture {
            link: LinkState::Connected(1),
            has_usage: true,
            screen: Screen::SeaA,
            usage: solmarin_protocol::bobber::Usage {
                count: 1,
                ..Default::default()
            },
            ..Picture::default()
        };
        picture.usage.accounts[0].name = solmarin_protocol::bobber::Name::from_text("OpenCode");
        picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 29_448 };
        assert!(!is_animated(&picture));
        let mut pixels = vec![0; PIXELS];
        let mut tiles = Tiles::new();
        let mut measure = |pixels: &[u16]| {
            let mut bytes = 0;
            tiles.changed(pixels, |block| {
                let width = usize::from(block.x1 - block.x0 + 1);
                let height = usize::from(block.y1 - block.y0 + 1);
                bytes += 2 * width * height;
                true
            });
            bytes
        };
        draw(&mut Canvas::new(&mut pixels), &picture, 0);
        assert_eq!(measure(&pixels), 115_200);
        draw(&mut Canvas::new(&mut pixels), &picture, 1_000);
        assert_eq!(measure(&pixels), 0);
        picture.usage.accounts[0].headline = Limit::NoLimit { tokens: 29_992 };
        draw(&mut Canvas::new(&mut pixels), &picture, 2_000);
        let bytes = measure(&pixels);
        // The count is the big figure on the sea, so a new one covers about a dozen tiles.
        assert!((1..=8192).contains(&bytes), "{bytes} bytes");
        println!("Changed token count transmits {bytes} RGB565 bytes");
    }

    #[test]
    fn music_bars_only_change_tiles_above_the_track_title() {
        use solmarin_protocol::bobber::displays::Media;

        let mut pixels = vec![0; PIXELS];
        let mut tiles = Tiles::new();
        let mut playing = Picture {
            screen: Screen::Music,
            link: LinkState::Connected(1),
            ..Picture::default()
        };
        playing.extras.music = Some(Media {
            state: MediaState::Playing,
            ..Media::default()
        });
        draw(&mut Canvas::new(&mut pixels), &playing, 0);
        tiles.changed(&pixels, |_| true);
        playing.extras.music_level = 63;
        draw(&mut Canvas::new(&mut pixels), &playing, 0);
        let mut bytes = 0;
        tiles.changed(&pixels, |block| {
            assert!(block.y1 < 128);
            bytes += 2 * u32::from(block.x1 - block.x0 + 1) * u32::from(block.y1 - block.y0 + 1);
            true
        });
        assert!(bytes > 0 && bytes <= 20_480, "{bytes} bytes");
    }
}
