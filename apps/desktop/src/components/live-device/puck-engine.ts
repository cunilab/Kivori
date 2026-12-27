import {
  Color,
  Group,
  LatheGeometry,
  Mesh,
  MeshPhysicalMaterial,
  Vector2,
  Vector3,
  type Material,
} from 'three';
import { Spring } from './figure';
import { onto } from './flatten';
import type { Shot } from './shot';
import { Stage, type Point } from './stage';

// A round device with a screen on top, seen on the desk. There is no enclosure for it yet, so this
// body is a stand-in in the materials of the other product, and says nothing about the real shape.
// Its screen is the page's own element, laid onto the glass in perspective: the texts on it are the
// ones a screen reader reads.

const HEIGHT = 25;
const RADIUS = 44;
const GLASS = 35;
const DEGREE = Math.PI / 180;

export interface PuckState {
  shot: Shot;
  dark: boolean;
}

export interface PuckLayout {
  left: Point;
  right: Point;
}

export interface PuckEvents {
  /** The figure was pressed, or an arrow key: the next screen, or the one before. */
  onFlip: (by: 1 | -1) => void;
  onAway: () => void;
  onLayout: (layout: PuckLayout) => void;
}

/** Points on a circle, to round an edge of the turned body. */
function round(x: number, y: number, radius: number, from: number, to: number): Vector2[] {
  return Array.from({ length: 11 }, (_, i) => {
    const angle = (from + ((to - from) * i) / 10) * DEGREE;
    return new Vector2(x + radius * Math.cos(angle), y + radius * Math.sin(angle));
  });
}

function makePuck(): { root: Group; dispose: () => void } {
  const root = new Group();
  const things: { dispose: () => void }[] = [];
  const turned = (points: Vector2[], color: string, roughness: number): void => {
    const geometry = new LatheGeometry(points, 96);
    const material: Material = new MeshPhysicalMaterial({
      color: new Color(color),
      roughness,
      metalness: 0,
      envMapIntensity: 0.55,
    });
    const mesh = new Mesh(geometry, material);
    mesh.castShadow = mesh.receiveShadow = true;
    root.add(mesh);
    things.push(geometry, material);
  };
  turned(
    [
      new Vector2(0, 0),
      ...round(RADIUS - 4, 4, 4, -90, 0),
      ...round(RADIUS - 5, HEIGHT - 5, 5, 0, 90),
      new Vector2(37, HEIGHT),
      new Vector2(36.6, HEIGHT - 1.2),
      new Vector2(0, HEIGHT - 1.2),
    ],
    '#232324',
    0.52,
  );
  turned([...round(35.9, HEIGHT + 0.4, 0.95, 0, 180)], '#e9e7e1', 0.55);
  return { root, dispose: () => things.forEach((thing) => thing.dispose()) };
}

/** Throws where the web view cannot draw it (no WebGL). */
export class PuckEngine {
  private readonly stage: Stage;
  private readonly puck = makePuck();
  private readonly calm = window.matchMedia('(prefers-reduced-motion: reduce)');
  private readonly watcher = new AbortController();
  private readonly leanX = new Spring(130, 17);
  private readonly leanZ = new Spring(130, 17);
  private readonly lift = new Spring(190, 19);
  /** The water stays level a moment longer than the body, then swings after it. */
  private readonly slosh = new Spring(60, 4.5);
  private readonly eyes = { x: 0, y: 0, toX: 0, toY: 0 };
  private held = false;
  private frame = 0;
  private last = 0;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    /** The page's element for the screen, a square of `size` pixels. */
    private readonly glass: HTMLElement,
    private readonly size: number,
    private state: PuckState,
    private readonly events: PuckEvents,
  ) {
    this.stage = new Stage(canvas, 'round');
    this.stage.add(this.puck.root);
    this.listen();
    this.update(state);
  }

  private get still(): boolean {
    return this.calm.matches;
  }

  update(state: PuckState): void {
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

  /** One hop: something on the screen wants to be seen. */
  hop(): void {
    if (this.still) return;
    this.lift.speed += 62;
    this.leanZ.speed += 24;
    this.wake();
  }

  dispose(): void {
    this.watcher.abort();
    cancelAnimationFrame(this.frame);
    this.puck.dispose();
    this.stage.dispose();
  }

  private wake(): void {
    if (this.frame || document.hidden || this.watcher.signal.aborted) return;
    this.frame = requestAnimationFrame((now) => this.draw(now));
  }

  private draw(now: number): void {
    this.frame = 0;
    const dt = Math.min(0.05, Math.max(0.001, (now - this.last) / 1000));
    this.last = now;
    const { root } = this.puck;
    const { leanX, leanZ, lift, slosh, still } = this;
    if (still) leanX.to = leanZ.to = lift.to = 0;
    const cameraMoves = this.stage.step(dt);
    if (cameraMoves) this.layout();
    let moves = [leanX, leanZ, lift].map((value) => value.step(dt, still)).some(Boolean);
    slosh.to = -leanZ.at * 3.1 - leanZ.speed * 0.22;
    moves = slosh.step(dt, still) || moves;
    root.rotation.set(leanX.at * DEGREE, 0, leanZ.at * DEGREE);
    root.position.y = Math.max(0, lift.at) + Math.abs(leanX.at) * 0.75 + Math.abs(leanZ.at) * 0.75;
    root.updateMatrixWorld();

    const share = still ? 1 : 1 - Math.exp(-dt * 9);
    this.eyes.x += (this.eyes.toX - this.eyes.x) * share;
    this.eyes.y += (this.eyes.toY - this.eyes.y) * share;
    const looks = Math.abs(this.eyes.toX - this.eyes.x) + Math.abs(this.eyes.toY - this.eyes.y);

    this.stage.render(this.state.dark, lift.at);
    this.lay();
    if (cameraMoves || moves || looks > 0.01) this.wake();
  }

  /** Puts the page's screen onto the glass, and tells it how the water and the eyes stand. */
  private lay(): void {
    const corner = (x: number, z: number): Point =>
      this.stage.project(
        new Vector3(x * GLASS, HEIGHT + 0.3, z * GLASS).applyMatrix4(this.puck.root.matrixWorld),
      );
    const { style } = this.glass;
    style.transform = onto(this.size, [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)]);
    style.visibility = 'visible';
    style.setProperty('--slosh', `${Math.max(-14, Math.min(14, this.slosh.at)).toFixed(2)}deg`);
    style.setProperty('--eye-x', `${(this.eyes.x * 7).toFixed(2)}px`);
    style.setProperty('--eye-y', `${(this.eyes.y * 5).toFixed(2)}px`);
  }

  private layout(): void {
    const at = (x: number): Point => this.stage.project(new Vector3(x, HEIGHT, 0));
    this.events.onLayout({ left: at(-RADIUS - 7), right: at(RADIUS + 7) });
  }

  private on({ x, y }: Point): boolean {
    return this.stage.hit(x, y, this.puck.root) !== null;
  }

  private lean({ x, y }: Point): void {
    if (this.still) return;
    const centre = this.stage.project(new Vector3(0, HEIGHT, 0));
    const radius = this.stage.project(new Vector3(RADIUS, HEIGHT, 0)).x - centre.x || 1;
    const right = (x - centre.x) / radius;
    const down = (y - centre.y) / radius;
    if (Math.hypot(right, down) > 1.25) return this.settle();
    const share = this.held ? 0.7 : 1;
    this.leanX.to = Math.max(-1, Math.min(1, down)) * 3.4 * share;
    this.leanZ.to = Math.max(-1, Math.min(1, right)) * -3.8 * share;
    this.lift.to = this.held ? 0 : 1.5;
  }

  private settle(): void {
    this.leanX.to = this.leanZ.to = this.lift.to = 0;
  }

  private listen(): void {
    const { canvas } = this;
    const { signal } = this.watcher;
    const at = (event: MouseEvent): Point => {
      const box = canvas.getBoundingClientRect();
      return { x: event.clientX - box.left, y: event.clientY - box.top };
    };
    const move = (event: PointerEvent): void => {
      const point = at(event);
      const { width, height } = this.stage.size;
      this.eyes.toX = Math.max(-1, Math.min(1, (point.x / width - 0.5) * 3));
      this.eyes.toY = Math.max(-1, Math.min(1, (point.y / height - 0.5) * 3));
      this.lean(point);
      canvas.style.cursor = this.on(point) ? 'pointer' : '';
      this.wake();
    };
    canvas.addEventListener('pointermove', move, { signal });
    canvas.addEventListener(
      'pointerdown',
      (event) => {
        if (event.button !== 0) return;
        if (!this.on(at(event))) return this.events.onAway();
        canvas.setPointerCapture(event.pointerId);
        this.held = true;
        if (!this.still) this.lift.speed -= 26;
        move(event);
      },
      { signal },
    );
    canvas.addEventListener(
      'pointerup',
      (event) => {
        if (!this.held) return;
        this.held = false;
        this.lean(at(event));
        this.wake();
        if (this.on(at(event))) this.events.onFlip(1);
      },
      { signal },
    );
    const leave = (): void => {
      this.held = false;
      this.eyes.toX = this.eyes.toY = 0;
      this.settle();
      this.wake();
    };
    canvas.addEventListener('pointercancel', leave, { signal });
    canvas.addEventListener('pointerleave', leave, { signal });
    canvas.addEventListener(
      'keydown',
      (event) => {
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return;
        event.preventDefault();
        this.events.onFlip(event.key === 'ArrowRight' ? 1 : -1);
      },
      { signal },
    );
    document.addEventListener('visibilitychange', () => this.wake(), { signal });
    this.calm.addEventListener('change', () => this.wake(), { signal });
  }
}
