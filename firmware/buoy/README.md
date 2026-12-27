# Kivori Buoy firmware

Buoy uses a Waveshare RP2040-Zero, a 240×240 GC9A01 display, a TTP223 touch sensor and a passive
buzzer. The firmware connects to Kivori over USB CDC. It owns the AI and clock faces, Agents,
the focus timer, Music, and Computer load. Kivori supplies current readings and saved choices
and reports actions it can confirm.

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
`firmware/buoy/target/buoy.uf2`. The command also prints flash and static RAM use. It never opens a port
or flashes a board. To capture the renderer's example screens on a Windows PC, run these commands.

```powershell
Set-Location firmware/buoy
cargo run --locked -j 3 --target x86_64-pc-windows-msvc --example screens -- target/screens
```

The same host target runs the firmware's unit tests with `cargo test --locked -j 3 --target
x86_64-pc-windows-msvc`. The repository's `kivori-e2e-host-sim` tests exercise the real serial
protocol and native desktop session with fake AI readings and focus outcomes.

## Board test checklist

1. Hold BOOT while connecting the Buoy board. Copy the Buoy UF2 to `RPI-RP2`. After reboot, check
   that the waiting screen is legible and the app identifies the device as Kivori Buoy.
2. With no AI accounts, check the prompt for the app's AI accounts page. With accounts, compare the
   weekly value, five-hour ring, expired readings, account names and agent status to the app.
3. Press and check that the current picture nudges. Lift and check that a single tap moves after
   a quarter second. A double tap acts on the current display a quarter second after the second
   lift, and a triple tap makes Buoy laugh and changes nothing else. While a laugh or a message
   covers the display, a tap only closes it and a double tap does nothing. Hold on Needs you and
   let the agent finish before the second is over: nothing else must happen.
   Check each AI usage face, all three clocks, and the selected display order.
4. Check each tune and alert. On Needs you, tap and verify the focus result, or hold and verify the
   reminder after ten minutes if the same request still needs attention. Double tap Agents with an
   agent waiting. The app never accepts an agent's request for you.
5. Quit Kivori, reopen it, suspend and wake the PC, and interrupt USB data without cutting power if
   your setup allows. Confirm that Buoy clears live numbers and time and reconnects on its own.
6. For the next update, use the CDC 1200-baud touch with DTR low to re-enter `RPI-RP2`, then apply
   only the Buoy image. Check that a regular connection and disconnect do not enter BOOT mode.
7. Start focus, close and reopen Kivori without losing USB power, and check that the timer carries
   on. Verify the quiet completion chime and the happy face. Confirm that Needs you can interrupt
   a running timer and other alerts leave it visible.
8. Compare Music and Computer load with the PC, including stopped media and a long title. Verify
   the configured Hold action and test a return from lock with a real agent update.
9. Try the five brightness steps and sound off. Reconnect while a request is waiting and verify
   that the saved brightness and volume apply before its alert. Powering up with Kivori closed
   uses firmware defaults until the app reconnects.
