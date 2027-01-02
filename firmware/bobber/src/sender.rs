//! The second core's whole work: sending the tiles the first core left for it.

use solmarin_bobber::brightness::Brightness;
use solmarin_bobber::outbox::{Sending, Tile};

#[cfg(feature = "frame-timing")]
use core::sync::atomic::{AtomicU32, Ordering};

/// Tiles there is room for: more than a moving sea changes in one picture, 32 KB.
pub const ROOM: usize = 64;

/// Microseconds spent sending since start, for the measuring version. It wraps.
#[cfg(feature = "frame-timing")]
pub static BUSY_US: AtomicU32 = AtomicU32::new(0);

/// Never returns. With nothing to send it sleeps until the first core has put a tile in.
pub fn run(
    mut outbox: Sending<'static, ROOM>,
    #[cfg(feature = "frame-timing")] timer: rp2040_hal::Timer,
    mut show: impl FnMut(&Tile, &Brightness),
) -> ! {
    let mut dim = Brightness::new(5);
    loop {
        let sent = outbox.take(|tile| {
            if dim.step() != tile.brightness {
                dim = Brightness::new(tile.brightness);
            }
            #[cfg(feature = "frame-timing")]
            let started = timer.get_counter().ticks();
            show(tile, &dim);
            #[cfg(feature = "frame-timing")]
            {
                let busy = (timer.get_counter().ticks() - started) as u32;
                // Only this core writes it, and the M0+ has no atomic addition.
                let total = BUSY_US.load(Ordering::Relaxed).wrapping_add(busy);
                BUSY_US.store(total, Ordering::Relaxed);
            }
        });
        if !sent {
            cortex_m::asm::wfe();
        }
    }
}
