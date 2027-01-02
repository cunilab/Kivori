//! The screen's bus: SPI0, written straight into its transmit queue.
//!
//! The HAL's blocking write waits for each byte to leave before it hands over the next, which
//! took over three times as long as the wire. Here the queue is kept full, and pixels go as one
//! 16-bit frame each.

use core::convert::Infallible;
use embedded_hal::digital::OutputPin;
use mipidsi::interface::{Interface, InterfaceKind};
use rp2040_hal::pac;

/// The screen on SPI0 with its chip select and data/command pins.
pub struct Panel<S, CS, DC> {
    /// Held so that nothing else can use the bus: the registers below are this one's.
    _spi: S,
    cs: CS,
    dc: DC,
}

fn spi() -> &'static pac::spi0::RegisterBlock {
    // SAFETY: `Panel` owns SPI0, and only its methods, which borrow it, come here.
    unsafe { &*pac::SPI0::ptr() }
}

/// Queues one frame, waiting only while the queue is full.
#[inline]
fn put(value: u16) {
    while spi().sspsr().read().tnf().bit_is_clear() {}
    // SAFETY: every value of the data field is a frame to send.
    spi().sspdr().write(|w| unsafe { w.data().bits(value) });
}

/// Waits until everything queued is on the wire, and drops what came back meanwhile.
fn drain() {
    while spi().sspsr().read().bsy().bit_is_set() {}
    while spi().sspsr().read().rne().bit_is_set() {
        let _ = spi().sspdr().read();
    }
    spi().sspicr().write(|w| w.roric().clear_bit_by_one());
}

/// Sets the bits in a frame. Only while nothing is queued.
fn frame_bits(bits: u8) {
    spi().sspcr1().modify(|_, w| w.sse().clear_bit());
    // SAFETY: the field holds the size less one, and 8 and 16 bits are both supported.
    spi()
        .sspcr0()
        .modify(|_, w| unsafe { w.dss().bits(bits - 1) });
    spi().sspcr1().modify(|_, w| w.sse().set_bit());
}

impl<S, CS: OutputPin, DC: OutputPin> Panel<S, CS, DC> {
    /// `spi` must be SPI0, set to 8 bits.
    pub fn new(spi: S, cs: CS, dc: DC) -> Self {
        Self { _spi: spi, cs, dc }
    }

    /// One stretch with the screen selected. The pins cannot fail on this chip.
    fn selected(&mut self, send: impl FnOnce(&mut DC)) {
        let _ = self.cs.set_low();
        send(&mut self.dc);
        drain();
        let _ = self.cs.set_high();
    }
}

impl<S, CS: OutputPin, DC: OutputPin> Interface for Panel<S, CS, DC> {
    type Word = u8;
    type Error = Infallible;

    const KIND: InterfaceKind = InterfaceKind::Serial4Line;

    fn send_command(&mut self, command: u8, args: &[u8]) -> Result<(), Self::Error> {
        self.selected(|dc| {
            let _ = dc.set_low();
            put(u16::from(command));
            drain();
            let _ = dc.set_high();
            for &byte in args {
                put(u16::from(byte));
            }
        });
        Ok(())
    }

    fn send_pixels<const N: usize>(
        &mut self,
        pixels: impl IntoIterator<Item = [Self::Word; N]>,
    ) -> Result<(), Self::Error> {
        if N == 2 {
            frame_bits(16);
            self.selected(|_| {
                for pixel in pixels {
                    put(u16::from_be_bytes([pixel[0], pixel[1]]));
                }
            });
            frame_bits(8);
        } else {
            self.selected(|_| {
                for byte in pixels.into_iter().flatten() {
                    put(u16::from(byte));
                }
            });
        }
        Ok(())
    }

    fn send_repeated_pixel<const N: usize>(
        &mut self,
        pixel: [Self::Word; N],
        count: u32,
    ) -> Result<(), Self::Error> {
        self.send_pixels((0..count).map(|_| pixel))
    }
}
