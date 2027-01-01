# ADR-0021 · Buoy over the device link

- **Status** Proposed
- **Date** 2026-12-26
- **Related** [ADR-0002](./0002-one-wire-protocol-crate.md), [ADR-0014](./0014-versions-product-identity-and-product-catalog.md), [ADR-0017](./0017-product-contract-and-capability-driven-desktop.md), [ADR-0018](./0018-product-owned-virtual-device-processes.md), [ADR-0020](./0020-ai-usage-and-agent-alerts.md)

## Context

Buoy needs current AI usage, agent activity, alerts and local time from Kivori on the same PC. The
RP2040-Zero reports the same CDC USB IDs as Pip. A wrong connection must never enable product
actions or select another product's firmware.

## Decision

Register Buoy as product 2 on the existing RP2040-Zero board 2. USB IDs nominate a serial port.
The shared handshake establishes the per-connection nonce and negotiates capabilities. The device's
`Identity` identifies the product and board. Buoy declines a handshake without identity support,
which prevents it from appearing as legacy Pip. A host that supports identity but lacks the Buoy capability
sees the product identity and gets no Buoy feature traffic. The existing catalog-driven firmware
bundle and exact image match handle flashing. A bare BOOT drive needs explicit confirmation of the
product and board. The website's catalog generator honors the `public_catalog` flag.

Wire revision 0.6 appends tags 29–34 for Usage, Agents, Time, Alert, Action and Result. All six
require both negotiated `BUOY_LINK_V1` and a live identity for a catalog product that declares it.
Desktop can send up to 12 accounts, the first eight
prioritized agents plus the total, and the observed local date and time. Fields are bounded and
display strings and opaque handles are the only labels on the wire. Refreshes use the heartbeat's
silent path through the session on service changes and at least once a second. The app's native path
reads only in-memory AI service observations for Buoy. The firmware tracks expiry by data kind and
refuses old session data. Each side clears session-owned state during reconnect.

An outstanding Needs you alert has a renewable lease. A renewal can restore a hidden popup without
playing its tune again. Action IDs make retries idempotent. Later sets a ten-minute reminder on the
host, and the Agents display can still open that request by hand. Queued notices are checked against
the current service state before display.

The host observes window focus for up to 1.5 seconds off the device thread. When Kivori is visible
and still in the background it requests system attention. The same request stays pending and its
popup returns silently after the result. The appended `KivoriWaiting` result requires the optional
`BUOY_ATTENTION_V1` bit, so older Buoy builds keep decoding action results.

The desktop and Buoy firmware enable the protocol crate's `usage-display` Cargo feature.
That feature includes wire tags 29 through 41. Pip builds without it and rejects these tags
as unknown while keeping its session alive. Tags 0 through 28 have the same encoding in both
builds. Live desktop traffic still depends on negotiated capabilities and resolved identity.
No gesture answers an agent. Screens, immediate local gestures and sound belong to the firmware.

Wire revision 0.7 appends the display extension, gated by `BUOY_DISPLAYS_V1`. Tags 35–41 carry
settings, usage detail, media, load, welcome and controls. Kivori sends its stored settings before
alerts on every connection. Buoy retains the last applied settings while powered and runs its focus
timer from the board clock. The extension leaves tags 29–34 and Pip's capabilities intact.

Buoy sends a control request once and says "not confirmed" after three seconds without a result. The
app gives the request 2.3 seconds, counted from the last time it found the port empty before reading
it, so neither a late copy nor a late read can change anything after Buoy has given up.

Windows hook reports can include bounded process identities for finding an agent's host window.
The app validates the creation time and ownership of a candidate window before requesting focus.
This evidence identifies a window. Tab selection remains with the host program. The process and
window identities stay in native memory on the same PC.

Wire revision 0.8 appends tag 42 behind the optional `USAGE_SCREEN_V1` bit and the
`usage-display` Cargo feature. A report carries the selected face, the visible layer and its
renderer inputs, and a counter of settled physical taps. The counter starts at zero on each
connection. The device sends at most two reports a second after the panel accepts a frame and
leaves the link queue available for controls. The desktop uses the same renderer as the device
and clears the preview when its session changes or its last report is two seconds old.
Revision 0.7 peers keep their displays and settings. Pip builds continue to advertise revision 0.7.

## Consequences

The catalog and shared crates are Pip build inputs, so Pip's next image and build ID change. Old
and new Pip builds keep the same effective capabilities. Keep the release guard and choose the Pip
version in the release workflow. Build ID differences remain diagnostic information.

The fixed sizes fit the existing framing and RP2040 memory budget. A host-side runner exercises
the real firmware model, desktop session and time and action projections over a byte stream. An
interactive simulator and multi-device session scheduling can build on these boundaries.

## Alternatives considered

- A different VID:PID would help identify candidate ports, but prospective USB IDs are outside the
  project. The wire identity already identifies these shared boards.
- Sending pixels or an entire AI snapshot would require larger frames and send data the board
  cannot use. Product-owned drawing and bounded fields keep the link's scope small.
