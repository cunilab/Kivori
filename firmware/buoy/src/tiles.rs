//! Which parts of the picture changed since it was last sent, so that moving waves cost a few
//! small transfers instead of a full screen each frame.

use crate::canvas::SIZE;

/// Side of a square tile in pixels.
const TILE: usize = 16;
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
    valid: bool,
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
            valid: false,
        }
    }

    /// Calls `send` with each changed block; neighbours in one row of tiles come as one block.
    /// The first call sends everything.
    pub fn changed(&mut self, pixels: &[u16], mut send: impl FnMut(Block)) {
        for row in 0..PER_SIDE {
            let mut run: Option<usize> = None;
            for column in 0..=PER_SIDE {
                let dirty = column < PER_SIDE && {
                    let hash = hash(pixels, column, row);
                    let slot = &mut self.sent[row * PER_SIDE + column];
                    let dirty = !self.valid || *slot != hash;
                    *slot = hash;
                    dirty
                };
                match (dirty, run) {
                    (true, None) => run = Some(column),
                    (false, Some(first)) => {
                        send(Block {
                            x0: (first * TILE) as u16,
                            y0: (row * TILE) as u16,
                            x1: (column * TILE - 1) as u16,
                            y1: ((row + 1) * TILE - 1) as u16,
                        });
                        run = None;
                    }
                    _ => {}
                }
            }
        }
        self.valid = true;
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

    fn blocks(tiles: &mut Tiles, pixels: &[u16]) -> Vec<Block> {
        let mut out = Vec::new();
        tiles.changed(pixels, |b| out.push(b));
        out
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
}
