import {
  BackSide,
  BoxGeometry,
  CanvasTexture,
  Color,
  DirectionalLight,
  Mesh,
  MeshBasicMaterial,
  NoToneMapping,
  PCFSoftShadowMap,
  PerspectiveCamera,
  PlaneGeometry,
  PMREMGenerator,
  Raycaster,
  Scene,
  ShadowMaterial,
  Vector2,
  WebGLRenderer,
  type Object3D,
  type Texture,
  type Vector3,
} from 'three';
import { PART } from './figure';
import type { PartId } from './parts';
import { DEFAULT_SHOT, type Shot } from './shot';

const DEGREE = Math.PI / 180;
const TARGET_HEIGHT = 6;

export interface Point {
  x: number;
  y: number;
}

/** A few light panels in a grey room. It only exists to be reflected by the figure. */
function studioLight(renderer: WebGLRenderer): Texture {
  const room = new Scene();
  const box = new BoxGeometry(1, 1, 1);
  const wall = new Mesh(
    box,
    new MeshBasicMaterial({ color: new Color(0.34, 0.34, 0.35), side: BackSide }),
  );
  wall.scale.set(20, 12, 20);
  wall.position.y = 4;
  room.add(wall);
  const panels: [
    position: [number, number, number],
    size: [number, number, number],
    power: number,
  ][] = [
    [[-6, 7, 3], [5, 0.2, 7], 9],
    [[6.5, 5, -2], [0.2, 5, 7], 4.5],
    [[0, 8.5, -7], [12, 0.2, 2.5], 7],
    [[0, 1.5, 9], [10, 1.4, 0.2], 1.6],
  ];
  for (const [position, size, power] of panels) {
    const panel = new Mesh(box, new MeshBasicMaterial({ color: new Color(power, power, power) }));
    panel.position.set(...position);
    panel.scale.set(...size);
    room.add(panel);
  }
  const generator = new PMREMGenerator(renderer);
  const { texture } = generator.fromScene(room, 0.035);
  generator.dispose();
  box.dispose();
  return texture;
}

/** What a figure covers of the desk. */
export type Footprint = 'box' | 'round';

/** The soft dark patch right under the figure, where the desk is hidden from the light. */
function contactPatch(footprint: Footprint): CanvasTexture {
  const size = 256;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('No 2D canvas.');
  const image = context.createImageData(size, size);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const dx = Math.max(0, Math.abs(x - 128) - 66) / 62;
      const dy = Math.max(0, Math.abs(y - 128) - 72) / 56;
      const beside =
        footprint === 'box' ? Math.hypot(dx, dy) : (Math.hypot(x - 128, y - 128) - 60) / 60;
      const away = Math.max(0, Math.min(1, beside));
      image.data[(y * size + x) * 4 + 3] = 120 * (1 - away) ** 2.8;
    }
  }
  context.putImageData(image, 0, 0);
  return new CanvasTexture(canvas);
}

/** The desk, the light and the camera. Throws where the web view has no WebGL. */
export class Stage {
  readonly size = { width: 1, height: 1 };
  private readonly renderer: WebGLRenderer;
  private readonly scene = new Scene();
  private readonly camera = new PerspectiveCamera(DEFAULT_SHOT.field, 1, 20, 4000);
  private readonly contact: Mesh<PlaneGeometry, MeshBasicMaterial>;
  private readonly ray = new Raycaster();
  private now: Shot = { ...DEFAULT_SHOT };
  private goal: Shot = { ...DEFAULT_SHOT };
  private placed = false;

  constructor(canvas: HTMLCanvasElement, footprint: Footprint = 'box') {
    this.renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true });
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = PCFSoftShadowMap;
    this.renderer.toneMapping = NoToneMapping;
    this.renderer.setClearColor(0, 0);
    this.scene.environment = studioLight(this.renderer);

    const sun = new DirectionalLight('#fff', 1.12);
    sun.position.set(-150, 260, 130);
    sun.castShadow = true;
    sun.shadow.mapSize.set(2048, 2048);
    Object.assign(sun.shadow.camera, {
      left: -190,
      right: 190,
      top: 170,
      bottom: -170,
      near: 40,
      far: 640,
    });
    sun.shadow.radius = 5;
    sun.shadow.bias = -0.0006;
    sun.shadow.normalBias = 0.25;
    this.scene.add(sun);

    const floor = new Mesh(new PlaneGeometry(3000, 3000), new ShadowMaterial({ opacity: 0.3 }));
    floor.rotation.x = -Math.PI / 2;
    floor.receiveShadow = true;
    this.contact = new Mesh(
      new PlaneGeometry(168, 172),
      new MeshBasicMaterial({ map: contactPatch(footprint), transparent: true, depthWrite: false }),
    );
    this.contact.rotation.x = -Math.PI / 2;
    this.contact.position.set(0, 0.15, 3);
    this.scene.add(floor, this.contact);
    this.place();
  }

  add(thing: Object3D): void {
    this.scene.add(thing);
  }

  resize(width: number, height: number, ratio: number): void {
    this.size.width = Math.max(1, width);
    this.size.height = Math.max(1, height);
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(this.size.width, this.size.height, false);
    this.camera.aspect = this.size.width / this.size.height;
    this.camera.updateProjectionMatrix();
    this.place();
  }

  /** Sends the camera to `shot`; the first one, and every one while `still`, is a cut. */
  fly(shot: Shot, still: boolean): void {
    this.goal = shot;
    if (this.placed && !still) return;
    this.placed = true;
    this.now = { ...shot };
    this.place();
  }

  /** Moves the camera by `dt` seconds. Returns whether it moved. */
  step(dt: number): boolean {
    const share = 1 - Math.exp(-dt * 6.5);
    let moved = false;
    for (const key of Object.keys(this.goal) as (keyof Shot)[]) {
      const distance = this.goal[key] - this.now[key];
      if (distance === 0) continue;
      moved = true;
      const near = Math.abs(distance) < (key === 'up' ? 0.0001 : 0.02);
      this.now[key] = near ? this.goal[key] : this.now[key] + distance * share;
    }
    if (moved) this.place();
    return moved;
  }

  private place(): void {
    const { around, above, distance, x, z, up, field } = this.now;
    const { width, height } = this.size;
    const a = around * DEGREE;
    const e = above * DEGREE;
    this.camera.fov = field;
    this.camera.position.set(
      x + distance * Math.cos(e) * Math.sin(a),
      TARGET_HEIGHT + distance * Math.sin(e),
      z + distance * Math.cos(e) * Math.cos(a),
    );
    this.camera.lookAt(x, TARGET_HEIGHT, z);
    this.camera.setViewOffset(width, height, 0, up * height, width, height);
    this.camera.updateMatrixWorld();
  }

  /** Where a point of the scene is on the canvas, in CSS pixels. */
  project(point: Vector3): Point {
    const seen = point.clone().project(this.camera);
    return {
      x: ((seen.x + 1) / 2) * this.size.width,
      y: ((1 - seen.y) / 2) * this.size.height,
    };
  }

  /** The part under a point of the canvas, `body` for the shell, `null` for the desk. */
  hit(x: number, y: number, root: Object3D): PartId | 'body' | null {
    const at = new Vector2((x / this.size.width) * 2 - 1, 1 - (y / this.size.height) * 2);
    this.ray.setFromCamera(at, this.camera);
    const found = this.ray.intersectObject(root, true)[0];
    if (!found) return null;
    return (found.object.userData[PART] as PartId | 'body' | undefined) ?? 'body';
  }

  /** `lift` is how far the figure is off the desk: its contact patch fades with it. */
  render(dark: boolean, lift: number): void {
    this.contact.material.opacity = (dark ? 0.9 : 0.45) * (1 - Math.min(0.45, lift * 0.13));
    this.renderer.render(this.scene, this.camera);
  }

  dispose(): void {
    this.scene.environment?.dispose();
    this.contact.material.map?.dispose();
    this.renderer.dispose();
  }
}
