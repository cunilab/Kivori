//! Pins, clocks, the screen transfer and a 1 ms tick that reads
//! the touch sensor and works the buzzer, so neither waits for the picture.
#![no_std]
#![no_main]

mod usb;

use core::cell::RefCell;
use core::mem::MaybeUninit;
use critical_section::Mutex;
use embedded_graphics_core::pixelcolor::{raw::RawU16, Rgb565};
use embedded_hal::digital::InputPin;
use embedded_hal::pwm::SetDutyCycle;
use embedded_hal_bus::spi::ExclusiveDevice;
use kivori_buoy::app::{App, Picture, TouchMotion};
use kivori_buoy::canvas::{Canvas, PIXELS};
use kivori_buoy::config::{self, BoardPins};
use kivori_buoy::link::Link;
use kivori_buoy::melody::{drive, pwm_for, Buzz, BuzzerPin, PinDrive};
use kivori_buoy::screens;
use kivori_buoy::tiles::{Block, Tiles};
use mipidsi::interface::SpiInterface;
use mipidsi::models::GC9A01;
use mipidsi::options::{ColorInversion, ColorOrder, Orientation, Rotation};
use mipidsi::Builder;
use rp2040_hal::clocks::init_clocks_and_plls;
use rp2040_hal::fugit::{MicrosDurationU32, RateExtU32};
use rp2040_hal::gpio::bank0::Gpio14;
use rp2040_hal::gpio::{
    DynFunction, DynPinId, DynSioConfig, FunctionNull, FunctionSio, FunctionSpi,
    OutputDriveStrength, Pin, PinId, PinState, Pins, PullDown, PullUp, SioInput, ValidFunction,
};
use rp2040_hal::pac::{self, interrupt};
use rp2040_hal::pwm::{FreeRunning, Pwm5, Pwm6, Pwm7, Slice, SliceId, Slices};
use rp2040_hal::timer::{Alarm, Alarm0};
use rp2040_hal::{Clock as _, Sio, Spi, Timer, Watchdog};
use sha2::{Digest, Sha256};

/// The second-stage bootloader, for the RP2040-Zero's W25Q16 flash (as in firmware/pip).
#[link_section = ".boot2"]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;

/// The RP2040-Zero's crystal.
const XOSC_HZ: u32 = 12_000_000;
/// How often the touch sensor is read and the buzzer updated.
const TICK: MicrosDurationU32 = MicrosDurationU32::from_ticks(1000);
/// Time between pictures of a moving screen.
const FRAME_MS: u64 = 33;
/// The backlight's PWM period in system clocks: 25 kHz, above hearing.
const BACKLIGHT_TOP: u16 = 4999;
const NUDGE_X: u16 = 224;
const NUDGE_Y: u16 = 112;

#[derive(Default)]
struct NudgeCue {
    announced: bool,
    wrote_tile: bool,
}

impl NudgeCue {
    fn poll(&mut self, lit: bool, send: impl FnOnce() -> bool) {
        if !lit || !with_tick(|tick| tick.app.nudged()).unwrap_or(false) {
            self.announced = false;
        } else if !self.announced && send() {
            self.announced = true;
            self.wrote_tile = true;
        }
    }
}

/// The first visible response is one fast tile near the edge. The normal frame supplies the
/// whole-picture nudge and replaces the tile.
fn nudge_pixels() -> impl Iterator<Item = Rgb565> {
    (0..16).flat_map(|y| {
        (0..16).map(move |x| {
            let offset = (y - 7_i32).abs();
            let color = if offset <= 5 && (x - (7 - offset)).abs() <= 1 {
                0x7d9f
            } else {
                0x0020
            };
            Rgb565::from(RawU16::new(color))
        })
    })
}

#[used]
static FW_VERSION: &[u8] =
    concat!("KIVORI-FW-VERSION:", env!("CARGO_PKG_VERSION"), "\0").as_bytes();
#[used]
static FW_IDENTITY: &[u8] = concat!(
    "KIVORI-FW-IDENTITY:p=",
    env!("KIVORI_PRODUCT_NUM"),
    ";b=",
    env!("KIVORI_BOARD_NUM"),
    ";v=",
    env!("CARGO_PKG_VERSION"),
    ";m=",
    env!("KIVORI_MIN_PROTOCOL"),
    "\0"
)
.as_bytes();

/// The whole picture, 115,200 bytes. Kept out of `.bss` so that start-up does not spend time
/// clearing it before the buzzer pin is made safe.
#[link_section = ".uninit.framebuffer"]
static mut FRAMEBUFFER: MaybeUninit<[u16; PIXELS]> = MaybeUninit::uninit();

/// A panic silences the bridge immediately, then lets the watchdog reset the board.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    // SAFETY: all IRQs are masked and core 1 is stopped. Force the pads to input regardless
    // of the pin mux or PWM state, without borrowing the possibly interrupted buzzer.
    unsafe {
        let resets = &*pac::RESETS::ptr();
        if resets.reset_done().read().io_bank0().bit_is_set() {
            let bank = &*pac::IO_BANK0::ptr();
            for pin in [15, 26, 27, 28, 29] {
                bank.gpio(pin)
                    .gpio_ctrl()
                    .modify(|_, w| w.oeover().disable());
            }
        }
    }
    loop {
        cortex_m::asm::wfi();
    }
}

/// GP15, and GP26 to GP29.
const BUZZER_PINS: usize = 5;
/// Slices 5 (GP26, GP27) and 6 (GP28, GP29), as bits of the PWM block's shared enable register.
const BRIDGE_SLICES: u32 = 1 << 5 | 1 << 6;

struct BuzzerGpio(Pin<DynPinId, DynFunction, PullUp>);

impl BuzzerGpio {
    /// Puts a pin to rest, input with pull-up: silent with or without a transistor. Its output
    /// value must already be low.
    fn rest<I>(pin: Pin<I, FunctionNull, PullDown>) -> Self
    where
        I: PinId + ValidFunction<FunctionSio<SioInput>>,
    {
        let mut pin: Pin<I, FunctionSio<SioInput>, PullUp> = pin.reconfigure();
        // As much as the pin gives, for loudness; it counts only while the pin is an output, and
        // the resistor stays.
        pin.set_drive_strength(OutputDriveStrength::TwelveMilliAmps);
        let pin = pin.into_dyn_pin().try_into_function().ok();
        Self(pin.expect("every pin can change its function"))
    }
}

impl BuzzerPin for BuzzerGpio {
    fn set(&mut self, drive: PinDrive) {
        let function = match drive {
            PinDrive::Released => DynFunction::Sio(DynSioConfig::Input),
            // The output value is never set high, so this drives the pin low.
            PinDrive::Low => DynFunction::Sio(DynSioConfig::Output),
            PinDrive::Wave => DynFunction::Pwm,
        };
        // Cannot fail: every one of these pins has both functions.
        let _ = self.0.try_set_function(function);
    }
}

/// Equal positive and negative pulses on the bridge, separated by a quiet portion of the period.
fn set_pitch<I: SliceId>(slice: &mut Slice<I, FreeRunning>, divider: u8, top: u16, volume: u8) {
    slice.set_div_int(divider);
    slice.set_top(top);
    let pulse = (u32::from(top) * u32::from(volume) / 200) as u16;
    let _ = slice.channel_a.set_duty_cycle(pulse);
    let _ = slice.channel_b.set_duty_cycle(top - pulse);
}

/// Starts or stops the bridge's two slices in one write, so that their counters run in step.
fn run_bridge(on: bool) {
    // SAFETY: after start-up only the tick writes this register.
    let pwm = unsafe { &*pac::PWM::ptr() };
    pwm.en().modify(|r, w| {
        let others = r.bits() & !BRIDGE_SLICES;
        // SAFETY: each of the low eight bits is one slice's enable.
        unsafe { w.bits(others | if on { BRIDGE_SLICES } else { 0 }) }
    });
}

struct Buzzer {
    pins: [BuzzerGpio; BUZZER_PINS],
    /// GP15's slice. Its other channel is not used: GP14 is the touch input.
    single: Slice<Pwm7, FreeRunning>,
    /// The louder wiring's slices. Channel B of each is upside down.
    bridge: (Slice<Pwm5, FreeRunning>, Slice<Pwm6, FreeRunning>),
    clock_hz: u32,
    volume: u8,
}

impl Buzzer {
    fn apply(&mut self, buzz: Buzz, volume: u8) {
        self.volume = volume;
        let buzz = if volume == 0 { Buzz::Silent } else { buzz };
        if let Buzz::Tone(hz) = buzz {
            let (divider, top) = pwm_for(self.clock_hz, hz);
            set_pitch(&mut self.single, divider, top, volume);
            // Out of step the bridge gets quiet, so its slices count from 0 again together.
            run_bridge(false);
            let (first, second) = &mut self.bridge;
            set_pitch(first, divider, top, volume);
            set_pitch(second, divider, top, volume);
            first.set_counter(0);
            second.set_counter(0);
            run_bridge(true);
        }
        drive(&mut self.pins, buzz);
    }
}

/// What the tick owns, shared with the main loop.
struct Tick {
    alarm: Alarm0,
    timer: Timer,
    touch: Pin<Gpio14, FunctionSio<SioInput>, PullDown>,
    /// Run here rather than by the main loop, so that a tap acts, and stops a melody, even while
    /// a picture is being drawn.
    app: App,
    buzzer: Buzzer,
}

static TICKING: Mutex<RefCell<Option<Tick>>> = Mutex::new(RefCell::new(None));

fn with_tick<T>(f: impl FnOnce(&mut Tick) -> T) -> Option<T> {
    critical_section::with(|cs| TICKING.borrow_ref_mut(cs).as_mut().map(f))
}

fn now_ms(timer: &Timer) -> u64 {
    timer.get_counter().ticks() / 1000
}

#[interrupt]
fn TIMER_IRQ_0() {
    with_tick(|tick| {
        tick.alarm.clear_interrupt();
        // Cannot fail: 1 ms is far inside the alarm's range.
        let _ = tick.alarm.schedule(TICK);
        let now = now_ms(&tick.timer);
        let touched = tick.touch.is_high().unwrap_or(false);
        let changed = tick.app.sample(touched, now);
        let volume = tick.app.buzzer_volume();
        if changed.is_some() || tick.buzzer.volume != volume {
            tick.buzzer
                .apply(changed.unwrap_or_else(|| tick.app.buzzer_output()), volume);
        }
    });
}

#[rp2040_hal::entry]
fn main() -> ! {
    let mut pac = pac::Peripherals::take().expect("peripherals are taken once");
    let mut watchdog = Watchdog::new(pac.WATCHDOG);
    // clk_ref initially runs from ROSC. The HAL switches to the crystal during clock setup;
    // until then the timeout is approximate, but it can already recover a stuck clock start.
    watchdog.enable_tick_generation((XOSC_HZ / 1_000_000) as u8);
    watchdog.start(MicrosDurationU32::from_ticks(1_000_000));
    // SAFETY: both markers are live static data. The reads retain them for the image validator.
    unsafe {
        core::ptr::read_volatile(FW_VERSION.as_ptr());
        core::ptr::read_volatile(FW_IDENTITY.as_ptr());
    }
    let sio = Sio::new(pac.SIO);
    let pins = BoardPins::take(Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    ));
    // Before anything else: the buzzer's pins at rest, all alike.
    // SAFETY: a write of ones to this register only clears those output values.
    unsafe {
        let sio = &*pac::SIO::ptr();
        sio.gpio_out_clr().write(|w| w.bits(1 << 15 | 0b1111 << 26));
    }
    let (plus, minus, plus2, minus2) = pins.bridge;
    let buzzer_pins = [
        BuzzerGpio::rest(pins.buzzer),
        BuzzerGpio::rest(plus),
        BuzzerGpio::rest(minus),
        BuzzerGpio::rest(plus2),
        BuzzerGpio::rest(minus2),
    ];

    let clocks = init_clocks_and_plls(
        XOSC_HZ,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .expect("clock bring-up");
    watchdog.feed();
    let mut timer = Timer::new(pac.TIMER, &mut pac.RESETS, &clocks);
    let clock_hz = clocks.system_clock.freq().to_Hz();

    let mut unique = [0; 8];
    // SAFETY: nothing executes from flash while the ROM command has XIP disabled. Core 1 and
    // peripherals that could read from flash are still stopped, and interrupts are masked.
    critical_section::with(|_| unsafe { rp2040_flash::flash::flash_unique_id(&mut unique, true) });
    let mut hash = Sha256::new();
    hash.update(b"kivori-buoy-device-id-v1");
    hash.update(unique);
    let mut device_id = [0; 16];
    device_id.copy_from_slice(&hash.finalize()[..16]);
    let mut link = Link::new(device_id);

    // The backlight stays off until the first picture is on the panel.
    let slices = Slices::new(pac.PWM, &mut pac.RESETS);
    let backlight_duty = |percent: u8| {
        if config::BACKLIGHT_ON_HIGH {
            percent
        } else {
            100 - percent
        }
    };
    let mut backlight = slices.pwm3;
    backlight.set_top(BACKLIGHT_TOP);
    backlight.enable();
    let _ = backlight
        .channel_b
        .set_duty_cycle_percent(backlight_duty(0));
    let _backlight_pin = backlight.channel_b.output_to(pins.blk);

    let mut single = slices.pwm7;
    single.enable();
    // The bridge's slices start with their first note.
    let mut bridge = (slices.pwm5, slices.pwm6);
    bridge.0.channel_b.set_inverted();
    bridge.1.channel_b.set_inverted();

    let spi = Spi::<_, _, _, 8>::new(
        pac.SPI0,
        (
            pins.sda.into_function::<FunctionSpi>(),
            pins.scl.into_function::<FunctionSpi>(),
        ),
    )
    .init(
        &mut pac.RESETS,
        clocks.peripheral_clock.freq(),
        config::SPI_HZ.Hz(),
        embedded_hal::spi::MODE_0,
    );
    let cs = pins.cs.into_push_pull_output_in_state(PinState::High);
    let dc = pins.dc.into_push_pull_output();
    let rst = pins.rst.into_push_pull_output_in_state(PinState::High);
    let device = ExclusiveDevice::new(spi, cs, timer).expect("chip select");
    let mut transfer = [0; 2048];
    let rotation = match config::ROTATION_DEGREES {
        90 => Rotation::Deg90,
        180 => Rotation::Deg180,
        270 => Rotation::Deg270,
        _ => Rotation::Deg0,
    };
    let mut orientation = Orientation::new().rotate(rotation);
    if config::MIRRORED {
        orientation = orientation.flip_horizontal();
    }
    let mut display = Builder::new(GC9A01, SpiInterface::new(device, dc, &mut transfer))
        .reset_pin(rst)
        .orientation(orientation)
        .color_order(if config::BLUE_FIRST {
            ColorOrder::Bgr
        } else {
            ColorOrder::Rgb
        })
        .invert_colors(if config::INVERT_COLORS {
            ColorInversion::Inverted
        } else {
            ColorInversion::Normal
        })
        .init(&mut timer)
        .expect("screen init");

    let mut alarm = timer.alarm_0().expect("the alarm is taken once");
    let _ = alarm.schedule(TICK);
    alarm.enable_interrupt();
    critical_section::with(|cs| {
        TICKING.borrow_ref_mut(cs).replace(Tick {
            alarm,
            timer,
            touch: pins.touch.reconfigure(),
            app: App::new(),
            buzzer: Buzzer {
                pins: buzzer_pins,
                single,
                bridge,
                clock_hz,
                volume: 100,
            },
        });
    });
    // SAFETY: both IRQs are configured before being enabled. No other code sets their priorities.
    unsafe {
        let mut core = cortex_m::Peripherals::steal();
        core.NVIC.set_priority(pac::Interrupt::TIMER_IRQ_0, 0);
        core.NVIC.set_priority(pac::Interrupt::USBCTRL_IRQ, 128);
        pac::NVIC::unmask(pac::Interrupt::TIMER_IRQ_0);
    }
    usb::init(
        rp2040_hal::usb::UsbBus::new(
            pac.USBCTRL_REGS,
            pac.USBCTRL_DPRAM,
            clocks.usb_clock,
            true,
            &mut pac.RESETS,
        ),
        &device_id,
    );

    // SAFETY: `main` runs once and this is the only reference ever made. Zeroing first makes
    // every element a valid value.
    let framebuffer = unsafe {
        let start = (&raw mut FRAMEBUFFER).cast::<u16>();
        start.write_bytes(0, PIXELS);
        &mut *start.cast::<[u16; PIXELS]>()
    };
    let mut tiles = Tiles::new();
    let mut drawn: Option<Picture> = None;
    let mut drawn_at = 0;
    let mut next_frame = 0;
    let mut lit = false;
    let mut current_brightness = 0;
    let mut retry_transfer = false;
    let mut nudge_cue = NudgeCue::default();
    loop {
        watchdog.feed();
        let now = now_ms(&timer);
        // Parse outside the critical section and limit the work before the next display pass.
        for _ in 0..16 {
            let mut packet = [0; 64];
            let count = usb::read(&mut packet);
            for &byte in &packet[..count] {
                if let Some(event) = link.push(byte, now) {
                    with_tick(|tick| tick.app.receive(event, now));
                }
            }
            if count < packet.len() {
                break;
            }
        }
        if let Some(event) = link.tick(now) {
            with_tick(|tick| tick.app.receive(event, now));
        }
        if let Some(action) = with_tick(|tick| tick.app.action(now)).flatten() {
            link.send_action(action);
        }
        if let Some(control) = with_tick(|tick| tick.app.control(now)).flatten() {
            link.send_control(control);
        }
        link.consume(usb::write(link.outgoing()));
        let (picture, brightness, taps) = with_tick(|tick| {
            (
                tick.app.picture(now),
                tick.app.brightness(),
                tick.app.settled_taps(),
            )
        })
        .expect("touch tick is installed");
        if lit && current_brightness != brightness {
            let duty = config::BACKLIGHT_STEPS[usize::from(brightness - 1)];
            let _ = backlight
                .channel_b
                .set_duty_cycle_percent(backlight_duty(duty));
            current_brightness = brightness;
        }
        let redraw =
            drawn != Some(picture) || (screens::is_animated(&picture) && now >= next_frame);
        if !(redraw || (retry_transfer && now >= next_frame)) {
            if !retry_transfer {
                link.report_screen(&picture, drawn_at, taps, now);
            }
            // The next tick wakes the core.
            cortex_m::asm::wfi();
            continue;
        }
        next_frame = now + FRAME_MS;
        if redraw {
            let mut checkpoint = || {
                nudge_cue.poll(lit, || {
                    display
                        .set_pixels(NUDGE_X, NUDGE_Y, NUDGE_X + 15, NUDGE_Y + 15, nudge_pixels())
                        .is_ok()
                })
            };
            let mut canvas = Canvas::new(framebuffer).with_checkpoint(&mut checkpoint);
            screens::draw(&mut canvas, &picture, now);
            drawn = Some(picture);
            drawn_at = now as u32;
        }
        if core::mem::take(&mut nudge_cue.wrote_tile) {
            tiles.invalidate_at(NUDGE_X, NUDGE_Y);
            if picture.motion != TouchMotion::Nudge {
                retry_transfer = true;
                continue;
            }
        }
        let pixels = &*framebuffer;
        retry_transfer = !tiles.changed(pixels, |block: Block| {
            nudge_cue.poll(lit, || {
                display
                    .set_pixels(NUDGE_X, NUDGE_Y, NUDGE_X + 15, NUDGE_Y + 15, nudge_pixels())
                    .is_ok()
            });
            if nudge_cue.wrote_tile && picture.motion != TouchMotion::Nudge {
                return false;
            }
            let rows = (block.y0..=block.y1).flat_map(|y| {
                let row = usize::from(y) * 240;
                &pixels[row + usize::from(block.x0)..=row + usize::from(block.x1)]
            });
            display
                .set_pixels(
                    block.x0,
                    block.y0,
                    block.x1,
                    block.y1,
                    rows.map(|&value| Rgb565::from(RawU16::new(value))),
                )
                .is_ok()
        });
        if core::mem::take(&mut nudge_cue.wrote_tile) {
            tiles.invalidate_at(NUDGE_X, NUDGE_Y);
            retry_transfer = true;
        }
        if !retry_transfer {
            link.report_screen(&picture, drawn_at, taps, now);
        }
        if !lit && !retry_transfer {
            let duty = config::BACKLIGHT_STEPS[usize::from(brightness - 1)];
            let _ = backlight
                .channel_b
                .set_duty_cycle_percent(backlight_duty(duty));
            lit = true;
            current_brightness = brightness;
        }
    }
}
