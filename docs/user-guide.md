# Kivori user guide

A short guide for beta customers. Kivori Pip (model KV-P1) is a desk buddy with a knob, three
buttons and a small screen. It controls your computer and shows what is going on. Windows, Apple Silicon macOS and Linux builds share the same controls; platform differences are called out.

## What's in the box

- Kivori Pip unit (knob, three buttons, screen) _(to be confirmed)_
- USB-C data cable _(to be confirmed)_
- Installer download link or USB stick _(to be confirmed)_
- Quick-start card _(to be confirmed)_

## Install

1. Run the Kivori installer. It installs for your user only and does not ask for administrator
   rights.
2. This beta installer is not signed yet, so Windows SmartScreen may show "Windows protected your
   PC". This is expected for an unsigned app. If you got the installer from us, choose **More
   info**, then **Run anyway**.
3. Finish the installer and open Kivori.

**macOS (Apple Silicon):** open the `.dmg`, drag Kivori to Applications, eject the disk image, then
open the installed app. Keep Kivori in Applications so
its Accessibility permission belongs to the installed copy. Install a newer `.dmg` manually to
update the app.

The first time you open it, macOS says it cannot verify the app (Kivori is not notarized yet).
This is expected. Close the message, open **System Settings**, go to **Privacy & Security**, scroll
down to the message about Kivori and choose **Open Anyway**, then confirm with your password or
Touch ID. You only do this once. Do not turn Gatekeeper off. Public distribution readiness is
tracked in [macOS support](./macos.md).

Most things work without any permission on a Mac. Only keyboard shortcuts need **Accessibility**.
Kivori asks once if it is not on yet (in setup, or in one card the first time you open an updated
Kivori), and never when it is already on. Choose **Allow**, then switch Kivori on in System
Settings, Privacy & Security, Accessibility. If you choose **Not now**, it will not ask again by
itself: the Controls page reminds you when you bind a shortcut, and Settings shows whether it is
**Allowed** and lets you allow it. Play/pause, next, previous, volume and mute never need it.

### Linux (Ubuntu / Debian)

Install the published `.deb` with `sudo apt install ./Kivori_*_amd64.deb`, then reconnect the
USB device. The package installs its USB access rule. For AppImage, make the download executable
and choose **Grant access** to install the USB rule; see [Linux setup](./linux.md). Signed AppImages support
in-app updates; `.deb` installs show updates as unsupported. Download and install a newer `.deb` from the website, or use your package manager if available. Volume, microphone mute and media work on
X11 and Wayland; keyboard shortcuts and automatic app profiles require X11. On Wayland use
General or pin a profile. GNOME needs the AppIndicator extension for the tray icon.

## First run and setup

Kivori walks you through a short setup. You can skip any step, and "Skip setup" is always at the top.

1. **Welcome.**
2. **Plug in.** Connect Kivori with a USB-C **data** cable. Kivori finds it by itself; there is no
   port to choose.
3. **Allow Accessibility (macOS only).** Shown only if it is not on yet. **Allow** opens System
   Settings; the step continues by itself once you switch Kivori on. **Not now** skips it.
4. **Try it.** Follow the guidance for your device's supported controls and check their assigned
   actions in Controls. This step does not automatically tick or verify the hardware; continue
   when you are ready.
5. **How will you use Kivori?** Pick what fits. Kivori puts the matching profiles on your device so
   you can switch with the knob. You can change this later in Controls.
6. **Make it yours.** Pick the starting screen, your buddy's personality, and whether Kivori starts
   at login.

You can repeat setup any time: Device page, **Run setup again**.

## The controls

| Control                                           | What it does by default                                                          |
| ------------------------------------------------- | -------------------------------------------------------------------------------- |
| Turn the knob                                     | Volume (faster turns take bigger steps)                                          |
| Press the knob                                    | System output mute / unmute (every profile)                                      |
| Hold the knob for one second, then release        | Nothing, until you bind a Hold. Release before two seconds; recovery starts then |
| Hold + turn the knob (two detents)                | Open profile picker; turn to choose, release to select (you can bind this)       |
| Double-press the knob                             | Switch screen view (the default; you can bind another action)                    |
| Left / middle / right button                      | Previous track / Play-Pause / Next track                                         |
| Hold the middle button for 1 second, then release | Mic mute on every capture device (the default; you can bind another action)      |
| Hold the knob for about 10 seconds                | Restarts Kivori, even if the app is closed                                       |

A short press means pressed and released within one second. Holding the knob past about 2
seconds starts recovery until the 10-second restart, and the screen shows its progress. Each button can be given a Hold action in the app; holding one for a long time never
restarts anything.

With double press enabled, a single knob press waits about a quarter second after release so
Kivori can distinguish it from a double press.

## Profiles

Kivori changes what the controls do to suit the app in front of you, for example media keys in a
player or Back / Reload / Forward in a browser. This is **Auto**, and the profile name shows at the top left of
the screen. The built-in profiles include General, Browser, Code, Media, Zoom and Teams. In Zoom and
Teams the left button mutes your microphones. Editable [starter profiles](./starter-profiles.md)
also cover CapCut, Photoshop, After Effects, Premiere Pro, Blender, Claude Code, Codex and OpenCode.

On Controls, choose **Lock to this profile** to pin the selected profile, or **Unlock (follow apps)**
to return to Auto. Agent profiles need manual selection because Kivori cannot identify the agent
inside a terminal window. Review the starter shortcuts for your app version and keymap before use.

To stay on one profile, **pin it to the device**: on Controls, switch on **Show on device** for the
profiles you want on the knob (General, Browser, Code, Media, Zoom and Teams start pinned; the
starter and your own profiles start unpinned; the device holds up to 10). Then hold the knob down
and turn it two detents: the screen shows the profile picker, with the profile name large and a row of marks for
Auto and each pinned profile. Turn to move the highlight, release to select. **Auto** follows the
app in front again. The picker says "Pinned" (or "Following your apps") only once Kivori reports it
now runs that profile; if Kivori does not answer it says "Not confirmed" and shows what is really
active. Middle-button hold mutes every microphone unless you bind it to something else; wait for its one-second ring to fill, then release. A dot
next to the name shows a profile is pinned. On a protected window (such as a Windows permission
prompt or the lock screen) shortcuts and app launches pause, while volume, media keys and mute keep
working.

## Muting your microphones

The **Mic mute** action (the left button in Zoom and Teams, or any control you give it on the
Controls page) mutes every microphone your computer has, not just one app's, and then checks each
one. The buddy covers its mouth and a slashed microphone shows in the corner only when every
microphone reads muted. If one stays live, Kivori says so and shows it as failed, and the Home page
names the microphone. It is the computer's microphone, not Zoom's or Teams' own mute button, so
those apps can still show their own mute as off. A red microphone ("Live") shows when an app is
using an unmuted microphone, where your computer reports that; if it does not, nothing shows.

## Customising controls and macros

Open the **Controls** page. Pick a profile, then **Edit** any control to choose a different action:
system or per-app volume, media, mute, a keyboard shortcut, launching an app, or a macro. **Test**
runs the selected action. Keyboard shortcuts, including those in macros, first show a 3-second
countdown: focus the receiving app, or choose **Cancel** before it runs. The test shows Processing
while it waits for its result. **Reset** puts the built-in action back. Changes are saved on this
computer for your Windows user.

Choose the knob or a button on the device illustration to see its gestures and bindings. The
Knob, Left, Middle and Right tabs make the same selection, including when no device is connected.
Selecting a control never runs its action; use **Test** when you want to try the saved binding.

For keyboard shortcuts, choose **Record** and press the combination, then review it before
saving. **Escape** or **Cancel** leaves the previous value in place; you can also type
the shortcut manually. Recording is available for buttons, both knob directions and macro steps.
Some shortcuts are intercepted by the operating system or terminal and must be entered manually.

**Hold** on the knob is unbound until you give it an action. Hold for one second and release
before two seconds. At about two seconds recovery takes the knob and the Hold does not run.
Firmware that does not support knob Hold keeps the binding saved and does not run it.

**Hold + rotate** opens the profile picker by default: two detents while the knob is held, then
release to choose. You can bind it to volume or shortcuts instead, per profile. If no profile
keeps the picker, switch profiles from the desktop with Lock. A shortcut pair saved for this
gesture before it was the picker is dropped the next time those settings are opened. The row says
when the connected firmware cannot use the binding; update the device from the Device page.

**Hold ring.** Hold a button, or the knob switch when its Hold does something, and a ring on the
device fills over one second; when it is full and bright, releasing runs the Hold. Release earlier
and it is an ordinary press. The ring appears only for controls whose Hold does something, so an
unbound Hold shows nothing. The restart hold (about 2 seconds on the knob switch) takes over from
the ring. A turn that opens the picker, or a held turn you bound to something else, takes the
press and shows no ring.

A **macro** runs up to 8 steps in order, with optional waits. It stops at the first step that fails
and does not undo earlier steps. Create macros on the Controls page, then bind one to a control.

## Display views and the buddy

The screen is home to your buddy, with the profile, clock and control labels around it. Under
**Display** you choose the starting view and what a double press switches to. The views are Buddy,
Clock, Volume, Media and System (CPU and memory).

The buddy shows what your computer is really doing: it looks strained under heavy load, muted when
you are muted, and happy after a confirmed action. Under Display you can switch its reactions on or
off and set its intensity (Low, Normal, High).

## What the badges mean

Feedback badges have these meanings:

| Badge       | Meaning                                                                                                                                |
| ----------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Green check | **Confirmed.** Kivori read the new state back from your computer.                                                                      |
| Blue arrow  | **Started.** The computer accepted it and started it (for example launching an app).                                                   |
| Amber "?"   | **Unverified.** Kivori cannot confirm the final effect.                                                                                |
| Red cross   | **Error.** Kivori could not complete the action. Earlier macro steps may already have run; check the computer's state before retrying. |

Keyboard shortcuts and media keys remain **Unverified** in Activity. On the device they use a
quiet press/label pulse instead of an amber badge; that pulse does not confirm the final effect.

## Sleep and lock

- When your computer goes to sleep, the buddy shows **Sleeping**, then Kivori lets go of the USB
  port. On wake it reconnects by itself. Nothing you turned or pressed before sleep runs afterwards.
- Locking the screen puts the buddy to sleep. Unlocking brings back what you had.
- If the Kivori app stops or crashes, the screen shows **Offline** within about 4 seconds.
- Kivori can start at login and sits in the tray. The window is optional: close it and Kivori
  keeps working. Use the tray icon to open it or quit.

## Updating firmware

On the **Device** page, Kivori shows the firmware on your device and the firmware inside the app, and
says when an update is available. An update is never installed without you asking.

1. Choose **Flash firmware**, then **Flash now**.
2. Keep USB plugged in. The screen shows **Updating**. This takes a short while.
3. Kivori reconnects when it is done. A failed update says so.

## Recovery with the BOOT button

If an update failed or the device will not connect, use **Restore with the BOOT button** on the
Device page (or in setup). Connect only one Kivori, then follow the three steps in the app:

1. Unplug your Kivori from the computer.
2. Hold down the BOOT button, and keep holding it while you plug the USB cable back in.
3. Let go of the BOOT button, then choose **Restore now**.

On the updated v8 Pip enclosure, use a blunt nonconductive probe through the **B** hole
in the bottom plate. The **R** hole is for RESET.

## Troubleshooting

- **Not connecting.** Wait a few seconds, then try another USB port, plugged straight into the
  computer rather than through a hub.
- **Charge-only cable.** Some USB-C cables only carry power. Use a data cable.
- **Another program has the port.** Close serial monitors and other apps that use USB serial devices.
- **Windows blocks Kivori or the flashing tool.** Record the exact warning and affected file using
  the [Windows checklist](./windows-validation.md#windows-security-warning). SmartScreen warnings
  and antivirus detections need different investigation; do not assume a detection is a false positive.
- **Shortcuts do nothing (macOS).** Allow Kivori under System Settings, Privacy & Security,
  Accessibility. If you switched it on and Kivori still says it is off, choose **Reset and ask
  again** in the notice on the Controls page (or in Settings, General), then switch it on once
  more.
- **macOS will not open Kivori the first time.** See Open Anyway above.
- **Still stuck.** Try the BOOT button recovery above.
- **Asking for help.** On the Device page choose **Copy diagnostics** and paste it into your message.
  It holds versions and status only: no port names, file paths or device IDs.

## AI accounts and the Buoy preview

The **AI accounts** page follows Claude Code, Codex, Antigravity CLI, OpenCode and GitHub Copilot CLI and shows what Buoy,
a separate round desk device, will show. Buoy itself is not available yet. Kivori does not touch any
AI tool until you open this page.

**Your accounts.** The first time you open the page, Kivori checks for the official programs and
their folders. For Claude Code and Codex, it asks the tool to confirm each sign-in. It also checks
`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `COPILOT_HOME` and known Orca account folders. Antigravity CLI and OpenCode each
have one account. OpenCode uses `OPENCODE_CONFIG_DIR` or its usual XDG folders when set. You can
rename the accounts, and an account you remove stays removed. The question about alerts comes at
the end of the search. Kivori never opens a sign-in file.

A folder Kivori could not check is named on the page, also after you restart it, and **Look again**
tries it again. It also tries an account again that only could not be saved. A possible charge is
different: if a check may have cost money, and no sign-in was confirmed or the account could not be
saved, the page names the folder separately and **Look again** leaves it out. The search only repeats
when you ask.

**Add by hand.** For any other folder, or one the page says it could not check, choose **Add by
hand**, pick the tool, give it a short name and choose its folder if offered. To follow another
Claude Code, Codex or Copilot CLI account, use its own folder. Sign in with the tool's own steps. Until you run `/login` in a new Copilot folder, Copilot uses another sign-in saved on this computer, for example the GitHub CLI's. Kivori never sees or stores your
password. The **Read usage again** button refreshes the usage when **Read usage** is on.

**Usage.** With **Read usage** on, Kivori reads each account every few minutes and after an agent
finishes. The screens show the percentage **left**: green above 20, amber at 20 or less, red at 5 or
less. Numbers that are old are marked, and a limit whose reset time has passed shows as out of date
until the next reading. **Use next** only suggests an account; Kivori never switches for you.

Antigravity CLI shows each model group's percentage left and reset time. The lowest percentage is
the main reading. OpenCode shows **No limit** when OpenCode confirms there is no plan limit.
If Kivori cannot read the limits, it shows **Limits unavailable now** and keeps the last reading.
Today's token count appears when available and refreshes for each local day.
The app lists cache reads and writes separately. OpenCode Go shows 5-hour, weekly and monthly
percentages, and OpenCode Console shows the percentage of the budget spent and its reset time.
GitHub Copilot CLI shows the percentage of the month's AI credits left and when they reset, and
chat messages too on a plan that limits them. A plan without a limit shows **No limit**.
If Copilot uses the GitHub CLI's sign-in on this computer instead of the folder's own sign-in,
the account says that and explains how to use another account: start Copilot for that account's folder
and type `/login`.

A reading normally costs nothing. Kivori checks that after every reading, and caps a Claude Code
reading at 0.01 USD, which is Claude Code's own estimate. A new account starts with **Read usage**
on.

When Kivori cannot tell whether a reading was free, it normally stops reading the account and says
so; turn **Read usage** off and on to try again. It does not stop, and tries again later, in two
cases: the tool printed nothing, or the run began normally and never gave a result. The 0.01 USD cap
is for each reading, not for all of them together. If a stop cannot be saved, for example on a full
disk, closing Kivori first allows one more reading. A reading that fails, for example without a
connection, leaves the last numbers with their time.

**Alerts.** For the accounts it found, the page asks once: **Tell me when an agent needs me or
finishes**. Alerts stay off until you choose **Turn on alerts** and confirm in the window that
opens. **Show details** names the settings file, the Kivori lines that would be written and where
its copy would go. If the file already has the lines, the window says so. Nothing is written before
you confirm. If one file fails, the page names it and continues with the other accounts. Each account
also has its own **Alerts** switch. The page shows whether alerts are on, whether a check or update
is needed, or whether the installed tool is too old. The last event only shows that one hook ran.

Kivori keeps a copy of each file it replaces. Your other hooks and your status line stay.
The lines only report that work started, finished or needs you: they cannot approve, deny or block
anything, and do nothing while Kivori is closed. Turning alerts off, or removing the account, takes
out Kivori's lines only. If Kivori cannot read a settings file, you can still remove the account, but
its lines then stay in that file. They still start Kivori's program, and Kivori ignores what they
report. Take them out by hand once you have repaired the file.

With alerts on, choose **Test alert** on an account to send a five-second **Needs you** alert to
Buoy. The app reports when Buoy confirms receipt. Quiet mode can hide and silence the alert, and
real alerts take priority. The test checks the connection from Kivori to Buoy. The **Buoy preview**
tab shows the sample screens.

Kivori adds a named entry for Antigravity CLI, a plugin file for OpenCode and a hooks file of its
own for GitHub Copilot CLI. **Show details** shows each kind. Turning alerts off removes only what
Kivori installed. If Kivori
moves, use **Update alerts** on the affected account.

If you already use Claude Code or Codex alerts, **AI
accounts** offers **Update alerts** so Buoy can also tell when an agent asks a question or waits for
plan approval. **Show details** opens the review with the file, the lines and the copy for each
account. Existing alerts keep working while you decide. Confirm once to update all listed accounts.
Codex needs version 0.180.0 or newer for alerts from `request_user_input` and
`request_user_input_async`. **Update alerts** also offers the new line when you already have
alerts for the blocking question tool. Restart open agent sessions after updating.

If the page warns about a replacement, it shows the settings file and the copy. If the file is
missing, put the copy back under the settings file name. If the file exists, keep both and compare
or combine them. The warning stays on the page until you close it.

**What Kivori changes in Codex.** Codex runs a hook only once it is trusted, so Kivori has Codex
trust its lines for you. It asks the installed `codex app-server` which hooks it sees and verifies
that the settings file and hook groups still match the ones you approved. It asks Codex to trust
only its own enabled lines and checks the result. Codex records this in its own `config.toml`.

- Codex keeps the trust and off settings for existing hooks during an update. A Kivori line you
  switched off in Codex stays off, and the account says that some alerts will not arrive.
- If Codex cannot confirm trust, open Codex, type `/hooks` and trust the Kivori entries you want to
  run. Use **Check trust again** in the account to retry, even with **Read usage** off.
- While **Read usage** is on, each reading also checks that Codex still trusts the lines. The page
  still shows the usage numbers if that check takes too long.
- After you turn alerts off, Codex still keeps its note that it trusted the lines. Without the lines
  the note does nothing.
- Codex remembers each hook's position. Kivori updates its lines in place. If a hook shares a group
  with a Kivori line and the group has a different matcher, Kivori leaves the file alone. It also
  leaves the file alone if removing a duplicate or no longer used Kivori line would move your hook.
- Turning alerts off can leave an empty group so later groups keep their positions. A later install
  can reuse it. If your hook follows Kivori's inside the same group, Kivori refuses to turn
  alerts off or remove the account. The Alerts switch stays as it was.
- When Kivori leaves a file alone for one of these reasons, it names the file. Move your hook to a
  new group at the end of the same event, with the same matcher if the old group had one, then try
  again. Codex treats a moved hook as new. You may need to trust it again, and a hook you had
  switched off can be on again. Check it in Codex with `/hooks`.

- Alerts need Claude Code 2.1.78 or newer. With an older one the page says so, failed turns are not
  reported, and it may warn about lines it does not know.
- Claude Code reports an interrupted turn only from version 2.1.335. Kivori leaves that line out for
  older versions. After you change tool versions or move Kivori, use the update button offered in
  **AI accounts** to review the lines for your current setup.

**What Kivori cannot tell.**

- A question written as ordinary text looks like finished work.
- No tool reports that you approved something. "Needs you" stays until the approved tool has finished,
  which can take minutes.
- An asynchronous Codex question stays on **Needs you** while Codex works and after the turn ends.
  Your next message in that session, an interrupt or closing the session clears it. Selecting an
  answer counts once Codex receives it as a message. A skipped question can stay on the screen for
  30 minutes after the last news from the session. An unanswered question also expires after
  30 minutes without news.
- Kivori can track several interactive questions separately when the tool identifies each call.
  General permission notices can clear while another request still waits.
- Claude Code reports some prompts only as a general reminder, so "needs you" can stay until the turn
  ends. After an interrupted or failed turn, a request nobody answered goes after 30 minutes.
- Alerts come only from sessions that use an account's folder.
- On Windows, **Working** and **Needs you** clear in the app and on Buoy within about 15 seconds
  when Kivori can confirm that the local Claude Code, Codex or Copilot CLI program closed. Kivori
  links a session to its program when you send a prompt or the agent asks you something. A session
  open in two windows clears once both programs have closed. A later event brings the session back.
  This does not cover a request from a sub-agent or agents left working in the background. Finished
  alerts keep their usual display time. Antigravity CLI, OpenCode, macOS, Linux, WSL, remote
  sessions and unverified process chains use the tool's events and the usual timeouts. So does a
  session once one of its reports came from a program Kivori could not tell.
- A run without a window can end before "finished" arrives. It then just disappears.
- Antigravity CLI shows questions, working turns and finishes. Permission waits are not shown.
  A session that stops reporting goes quiet after 60 minutes of Working or 12 hours of Needs you.
- OpenCode shows failed turns and keeps a permission or question wait until the corresponding
  reply, cancellation or session end clears it.
- Copilot CLI can leave **Needs you** or **Working** showing while the program is open after you
  refuse a request or stop a run. Without further updates or a confirmed exit, the timeouts are
  12 hours for **Needs you** and 60 minutes for **Working**.

**What goes online.** Looking for accounts and reading usage run the official Claude Code, Codex,
Antigravity CLI, OpenCode and GitHub Copilot CLI programs. Those programs may contact their own services. Turn **Read usage**
off to stop the readings. Kivori sends nothing online itself, and alerts never leave your computer.
Kivori stores the account names, folder paths and usage settings; it never stores your sign-in,
prompts or replies.

## Uninstall

If you turned alerts on, turn them off or remove the accounts first, so Kivori takes its lines out of
your AI tools' settings. Lines left behind do nothing once Kivori is gone.

Windows: Settings, Apps, Kivori, Uninstall. This also removes the start-with-Windows entry. Your
settings stay in your user data folder (`%LOCALAPPDATA%\id.cunilab.kivori`, plus
`%LOCALAPPDATA%\id.immer.kivori` if you used a version from before November 2026); delete them if you
want them gone. macOS: drag Kivori from Applications to the Bin. Linux: remove the Debian package with your
package manager, or delete the AppImage; configuration remains in your user data folder.

## Privacy

Kivori has no telemetry, no Kivori account and no cloud. The controls and the screen work without
the internet. What can go online: the app update check, and, if you turn on **Read usage** for an AI
account, the official AI program may contact its own service. Your
settings and the session activity list stay on your computer.

Knob Hold alone has no action and no hold ring. Existing knob-Hold bindings are ignored. Double press and the middle button's Hold keep their old behaviour unless you bind them to something else: view switching, and mic mute. Your pinned profile list stays available in the picker.

The core profiles use these button presses. Left and right holds start unbound in every built-in profile.

| Profile | Left press             | Middle press | Right press | Turn target   |
| ------- | ---------------------- | ------------ | ----------- | ------------- |
| General | Previous track         | Play / Pause | Next track  | System volume |
| Browser | Back                   | Reload       | Forward     | System volume |
| Code    | Terminal               | Run          | Git         | System volume |
| Media   | Previous track         | Play / Pause | Next track  | System volume |
| Zoom    | Mic mute (all devices) | Camera       | Leave       | System volume |
| Teams   | Mic mute (all devices) | Camera       | Leave       | System volume |

Media buttons use the system media backend (MPRIS on Linux); Browser and Code actions and Camera / Leave use application shortcuts. Microphone mute affects every capture device, so the call app's own mute icon may not change.

Every built-in profile turns system volume. To opt in to browser tabs, Premiere frames, or agent history/navigation on the knob, open **Controls → Rotate → Edit** and choose the suggested action, then **Save**. Your saved rotate overrides and custom profiles keep their existing targets.
