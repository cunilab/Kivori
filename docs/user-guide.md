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
Kivori asks once if it is not on yet (in setup, or in one message above the picture the first time
you open an updated Kivori), and never when it is already on. Choose **Allow**, then switch Kivori
on in System Settings, Privacy & Security, Accessibility. If you choose **Not now**, it will not ask
again by itself unless one of your controls needs it, and **Settings** always shows whether macOS
allows it. Play/pause, next, previous, volume and mute never need it.

### Linux (Ubuntu / Debian)

Install the published `.deb` with `sudo apt install ./Kivori_*_amd64.deb`, then reconnect the
USB device. The package installs its USB access rule. For AppImage, make the download executable
and choose **Grant access** to install the USB rule; see [Linux setup](./linux.md). Signed AppImages support
in-app updates; `.deb` installs show updates as unsupported. Download and install a newer `.deb` from the website, or use your package manager if available. Volume, microphone mute and media work on
X11 and Wayland; keyboard shortcuts and automatic app profiles require X11. On Wayland use
General or pin a profile. GNOME needs the AppIndicator extension for the tray icon.

## First run and setup

Kivori walks you through a short setup. You can skip any step, and "Skip setup" is always at the top.

1. **Plug in.** Connect Kivori with a USB-C **data** cable. Kivori finds it by itself; there is no
   port to choose.
2. **Allow Accessibility (macOS only).** Shown only if it is not on yet. **Allow** opens System
   Settings; the step continues by itself once you switch Kivori on. **Not now** skips it.
3. **What will you use it for?** Pick what fits. Kivori puts the matching profiles on your device so
   you can switch with the knob. You can change this later.
4. **Make it yours.** Pick the starting view, how lively your buddy is, and whether Kivori starts at
   login.
5. **Now try it.** Three things to do on the device itself. This step does not verify the hardware;
   finish when you are ready.

You can repeat setup any time: **Settings**, **Run setup again**.

## The app window

The window has three pages. The first carries your device's name, for example **Pip**, and shows the
device itself; **Macros** and **Settings** are the other two. The top right says whether the device
is connected and opens its details: model, firmware, **Copy a report** and **Restore with BOOT**.

- **Turn the knob in the picture** (drag it, scroll on it, or use the arrow keys) and your volume
  changes for real, when the knob controls a volume. A knob that sends shortcuts only says which
  keys it would send.
- **Click a key, the knob or the screen** to change it. Selecting never runs an action; **Try it**
  does.
- **Hold the knob in the picture and turn it** to walk through your profiles, as on the device.
- The picture shows what the app can do. It does not follow your hand on the real device.
- One message at a time appears above the picture when something needs you, with the next step on it.
- Without a device everything is still editable. Your changes reach it when it connects.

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

The list on the left of the first page shows your profiles. Pick one to see and change its controls.
**Lock** keeps it in every app; **Unlock** returns to Auto. Agent profiles need locking by hand,
because Kivori cannot identify the agent inside a terminal window. **Add an app** gives an app its own
profile, and **Edit profile** holds its name, its apps, the reset and the delete. Review the starter
shortcuts for your app version and keymap before use.

To pick profiles with the knob, open **Edit profile** and switch on **Show on the knob** for the
profiles you want there (General, Browser, Code, Media, Zoom and Teams start pinned; the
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

The **Mic** action (the left button in Zoom and Teams, or any control you give it) mutes every microphone your computer has, not just one app's, and then checks each
one. The buddy covers its mouth and a slashed microphone shows in the corner only when every
microphone reads muted. If one stays live, Kivori says so and shows it as failed, and **This computer**
names the microphone. It is the computer's microphone, not Zoom's or Teams' own mute button, so
those apps can still show their own mute as off. A red microphone ("Live") shows when an app is
using an unmuted microphone, where your computer reports that; if it does not, nothing shows.

## Customising controls and macros

On the first page, pick a profile, then click a key or the knob. Its panel lists what you do with it
(press, hold, twice, turn) and the actions it can have as caps. Click a cap, or drag it onto the
device: it is saved at once, and **Undo** takes it back. **More actions** holds one app's volume or
mute, a shortcut, opening an app, the screen view and your macros. **Try it** runs the saved action.
Keyboard shortcuts, including those in macros, first show a 3-second countdown: click the app that
should get the keys, or choose **Cancel**. **Use built-in** puts the original action back. Changes
are saved on this computer for your user.

For keyboard shortcuts, choose **Record** and press the combination, then review it before
saving. **Escape** or **Cancel** leaves the previous value in place; you can also type
the shortcut manually. Recording is available for buttons, both knob directions and macro steps.
Some shortcuts are intercepted by the operating system or terminal and must be entered manually.

**Hold** on the knob is unbound until you give it an action. Hold for one second and release
before two seconds. At about two seconds recovery takes the knob and the Hold does not run.
Firmware that does not support knob Hold keeps the binding saved and does not run it.

**Hold + rotate** opens the profile picker by default: two detents while the knob is held, then
release to choose. You can bind it to volume or shortcuts instead, per profile. If no profile
keeps the picker, switch profiles in the app with **Lock**. A shortcut pair saved for this
gesture before it was the picker is dropped the next time those settings are opened. The panel
says when the connected firmware cannot use the binding; **Updates** has the newer firmware.

**Hold ring.** Hold a button, or the knob switch when its Hold does something, and a ring on the
device fills over one second; when it is full and bright, releasing runs the Hold. Release earlier
and it is an ordinary press. The ring appears only for controls whose Hold does something, so an
unbound Hold shows nothing. The restart hold (about 2 seconds on the knob switch) takes over from
the ring. A turn that opens the picker, or a held turn you bound to something else, takes the
press and shows no ring.

A **macro** runs up to 8 steps in order, with optional waits. It stops at the first step that fails
and does not undo earlier steps. Make macros on the **Macros** page, where they save by themselves,
then give one to a control under **More actions**.

## Display views and the buddy

The screen is home to your buddy, with the profile, clock and control labels around it. Click the
screen in the picture to switch what it shows now, and to choose the starting view, what pressing the
knob twice goes to, and the brightness. The views are Buddy, Clock, Volume, Media and System (CPU and
memory).

The buddy shows what your computer is really doing: it looks strained under heavy load, muted when
you are muted, and happy after a confirmed action. In the same panel you can switch its reactions on
or off and choose how lively it is (Calm, Cozy, Playful).

## What the results mean

The device shows a small badge after an action, and the app says the same in words:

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

When newer firmware is ready, a message says so on the first page. **Updates** (from the button at the
top right, or in Settings) shows the firmware inside the app and lets you start an update yourself. An
update is never installed without you asking.

1. Choose **Update now** in the message, or **Update** and then **Update now** in Updates.
2. Keep USB plugged in. The screen shows **Updating**. This takes a short while.
3. Kivori reconnects when it is done. A failed update says so.

## Recovery with the BOOT button

If an update failed or the device will not connect, use **Restore with BOOT**: click the
status at the top right, or use the message on the first page (setup offers it too). Connect only one Kivori, then follow the three steps in the app:

1. Unplug your Kivori from the computer.
2. Hold down the BOOT button, and keep holding it while you plug the USB cable back in.
3. Let go of the BOOT button, then choose **Restore now**.

BOOT is the pinhole in the base labelled BOOT; a paperclip reaches it.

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
  again** in Settings, then switch it on once more.
- **macOS will not open Kivori the first time.** See Open Anyway above.
- **Still stuck.** Try the BOOT button recovery above.
- **Asking for help.** Click the status at the top right, choose **Copy a report** and paste it into
  your message.
  It holds versions and status only: no port names, file paths or device IDs.

## Buoy and your AI accounts

Buoy is a separate round desk device that will show what is left of your Claude Code and Codex plans
and when an agent needs you. It is not available yet, but its page already works: open it under
**Buoy** in Settings. It then has its own place in the row on top, and **Hide** takes it out again.
Kivori does not touch any AI tool until you open this page. Buoy will work beside your other Kivori,
at the same time.

**The page.** Buoy sits in the middle with its screen live. Click it, or a word beside it, to see
each of its eight screens. Your accounts are on the left with what each has left; choose one, or
**Lowest first** to see what Buoy shows by itself. **Edit account** opens its limits, switches and
name, and **Show a sample alert** shows how Buoy will call you. When an agent starts to need you, the
page turns to it. On any other page, the Buoy tab says **Needs you**.

**Your accounts.** The first time you open the page, Kivori looks for Claude Code and Codex on this
computer and adds each account whose sign-in the official program confirms, as Claude, Codex, Claude
2 and so on. You can rename them. It looks in each tool's own folder, in the folder named by
`CLAUDE_CONFIG_DIR` or `CODEX_HOME` if Kivori was started with one, and in the account folders of the
Orca app. It never opens a sign-in file: it asks the official program. The question about alerts
comes when the search is done. An account you remove stays removed.

A folder Kivori could not check is listed under **folders left out**, also after you restart it, and
**Look again** tries it again. It also tries an account again that only could not be saved. A possible charge is
different: if a check may have cost money, and no sign-in was confirmed or the account could not be
saved, the page names the folder separately and **Look again** leaves it out. The search only repeats
when you ask.

**Add an account.** For any other folder, or one that was left out, choose **Add an account**, pick the tool, give it a short name and choose the folder. Two accounts of one tool need two
folders. Sign in with the tool's own steps, which the page shows; Kivori never sees or stores your
password. **Read now** reads the usage at once.

**Usage.** With **Read usage** on, Kivori reads each account every few minutes and after an agent
finishes. The screens show the percentage **left**: green above 20, amber at 20 or less, red at 5 or
less. Numbers that are old are marked, and a limit whose reset time has passed shows as out of date
until the next reading. **Use next** only suggests an account; Kivori never switches for you.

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

Kivori saves a copy of each file before it changes it. Your other hooks and your status line stay.
The lines only report that work started, finished or needs you: they cannot approve, deny or block
anything, and do nothing while Kivori is closed. Turning alerts off, or removing the account, takes
out Kivori's lines only. If Kivori cannot read a settings file, you can still remove the account, but
its lines then stay in that file. They still start Kivori's program, and Kivori ignores what they
report. Take them out by hand once you have repaired the file. If Kivori cannot finish writing a
settings file and cannot put the old one back, it shows where the copy is; copy that file over your
settings file if they are gone.

**What Kivori changes in Codex.** Codex runs a hook only once it is trusted, so Kivori has Codex
trust its lines for you. It asks the installed `codex app-server` which hooks it sees and verifies
that the settings file and hook groups still match the ones you approved. It asks Codex to trust
only its own enabled lines and checks the result. Codex records this in its own `config.toml`.

- Codex keeps the trust and off settings for existing hooks during an update. A Kivori line you
  switched off in Codex stays off, and the account says that some alerts will not arrive.
- If Codex cannot confirm trust, the account shows how to check it. Open Codex, type `/hooks` and
  trust the Kivori entries you want to run.
- While **Read usage** is on, each reading also checks that Codex still trusts the lines. With it
  off, Kivori checks only when you turn alerts on or update the lines, and after a restart it says
  that it has not checked. If checking trust takes too long, Kivori shows the usage numbers and
  leaves trust unknown.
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
  older versions, which would warn about it, and offers **Update lines** after you upgrade or
  downgrade.
- If Kivori is moved or reinstalled elsewhere, the page says the lines no longer match; choose
  **Update lines**.

**What Kivori cannot tell.**

- A question written as ordinary text looks like finished work.
- No tool reports that you approved something. "Needs you" stays until the approved tool has finished,
  which can take minutes.
- When one agent runs several tools at once, or Codex uses subagents, "needs you" can go away while
  another request still waits.
- Claude Code reports some prompts only as a general reminder, so "needs you" can stay until the turn
  ends. After an interrupted or failed turn, a request nobody answered goes after 30 minutes.
- Alerts come only from sessions that use an account's folder.
- A run without a window can end before "finished" arrives. It then just disappears.

**What goes online.** Looking for accounts and reading usage run the official Claude Code or Codex
program on your computer, and that program contacts its own company's service. Turn **Read usage**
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
account, the official Claude Code or Codex program contacting its own company's service. Your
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

Every built-in profile turns system volume. To opt in to browser tabs, Premiere frames, or agent history/navigation on the knob, click the knob, choose **Turn** and pick the suggested cap (**Tabs**, **Frames**, **History** or **Navigate**). Your saved rotate overrides and custom profiles keep their existing targets.
