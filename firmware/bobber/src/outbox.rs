//! The changed tiles on their way to the panel. The first core copies them here and the second
//! sends them, so that the next picture is drawn while the last one is still going out. A copy,
//! because the picture they came from is drawn over meanwhile.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::tiles::TILE;

/// The pixels of one tile.
pub type Pixels = [u16; TILE * TILE];

/// One square of the screen to send.
pub struct Tile {
    /// Its top left corner.
    pub x: u16,
    pub y: u16,
    /// The brightness step it is to be shown at.
    pub brightness: u8,
    pub pixels: Pixels,
}

/// Room for `N` tiles, filled at one end and sent from the other. All zeros is an empty one.
pub struct Outbox<const N: usize> {
    tiles: [UnsafeCell<Tile>; N],
    /// How many tiles were ever put in, and taken out. Both wrap.
    added: AtomicUsize,
    sent: AtomicUsize,
}

// SAFETY: a place belongs to the one filling until `added` passes it, and to the one sending from
// then until `sent` does. Each end exists once, by `split`.
unsafe impl<const N: usize> Sync for Outbox<N> {}

impl<const N: usize> Outbox<N> {
    /// So that the counters may wrap.
    const ROOM: () = assert!(N.is_power_of_two());

    #[must_use]
    pub const fn new() -> Self {
        let () = Self::ROOM;
        Self {
            tiles: [const {
                UnsafeCell::new(Tile {
                    x: 0,
                    y: 0,
                    brightness: 0,
                    pixels: [0; TILE * TILE],
                })
            }; N],
            added: AtomicUsize::new(0),
            sent: AtomicUsize::new(0),
        }
    }

    pub fn split(&mut self) -> (Filling<'_, N>, Sending<'_, N>) {
        (Filling(self), Sending(self))
    }
}

impl<const N: usize> Default for Outbox<N> {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Filling<'a, const N: usize>(&'a Outbox<N>);

impl<const N: usize> Filling<'_, N> {
    /// Takes in a tile whose pixels `paint` writes, or refuses while every place is taken.
    #[must_use]
    pub fn put(&mut self, x: u16, y: u16, brightness: u8, paint: impl FnOnce(&mut Pixels)) -> bool {
        let added = self.0.added.load(Ordering::Relaxed);
        if added.wrapping_sub(self.0.sent.load(Ordering::Acquire)) == N {
            return false;
        }
        // SAFETY: the sending end does not read this place until `added` passes it.
        let tile = unsafe { &mut *self.0.tiles[added % N].get() };
        (tile.x, tile.y, tile.brightness) = (x, y, brightness);
        paint(&mut tile.pixels);
        self.0.added.store(added.wrapping_add(1), Ordering::Release);
        true
    }

    /// How many tiles have gone, ever. It wraps.
    fn sent(&self) -> usize {
        self.0.sent.load(Ordering::Acquire)
    }

    /// Whether every tile has gone.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.added.load(Ordering::Relaxed) == self.0.sent.load(Ordering::Acquire)
    }
}

/// Tiles that wait this long and none goes: the sending end has stopped. One takes under a
/// millisecond.
const STALLED_MS: u64 = 500;

/// Watches that the box goes on being emptied.
#[derive(Default)]
pub struct Watch {
    sent: usize,
    /// When a tile last went, or none was waiting.
    since: u64,
}

impl Watch {
    /// Whether the sending end is alive, which is whether the watchdog may be fed.
    pub fn alive<const N: usize>(&mut self, filling: &Filling<'_, N>, now: u64) -> bool {
        let sent = filling.sent();
        if filling.is_empty() || sent != self.sent {
            (self.sent, self.since) = (sent, now);
        }
        now.saturating_sub(self.since) < STALLED_MS
    }
}

pub struct Sending<'a, const N: usize>(&'a Outbox<N>);

impl<const N: usize> Sending<'_, N> {
    /// Gives the tile that has waited longest to `send`, or says that none waits.
    pub fn take(&mut self, send: impl FnOnce(&Tile)) -> bool {
        let sent = self.0.sent.load(Ordering::Relaxed);
        if self.0.added.load(Ordering::Acquire) == sent {
            return false;
        }
        // SAFETY: the filling end does not write this place until `sent` passes it.
        send(unsafe { &*self.0.tiles[sent % N].get() });
        self.0.sent.store(sent.wrapping_add(1), Ordering::Release);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_go_out_in_the_order_they_came_and_a_full_box_refuses() {
        let mut outbox = Outbox::<4>::new();
        let (mut filling, mut sending) = outbox.split();
        assert!(filling.is_empty() && !sending.take(|_| panic!("nothing waits")));
        for at in 0..4_u16 {
            assert!(filling.put(at * 16, 32, 3, |pixels| pixels.fill(at)));
        }
        assert!(!filling.put(64, 32, 3, |_| panic!("no place")));
        for at in 0..4_u16 {
            assert!(!filling.is_empty());
            assert!(sending.take(|tile| {
                assert_eq!((tile.x, tile.y, tile.brightness), (at * 16, 32, 3));
                assert!(tile.pixels.iter().all(|&pixel| pixel == at));
            }));
        }
        assert!(filling.is_empty() && !sending.take(|_| panic!("nothing waits")));
    }

    #[test]
    fn a_sending_end_that_stops_is_noticed_and_an_idle_one_is_not() {
        let mut outbox = Outbox::<4>::new();
        let (mut filling, mut sending) = outbox.split();
        let mut watch = Watch::default();
        // Nothing to send for an hour is no reason to restart.
        for now in (0..3_600_000).step_by(1_000) {
            assert!(watch.alive(&filling, now), "idle at {now}");
        }
        assert!(filling.put(0, 0, 5, |pixels| pixels.fill(1)));
        assert!(filling.put(16, 0, 5, |pixels| pixels.fill(2)));
        assert!(watch.alive(&filling, 3_599_400));
        // One goes, so the time starts again.
        assert!(sending.take(|_| {}));
        assert!(watch.alive(&filling, 3_600_000));
        assert!(watch.alive(&filling, 3_600_000 + STALLED_MS - 1));
        // The other one stays: a panic, a hang or a bus that stands still.
        assert!(!watch.alive(&filling, 3_600_000 + STALLED_MS));
        assert!(!watch.alive(&filling, 3_700_000));
    }

    #[test]
    fn a_tile_is_never_read_while_it_is_written() {
        const TILES: u16 = 2_000;
        let mut outbox = Outbox::<2>::new();
        let (mut filling, mut sending) = outbox.split();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                for at in 0..TILES {
                    while !filling.put(at, at, 0, |pixels| pixels.fill(at)) {
                        std::thread::yield_now();
                    }
                }
            });
            // Every tile is taken out even after a wrong one, so that the filling end can finish:
            // a check that stops here would leave it waiting for room forever.
            let (mut next, mut wrong) = (0, 0);
            while next < TILES {
                let taken = sending.take(|tile| {
                    let whole = tile.pixels.iter().all(|&pixel| pixel == tile.x);
                    wrong += u32::from(tile.x != next || !whole);
                });
                if taken {
                    next += 1;
                } else {
                    std::thread::yield_now();
                }
            }
            assert_eq!(wrong, 0, "tiles torn or out of order");
        });
    }
}
