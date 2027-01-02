import type { DisplayMode } from '@/lib/ipc/types';
import { makeFigure, readParts, type Figure } from './figure';
import { isKey, KEYS, partOf, type GestureId, type KeyId, type PartId } from './parts';
import partsUrl from './rotary-three-button.bin?url';
import {
  drawCapPrint,
  drawKnobTop,
  drawScreen,
  type ResultMark,
  type ScreenFacts,
  type ScreenMoment,
} from './screen-art';
import type { Shot } from './shot';
import { Stage, type Point } from './stage';

// The figure in the middle of the app, and how it answers a hand. Its rules:
// - only the figure moves, never the desk or the words around it;
// - a click chooses a control and never runs its action;
// - every gesture on screen is the one made on the real device, with the same timing.

/** One step of the knob. */
const DETENT = Math.PI / 12;
/** Holding this long turns a knob press into a hold (and a drag into hold-and-turn). */
const KNOB_HELD_MS = 330;
/** The device's own hold time: the ring starts after a moment and is full at one second. */
const RING_DELAY_MS = 220;
const HOLD_MS = 1000;
/** After this the device begins its restart, and a hold no longer counts. */
const HOLD_LOST_MS = 2000;
const DOUBLE_PRESS_MS = 340;
/** Leaving a pressed key by this many pixels takes the press back. */
const CANCEL_DISTANCE = 24;
const ASLEEP_AFTER_MS = 60_000;

/** What React hands over; everything the figure shows follows from it. */
export interface LiveState {
  facts: ScreenFacts;
  shot: Shot;
  /** The control the open panel is about. */
  chosen: GestureId | 'screen' | null;
  /** Backlight step, 1 to 5. */
  brightness: number;
  dark: boolean;
  /** What the picker offers, `Auto` first; which one is in force. */
  profiles: readonly string[];
  profileAt: number;
  /** Whether the knob does something when held, so its ring fills. */
  knobHolds: boolean;
}

export interface LiveEvents {
  /** A gesture was finished on a control. */
  onChoose: (gesture: GestureId | 'screen') => void;
  /** The knob was turned by `detents`. Returns the share of its range it is at, when it has one. */
  onTurn: (detents: number) => 'end' | null;
  onKnobTurn?: (detents: number) => void;
  /** A profile was picked by holding the knob and turning. */
  onPickProfile: (index: number) => void;
  /** The pointer is on a part, or left it. */
  onHover: (part: PartId | null) => void;
  /** Something to say in the line under the figure. */
  onSay: (line: Say) => void;
  /** The desk beside the figure was clicked. */
  onAway: () => void;
  /** Where the words around the figure belong. */
  onLayout: (layout: LiveLayout) => void;
}

export type Say =
  | { kind: 'holding' }
  | { kind: 'picking'; name: string }
  | { kind: 'cancelled' }
  | { kind: 'heldTooLong'; knob: boolean };

export interface LiveLayout {
  knob: Point;
  knobEdge: Point;
  screen: Point;
  screenEdge: Point;
  keys: Record<KeyId, Point>;
}

interface Grip {
  part: PartId;
  from: Point;
  /** Knob only: its centre, the pointer's angle around it and the turn not yet spent. */
  centre: Point;
  angle: number;
  rest: number;
  turned: number;
  spun: boolean;
  held: boolean;
  cancelled: boolean;
  timer: ReturnType<typeof setTimeout> | undefined;
}

const clamp = (value: number, limit: number): number => Math.max(-limit, Math.min(limit, value));

let partsFile: Promise<ArrayBuffer> | null = null;
function loadParts(): Promise<ArrayBuffer> {
  partsFile ??= fetch(partsUrl)
    .then((answer) => {
      if (!answer.ok) throw new Error(`The figure could not be read (${answer.status}).`);
      return answer.arrayBuffer();
    })
    .catch((error: unknown) => {
      partsFile = null;
      throw error;
    });
  return partsFile;
}

/** Builds the engine on `canvas`. Rejects where the figure cannot be drawn (no WebGL). */
export async function createLiveEngine(
  canvas: HTMLCanvasElement,
  state: LiveState,
  events: LiveEvents,
): Promise<LiveEngine> {
  const file = await loadParts();
  return new LiveEngine(canvas, makeFigure(readParts(file)), state, events);
}

export class LiveEngine {
  private readonly stage: Stage;
  private readonly calm = window.matchMedia('(prefers-reduced-motion: reduce)');
  private readonly watcher = new AbortController();
  private readonly beats: ReturnType<typeof setInterval>[];
  private frame = 0;
  private last = 0;
  private grip: Grip | null = null;
  private pressed: { part: PartId; at: number } | null = null;
  private hover: PartId | null = null;
  private dropTarget: PartId | null = null;
  private lastPress = 0;
  private wheel = 0;
  private lastSeen = performance.now();
  private picker: number | null = null;
  private over: { view: DisplayMode; until: number } | null = null;
  private mark: { mark: ResultMark; until: number } | null = null;
  private happyUntil = 0;
  private litUntil = 0;
  private nextBlink = 2500;
  private readonly eyes = { x: 0, y: 0, toX: 0, toY: 0 };
  private printed = '';
  private topDrawn = '';
  private demo: { at: number; run: () => void } | null = null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly figure: Figure,
    private state: LiveState,
    private readonly events: LiveEvents,
  ) {
    this.stage = new Stage(canvas);
    this.stage.add(figure.root);
    this.listen();
    this.beats = [
      // The clock face and the legends change without a hand on the figure.
      setInterval(() => this.wake(), 1000),
      // Asa blinks now and then.
      setInterval(() => {
        if (!this.still && performance.now() > this.nextBlink) this.wake();
      }, 170),
    ];
    this.update(state);
  }

  private get still(): boolean {
    return this.calm.matches;
  }

  // From React ------------------------------------------------------------------------------------

  update(state: LiveState): void {
    this.state = state;
    this.stage.fly(state.shot, this.still);
    this.layout();
    this.wake();
  }

  resize(width: number, height: number): void {
    this.stage.resize(width, height, Math.min(2, window.devicePixelRatio || 1));
    this.layout();
    this.wake();
  }

  /** Raises the part whose words the pointer is on. */
  glow(part: PartId | null): void {
    this.hover = part;
    this.wake();
  }

  /** Shows a view for a moment, over the chosen one. */
  show(view: DisplayMode, ms = 1200): void {
    this.over = { view, until: performance.now() + ms };
    this.wake();
  }

  result(mark: ResultMark): void {
    const now = performance.now();
    this.mark = { mark, until: now + 1700 };
    if (mark === 'confirmed') this.happyUntil = now + 900;
    else if (mark !== 'failed') this.litUntil = now + 420;
    this.wake();
  }

  /** The figure lands on the desk and is glad: it was just connected. */
  arrive(): void {
    if (!this.still) this.figure.lift.at = 5;
    this.happyUntil = performance.now() + 1100;
    this.wake();
  }

  /** The three keys ripple once: another profile put other actions on them. */
  ripple(): void {
    if (this.still) return;
    KEYS.forEach((id, i) => {
      setTimeout(() => {
        this.figure.keys[id].down.at = 2;
        this.wake();
      }, i * 60);
    });
  }

  /** A saved change goes down on its control. */
  tap(gesture: GestureId | 'screen'): void {
    const part = partOf(gesture);
    if (part === 'knob') this.figure.knob.down.at = 1.8;
    else if (isKey(part)) this.figure.keys[part].down.at = 2.7;
    this.thud();
    this.wake();
  }

  /** Makes a gesture by itself, then calls `done`: what "Try it" looks like. */
  perform(gesture: GestureId, done: () => void): void {
    const now = performance.now();
    const after = (ms: number, run: () => void): void => {
      this.demo = { at: performance.now() + ms, run };
    };
    const part = partOf(gesture);
    if ((gesture === 'hold' || gesture.endsWith('Hold')) && part) {
      this.pressed = { part, at: now };
      after(HOLD_MS + 80, () => {
        this.pressed = null;
        done();
      });
    } else if (gesture === 'rotate' || gesture === 'heldRotate') {
      this.figure.knob.angle.to += DETENT;
      after(380, () => {
        this.figure.knob.angle.to -= DETENT;
        after(260, done);
      });
    } else {
      this.tap(gesture);
      after(gesture === 'doublePress' ? 170 : 220, () => {
        if (gesture !== 'doublePress') return done();
        this.tap(gesture);
        after(200, done);
      });
    }
    this.wake();
  }

  stopPerforming(): void {
    this.demo = null;
    this.pressed = null;
    this.wake();
  }

  /** The control under a dragged cap, given in window coordinates. */
  aim(clientX: number, clientY: number, knobOnly: boolean): PartId | null {
    const box = this.canvas.getBoundingClientRect();
    const at = { x: clientX - box.left, y: clientY - box.top };
    const part = this.partAt(at);
    this.dropTarget = part && part !== 'screen' && (!knobOnly || part === 'knob') ? part : null;
    this.lean(at);
    this.wake();
    return this.dropTarget;
  }

  clearAim(): void {
    this.dropTarget = null;
    this.settle();
    this.wake();
  }

  dispose(): void {
    this.watcher.abort();
    this.beats.forEach(clearInterval);
    cancelAnimationFrame(this.frame);
    clearTimeout(this.grip?.timer);
    this.figure.dispose();
    this.stage.dispose();
  }

  // Drawing ---------------------------------------------------------------------------------------

  wake(): void {
    if (this.frame || document.hidden || this.watcher.signal.aborted) return;
    this.frame = requestAnimationFrame((now) => this.draw(now));
  }

  private draw(now: number): void {
    this.frame = 0;
    const dt = Math.min(0.05, Math.max(0.001, (now - this.last) / 1000));
    this.last = now;
    if (this.over && now > this.over.until) this.over = null;
    if (this.mark && now > this.mark.until) this.mark = null;
    if (this.demo && now >= this.demo.at) {
      const { run } = this.demo;
      this.demo = null;
      run();
    }

    this.pose(now);
    const cameraMoves = this.stage.step(dt);
    if (cameraMoves) this.layout();
    const figureMoves = this.figure.step(dt, this.still);
    const { eyesMove, blink } = this.look(now, dt);
    this.print();
    const playing = this.viewShown() === 'media' && this.state.facts.media === 'playing';
    drawScreen(this.figure.screen.context, this.state.facts, this.moment(now, blink), 512);
    this.figure.screen.push();
    this.stage.render(this.state.dark, this.figure.lift.at);

    const busy =
      cameraMoves ||
      figureMoves ||
      eyesMove ||
      this.pressed ||
      this.over ||
      this.mark ||
      this.demo ||
      now < this.happyUntil ||
      now < this.litUntil ||
      (!this.still && (playing || this.state.facts.power === 'updating'));
    if (busy) this.wake();
  }

  private viewShown(): DisplayMode {
    return this.over?.view ?? this.state.facts.view;
  }

  /** How far the current hold has come: 0 before the ring shows and once the hold is lost. */
  private holdProgress(now: number): number {
    if (!this.pressed || this.pressed.part === 'screen') return 0;
    if (this.pressed.part === 'knob') {
      if (!this.state.knobHolds || this.picker !== null || this.grip?.turned) return 0;
    }
    const held = now - this.pressed.at;
    if (held > HOLD_LOST_MS) return 0;
    return Math.max(0, Math.min(1, (held - RING_DELAY_MS) / (HOLD_MS - RING_DELAY_MS)));
  }

  private moment(now: number, blink: number): ScreenMoment {
    const progress = this.holdProgress(now);
    const part = this.pressed?.part;
    return {
      now,
      eyes: { x: this.eyes.x, y: this.eyes.y, blink },
      over: this.over?.view ?? null,
      picker: this.picker === null ? null : { names: this.state.profiles, at: this.picker },
      hold: progress > 0 && part && part !== 'screen' ? { part, progress } : null,
      pressed: this.pressed !== null,
      happy: now < this.happyUntil,
      lit: now < this.litUntil,
      mark: this.mark?.mark ?? null,
      still: this.still,
    };
  }

  /** Sends every part to where the pointer, the grip and the chosen control want it. */
  private pose(now: number): void {
    const { knob, keys, glass } = this.figure;
    const lit = this.dropTarget ?? partOf(this.state.chosen);
    const free = !this.grip;
    const pressed = this.pressed?.part;
    knob.down.to = pressed === 'knob' ? 1.7 : this.hover === 'knob' && free ? -0.7 : 0;
    knob.tint.to = lit === 'knob' ? 1 : 0;
    for (const id of KEYS) {
      const hovered = this.hover === id && free;
      keys[id].down.to = pressed === id ? 2.8 : this.dropTarget === id ? 1.4 : hovered ? -0.9 : 0;
      keys[id].tint.to = lit === id ? 1 : hovered ? 0.16 : 0;
    }
    const volume = this.state.facts.volume;
    const loud = this.over?.view === 'volume' && volume !== null && !this.state.facts.muted;
    const arrows = this.hover === 'knob' && free && pressed === undefined;
    knob.topShown.to = loud || arrows ? 1 : 0;
    const top = loud ? volume / 100 : 'arrows';
    if ((loud || arrows) && this.topDrawn !== String(top)) {
      this.topDrawn = String(top);
      drawKnobTop(knob.top.context, top, knob.top.size);
      knob.top.push();
    }
    glass.color.setScalar(
      (0.45 + this.state.brightness * 0.11) * (this.hover === 'screen' ? 1 : 0.94),
    );
    if (now - this.lastSeen > ASLEEP_AFTER_MS) this.eyes.toX = this.eyes.toY = 0;
  }

  private look(now: number, dt: number): { eyesMove: boolean; blink: number } {
    const share = this.still ? 1 : 1 - Math.exp(-dt * 9);
    this.eyes.x += (this.eyes.toX - this.eyes.x) * share;
    this.eyes.y += (this.eyes.toY - this.eyes.y) * share;
    let blink = 0;
    if (!this.still) {
      if (now > this.nextBlink + 170) this.nextBlink = now + 2600 + ((now * 7919) % 2600);
      if (now > this.nextBlink) blink = Math.sin(((now - this.nextBlink) / 170) * Math.PI);
    }
    const away = Math.abs(this.eyes.toX - this.eyes.x) + Math.abs(this.eyes.toY - this.eyes.y);
    return { eyesMove: away > 0.01 || blink > 0, blink };
  }

  /** Prints the caps again when an action on them changed. */
  private print(): void {
    const wanted = KEYS.map((id) => this.state.facts.keys[id]?.icon ?? '').join();
    if (wanted === this.printed) return;
    this.printed = wanted;
    for (const id of KEYS) {
      const { print } = this.figure.keys[id];
      drawCapPrint(print.context, this.state.facts.keys[id], print.size);
      print.push();
    }
  }

  /** The words stand beside the figure at rest, so they never follow its leaning. */
  private layout(): void {
    const at = (part: PartId, dx = 0, dy = 0): Point =>
      this.stage.project(this.figure.rest(part, dx, dy));
    const middle = at('button2').x;
    // Under the front edge of the case, on the desk.
    const front = this.stage.project(this.figure.rest('button2', 0, -14).setY(3)).y;
    // The words are wider than the keys, so they stand further apart than the keys do.
    const spread = (id: KeyId): Point => ({
      x: middle + (at(id).x - middle) * 1.5,
      y: front + 18,
    });
    this.events.onLayout({
      knob: at('knob', -47),
      knobEdge: at('knob', -21),
      screen: at('screen', 47),
      screenEdge: at('screen', 14),
      keys: { button1: spread('button1'), button2: spread('button2'), button3: spread('button3') },
    });
  }

  // A hand on the figure --------------------------------------------------------------------------

  private partAt({ x, y }: Point): PartId | null {
    const found = this.stage.hit(x, y, this.figure.root);
    return found === 'body' ? null : found;
  }

  /** The figure tips toward the pointer, and lies flat again when the pointer is away from it. */
  private lean({ x, y }: Point): void {
    if (this.still) return;
    const centre = this.stage.project(this.figure.rest('knob', 0, 8));
    const edge = this.stage.project(this.figure.rest('knob', 46, 8));
    const radius = Math.abs(edge.x - centre.x) || 1;
    const right = (x - centre.x) / radius;
    const down = (y - centre.y) / radius;
    if (Math.abs(right) >= 1.2 || Math.abs(down) >= 1.25) return this.settle();
    const share = this.grip ? 0.7 : 1;
    this.figure.leanX.to = clamp(down, 1) * 2.9 * share;
    this.figure.leanZ.to = clamp(right, 1) * -3.2 * share;
    this.figure.lift.to = this.grip ? 0 : 1.5;
  }

  private settle(): void {
    this.figure.leanX.to = this.figure.leanZ.to = this.figure.lift.to = 0;
  }

  private thud(sideways = 0, down = 18): void {
    if (this.still) return;
    this.figure.lift.speed -= down;
    this.figure.leanZ.speed += sideways;
  }

  private turn(detents: number): void {
    this.figure.knob.angle.to += detents * DETENT;
    this.wake();
    this.events.onKnobTurn?.(detents);
    const { profiles, profileAt } = this.state;
    if (this.grip?.held) {
      // Held and turned: after two steps the device's own profile picker opens.
      this.grip.turned += Math.abs(detents);
      if (this.grip.turned < 2 || profiles.length < 2) return;
      this.picker =
        this.picker === null
          ? profileAt
          : (this.picker + detents + profiles.length) % profiles.length;
      this.events.onSay({ kind: 'picking', name: profiles[this.picker] ?? '' });
      return;
    }
    // The range is used up: the figure leans into it instead of turning on.
    if (this.events.onTurn(detents) === 'end') this.thud(detents > 0 ? -34 : 34, 0);
  }

  private press(at: Point): void {
    const now = performance.now();
    this.lastSeen = now;
    // The view may have moved since the first press, so the second one counts wherever it lands.
    const again = this.lastPress > 0 && now - this.lastPress < DOUBLE_PRESS_MS;
    const part = again ? 'knob' : this.partAt(at);
    if (!part) {
      if (this.stage.hit(at.x, at.y, this.figure.root) === null) this.events.onAway();
      return;
    }
    const centre = this.stage.project(this.figure.rest('knob'));
    const grip: Grip = {
      part,
      from: at,
      centre,
      angle: Math.atan2(at.y - centre.y, at.x - centre.x),
      rest: 0,
      turned: 0,
      spun: false,
      held: false,
      cancelled: false,
      timer: undefined,
    };
    this.grip = grip;
    if (isKey(part)) {
      this.pressed = { part, at: now };
      this.thud(part === 'button1' ? 14 : part === 'button3' ? -14 : 0, 26);
    } else if (part === 'knob') {
      grip.timer = setTimeout(() => {
        if (this.grip !== grip || grip.spun) return;
        grip.held = true;
        this.pressed = { part, at: now };
        this.thud(0, 26);
        this.events.onSay({ kind: 'holding' });
        this.wake();
      }, KNOB_HELD_MS);
    }
    this.lean(at);
    this.canvas.style.cursor = part === 'knob' ? 'grabbing' : 'pointer';
    this.wake();
  }

  private move(at: Point): void {
    const now = performance.now();
    if (now - this.lastSeen > ASLEEP_AFTER_MS) this.happyUntil = now + 900;
    this.lastSeen = now;
    const screen = this.stage.project(this.figure.rest('screen'));
    this.eyes.toX = clamp(((at.x - screen.x) / this.stage.size.width) * 3, 1);
    this.eyes.toY = clamp(((at.y - screen.y) / this.stage.size.height) * 3, 1);
    this.lean(at);
    this.wake();
    const { grip } = this;
    if (!grip) {
      const part = this.partAt(at);
      if (part !== this.hover) {
        this.hover = part;
        this.events.onHover(part);
      }
      this.canvas.style.cursor = part === 'knob' ? 'grab' : part ? 'pointer' : '';
      return;
    }
    const moved = Math.hypot(at.x - grip.from.x, at.y - grip.from.y);
    if (grip.part === 'knob') this.follow(grip, at, moved);
    else if (this.pressed && moved > CANCEL_DISTANCE && this.partAt(at) !== grip.part) {
      this.pressed = null;
      grip.cancelled = true;
      this.events.onSay({ kind: 'cancelled' });
    }
  }

  /** The knob follows the pointer around its centre, in steps. */
  private follow(grip: Grip, at: Point, moved: number): void {
    if (!grip.spun && !grip.held && moved < 5) return;
    if (!grip.held) grip.spun = true;
    const angle = Math.atan2(at.y - grip.centre.y, at.x - grip.centre.x);
    let by = angle - grip.angle;
    if (by > Math.PI) by -= Math.PI * 2;
    if (by < -Math.PI) by += Math.PI * 2;
    grip.angle = angle;
    grip.rest += by;
    const detents = Math.trunc(grip.rest / DETENT);
    if (detents === 0) return;
    grip.rest -= detents * DETENT;
    this.turn(detents);
  }

  private release(cancelled: boolean): void {
    const { grip, picker, pressed } = this;
    if (!grip) return;
    const now = performance.now();
    const full = this.holdProgress(now) >= 1;
    clearTimeout(grip.timer);
    this.grip = this.pressed = this.picker = this.hover = null;
    this.canvas.style.cursor = '';
    this.wake();
    if (cancelled || grip.cancelled || grip.spun) return;
    const { part } = grip;
    if (part === 'screen') return this.events.onChoose('screen');
    if (isKey(part)) {
      if (full) return this.events.onChoose(`${part}Hold`);
      if (pressed && now - pressed.at < HOLD_MS) return this.events.onChoose(part);
      return this.events.onSay({ kind: 'heldTooLong', knob: false });
    }
    if (grip.held) {
      if (picker !== null) return this.events.onPickProfile(picker);
      if (full) return this.events.onChoose('hold');
      if (pressed && now - pressed.at > HOLD_LOST_MS) {
        return this.events.onSay({ kind: 'heldTooLong', knob: true });
      }
      return this.events.onChoose('heldRotate');
    }
    this.figure.knob.down.at = 1.8;
    this.thud();
    if (this.lastPress > 0 && now - this.lastPress < DOUBLE_PRESS_MS) {
      this.lastPress = 0;
      return this.events.onChoose('doublePress');
    }
    this.lastPress = now;
    this.events.onChoose('press');
  }

  private listen(): void {
    const { canvas } = this;
    const { signal } = this.watcher;
    const at = (event: MouseEvent): Point => {
      const box = canvas.getBoundingClientRect();
      return { x: event.clientX - box.left, y: event.clientY - box.top };
    };
    canvas.addEventListener(
      'pointerdown',
      (event) => {
        if (event.button !== 0) return;
        canvas.setPointerCapture(event.pointerId);
        this.press(at(event));
      },
      { signal },
    );
    canvas.addEventListener('pointermove', (event) => this.move(at(event)), { signal });
    canvas.addEventListener('pointerup', () => this.release(false), { signal });
    canvas.addEventListener('pointercancel', () => this.release(true), { signal });
    canvas.addEventListener(
      'pointerleave',
      () => {
        if (this.grip) return;
        this.hover = null;
        this.events.onHover(null);
        this.eyes.toX = this.eyes.toY = 0;
        this.settle();
        this.wake();
      },
      { signal },
    );
    canvas.addEventListener(
      'wheel',
      (event) => {
        // Pinch-zoom keeps its meaning, and the page still scrolls beside the figure.
        if (event.ctrlKey) return;
        const point = at(event);
        if (this.stage.hit(point.x, point.y, this.figure.root) === null) return;
        event.preventDefault();
        this.wheel += event.deltaY * (event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 20 : 1);
        const detents = Math.trunc(this.wheel / 42);
        if (detents === 0) return;
        this.wheel -= detents * 42;
        this.turn(clamp(-detents, 3));
      },
      { passive: false, signal },
    );
    canvas.addEventListener('keydown', (event) => this.key(event), { signal });
    document.addEventListener('visibilitychange', () => this.wake(), { signal });
    this.calm.addEventListener('change', () => this.wake(), { signal });
  }

  private key(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
      event.preventDefault();
      this.turn(event.key === 'ArrowRight' ? 1 : -1);
      return;
    }
    const chosen: Partial<Record<string, GestureId | 'screen'>> = {
      '1': 'button1',
      '2': 'button2',
      '3': 'button3',
      k: 'press',
      s: 'screen',
    };
    const gesture = chosen[event.key.toLowerCase()];
    if (!gesture) return;
    event.preventDefault();
    this.tap(gesture);
    this.events.onChoose(gesture);
  }
}
