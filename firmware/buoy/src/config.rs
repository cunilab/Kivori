//! Everything to change if the hardware turns out to differ. Each entry says what you would see or
//! hear if it is wrong.

/// SPI clock to the screen. The 125 MHz clock divides to exactly this.
/// Too fast for the wires: speckles, shifted or torn lines, wrong colours or a blank screen. Then
/// set `12_500_000`. Once the picture is clean, the next step up is `62_500_000` (the chip's
/// limit).
pub const SPI_HZ: u32 = 31_250_000;

/// Backlight brightness in percent. Too low: a dim picture.
pub const BACKLIGHT_STEPS: [u8; 5] = [25, 40, 60, 80, 100];
/// The backlight is on when its pin is high. Wrong: the screen stays dark, though a torch shows a
/// faint picture. A screen without a BLK pin ignores this.
pub const BACKLIGHT_ON_HIGH: bool = true;

/// The panel takes blue first. Wrong: red and blue are swapped, so the "RED" picture is blue.
pub const BLUE_FIRST: bool = true;
/// The panel needs inverted colours. Wrong: every colour is its negative, so "RED" is light blue
/// and black is white.
pub const INVERT_COLORS: bool = true;
/// Turn of the picture: 0, 90, 180 or 270 degrees. Wrong: the words are sideways or upside down.
pub const ROTATION_DEGREES: u16 = 0;
/// Flip left and right. Wrong: the words read backwards.
pub const MIRRORED: bool = false;

/// The pins, by the names printed on the RP2040-Zero. The types hold each to what the chip can do
/// on it: GP2 and GP3 are SPI0, GP7 is PWM slice 3, GP15 is PWM slice 7 and GP26 to GP29 are
/// slices 5 and 6.
#[cfg(feature = "embedded")]
pub use pins::BoardPins;

#[cfg(feature = "embedded")]
mod pins {
    use rp2040_hal::gpio::bank0::{
        Gpio14, Gpio15, Gpio2, Gpio26, Gpio27, Gpio28, Gpio29, Gpio3, Gpio4, Gpio5, Gpio6, Gpio7,
    };
    use rp2040_hal::gpio::{FunctionNull, Pin, Pins, PullDown};

    type Free<I> = Pin<I, FunctionNull, PullDown>;

    pub struct BoardPins {
        /// GP2, screen SCL. Wrong: blank screen.
        pub scl: Free<Gpio2>,
        /// GP3, screen SDA. Wrong: blank screen.
        pub sda: Free<Gpio3>,
        /// GP4, screen DC. Wrong: blank screen or noise.
        pub dc: Free<Gpio4>,
        /// GP5, screen CS. Wrong: blank screen.
        pub cs: Free<Gpio5>,
        /// GP6, screen RST. Wrong: blank screen, or one that only starts after replugging.
        pub rst: Free<Gpio6>,
        /// GP7, screen BLK. Wrong: dark screen.
        pub blk: Free<Gpio7>,
        /// GP14, touch output, high while touched. Wrong: touch does nothing.
        pub touch: Free<Gpio14>,
        /// GP15, buzzer signal in the one-resistor wiring. Wrong: no sound.
        pub buzzer: Free<Gpio15>,
        /// GP26 and GP28 to the buzzer's `+` and GP27 and GP29 to its `-`, each through its own
        /// 220 ohm, in the louder wiring. Wrong: quiet or no sound.
        pub bridge: (Free<Gpio26>, Free<Gpio27>, Free<Gpio28>, Free<Gpio29>),
    }

    impl BoardPins {
        /// GP0 and GP1 stay free for a debug UART.
        pub fn take(pins: Pins) -> Self {
            Self {
                scl: pins.gpio2,
                sda: pins.gpio3,
                dc: pins.gpio4,
                cs: pins.gpio5,
                rst: pins.gpio6,
                blk: pins.gpio7,
                touch: pins.gpio14,
                buzzer: pins.gpio15,
                bridge: (pins.gpio26, pins.gpio27, pins.gpio28, pins.gpio29),
            }
        }
    }
}
