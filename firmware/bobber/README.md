# Solmarin Bobber firmware

Bobber uses a Waveshare RP2040-Zero, a 240×240 GC9A01 display, a TTP223 touch sensor and a passive
buzzer. The firmware connects to Solmarin over USB CDC. It owns the AI and clock faces, Agents,
the focus timer, Music, and Computer load. Solmarin supplies current readings and saved choices
and reports actions it can confirm.

## Wiring

| Part | RP2040-Zero connection |
| --- | --- |
| GC9A01 SCL, SDA | GP2, GP3 (SPI0 at 31.25 MHz) |
| GC9A01 DC, CS, RST, optional BLK | GP4, GP5, GP6, GP7 |
| GC9A01 power, ground | 3V3, GND |
| TTP223 OUT | GP14, momentary active high |
| TTP223 power, ground | 3V3, GND |
| Passive buzzer `+` | GP26 and GP28 through one 220 Ω resistor each |
| Passive buzzer `−` | GP27 and GP29 through one 220 Ω resistor each |

GP15 supports the bench's single-resistor buzzer wiring. With the four-resistor wiring, leave GP15
unconnected. The display's color order, inversion and reset sequence follow the bench build.
The five brightness steps dim the RGB565 pixels on the way to the panel. GP7 keeps the backlight fully on after the first frame. The app's preview stays at full brightness.

## Build and preview

From the repository root, run `node firmware/bobber/uf2.mjs` to build the release firmware and write
`firmware/bobber/target/bobber.uf2`. The command also prints flash and static RAM use. It never opens a port
or flashes a board. To capture the renderer's example screens on a Windows PC, run these commands.

```powershell
Set-Location firmware/bobber
cargo run --locked -j 3 --target x86_64-pc-windows-msvc --example screens -- target/screens
```

The same host target runs the firmware's unit tests with `cargo test --locked -j 3 --target
x86_64-pc-windows-msvc`. The repository's `solmarin-e2e-host-sim` tests exercise the real serial
protocol and native desktop session with fake AI readings and focus outcomes.

Firmware 0.1.2 adds optional media feedback at wire minor 9 (`USAGE_MEDIA_V1`). The Windows app
sends one peak level at most every 50 ms while Music is visible and playing. The board raises
the bars promptly and eases them back toward rest between samples. Older peers keep the existing
screen reports, playback control and other displays, with resting bars.

Firmware 0.1.3 adds OpenCode token readings at wire minor 10 (`USAGE_TOKENS_V1`).
Firmware 0.1.4 adds the OpenCode unavailable-limits state at wire minor 11 (`USAGE_LIMIT_STATUS_V1`).
When the app has tokens and no quota reading, the usage display shows **No limit** and today's
token count. Firmware 0.1.2 receives an unknown usage reading for that account and still shows its
agent activity.

Firmware 0.1.5 carries the Solmarin names: Asa on the screen in front of the sea, and "Solmarin
Bobber" as the USB name. The bytes on the wire are unchanged.

Firmware 0.1.6 shows the account closest to running out until a double tap picks one. A pick stays
when the numbers or the order of the list change, and ends when the link starts again or the account
is gone. At wire minor 12 (`USAGE_STEP_V1`) it also sends the step Asa is shown in, to an app that
asks for it; an older app gets the screen report it had before.

## Board test checklist

1. Hold BOOT while connecting the Bobber board. Copy the Bobber UF2 to `RPI-RP2`. After reboot, check
   that the waiting screen is legible and the app identifies the device as Solmarin Bobber.
2. With no AI accounts, check the prompt for the app's AI accounts page. With accounts, compare the
   weekly value, five-hour ring, expired readings, account names and agent status to the app.
3. Press and check that the current picture nudges. Lift and check that a single tap moves after
   a quarter second. A double tap acts on the current display a quarter second after the second
   lift, and a triple tap makes Bobber laugh and changes nothing else. While a laugh or a message
   covers the display, a tap only closes it and a double tap does nothing. Hold on Needs you and
   let the agent finish before the second is over: nothing else must happen.
   Check each AI usage face, all three clocks, and the selected display order.
4. Check each tune and alert. On Needs you, tap and verify the focus result, or hold and verify the
   reminder after ten minutes if the same request still needs attention. Double tap Agents with an
   agent waiting. The app never accepts an agent's request for you.
5. Quit Solmarin, reopen it, suspend and wake the PC, and interrupt USB data without cutting power if
   your setup allows. Confirm that Bobber clears live numbers and time and reconnects on its own.
6. For the next update, use the CDC 1200-baud touch with DTR low to re-enter `RPI-RP2`, then apply
   only the Bobber image. Check that a regular connection and disconnect do not enter BOOT mode.
7. Start focus, close and reopen Solmarin without losing USB power, and check that the timer carries
   on. Verify the quiet completion chime and the happy face. Confirm that Needs you can interrupt
   a running timer and other alerts leave it visible. Hold on Focus while running and while paused.
   Check for “Timer reset” and 25:00, then repeat with Solmarin closed.
8. Compare Music and Computer load with the PC, including stopped media and a long title. Verify
   that play and pause feedback follows the player. On Windows, try quiet and loud playback and
   switch the default sound output. Check that the bars rest after pausing. Verify the configured
   Hold action on another screen and test a return from lock with a real agent update.
9. Try the five brightness steps on a still screen, including a panel without BLK. Check the
   lowest step in daylight and in the dark. Reconnect while a request is waiting and verify
   that the saved brightness and volume apply before its alert. Powering up with Solmarin closed
   uses firmware defaults until the app reconnects.
10. View an early weekly or 5-hour forecast. Check for “Too early to tell” and its timing hint.
11. Ask Claude Code to use its question tool and try approving a plan. In Codex 0.180.0 or newer,
    use the question tool in Plan mode. Each question should cause one Needs you alert that clears
    after the tool finishes. Try both with the agent's usual permission settings.
