# Solmarin enclosure (prototype v3, "big keycap")

A 110 × 70 mm wedge case (32.7 mm thick at the far edge, 20.7 mm at the near edge, so the face tilts
about 10° towards you). It follows the blueprints in [`docs/assets/`](../../docs/assets/) and is
10 mm wider than drawn: at 100 mm, the Ø48 knob overlaps the left button.

The look is a big keycap, matching the keycap mascot on screen:

- **Shell:** the walls lean in 6° towards the face, and a 45° bevel frames it. The sides are
  clean: no latch windows or screws.
- **Visor:** a black panel, 1 mm proud of the face, carries the display window and the three
  button openings. Its edge follows the knob at an even gap.
- **Knob:** Ø48 × 10.5 mm. The encoder hangs deep in the case (see below), so a knob this low
  still covers its whole shaft and nothing needs cutting. Fine ribs round the edge give grip, with a line
  marker on top. Inside it is hollow: a hub round the shaft (round bore, then D-shaped over the
  shaft's flat), tied to the skirt by four ribs.
- **Plinth:** dark and set back under the shell, so the light shell seems to float above the desk.
  Its sides slope out at 45° to the back plate's edge, so the plate prints with no overhang.
- **Underside:** the 5 mm wordmark (no fine print: it prints on the bed), and four printed
  TPU rubber dots, one in each corner. Each dot (Ø6) is centred on the screw there (so it hides
  it), sits fully inside the plinth's rounded corner and presses a plug into the screw
  counterbore, so the plinth needs no recess.
- **Colours:** light matte shell; black visor, knob and plinth; accent-colour caps.

Inside is a **printed PCB** (`Carrier`): a plate with the outline, mounting holes and part positions
a real PCB would have. Components sit on it and are hand-wired point to point; the back is
flat. Once the prototype works, `export/pcb-outline.dxf` becomes the Edge.Cuts layer in KiCad.

Four M2 × 12 self-tapping screws hold it together, so it stays shut when dropped. Each one goes
up from under the plinth through a back-plate column and the printed PCB into a post on the
faceplate, and clamps all three together. The four posts sit symmetrically near the corners
(left and right mirror each other); they are slim (Ø4.2) so the front-right one clears the right
cap's flange. A spigot on each post runs right through the printed PCB and 1.5 mm on into a
socket in the back-plate column, so the PCB is held over its whole thickness. The four
hooks on the back plate (45° ramps both ways) stay: they line the plate up and hold it while you
screw.

How each part is held (on the printed PCB, except the HW-040), even with the case open:

| Part | Held by |
|---|---|
| HW-040 | It sits behind the printed PCB on the back plate: two pillars with pegs through its two holes (2.8 mm in 3.2 mm) stop it sliding or turning, and four corner brackets (a 1.2 mm ledge under each board corner and a 1 mm high wall, 0.3 mm clear of the board) stop it tipping when the knob is pressed. The resistors and solder joints in the middle of its back stay clear. Copper-trace version: its five header pins stand straight up (no bend) through pads on the printed PCB. Its square EC11 body stops 0.3 mm behind the printed PCB; only the round M7 bushing goes through, in a round Ø7.6 hole that also centres it. Sitting this deep (board front 20.2 mm behind the face) lets the long shaft end low, so the knob stays short. |
| Display | Four standoffs whose pegs go through its four corner holes. |
| SuperMini | With copper traces: stands on the front on its soldered header strips, pins through X cuts in the copper on the back (see Copper-tape traces). Hand-wired version: soldered pin headers: the two black header strips drop into two slots in the printed PCB, so the board lies flat on the back. The long pins point to the face; a 1 mm pocket in the faceplate gives their tips room. When closed, a pad on the back plate presses up under the USB connector. The board end sits up against a hidden pocket in the far wall, which leaves 0.8 mm of wall round the receptacle, so the port outside is just a small pill-shaped hole (9.6 × 4 mm) and a cable still plugs in fully. |
| 12×12 switches | Legs through the plate, bent over on the back before soldering. Each cap clicks onto the switch like a bought round 12×12 cap. The stem is a 3.8 mm square head on a narrower neck; four 2 mm wide fingers hang from the cap top round the head, and a lip on each snaps in under it (45° lead-in below the lip). A stop post on the cap top rests on the head, so the cap is held both ways without play and a press goes straight into the switch. |

The display pegs are 0.2 mm smaller than the holes (press fit), the HW-040 pegs (on the back plate) 0.4 mm smaller
(2.8 mm in its 3.2 mm holes). All stick out 1 mm past the module board.
To lock a part for good, touch each peg tip with the soldering iron so it melts into a small head
(heat-staking). To remove the part later, cut the head off. The faceplate has relief pockets over
the display pegs, so a staked head still fits.

## Files

| File | What |
|---|---|
| `build_case.py` | The whole model. Every dimension is a parameter at the top. |
| `solmarin-case.FCStd` | Generated FreeCAD document (printed parts plus blue stand-ins for the bought parts). |
| `export/*.stl` | Printed parts, already in print orientation (binary STL). |
| `export/pcb-outline.dxf` | PCB outline, mounting holes and pin holes, in mm (the real-PCB version: SuperMini pin holes, not the printed slots). |

To rebuild after changing a parameter, run it headless from the repo root:

```bash
/Applications/FreeCAD.app/Contents/Resources/bin/freecadcmd hardware/enclosure-v1/build_case.py
```

or in FreeCAD's Python console (or through the FreeCAD MCP):

```python
p = "<repo>/hardware/enclosure-v1/build_case.py"
exec(open(p).read(), {"__file__": p, "__name__": "__main__"})
```

It prints an interference report (`interference: none` is the goal), regenerates the document
and rewrites `export/`.

## Parts to print

FDM, 0.4 mm nozzle, 0.2 mm layers, 3 walls, 20 % infill. None of the parts needs supports.

Checked for FDM in each part's print orientation:

- **Overhangs:** nothing is steeper than 45° except short bridges (at most 2.3 mm: the visor-peg
  holes and the top of the USB hole) and the caps' 0.3 mm snap lips. The face bevel is a true 45°
  once the wall lean is added, the cap flanges slope 45° (the caps print top down), the plinth's
  sides are 45° to the bed, and the knob's grip grooves run out of the skirt edge.
- **Thin features:** nothing thinner than 0.7 mm (about two nozzle widths). On the printed PCB's
  copper side every gap along a trace is 0.95 mm wide (the cut lines between neighbouring pins
  0.74 mm) with straight walls, so the layer over it is only a short bridge (the widest gap is
  1.7 mm, a short one between two switches), and plastic left between two gaps is at least 1 mm. Small text is gone from the bed sides; the wordmark is engraved.
- **Fits:** FDM prints holes 0.1-0.2 mm small, so the fits allow for it: spigot 3.4 in 3.9, visor
  peg 1.8 in 2.3, knob bore 6.25 on the 6 mm shaft, cap 13.4 in a 14 mm opening.
- **Small parts:** the caps' snap
  fingers are 0.8 mm: if one cracks, print the caps in PETG.

| Part | Material | Orientation (already applied in the STL) |
|---|---|---|
| `Shell` | matte light PLA (white or warm grey) | face down |
| `Visor` | black PLA; a smooth PEI sheet gives it a glossy face | top down |
| `BackPlate` (with the plinth) | black **PETG** (the hooks crack in PLA) | desk side down |
| `Carrier` (printed PCB) | any PLA (hidden) | back down, pegs and standoffs up |
| `Knob` | black PLA | top down |
| `CapLeft` / `CapMiddle` / `CapRight` | accent-colour PLA (PETG if the fingers crack) | top down |
| `RubberDots` (all four in one file) | **TPU** (95A), black | flat, plugs up |

Every part is printed in a single colour; the two-tone look comes from printing the parts in
different filaments, so no filament change mid-print is needed.

## Bought parts

| Part | Notes |
|---|---|
| ESP32-C3 SuperMini | Behind the printed PCB, components facing the back plate, pin headers soldered with the plastic strips on the non-component side. Wires solder to the long pins. |
| ST7789 1.3" 240×240, 7-pin | On four standoffs with pegs, glass in a 0.6 mm pocket behind the window, header pins through the slot. |
| HW-040 rotary encoder | Hangs behind the printed PCB (see above). Its right-angle header points towards the middle of the case. The nut is not used (the bushing ends inside the face). |
| 3 × 12×12 mm push switch, 7.3 mm tall | Legs go through the printed PCB. |
| Thin wire (26–30 AWG) | Point to point on the back. |
| 4 × M2 × 12 self-tapping screws, pan head up to Ø4 | From under the plinth into the face posts. |
| 2 × M2 × 12 self-tapping screws, pan head up to Ø4 | Copper-trace version: HW-040 onto the printed PCB (hand-wired version: 2 × M2 × 8 into the back plate). |

## Assembly

1. Press the display onto its four pegs on the printed PCB, header through the slot. Press the
   HW-040 onto its two pegs on the back plate, between its corner brackets, encoder pointing up.
   Optionally heat-stake the six peg tips.
2. Put the three switches through their holes and bend the legs over on the back.
3. Drop the SuperMini's header strips into the two slots on the back, components facing out and
   USB-C towards the open end.
4. Wire point to point (table below); the HW-040's wires run from the back plate to the printed
   PCB, so leave them a little slack.
5. Drop the three caps into the face openings from inside the shell, flange first.
6. Lower the printed PCB over the four spigots and press it down onto the posts: each switch head
   clicks into its cap. The spigots stick out past the back and locate the back plate's columns.
7. Press the back plate straight in, the encoder through the hole in the printed PCB and its
   shaft through the face hole, until all four hooks click. Then drive the four screws in
   from under the plinth until snug (do not overtighten in PLA). Press the four TPU dots on,
   one plug into each screw hole.
8. Press the visor's three pegs into the face. A drop of CA glue or thin double-sided tape keeps
   it there.
9. Push the knob onto the D-shaft.

To open: pull the four dots off the screws, take the screws out, grip the plinth in the shadow
gap and pull. Copper-trace version: RST is a Ø1 needle hole in the visor, above the SuperMini
(a needle or SIM pin reaches the button through a guide tube). Hand-wired version: RST and BOOT
are pinholes in the plinth, labelled; a paperclip reaches the
SuperMini's buttons.

Labels are small (5 mm wordmark, 1.4–2 mm otherwise). Each sits in a recessed rounded box,
0.4 mm deep, with its letters left standing inside, so the text shows up out of the recess. A
0.15 mm stroke (`TEXT_STROKE`) keeps the small raised letters printable. The printed PCB's back
carries the pin and button names next to their holes.

## Copper-tape traces (`COPPER_TRACES = True`)

Instead of hand wiring, the back of the printed PCB carries copper-tape traces, like a one-sided
PCB: parts on the front, copper on the back. Each trace and pad is flush with the back, with a gap
0.95 mm wide and 0.6 mm deep along both sides, so taping is: lay the tape flat, cut along the gaps, peel off the
rest. Every trace and pad has square corners and runs along x or y, so every cut is a straight
knife line. Traces are 1.8 mm wide, as wide as the pin pads (no step where a trace leaves its pad), so
traces leaving neighbouring pins side by side are 0.74 mm apart, like the pins; elsewhere they
keep a 0.95 mm gap. Every trace stays inside the board with its full gap; the SuperMini's last
pins (IO5, 5V) sit on a tab whose edge runs straight across both rows, flush with their pads, so
no thin strip of plastic is left past them to overhang. Between the SuperMini rows the two outer
lanes run one gap from the rows' pads, so the gap lines along both rows stay straight, also past
the unused pins. Wherever two gaps would leave less than 1 mm of plastic between them
(or to a hole or the edge), that strip becomes gap too, and so does any island of plastic under
6 mm² between the gaps; gaps thinner than 0.35 mm are filled in. The clean-up runs on a 0.05 mm
grid of the back and every change is a rectangle snapped onto the traces' edges, so all corners
stay square, and only plastic touching a gap changes. So nothing small or thin prints.
The gaps are on the bed side with straight (90°) walls, so the blade has a square edge to follow;
the layer over each gap bridges it, so every gap is kept narrow (0.95 mm, the widest 1.7 mm; a
switch's facing GND and signal pads grow towards each other to one gap). The plastic round the post
holes stays whole. In the 2.54 mm
pin rows (SuperMini, display, encoder) each used pin has a 3.0 × 1.8 mm square pad with a 0.74 mm
cut line to its neighbours (about 0.3 mm of plastic is left round each hole there). The unused
SuperMini pins (5V, IO20, IO21) get a plain pad with no trace, so every pin row looks the same.
A switch leg with no trace (both left legs of the left switch, the upper-left leg of the middle
one, the upper-right leg of the right one; each is joined inside the switch to a leg that has
copper) gets no copper and no outline, and the plastic round its hole stays whole. The switch
legs have 2.8 mm square pads.

The SuperMini stands on the front on its own soldered header strips (components towards the face,
USB-C at the far edge), and its pins come through to the copper. Seen from its component side
with USB-C at the top, its power row (5V, GND, 3V3, IO4 to IO0) is on the right and its IO row
(IO5 to IO10, IO20, IO21) on the left; it faces the face, so seen from the face too the power
row is on the display side and the IO row on the knob side. The pin map is chosen for that (see
Wiring):

- Display: IO4 to IO0 leave the power row side by side and step down onto SCL, SDA, RES, DC and
  BLK in order. 3V3 and GND leave it just above them, run on east and step down onto VCC and GND.
- Encoder: four lanes run down between the rows (the only traces there) and into its pins from
  the east: CLK, DT and SW from the IO row (IO7, IO6, IO5), and 3V3 from the power row (the 3V3
  pin feeds the display one way and the encoder the other).
- GND runs on from the display's GND pin down the right edge to the right switch; on the way a
  branch runs west under the display onto the encoder's GND pin, below the four lanes. From
  switch to switch it runs through each switch's lower pin pair (joined inside the switch).
- B1, B2 and B3 (IO9, IO8, IO10) go west round the outside of the knob, B2 outermost. B1 and B2
  run on along the bottom edge and rise into their switches between the lower legs (the switch's
  own pin pairs bridge over them). B3 turns east above the switches, under the GND run, and drops
  onto the right switch's upper-left leg (joined inside to the upper-right one, which is boxed in
  by GND and the snap-hook cut-out).

No crossovers, so no Kapton tape is needed. (`copper_layout()` still takes crossover patches: one
added later shows amber in the model as `Dummy_Kapton`.)

The back plate holds the HW-040 on two pillars with pegs through its holes, and its four corners
sit in small brackets. Its five header pins are not bent: they stand straight up from the header
row (straighten the factory right-angle pins with pliers, or fit a straight 5-pin header) and go
0.5 mm into five holes in the printed PCB. When the case is opened the back plate lifts off and
the encoder stays on its pins.

No solder: every pin meets its copper through four petals of the tape itself. Cut an X in the
tape over each pin hole; a pin pushed through folds the petals along it and touches them. Check
each pin to its trace with a meter; a joint that keeps dropping out can take a drop of conductive
glue or a quick touch of solder.

1. Print the printed PCB in **PETG** (PLA softens under the iron).
2. Lay copper tape flat over the back and rub it down so the gaps show through.
3. Run a fresh blade along every gap (the gap guides it) and peel the copper off everything that is
   not a trace or pad, including along the cut lines between neighbouring pins. The pin and switch
   leg holes go right through: cut an X in the tape over each one with the blade tip. (`PIN_SKIN`
   > 0 prints them blind instead.)
4. Fit the display, the three switches and the SuperMini from the front, pressing each pin
   straight through its X so the petals fold along it. The switch legs with no pad (two on the
   left switch, one on each of the others): clip them short so they cannot touch a trace.
5. Check each pin to its trace with a meter.
6. Set the EC11 bushing into its round hole and push the HW-040's straight pin tips up through
   their X's (its board 8 mm off the printed PCB). The back plate's pegs then
   locate it when the case closes.
7. To solder instead: bend the switch legs over onto their pads, solder
   every pin on the back with low-temperature solder (Sn42Bi58, about 140 °C) and quick touches.

The SuperMini faces the face, so RST is reached through a Ø1 needle hole in the visor with a guide
tube down to the button (`RST_HOLE_D`; RST/BOOT positions are NOMINAL, `SM_BTN_*`). Set
`COPPER_TRACES = False` for the hand-wired version (SuperMini behind the printed PCB, header
strips in slots, RST/BOOT pinholes in the plinth).

## Wiring

Pins of the copper-trace version (the hand-wired version uses the current [`profile.rs`](../../firmware/esp32-c3/src/profile.rs)).

| SuperMini | Net | Goes to |
|---|---|---|
| IO4 | SCL | display SCL (hand-wired: IO6) |
| IO3 | SDA | display SDA (hand-wired: IO7) |
| IO2 | RES | display RES (hand-wired: IO3) |
| IO1 | DC | display DC (hand-wired: IO2) |
| IO0 | BLK | display BLK, backlight (hand-wired: IO8) |
| 3V3 | 3V3 | display VCC, encoder + (**never 5 V**) |
| GND | GND | display GND, encoder GND, one lower leg of each switch (the lower pair is joined inside) |
| IO7 | CLK | encoder CLK (hand-wired: IO4) |
| IO6 | DT | encoder DT (hand-wired: IO5) |
| IO5 | SW | encoder SW (hand-wired: IO10) |
| IO9 / IO8 / IO10 | B1 / B2 / B3 | left / middle / right switch, an upper leg: upper-right on the left and middle switch, upper-left on the right one (hand-wired: IO0 / IO1 / IO20) |
| IO20, IO21, 5V | none | IO20 / IO21 stay free for the serial port |

Firmware for this map: display `SCL = 4, SDA = 3, RST = 2, DC = 1, BL = 0`; `ROTARY = { clk: 7,
dt: 6, sw: 5 }`; `CONTEXT_BUTTONS = [9, 8, 10]` (this replaces the pin map first planned in issue
#67). Strapping pins: GPIO2 must not be low at reset; it drives the display's RES input, which
only listens (high impedance), so it floats as on a bare board and is not pulled low. GPIO9 is
the BOOT pin: holding B1 while pressing reset starts the download mode, which is harmless.
Validation row 5.1 still applies: check that the SuperMini has no 32.768 kHz crystal on
GPIO0/GPIO1 (now the display's DC and BLK).

## Dimensions to verify (NOMINAL in `build_case.py`)

The HW-040 shaft and holes, the display holes, the display glass and the SuperMini header were
measured on the real parts from photos next to a ruler (about ±0.3–0.5 mm). The rest is scaled from a dimensioned drawing and product photos
(about ±0.5 mm) or comes from KiCad footprints and seller listings. Ranked by risk:

1. **Display module** (`DISP_*`):
   - 4 corner holes, Ø2, centres 2.5 mm in from both edges (measured).
   - Board 39.22 × 27.78 mm, 3.0 mm thick with the glass.
   - Glass 28.0 × 26.3 mm including the FPC ledge, centre 0.8 mm from the board centre towards the
     header (measured). The visible area is centred 1.85 mm from the board centre towards the
     header, and the window is centred on it (measured: v1 showed the blue ledge at the window's
     left edge).
   - Header row 2.2 mm in from its end, header on the right as mounted (`DISP_HEADER_SIDE`), its
     centre 0.1 mm towards the far edge from the board centre (`DISP_HDR_V`, measured).
2. **HW-040** (`HW040_*`, in the module's own frame, origin at the board centre):
   - Board 26 × 18.5 × 1.3 mm.
   - Shaft at (−2.3, +1.8) (measured).
   - M3 holes, Ø3.2, at (−8.55, −6.9) and (+8.55, −6.9) (measured).
   - Header row at x = +10.25 (`HW040_HDR_X`, measured: 0.1 mm nearer the shaft than drawn).
   - Above the board front (measured from a side photo, scale checked on the 6 mm shaft): body
     top 7.7, bushing thread ends 16.2, shaft round to 22.1, then a 7.1 mm D-flat to the tip at
     29.2. The knob height follows the shaft tip (`EC11_SHAFT_H`), so the shaft is never cut.
3. **SuperMini**: BOOT/RST positions (`SM_BTN_*`), header pin order (`SM_COL_A/B`), USB-C size,
   and how far the receptacle sticks out past the board end (`SM_USB_OVERHANG`, 0.5 mm): that sets
   how close the receptacle comes to the port hole.
   Pin headers: plastic 2.5 mm, long pins 6 mm past it (measured).
4. **12 mm switch**: snap-fit stem, the 7.3 mm tall version (seller drawing).
   - Housing 11.7 × 11.7 × 3.6 mm with a round Ø6.4 platform up to 4.5 mm.
   - Stem: on the platform a 3.0 mm square neck only 1 mm tall, then the 3.8 × 3.8 mm square head
     (the grip), 1.7 mm tall, top at 7.2 mm. The cap's lips snap in under the head, into that
     1 mm neck. The switch top sits 3.0 mm under the face, so a square sleeve inside the cap
     reaches down to it and only the finger ends round the head flex.
   - The cap's lips reach 0.3 mm under the head (`CAP_SNAP`). Measure your head: if the cap
     falls off, raise `CAP_SNAP` a little (or lower `CAP_SNAP_CLR`); if it will not click on or a
     finger cracks, lower it.
   - Pins on a 12.5 × 5 mm grid (land pattern Ø1.5). Two extra Ø2 holes, 9 mm apart, clear the
     locating bosses some 12 × 12 switches have (Omron B3F); TS-G005 and TS13 show none, so the
     copper-trace version leaves them out.

A cheap check before the full print: print only the `Carrier` first (about 1 h), then press the
parts on. If a peg misses its hole, measure the hole position, change the parameter and rebuild.
