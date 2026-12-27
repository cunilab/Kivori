import type { DisplayMode, MediaStatus } from '@/lib/ipc/types';
import { FILLED, ICON_PATHS, type IconName } from './icons';
import { KEYS, type KeyId } from './parts';

// An illustration of the device's 240×240 screen, drawn for the figure in the app. It follows the
// firmware's layouts and colours, and shows only values this app has. It is never a copy of the
// device's pixels: that renderer is Device Studio's.

export interface Legend {
  label: string;
  icon: IconName;
}

/** What the device's screen shows as a whole. Anything but `on` covers the views. */
export type ScreenPower = 'on' | 'dark' | 'offline' | 'starting' | 'updating';

/** How an action ended, as the mark in the corner of the screen shows it. */
export type ResultMark = 'confirmed' | 'started' | 'unverified' | 'failed';

export interface ScreenFacts {
  power: ScreenPower;
  view: DisplayMode;
  volume: number | null;
  muted: boolean;
  micMuted: boolean;
  media: MediaStatus | null;
  title: string | null;
  artist: string | null;
  cpu: number | null;
  ram: number | null;
  /** The last minute of processor load, oldest first. */
  cpuHistory: readonly number[];
  /** The profile being shown; `null` leaves the corner empty, as General does. */
  profile: string | null;
  pinned: boolean;
  /** What turning the knob does. */
  turn: string;
  keys: Record<KeyId, Legend | null>;
  holds: Record<KeyId, Legend | null> & { knob: Legend | null };
}

export interface ScreenMoment {
  now: number;
  eyes: { x: number; y: number; blink: number };
  /** A view that shows for a moment over the chosen one, such as the volume while turning. */
  over: DisplayMode | null;
  picker: { names: readonly string[]; at: number } | null;
  /** How far a hold has come, 0 to 1, and on which control. */
  hold: { part: KeyId | 'knob'; progress: number } | null;
  pressed: boolean;
  happy: boolean;
  /** An action was just sent: the legends light up. */
  lit: boolean;
  mark: ResultMark | null;
  still: boolean;
}

export const SCREEN_FONT = 'Silkscreen, monospace';
const BACKGROUND = '#0c101c';
const TEXT = '#ffffff';
const DIM = '#8a94a8';
const FAINT = '#5c6680';
const TRACK = '#252e45';
const PLATE = '#171e30';
const MINT = '#7df2c4';
const SKY = '#4fc3f7';
const AMBER = '#f5a524';
const INK = '#10131a';

type Context = CanvasRenderingContext2D;

export function drawIcon(
  c: Context,
  name: IconName,
  x: number,
  y: number,
  size: number,
  color: string,
): void {
  c.save();
  c.translate(x - size / 2, y - size / 2);
  c.scale(size / 24, size / 24);
  c.fillStyle = c.strokeStyle = color;
  c.lineCap = c.lineJoin = 'round';
  const path = new Path2D(ICON_PATHS[name]);
  if (FILLED.has(name)) {
    c.fill(path);
    c.lineWidth = 1.4;
  } else {
    c.lineWidth = 2.1;
  }
  c.stroke(path);
  c.restore();
}

function text(
  c: Context,
  value: string,
  x: number,
  y: number,
  size: number,
  color: string,
  { align = 'center', bold = false }: { align?: CanvasTextAlign; bold?: boolean } = {},
): void {
  c.font = `${bold ? 700 : 400} ${size}px ${SCREEN_FONT}`;
  c.fillStyle = color;
  c.textAlign = align;
  c.textBaseline = 'middle';
  c.fillText(value.toUpperCase(), x, y);
}

/** Shortens `value` until it fits `width` at the given size. */
function fit(c: Context, value: string, width: number, size: number, bold = true): string {
  c.font = `${bold ? 700 : 400} ${size}px ${SCREEN_FONT}`;
  let shown = value.toUpperCase();
  if (c.measureText(shown).width <= width) return shown;
  while (shown.length > 1 && c.measureText(`${shown}.`).width > width) shown = shown.slice(0, -1);
  return `${shown}.`;
}

function disc(c: Context, x: number, y: number, radius: number, color: string): void {
  c.fillStyle = color;
  c.beginPath();
  c.arc(x, y, radius, 0, Math.PI * 2);
  c.fill();
}

function plate(
  c: Context,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
  color: string,
): void {
  c.fillStyle = color;
  c.beginPath();
  c.roundRect(x, y, w, h, r);
  c.fill();
}

function ring(
  c: Context,
  x: number,
  y: number,
  radius: number,
  width: number,
  color: string,
  from = 0,
  to = Math.PI * 2,
): void {
  c.lineWidth = width;
  c.lineCap = 'round';
  c.strokeStyle = color;
  c.beginPath();
  c.arc(x, y, radius, from, to);
  c.stroke();
}

function gauge(
  c: Context,
  x: number,
  y: number,
  radius: number,
  width: number,
  value: number | null,
): void {
  const from = Math.PI * 0.75;
  const sweep = Math.PI * 1.5;
  ring(c, x, y, radius, width, TRACK, from, from + sweep);
  if (value) ring(c, x, y, radius, width, SKY, from, from + sweep * (value / 100));
}

type Eyes = 'open' | 'happy' | 'asleep' | 'off';
type Mouth = 'none' | 'happy' | 'muted' | 'micMuted';

/** The keycap buddy (assets/mascot.svg), with a face that can look around. */
function buddy(
  c: Context,
  {
    eyes,
    mouth,
    lookX = 0,
    lookY = 0,
    pressed = 0,
    blink = 0,
  }: {
    eyes: Eyes;
    mouth: Mouth;
    lookX?: number;
    lookY?: number;
    pressed?: number;
    blink?: number;
  },
): void {
  plate(c, 44, 96, 152, 110, 14, '#35a87c');
  c.fillStyle = '#4fcf9f';
  c.fill(new Path2D('M56 158H184L190 194Q189 206 176 206H64Q51 206 50 194Z'));
  c.save();
  c.translate(0, pressed);
  c.fillStyle = '#35a87c';
  c.fill(new Path2D('M52 72C50 80 44 84 44 94V116H196V94C196 84 190 80 188 72Z'));
  plate(c, 52, 56, 136, 112, 16, MINT);
  c.lineCap = c.lineJoin = 'round';
  c.strokeStyle = 'rgba(16,19,26,.8)';
  c.lineWidth = 5;
  c.stroke(new Path2D('M67 71V89M79 71L69 80.5L79.5 89'));

  c.translate(lookX, lookY);
  c.fillStyle = c.strokeStyle = INK;
  for (const x of [104, 136]) {
    if (eyes === 'happy') {
      c.lineWidth = 7.5;
      c.stroke(new Path2D(`M${x - 11} 121Q${x} 102 ${x + 11} 121`));
    } else if (eyes === 'asleep') {
      plate(c, x - 11, 116, 22, 6.5, 3, INK);
    } else if (eyes === 'off') {
      c.globalAlpha = 0.55;
      disc(c, x, 116, 5, INK);
      c.globalAlpha = 1;
    } else {
      const height = 26 * (1 - blink * 0.86);
      plate(c, x - 7, 116 - height / 2, 14, height, Math.min(7, height / 2), INK);
    }
  }
  c.strokeStyle = c.fillStyle = INK;
  if (mouth === 'happy') {
    c.fill(new Path2D('M111 140Q120 154 129 140Z'));
  } else if (mouth === 'muted') {
    c.lineWidth = 3;
    c.stroke(new Path2D('M110 145H130M114 141V149M120 141V149M126 141V149'));
  } else if (mouth === 'micMuted') {
    plate(c, 109, 140, 22, 11, 5, '#35a87c');
    c.lineWidth = 2;
    c.stroke();
    c.stroke(new Path2D('M114 146H126'));
  }
  c.restore();
}

function clockTime(): string {
  const now = new Date();
  return `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
}

const percent = (value: number | null): string => (value === null ? '--' : String(value));

function volumeView(c: Context, facts: ScreenFacts): void {
  gauge(c, 120, 124, 88, 15, facts.muted ? 0 : facts.volume);
  if (facts.muted) text(c, 'Muted', 120, 120, 34, AMBER, { bold: true });
  else text(c, percent(facts.volume), 120, 120, 68, TEXT, { bold: true });
  text(c, 'Volume', 120, 170, 13, DIM);
}

function mediaView(c: Context, facts: ScreenFacts, moment: ScreenMoment): void {
  const playing = facts.media === 'playing';
  plate(c, 84, 34, 72, 72, 16, PLATE);
  if (playing) {
    drawIcon(c, 'play', 122, 70, 46, SKY);
  } else {
    c.fillStyle = SKY;
    c.fillRect(106, 54, 9, 32);
    c.fillRect(125, 54, 9, 32);
  }
  const state = { playing: 'Playing', paused: 'Paused', stopped: 'Stopped' } as const;
  text(c, facts.media ? state[facts.media] : 'No player', 120, 126, 12, SKY);
  if (facts.title) {
    const size = facts.title.length > 14 ? 14 : 18;
    text(c, fit(c, facts.title, 216, size), 120, 154, size, TEXT, { bold: true });
  }
  if (facts.artist) text(c, fit(c, facts.artist, 200, 12, false), 120, 178, 12, DIM);
  c.fillStyle = SKY;
  for (let i = 0; i < 9; i++) {
    const beat = moment.still ? 0.5 : Math.abs(Math.sin(moment.now / 260 + i * 1.7));
    const height = playing ? 6 + 16 * beat : 4;
    c.fillRect(74 + i * 11, 224 - height, 6, height);
  }
}

function clockView(c: Context): void {
  const seconds = new Date().getSeconds();
  c.lineWidth = 3;
  c.lineCap = 'round';
  for (let i = 0; i < 60; i++) {
    const angle = (i * Math.PI) / 30;
    const inner = i % 5 ? 104 : 99;
    c.strokeStyle = i <= seconds ? SKY : TRACK;
    c.beginPath();
    c.moveTo(120 + inner * Math.sin(angle), 120 - inner * Math.cos(angle));
    c.lineTo(120 + 111 * Math.sin(angle), 120 - 111 * Math.cos(angle));
    c.stroke();
  }
  text(c, clockTime(), 120, 118, 44, TEXT, { bold: true });
}

function systemView(c: Context, facts: ScreenFacts): void {
  for (const [name, value, x] of [
    ['CPU', facts.cpu, 66],
    ['RAM', facts.ram, 174],
  ] as const) {
    gauge(c, x, 88, 40, 9, value);
    text(c, percent(value), x, 86, 26, TEXT, { bold: true });
    text(c, name, x, 122, 12, DIM);
  }
  plate(c, 16, 146, 208, 78, 10, PLATE);
  text(c, 'CPU, last minute', 28, 162, 10, DIM, { align: 'left' });
  const history = facts.cpuHistory;
  if (history.length < 2) return;
  c.strokeStyle = SKY;
  c.lineWidth = 3;
  c.lineJoin = 'round';
  c.beginPath();
  history.forEach((value, i) => {
    const x = 212 - (history.length - 1 - i) * (184 / 59);
    const y = 214 - value * 0.38;
    if (i === 0) c.moveTo(x, y);
    else c.lineTo(x, y);
  });
  c.stroke();
}

function buddyView(c: Context, facts: ScreenFacts, moment: ScreenMoment): void {
  const happy = moment.happy;
  buddy(c, {
    eyes: happy ? 'happy' : 'open',
    mouth: happy ? 'happy' : facts.micMuted ? 'micMuted' : facts.muted ? 'muted' : 'none',
    lookX: moment.eyes.x * 9,
    lookY: moment.eyes.y * 6,
    pressed: moment.pressed ? 7 : happy ? 3 : 0,
    blink: moment.eyes.blink,
  });
  text(c, clockTime(), 120, 14, 15, DIM);
  if (!moment.mark) {
    if (facts.pinned) disc(c, 10, 14, 4, SKY);
    if (facts.profile) {
      const name = fit(c, facts.profile, 78, 12);
      text(c, name, facts.pinned ? 19 : 8, 14, 12, MINT, { align: 'left', bold: true });
    }
  }
  let x = 222;
  if (facts.micMuted) {
    drawIcon(c, 'mic', x, 15, 22, TEXT);
    x -= 26;
  }
  if (facts.muted) drawIcon(c, 'mute', x, 15, 22, TEXT);
  if (facts.turn) text(c, fit(c, facts.turn, 200, 12, false), 120, 38, 12, DIM);
  KEYS.forEach((id, i) => {
    const legend = facts.keys[id];
    if (!legend) return;
    text(c, fit(c, legend.label, 76, 12), 40 + i * 80, 221, 12, TEXT, { bold: true });
    c.fillStyle = moment.lit ? TEXT : FAINT;
    c.fillRect(32 + i * 80, 233, 16, 3);
  });
}

function holdRing(c: Context, facts: ScreenFacts, hold: NonNullable<ScreenMoment['hold']>): void {
  c.fillStyle = 'rgba(12,16,28,.82)';
  c.fillRect(0, 0, 240, 240);
  const full = hold.progress >= 1;
  const top = -Math.PI / 2;
  ring(c, 120, 112, 70, 14, TRACK);
  ring(c, 120, 112, 70, 14, full ? MINT : TEXT, top, top + hold.progress * Math.PI * 2);
  const legend = facts.holds[hold.part];
  if (legend) drawIcon(c, legend.icon, 120, 106, 54, full ? MINT : TEXT);
  text(c, full ? 'Let go' : (legend?.label ?? 'Not set'), 120, 214, 15, TEXT, { bold: true });
}

function profilePicker(c: Context, { names, at }: NonNullable<ScreenMoment['picker']>): void {
  const name = names[at] ?? '';
  text(c, 'Pick a profile', 120, 40, 13, DIM);
  text(c, fit(c, name, 224, name.length > 8 ? 24 : 34), 120, 112, name.length > 8 ? 24 : 34, TEXT, {
    bold: true,
  });
  text(c, 'Let go to choose', 120, 152, 11, FAINT);
  names.forEach((_, i) => {
    c.fillStyle = i === at ? MINT : TRACK;
    c.fillRect(120 + (i - names.length / 2) * 18 + 3, 196, 12, i === at ? 12 : 6);
  });
}

/** The mark in the corner. A check only when the computer confirmed the result. */
function resultMark(c: Context, mark: ResultMark): void {
  disc(c, 30, 28, 22, BACKGROUND);
  c.lineCap = c.lineJoin = 'round';
  if (mark === 'unverified') {
    ring(c, 30, 28, 16.5, 3, AMBER);
    text(c, '?', 31, 28, 22, AMBER, { bold: true });
    return;
  }
  disc(c, 30, 28, 18, { confirmed: '#2ea043', started: '#2f81f7', failed: '#e5484d' }[mark]);
  c.lineWidth = 4;
  c.strokeStyle = c.fillStyle = TEXT;
  if (mark === 'started') c.fill(new Path2D('M25 19V37L40 28Z'));
  else
    c.stroke(new Path2D(mark === 'confirmed' ? 'M22 29L27 34L38 22' : 'M23 21L37 35M37 21L23 35'));
}

function updating(c: Context, now: number, still: boolean): void {
  const turn = still ? 0 : now / 900;
  ring(c, 120, 96, 56, 10, TRACK);
  ring(c, 120, 96, 56, 10, MINT, turn, turn + Math.PI * 0.6);
  drawIcon(c, 'loop', 120, 96, 54, TEXT);
  text(c, 'Updating', 120, 184, 18, TEXT, { bold: true });
  text(c, 'Keep it plugged in', 120, 208, 11, DIM);
}

/** Draws the whole screen onto a square canvas of `size` pixels. */
export function drawScreen(
  c: Context,
  facts: ScreenFacts,
  moment: ScreenMoment,
  size: number,
): void {
  c.setTransform(size / 240, 0, 0, size / 240, 0, 0);
  c.fillStyle = facts.power === 'dark' ? '#060708' : BACKGROUND;
  c.fillRect(0, 0, 240, 240);
  switch (facts.power) {
    case 'dark':
      return;
    case 'offline':
      buddy(c, { eyes: 'off', mouth: 'none' });
      text(c, 'Offline', 120, 26, 18, TEXT, { bold: true });
      return;
    case 'starting':
      buddy(c, { eyes: 'happy', mouth: 'none' });
      text(c, 'Hello', 120, 26, 18, TEXT, { bold: true });
      return;
    case 'updating':
      updating(c, moment.now, moment.still);
      return;
  }
  if (moment.picker) {
    profilePicker(c, moment.picker);
    return;
  }
  const view = moment.over ?? facts.view;
  if (view === 'volume') volumeView(c, facts);
  else if (view === 'media') mediaView(c, facts, moment);
  else if (view === 'clock') clockView(c);
  else if (view === 'system') systemView(c, facts);
  else buddyView(c, facts, moment);
  if (moment.hold) holdRing(c, facts, moment.hold);
  if (moment.mark) resultMark(c, moment.mark);
}

/** The picture printed on a keycap; a faint plus while the button does nothing. */
export function drawCapPrint(c: Context, legend: Legend | null, size: number): void {
  c.setTransform(size / 256, 0, 0, size / 256, 0, 0);
  c.clearRect(0, 0, 256, 256);
  if (legend) {
    drawIcon(c, legend.icon, 128, 128, 158, '#1b1b1c');
    return;
  }
  c.strokeStyle = '#a5a39c';
  c.lineWidth = 9;
  c.lineCap = 'round';
  c.stroke(new Path2D('M128 88V168M88 128H168'));
}

/**
 * What lies on top of the knob while it matters: how loud it is during a turn, or which way it
 * turns while the pointer is on it.
 */
export function drawKnobTop(c: Context, value: number | 'arrows', size: number): void {
  c.setTransform(size / 256, 0, 0, size / 256, 0, 0);
  c.clearRect(0, 0, 256, 256);
  if (typeof value === 'number') {
    const from = Math.PI * 0.75;
    const sweep = Math.PI * 1.5;
    ring(c, 128, 128, 88, 9, 'rgba(0,0,0,.14)', from, from + sweep);
    if (value > 0) ring(c, 128, 128, 88, 9, '#0b7a54', from, from + sweep * value);
    return;
  }
  for (const side of [1, -1]) {
    c.save();
    c.translate(128, 128);
    c.scale(side, 1);
    ring(c, 0, 0, 84, 8, '#3a3a3a', -0.42, 0.5);
    c.translate(84 * Math.cos(0.5), 84 * Math.sin(0.5));
    c.rotate(0.5);
    c.stroke(new Path2D('M-14 -2L0 13L14 -2'));
    c.restore();
  }
}
