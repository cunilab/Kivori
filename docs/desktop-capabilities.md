# Desktop capability surfaces

This is the current main-window mapping. Capability names refer to the existing wire
contract in `solmarin-model`; they describe implemented messages, not inferred product traits.
The backend supplies current-session effective capabilities. Live UI additionally requires a
connected session with a known identity. Retained metadata never authorizes a live action.

## The window

Three pages: the device's own page (named after the connected product, or the last one that was;
"Solmarin" before any), **Macros** and **Settings**. All three stay available in every connection
state. The device page holds what Home, Controls, Display and Device used to:

- **The device, live.** Where the product declares a supported control layout and the window has
  WebGL2, the page draws it in 3D with its screen, and the knob, keys and screen are handles for
  their settings. Otherwise it shows the flat figure or the product's own artwork. The words around
  it say what each control does in the shown profile and are the keyboard way to reach the same
  panels. The picture is a simulation: IPC carries no input source, so it never claims to mirror the
  hand on the real device.
- **Selecting never runs an action.** A press in the picture opens the control's panel. **Try it**
  runs the saved action through `test_action` / `test_rotate`. Turning the knob in the picture calls
  `turn_volume`, which moves only a volume binding and refuses shortcuts and the profile picker.
- **One panel at a time** beside the device: a control, the screen, this computer, the device's
  details, updates, permissions, a profile or adding an app.
- **One message at a time** above the device, chosen by `features/desk/notice.ts`, most pressing
  first: a running or failed firmware update, the connection, recovered settings, a permission a
  binding needs, an app update, a firmware offer, a live microphone. Nothing else opens by itself.
- **Bobber's page** (ADR-0020) is a fourth page beside the device's, shown once it is opened from
  Settings. It needs no Solmarin device, and its screen is a preview drawn by the app: the round body
  is a stand-in, since Bobber has no enclosure yet. Opening the page is what starts the first search
  for accounts. While another page is open, its tab says when an agent needs the person. Hiding the
  page changes no account and no alert.
- **Profile in use.** Solmarin's own window keeps the profile of the app that was in front before it,
  so opening the settings does not change what the device does.

Settings saved on this computer stay editable while disconnected and across products. All control-id
bindings stay stored, including controls absent on the current device; those read **Not on this
device** once identity resolves. **Try it** keeps the existing action catalog, permission checks and
countdown and does not require a connected device.

Settings ends with **Developer tools**, off by default per computer: Activity, Versions and link
(diagnostics with protocol and state), Inside the device (internals), Social reactions and Device
Studio. Studio also requires its static frontend build gate and native build flag; its renderer,
playback and reaction previews work offline. Only the open tool mounts, so closing Internals or
switching the tools off stops its polling. When a focused control goes away, focus returns to the
page title.

**Copy a report** (in the device's details and in Settings) reads the safe base on demand, with the
developer tools on or off. With them on it may add only internals already observed by the active
instrumentation in the same connection generation. The optional envelope labels fresh (at most five
seconds old), stale or unavailable data; stale and unavailable entries carry no measurements. Report
age starts at native receipt, so cached IPC reads do not renew it. Session transitions, polling
failures and leaving instrumentation invalidate the frontend cache; late replies cannot restore it.
Copying never starts internals polling.

Catalog name/model and an optional artwork key are exposed on `DeviceInfoDto.presentation`, never
inside copied diagnostics. Shipping builds reject names/models/art keys over the IPC limit of 96
UTF-16 units. The device page and setup show those labels and only that product's bundled artwork for
a known current connected product/board. Missing/pending/unknown/disconnected identities never
borrow another product's picture; missing/failed artwork uses a neutral figure unless that product
declares a supported control layout. While the cable is out, the page keeps the last product's name
and layout (stored on this computer) with a dark screen.

Catalog `image` is empty or a lowercase kebab-case `.png` filename directly inside its product
directory. The build refuses symlinks, missing or malformed files, APNG, files over 512 KiB and
dimensions outside 1–1024 pixels per side. It fully decodes with a bounded build-only decoder and
checks the remaining chunks, then embeds a copy of the validated original bytes (including PNG
metadata). Cargo's recursive catalog watch covers artwork changes. `get_product_art` serves only
compiled keys as PNG data URLs: no runtime filesystem access/downloads, and no image bytes in status
updates or diagnostic copies. Lookups are cached in the frontend; product changes, disconnects and
image errors cannot retain the wrong image. Optional `control_layout = "rotary-three-button"`
declares the supported interactive geometry; absent layouts stay neutral or use catalog art. Layout
metadata is not capability authorization, and controls remain gated by the current session.

Setup uses the same effective control rules as the device page. Plug-in Continue requires a known
usable current session, including compatible legacy baseline sessions; a transport connection alone is
insufficient. Pending identity waits, unknown identity suggests updating the app, and identity-only
firmware says it needs attention. **Go on without it** and BOOT recovery remain available.

The last step, **Now try it**, is a suggestion, not a hardware test. It names rotary input, push-switch
and context buttons only when their effective capabilities are present. It has no completion ticks:
host volume changes and generic action results cannot identify physical controls or the session that
produced them. The step list stays stable through capability/session changes (only the host permission
filter applies). Attributed input verification would require separate backend/IPC work.

**Make it yours** keeps the starting view and Asa editable in every session state, with `Saved
only` whenever the current session lacks their features, including offline. Product switches change
guidance only and never write configuration. Launch-at-login consent is applied only on Finish; Skip
setup leaves it unchanged.

## Surface mapping

| Surface                                                     | Current rule                                                                                                                                                                                             |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| This computer: volume, microphones, media, load and last action | Host readings and host action outcomes; independent of device capabilities. Unknown readings retain their existing unavailable explanations.                                                             |
| Try it | Host action execution, available offline and before identity resolves. Normal action validation and protected-foreground rules still apply; device feedback uses effective session support.              |
| The device in the page and in setup | Catalog name/model only for a current connected identity with both product and board known. Only that product’s bundled artwork, otherwise a neutral figure; never infer hardware art from capabilities. |
| Setup Plug-in Continue                                      | Known current usable session, including legacy baseline; pending/unknown/identity-only cannot pass as ready. Skip stays available.                                                                       |
| Setup: Now try it | Non-blocking guidance using the same rotary/push-switch/context-button rules as the device page; no hardware verification or progress inferred from host status.                                                |
| Setup saved view/Asa                                      | Always editable; `Saved only` without the applicable current feature, including offline.                                                             |
| Screen panel: what it shows now | `deskStatusV1`.                                                                                                                                                                                          |
| Asa report (the drawn screen, Versions and link) | A current, resolved, usable session with an actual reported state. This is baseline protocol data, not proof of transient reaction support.                                                              |
| Turning the knob in the picture | A volume binding only (`turn_volume`), through the host; available offline like Try it. Holding it while turning only walks the profile list in the window. |
| Developer Social reactions                                  | Developer mode and `mascotInteraction`. Direct reaction controls are nowhere else.                                                                                                       |
| Screen panel: Show now | `deskStatusV1`, checked again by the backend. All five modes belong to this capability, including Asa and Media.                                                                                       |
| Saved default and secondary view                            | Always editable. Default view requires `deskStatusV1` to reach the device; secondary view requires physical input, push-switch and double-press support to be invoked.                                   |
| Saved brightness                                            | Always editable; sent through `AsaSettings` only with `idleLifeV1`.                                                                                                                                    |
| Saved Asa settings                                        | Always editable; used by device idle life (`idleLifeV1`) or desktop reactions (`mascotInteraction`).                                                                                                     |
| Rotary inputs                                               | `physicalInputV1`.                                                                                                                                                                                       |
| Push-switch press                                           | `physicalInputV1` and `buttonInputV1`.                                                                                                                                                                   |
| Knob Hold                                                   | `physicalInputV1` and `knobHoldV1`. Saved without it; the default is unbound. Release between 1 s and 2 s.                                                                                               |
| Hold + rotate                                               | `physicalInputV1` and `heldTurnModeV1`. Default is the on-device profile picker (`profilePickerV1` still carries the picker). The desktop does not offer `heldRotationV1`.                               |
| Push-switch double press                                    | Physical input, push-switch and `doublePressV1`. The action is the profile's Double press binding; the default switches the screen view.                                                                 |
| Context buttons                                             | `physicalInputV1` and `contextButtonsV1`.                                                                                                                                                                |
| Device Studio reaction preview                              | Host renderer always; request device playback only with `mascotInteraction`.                                                                                                                             |
| Device Studio Mirror                                        | Sendable state and a usable live session. Pending, unknown, disconnected and identity-only recovery sessions cannot change a later device's desired state.                                               |
| Developer Inside the device | Active Diagnostics tool with developer mode on, plus effective `deviceInternalsV1`; the existing visible-card polling and backend snapshot rules remain.                                                 |

Production desired-state changes retain the user's choice while offline or unresolved, then sync it
only to a usable session. Studio Mirror deliberately does not stage state for a later device.
Live display changes require current effective `deskStatusV1` and an idle flash workflow; an ordinary
flash requires a connected identity and its exact validated bundled image. Known identity-only
firmware can be flashed without authorizing ordinary display or mascot actions.

Queued live commands are checked against the session present when the device thread executes them;
they carry no originating connection generation. Activity request entries can precede refusal and
do not prove that a device applied an action. Binding requests to their originating session or
changing activity outcome semantics would require a separate implementation change.

`mediaInfoV1` adds now-playing title/artist messages. It is not a prerequisite for the Media view,
whose playback state is in `Status`. `mascotInteraction` enables transient actions and acknowledgments;
it is not a substitute for a screen or baseline-mascot capability. `heldRotationV1` is negotiated
independently and is never inferred from the firmware or protocol version.
Baseline `SetState` remains part of the current compatible protocol, including legacy firmware with
no advertised feature bits. This step does not invent a per-product baseline-state model.

The remaining message capabilities do not hide host readings or saved editors:

| Capability          | Surface or behavior                                                                                                                                          |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `presentationV1`    | The native rotary pipeline's transient device overlay; no separate desktop navigation item.                                                                  |
| `actionFeedbackV1`  | Device-side action outcome messages. The app still shows native host outcomes without it.                                                           |
| `controlLabelsV1`   | Labels sent to the device. Saved binding labels remain editable without it.                                                                                  |
| `hostTakeoversV1`   | Native sleep/update lifecycle messages; no feature page is hidden by this bit.                                                                               |
| `quietAckV1`        | Native trigger-feedback rendering policy; no extra desktop control.                                                                                          |
| `micStateV1`        | Device microphone indicator messages. Host microphone readings remain available independently.                                                               |
| `productIdentityV1` | Identity exchange and legacy fallback under ADR-0014; not an ordinary interactive feature.                                                                   |
| `buildInfoV1`       | The device reports its firmware source id (a hash of the committed firmware inputs) and an uncommitted-changes flag; shown in the device's details, never gates a feature. |

Known identity-only firmware shows an update message that leads to the existing guarded matching-image
workflow. Unknown identity shows app-update guidance and remains refused by
flashing. Pending identity shows waiting status. These states keep configuration and host monitoring.

## Evidence and scope

Frontend tests cover a test-only dial without screen/reactions/media messages, mixed capabilities,
identity pending/unknown/recovery, offline preview, binding retention and focus after switching
sessions. Native session tests cover control-specific input refusal and Mirror refusing to stage
state while pending or disconnected. Fake devices are injected in tests, never registered for shipping.

Catalog artwork delivery, capability-aware setup, product acceptance,
multi-image packaging and the identifier guard are implemented. The
[software closure audit](./validation.md#m28-software-closure-audit) maps the product-contract and
capability-UI criteria to their evidence. Hardware acceptance and PR review/merging remain separate.
Catalog metadata does not implement a new interaction model. See
[ADR-0017](./adr/0017-product-contract-and-capability-driven-desktop.md) and the
[M2.8 checklist](./roadmap.md#m28-desktop-organization-and-product-contract).

## macOS Accessibility

macOS lets an app press keys only with the Accessibility permission. Solmarin asks by itself exactly
once, and only while macOS reports it off. Already on means nothing is shown anywhere: no setup
step, no card, no prompt (AXIsProcessTrusted is read right before anything shows, and again when
the window regains focus, so anything showing disappears once it is granted).

- First run: setup has an Accessibility step, shown only while it is off. **Allow** shows the macOS
  prompt once and opens the Accessibility list; the step turns green and continues by itself once
  macOS says on. **Not now** moves on and is listed as still open on the last step.
- An install that finished setup before Solmarin asked (an update, or setup skipped): on start, if it
  is off and Solmarin never asked, one message above the device explains why (shortcuts need it; media
  and volume do not) with **Allow** and **Not now**. It waits while the connection needs attention.
- "Asked" is stored once (`onboarding.accessibilityAsked` in `config.json`) the moment the step or
  message shows, and by any button press that asks. After that nothing asks by itself again, whatever
  the person chose; "Reset all settings" keeps it.
- After that the just-in-time notices stay: the message returns once per run while a saved control
  presses keys, the control's word reads **Waiting for permission**, and This computer shows the ask
  when an action failed for lack of it. Settings has a permanent Accessibility row (macOS only).
- Each button press asks once; nothing prompts repeatedly. If macOS still reports it off after the
  user came back from System Settings, the notice offers "Reset and ask again", which runs
  `tccutil reset Accessibility` for Solmarin's own bundle identifier only, asks once and opens the
  settings pane.

| Action                                                         | Needs Accessibility on macOS          | Why                                                                                                                                                                                            |
| -------------------------------------------------------------- | ------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Play/pause, next, previous                                     | No                                    | Sent to the now-playing app through the bundled adapter (Apple's own `perl`). Only if the adapter is unavailable or fails does the media key event take over, and then it needs the permission |
| System volume, output mute, knob volume                        | No                                    | CoreAudio                                                                                                                                                                                      |
| Microphone mute, app mute                                      | No                                    | CoreAudio / session controls                                                                                                                                                                   |
| Launch an app                                                  | No                                    | Opens the app through the OS                                                                                                                                                                   |
| Keyboard shortcut (a button or the knob in a shortcut profile) | Yes                                   | A synthesized key event is the only way to type into another app                                                                                                                               |
| Knob Hold                                                      | When bound                            | Unbound by default. Needs `knobHoldV1`. The 1–2 s window ends when recovery starts at 2 s                                                                                                      |
| Hold + rotate                                                  | When it is shortcuts                  | Default is the profile picker on the device. Volume or shortcuts need `heldTurnModeV1`; the picker also needs `profilePickerV1`                                                                |
| Macro                                                          | Only if a step is a keyboard shortcut | Same                                                                                                                                                                                           |

The default bindings (push switch: play/pause and mute; buttons: previous, play/pause, next; knob:
volume) need none. The built-in Browser, Code, Zoom and Teams profiles use shortcuts, so they need it
while those apps are in front. The Diagnostics "Input permission" row reads Not needed while the
active profile presses no keys. Windows has no such permission and is unchanged.

## Host platform capabilities

| Host feature                | Windows                 | macOS                                         | Linux (Ubuntu)                                                                                                                                                                                        |
| --------------------------- | ----------------------- | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Master volume / output mute | Native audio, read-back | CoreAudio, read-back where writable           | libpulse, read-back (including PipeWire PulseAudio layer)                                                                                                                                             |
| Per-app volume / mute       | Native sessions         | Unavailable                                   | PulseAudio streams                                                                                                                                                                                    |
| Microphone mute             | All devices, read-back  | All devices, subject to writable mute support | All capture devices, read-back                                                                                                                                                                        |
| Media keys / now playing    | Native media            | Bundled media adapter                         | MPRIS on X11 and Wayland; with no player or unreachable bus, media-key fallback on X11 or via the authorized Solmarin GNOME extension (quiet, unverified acknowledgement)                               |
| Keyboard shortcuts          | Native input            | Accessibility required                        | X11; GNOME Wayland with Solmarin App Profiles extension v7+ (one logout after install/update and one remembered Shell approval for the installed executable); keyboard portal on other Wayland desktops |
| Automatic app profiles      | Foreground app          | Foreground app                                | X11 foreground app; GNOME Wayland works with the Solmarin GNOME extension (46–50)                                                                                                                       |
| CPU / RAM                   | Native                  | Native                                        | `/proc`                                                                                                                                                                                               |
| Sleep / wake / lock         | Native                  | Native                                        | systemd-logind D-Bus                                                                                                                                                                                  |
| App launch / login startup  | Native / Run entry      | Native                                        | XDG desktop entries / autostart                                                                                                                                                                       |
| Tray                        | Native                  | Native                                        | libayatana-appindicator; GNOME extension required                                                                                                                                                     |
| App updater                 | Signed NSIS             | Manual DMG replacement                        | Signed AppImage only; `.deb` updates unsupported in app (install a newer package from the website or a package manager if available)                                                                  |

Linux implementation and host tests do not close physical acceptance. See [linux.md](./linux.md)
for setup, the GNOME Wayland focus extension, XWayland limits, USB rules and pending hands-on checks.

GNOME Wayland shortcuts use a verified, approved executable and one authorized bus peer. Trust and saved consent are snapshotted at enable; disk edits cannot silently authorize input in the running session. Reinstall/update requires re-login, and first shortcut use opens a Shell dialog showing the full executable path if consent is needed. This protects against other apps silently pressing keys in this session, relies on home-folder files like any GNOME extension, and does not defend against malware already running as you. Focus subscriptions alone cannot inject. Only Ctrl/Alt/Super chords or explicit lone non-text keys are allowed; plain text, lone Return, modifier-only keys, Alt+F2, Ctrl+Alt+F1–F12/Delete/Backspace, Super+L and clipboard-paste chords (Ctrl+V, Ctrl+Shift+V, Super+V) are blocked, with a reason in the action picker. Protection validation fails closed; every chord carries a bounded Shell-clock deadline and focus generation. Failed releases suspend injection and reset/dispose the virtual keyboard. See [Linux setup and shortcut policy](linux.md) for the complete allowed-key list and recovery steps.
