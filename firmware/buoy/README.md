# Kivori Buoy firmware

Buoy uses a Waveshare RP2040-Zero, a 240×240 GC9A01 display, a TTP223 touch sensor and a passive
buzzer. The firmware connects to the Kivori app over USB CDC. It draws Living sea B, All accounts,
Digital clock and Agents, and plays the four alert tunes. The app supplies current readings and
confirms actions it can observe.

## Wiring

| Part | RP2040-Zero connection |
| --- | --- |
| GC9A01 SCL, SDA | GP2, GP3 (SPI0 at 31.25 MHz) |
| GC9A01 DC, CS, RST, BLK | GP4, GP5, GP6, GP7 |
| GC9A01 power, ground | 3V3, GND |
| TTP223 OUT | GP14, momentary active high |
| TTP223 power, ground | 3V3, GND |
| Passive buzzer `+` | GP26 and GP28 through one 220 Ω resistor each |
| Passive buzzer `−` | GP27 and GP29 through one 220 Ω resistor each |

GP15 supports the bench's single-resistor buzzer wiring. With the four-resistor wiring, leave GP15
unconnected. The display's color order, inversion and reset sequence follow the bench build.

## Build and preview

From the repository root, run `node firmware/buoy/uf2.mjs` to build the release firmware and write
`.warren/buoy-uf2/buoy.uf2`. The command also prints flash and static RAM use. It never opens a port
or flashes a board. To capture the renderer's example screens on a Windows PC, run these commands.

```powershell
Set-Location firmware/buoy
cargo run --locked -j 3 --target x86_64-pc-windows-msvc --example screens -- ../../.warren/buoy-screens
```

The same host target runs the firmware's unit tests with `cargo test --locked -j 3 --target
x86_64-pc-windows-msvc`. The repository's `kivori-e2e-host-sim` tests exercise the real serial
protocol and native desktop session with fake AI readings and focus outcomes.

## Board test checklist

1. Hold BOOT while connecting the Buoy board. Copy the Buoy UF2 to `RPI-RP2`. After reboot, check
   that the waiting screen is legible and the app identifies the device as Kivori Buoy.
2. With no AI accounts, check the prompt for the app's AI accounts page. With accounts, compare the
   weekly value, five-hour ring, expired readings, account names and agent status to the app.
3. Tap through Living sea B, All accounts, Digital clock and Agents. Double tap Living sea B for
   the next account and Clock for the date. Triple tap for the laugh. Hold to enter Quiet mode,
   check that it stays quiet on an alert, then hold to wake it.
4. Check each tune and alert. On Needs you, tap and verify the focus result, or hold and verify the
   reminder after ten minutes if the same request still needs attention. Double tap Agents with an
   agent waiting. The app never accepts an agent's request for you.
5. Quit Kivori, reopen it, suspend and wake the PC, and interrupt USB data without cutting power if
   your setup allows. Confirm that Buoy clears live numbers and time and reconnects on its own.
6. For the next update, use the CDC 1200-baud touch with DTR low to re-enter `RPI-RP2`, then apply
   only the Buoy image. Check that a regular connection and disconnect do not enter BOOT mode.
