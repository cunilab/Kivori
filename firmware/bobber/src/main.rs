//! Pins, clocks, the screen transfer and a 1 ms tick that reads
//! the touch sensor and works the buzzer, so neither waits for the picture.
#![no_std]
#![no_main]

#[cfg(feature = "frame-timing")]
mod demo;
#[cfg(feature = "frame-timing")]
mod frame_timing;
mod panel;
mod sender;
mod usb;

use core::cell::RefCell;
use core::mem::MaybeUninit;
use critical_section::Mutex;
use embedded_graphics_core::pixelcolor::{raw::RawU16, Rgb565};
use embedded_hal::digital::{InputPin, OutputPin};
use embedded_hal::pwm::SetDutyCycle;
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
use rp2040_hal::multicore::{Multicore, Stack};
use rp2040_hal::pac::{self, interrupt};
use rp2040_hal::pwm::{FreeRunning, Pwm5, Pwm6, Pwm7, Slice, SliceId, Slices};
use rp2040_hal::timer::{Alarm, Alarm0};
use rp2040_hal::{Clock as _, Sio, Spi, Timer, Watchdog};
use sha2::{Digest, Sha256};
use solmarin_bobber::app::{App, Picture, TouchMotion};
use solmarin_bobber::brightness::Brightness;
use solmarin_bobber::canvas::{Canvas, PIXELS};
use solmarin_bobber::config::{self, BoardPins};
use solmarin_bobber::link::Link;
use solmarin_bobber::melody::{drive, pwm_for, Buzz, BuzzerPin, PinDrive};
use solmarin_bobber::outbox::{Outbox, Pixels, Watch};
use solmarin_bobber::screens::{self, SeaMemory};
use solmarin_bobber::tiles::{Block, Tiles};
use solmarin_usage_renderer::sea_text::{SeaText, STORAGE_PIXELS};

/// The second-stage bootloader, for the RP2040-Zero's W25Q16 flash (as in firmware/capstan).
#[link_section = ".boot2"]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;

/// The RP2040-Zero's crystal.
const XOSC_HZ: u32 = 12_000_000;
/// How often the touch sensor is read and the buzzer updated.
const TICK: MicrosDurationU32 = MicrosDurationU32::from_ticks(1000);
/// Time between pictures of a moving screen.
const FRAME_MS: u64 = 33;
/// Link work between display chunks is paced to avoid polling the USB bus for each draw operation.
const LINK_SERVICE_MS: u64 = 2;
const SCREEN_SAMPLE_MS: u64 = 16;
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
fn nudge_pixels(tile: &mut Pixels) {
    for (at, pixel) in tile.iter_mut().enumerate() {
        let (x, offset) = ((at % 16) as i32, ((at / 16) as i32 - 7).abs());
        *pixel = if offset <= 5 && (x - (7 - offset)).abs() <= 1 {
            0x7d9f
        } else {
            0x0020
        };
    }
}

#[used]
static FW_VERSION: &[u8] =
    concat!("KIVORI-FW-VERSION:", env!("CARGO_PKG_VERSION"), "\0").as_bytes();
#[used]
static FW_IDENTITY: &[u8] = concat!(
    "KIVORI-FW-IDENTITY:p=",
    env!("SOLMARIN_PRODUCT_NUM"),
    ";b=",
    env!("SOLMARIN_BOARD_NUM"),
    ";v=",
    env!("CARGO_PKG_VERSION"),
    ";m=",
    env!("SOLMARIN_MIN_PROTOCOL"),
    "\0"
)
.as_bytes();

/// The whole picture, 115,200 bytes. Kept out of `.bss` so that start-up does not spend time
/// clearing it before the buzzer pin is made safe.
#[link_section = ".uninit.framebuffer"]
static mut FRAMEBUFFER: MaybeUninit<[u16; PIXELS]> = MaybeUninit::uninit();

/// Cached sea text on both backgrounds. No second full framebuffer is needed.
#[link_section = ".uninit.framebuffer"]
static mut SEA_TEXT_STORAGE: MaybeUninit<[u16; STORAGE_PIXELS]> = MaybeUninit::uninit();

/// Tiles on their way to the panel, and the second core's stack.
#[link_section = ".uninit.framebuffer"]
static mut OUTBOX: MaybeUninit<Outbox<{ sender::ROOM }>> = MaybeUninit::uninit();
static CORE1_STACK: Stack<1024> = Stack::new();

/// A panic silences the bridge immediately, then lets the watchdog reset the board.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    // SAFETY: all IRQs are masked, and core 1 only ever drives the screen. Force the pads to input regardless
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

fn service_link(link: &mut Link, now: u64, next_screen_sample: &mut u64, sea: SeaMemory) {
    // Parse outside the critical section and bound the input work before returning to drawing.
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
    if now >= *next_screen_sample {
        *next_screen_sample = now + SCREEN_SAMPLE_MS;
        if let Some((mut picture, taps)) =
            with_tick(|tick| (tick.app.picture(now), tick.app.settled_taps()))
        {
            picture.extras.sea_step = sea.step(&picture);
            link.report_screen(&picture, now as u32, taps, now);
        }
    }
    loop {
        let count = usb::write(link.outgoing());
        if count == 0 {
            break;
        }
        link.consume(count, now);
    }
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
    let mut sio = Sio::new(pac.SIO);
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
    let backlight_on = if config::BACKLIGHT_ON_HIGH {
        PinState::High
    } else {
        PinState::Low
    };
    let mut backlight = pins.blk.into_push_pull_output_in_state(!backlight_on);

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
    let mut display = Builder::new(GC9A01, panel::Panel::new(spi, cs, dc))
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

    // SAFETY: `main` runs once and this is the only reference ever made. All zeros is an empty box.
    let outbox = unsafe {
        let start = (&raw mut OUTBOX).cast::<Outbox<{ sender::ROOM }>>();
        start.write_bytes(0, 1);
        &mut *start
    };
    let (mut outbox, sending) = outbox.split();
    // From here the screen belongs to the second core, which sends while this one draws.
    let mut multicore = Multicore::new(&mut pac.PSM, &mut pac.PPB, &mut sio.fifo);
    multicore.cores()[1]
        .spawn(
            CORE1_STACK.take().expect("the stack is taken once"),
            move || {
                sender::run(
                    sending,
                    #[cfg(feature = "frame-timing")]
                    timer,
                    move |tile, dim| {
                        let (left, top) = (usize::from(tile.x), usize::from(tile.y));
                        let colors = tile.pixels.iter().enumerate().map(|(at, &value)| {
                            let value = dim.pixel(value, left + at % 16, top + at / 16);
                            Rgb565::from(RawU16::new(value))
                        });
                        // The bus cannot fail on this chip: its error has no value.
                        let Ok(()) =
                            display.set_pixels(tile.x, tile.y, tile.x + 15, tile.y + 15, colors);
                    },
                )
            },
        )
        .expect("the second core starts");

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
    // SAFETY: as for the framebuffer, main is the only owner of this display scratch storage.
    let sea_storage = unsafe {
        let start = (&raw mut SEA_TEXT_STORAGE).cast::<u16>();
        start.write_bytes(0, STORAGE_PIXELS);
        &mut *start.cast::<[u16; STORAGE_PIXELS]>()
    };
    let mut sea_text = SeaText::new();
    let mut tiles = Tiles::new();
    let mut drawn: Option<Picture> = None;
    let mut next_frame = 0;
    let mut next_screen_sample = 0;
    let mut lit = false;
    let mut dim = Brightness::new(5);
    let mut retry_transfer = false;
    let mut nudge_cue = NudgeCue::default();
    #[cfg(feature = "frame-timing")]
    let mut timing = frame_timing::FrameTiming::default();
    #[cfg(feature = "frame-timing")]
    let mut sent_us = 0_u32;
    let mut watch = Watch::default();
    loop {
        let now = now_ms(&timer);
        // A second core that stops sending restarts the board, as a first core that hangs does.
        if watch.alive(&outbox, now) {
            watchdog.feed();
        }
        // Drawing holds the display's memory, so the reports meanwhile read this copy of it.
        let sea = SeaMemory::of(&sea_text);
        service_link(&mut link, now, &mut next_screen_sample, sea);
        let mut next_link_service = now + LINK_SERVICE_MS;
        let mut service_between_chunks = || {
            let now = now_ms(&timer);
            if now >= next_link_service {
                service_link(&mut link, now, &mut next_screen_sample, sea);
                next_link_service = now + LINK_SERVICE_MS;
            }
        };
        let (picture, brightness) =
            with_tick(|tick| (tick.app.picture(now), tick.app.brightness()))
                .expect("touch tick is installed");
        #[cfg(feature = "frame-timing")]
        let picture = {
            // Nothing from the app is shown in this version.
            let _ = picture;
            demo::picture(now)
        };
        let brightness_changed = dim.step() != brightness;
        if brightness_changed {
            dim = Brightness::new(brightness);
            tiles.invalidate_all();
        }
        let redraw = drawn != Some(picture)
            || (screens::is_moving(&picture, &sea_text) && now >= next_frame);
        if !(redraw || brightness_changed || (retry_transfer && now >= next_frame)) {
            // The next tick wakes the core.
            cortex_m::asm::wfi();
            continue;
        }
        next_frame = now + FRAME_MS;
        #[cfg(feature = "frame-timing")]
        let draw_started = timer.get_counter().ticks();
        #[cfg(feature = "frame-timing")]
        let mut costs = frame_timing::Costs::default();
        if redraw {
            let mut checkpoint = || {
                service_between_chunks();
                nudge_cue.poll(lit, || {
                    let put = outbox.put(NUDGE_X, NUDGE_Y, dim.step(), nudge_pixels);
                    cortex_m::asm::sev();
                    put
                })
            };
            #[cfg(feature = "frame-timing")]
            let mut marker = {
                let mut since = draw_started;
                let parts = &mut costs.parts;
                move |part| {
                    let now = timer.get_counter().ticks();
                    parts[part as usize] += now - since;
                    since = now;
                }
            };
            let canvas = Canvas::new(framebuffer).with_checkpoint(&mut checkpoint);
            #[cfg(feature = "frame-timing")]
            let canvas = canvas.with_marker(&mut marker);
            let mut canvas = canvas;
            // The framebuffer is drawn nowhere else, so it still holds the last picture.
            screens::draw_next(&mut canvas, &picture, now, &mut sea_text, sea_storage);
            drawn = Some(picture);
        }
        if core::mem::take(&mut nudge_cue.wrote_tile) {
            tiles.invalidate_at(NUDGE_X, NUDGE_Y);
            if picture.motion != TouchMotion::Nudge {
                retry_transfer = true;
                continue;
            }
        }
        let pixels = &*framebuffer;
        #[cfg(feature = "frame-timing")]
        let transfer_started = timer.get_counter().ticks();
        retry_transfer = !tiles.changed(pixels, |block: Block| {
            service_between_chunks();
            nudge_cue.poll(lit, || {
                let put = outbox.put(NUDGE_X, NUDGE_Y, dim.step(), nudge_pixels);
                cortex_m::asm::sev();
                put
            });
            if nudge_cue.wrote_tile && picture.motion != TouchMotion::Nudge {
                return false;
            }
            // A block is one row of tiles high.
            for x in (block.x0..=block.x1).step_by(16) {
                let copy = |tile: &mut Pixels| {
                    for (row, line) in tile.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                        let start = (usize::from(block.y0) + row) * 240 + usize::from(x);
                        line.copy_from_slice(&pixels[start..start + 16]);
                    }
                };
                // A full box empties in a few milliseconds. A second core that stopped is left to
                // the watchdog, which is not fed here.
                while !outbox.put(x, block.y0, dim.step(), copy) {
                    service_between_chunks();
                }
                cortex_m::asm::sev();
                #[cfg(feature = "frame-timing")]
                {
                    costs.tiles += 1;
                }
            }
            true
        });
        if core::mem::take(&mut nudge_cue.wrote_tile) {
            tiles.invalidate_at(NUDGE_X, NUDGE_Y);
            retry_transfer = true;
        }
        if !lit && !retry_transfer {
            // Light only what is on the panel.
            while !outbox.is_empty() {
                service_between_chunks();
            }
            let _ = backlight.set_state(backlight_on);
            lit = true;
        }
        #[cfg(feature = "frame-timing")]
        if redraw && !retry_transfer {
            use solmarin_bobber::app::{Layer, Screen};
            if matches!(
                picture.layer(),
                Layer::Display(Screen::LivingSea | Screen::SeaA)
            ) && screens::is_animated(&picture)
            {
                let transferred = timer.get_counter().ticks();
                costs.draw = transfer_started - draw_started;
                costs.transfer = transferred - transfer_started;
                // Of the pictures sent since the last one counted, which is this or the one before.
                let busy_us = sender::BUSY_US.load(core::sync::atomic::Ordering::Relaxed);
                costs.panel = u64::from(busy_us.wrapping_sub(sent_us));
                sent_us = busy_us;
                if let Some(samples) = timing.record(draw_started, transferred, costs) {
                    link.report_timing(&samples);
                }
            } else {
                timing = Default::default();
            }
        }
    }
}
