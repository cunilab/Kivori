import {
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  Color,
  DataTexture,
  Group,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  PlaneGeometry,
  RGBAFormat,
  SRGBColorSpace,
  Vector3,
  type Material,
} from 'three';
import { KEYS, type KeyId, type PartId } from './parts';
import table from './rotary-three-button.json';

// The device as a live 3D object, built from its printed enclosure parts (see
// scripts/bake-device-figure.mjs). Lengths are millimetres on the slanted front face.

type PartName = keyof typeof table;
export type PartGeometry = Record<PartName, BufferGeometry>;

const SHELL = '#232324';
const KNOB = '#131314';
const WHITE = new Color('#e9e7e1');
const CHOSEN = new Color('#4fe8ae');

/** Where each part sits on the face: x, y, and the height of its top. */
const PLACE: Record<PartId, readonly [number, number, number]> = {
  knob: [43, 40, 16.2],
  button1: [25, 11, 5.2],
  button2: [43, 11, 5.2],
  button3: [61, 11, 5.2],
  screen: [43, 78, 5.4],
};
const CAP: Record<KeyId, PartName> = {
  button1: 'CapLeft',
  button2: 'CapMiddle',
  button3: 'CapRight',
};
const PRINT_TOP = 5.03;
const KNOB_TOP = 16.14;

/** Unpacks the baked file: 16-bit positions, 8-bit normals and 16-bit indices per part. */
export function readParts(file: ArrayBuffer): PartGeometry {
  const parts = Object.entries(table).map(([name, part]) => {
    const packed = new Int16Array(file, part.positionAt, part.vertices * 3);
    const packedNormals = new Int8Array(file, part.normalAt, part.vertices * 3);
    const position = Float32Array.from(
      packed,
      (value, i) => (value / 32767) * part.size + part.min[i % 3]!,
    );
    const normal = Float32Array.from(packedNormals, (value) => value / 127);
    const geometry = new BufferGeometry();
    geometry.setAttribute('position', new BufferAttribute(position, 3));
    geometry.setAttribute('normal', new BufferAttribute(normal, 3));
    geometry.setIndex(new BufferAttribute(new Uint16Array(file, part.indexAt, part.indices), 1));
    return [name, geometry] as const;
  });
  return Object.fromEntries(parts) as PartGeometry;
}

/** A texture drawn with a 2D canvas. `push` hands the drawing over to the graphics card. */
export interface Ink {
  context: CanvasRenderingContext2D;
  size: number;
  texture: DataTexture;
  push: () => void;
}

export function makeInk(size: number): Ink {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) throw new Error('No 2D canvas.');
  const pixels = new Uint8Array(size * size * 4);
  const texture = new DataTexture(pixels, size, size, RGBAFormat);
  texture.colorSpace = SRGBColorSpace;
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.anisotropy = 8;
  return {
    context,
    size,
    texture,
    push() {
      // Canvas rows run down, texture rows run up.
      const { data } = context.getImageData(0, 0, size, size);
      const row = size * 4;
      for (let y = 0; y < size; y++) {
        pixels.set(data.subarray(y * row, (y + 1) * row), (size - 1 - y) * row);
      }
      texture.needsUpdate = true;
    },
  };
}

/** A value on a spring: `to` is where it is pulled, `at` where it is now. */
export class Spring {
  at = 0;
  to = 0;
  speed = 0;
  constructor(
    private readonly pull: number,
    private readonly drag: number,
  ) {}
  /** Moves by `dt` seconds. Returns whether it is still moving. */
  step(dt: number, still: boolean): boolean {
    if (still) {
      this.at = this.to;
      this.speed = 0;
      return false;
    }
    const h = Math.min(dt, 0.05) / 4;
    for (let i = 0; i < 4; i++) {
      this.speed += ((this.to - this.at) * this.pull - this.speed * this.drag) * h;
      this.at += this.speed * h;
    }
    return Math.abs(this.at - this.to) + Math.abs(this.speed) * 0.05 > 0.002;
  }
}

/** A value that glides to `to` without overshoot. */
class Glide {
  at = 0;
  to = 0;
  step(dt: number, still: boolean): boolean {
    const distance = this.to - this.at;
    if (still || Math.abs(distance) < 0.0005) {
      this.at = this.to;
      return false;
    }
    this.at += distance * (1 - Math.exp(-dt * 26));
    return true;
  }
}

interface Key {
  down: Spring;
  tint: Glide;
  print: Ink;
}

/** The figure's moving parts. Set each one's `to`, call `step`, and draw. */
export interface Figure {
  root: Group;
  /** Leaning toward the pointer, in degrees, and the lift off the desk in millimetres. */
  leanX: Spring;
  leanZ: Spring;
  lift: Spring;
  knob: { angle: Glide; down: Spring; tint: Glide; top: Ink; topShown: Glide };
  keys: Record<KeyId, Key>;
  screen: Ink;
  glass: MeshBasicMaterial;
  step: (dt: number, still: boolean) => boolean;
  /** A point on a part at rest, in the scene. */
  rest: (part: PartId, dx?: number, dy?: number) => Vector3;
  dispose: () => void;
}

/** Marks a mesh with the part a pointer on it is on; `body` is the shell. */
export const PART = 'part';

export function makeFigure(parts: PartGeometry): Figure {
  const disposables: { dispose: () => void }[] = [...Object.values(parts)];
  const keep = <T extends { dispose: () => void }>(thing: T): T => {
    disposables.push(thing);
    return thing;
  };
  const plastic = (color: string | Color, roughness: number, clearcoat = 0) =>
    keep(
      new MeshPhysicalMaterial({
        color,
        roughness,
        metalness: 0,
        clearcoat,
        clearcoatRoughness: 0.4,
        envMapIntensity: 0.55,
      }),
    );
  const mesh = (geometry: BufferGeometry, material: Material, part: PartId | 'body'): Mesh => {
    const made = new Mesh(geometry, material);
    made.castShadow = made.receiveShadow = true;
    made.userData[PART] = part;
    return made;
  };
  /** A flat picture lying on a part. */
  const decal = (ink: Ink, width: number, part: PartId, transparent: boolean): Mesh => {
    keep(ink.texture);
    const material = keep(
      new MeshBasicMaterial({
        map: ink.texture,
        transparent,
        depthWrite: !transparent,
        toneMapped: false,
        polygonOffset: transparent,
        polygonOffsetFactor: -2,
        polygonOffsetUnits: -2,
      }),
    );
    const made = new Mesh(keep(new PlaneGeometry(width, width)), material);
    made.userData[PART] = part;
    return made;
  };

  const root = new Group();
  // The face frame: laid flat, tipped to the enclosure's slant, and centred on the desk.
  const face = new Group();
  face.matrixAutoUpdate = false;
  face.matrix
    .makeTranslation(-43, 0, 47.5)
    .multiply(new Matrix4().makeRotationX(-Math.PI / 2))
    .multiply(new Matrix4().makeTranslation(0, 0, 3))
    .multiply(new Matrix4().makeRotationX(Math.atan(12 / 95)))
    .multiply(new Matrix4().makeTranslation(0, 0, 18.8));
  root.add(face);

  const shell = plastic(SHELL, 0.52);
  const white = plastic(WHITE, 0.55);
  face.add(
    mesh(parts.Shell, shell, 'body'),
    mesh(parts.DisplayCowl, shell, 'body'),
    mesh(parts.DisplayBezel, white, 'screen'),
    mesh(parts.HaloDiffuser, white, 'body'),
    mesh(parts.BackPlate, white, 'body'),
  );

  const screen = makeInk(512);
  const glassMesh = decal(screen, 23.4, 'screen', false);
  glassMesh.position.set(PLACE.screen[0], PLACE.screen[1], 3.3);
  const behind = new Mesh(
    keep(new PlaneGeometry(27, 27)),
    keep(new MeshBasicMaterial({ color: '#000' })),
  );
  behind.position.set(PLACE.screen[0], PLACE.screen[1], 3.2);
  face.add(glassMesh, behind);

  const [knobX, knobY] = PLACE.knob;
  const turning = new Group();
  turning.position.set(knobX, knobY, 0);
  const capMaterial = plastic(WHITE, 0.55);
  const mark = mesh(keep(new BoxGeometry(1.1, 5, 0.12)), plastic('#2b2b2c', 0.6), 'knob');
  mark.position.set(0, 11.6, 16.12);
  turning.add(
    mesh(keep(parts.Knob.clone().translate(-knobX, -knobY, 0)), plastic(KNOB, 0.36, 0.25), 'knob'),
    mesh(keep(parts.KnobCap.clone().translate(-knobX, -knobY, 0)), capMaterial, 'knob'),
    mark,
  );
  const top = makeInk(256);
  const topMesh = decal(top, 31, 'knob', true);
  topMesh.position.set(knobX, knobY, KNOB_TOP);
  face.add(turning, topMesh);

  const moving = KEYS.map((id) => {
    const group = new Group();
    const material = plastic(WHITE, 0.55);
    const print = makeInk(256);
    const printMesh = decal(print, 10.6, id, true);
    printMesh.position.set(PLACE[id][0], PLACE[id][1], PRINT_TOP);
    group.add(mesh(parts[CAP[id]], material, id), printMesh);
    face.add(group);
    const key: Key = { down: new Spring(1500, 46), tint: new Glide(), print };
    return { id, group, material, key };
  });
  const keys = Object.fromEntries(moving.map(({ id, key }) => [id, key])) as Record<KeyId, Key>;

  const leanX = new Spring(130, 17);
  const leanZ = new Spring(130, 17);
  const lift = new Spring(190, 19);
  const knob = {
    angle: new Glide(),
    down: new Spring(1500, 46),
    tint: new Glide(),
    top,
    topShown: new Glide(),
  };
  const glass = glassMesh.material as MeshBasicMaterial;
  const topMaterial = topMesh.material as MeshBasicMaterial;

  return {
    root,
    leanX,
    leanZ,
    lift,
    knob,
    keys,
    screen,
    glass,
    step(dt, still) {
      if (still) leanX.to = leanZ.to = lift.to = 0;
      let moves = false;
      for (const value of [
        leanX,
        leanZ,
        lift,
        ...Object.values(knob),
        ...moving.flatMap(({ key }) => [key.down, key.tint]),
      ]) {
        if (value instanceof Spring || value instanceof Glide)
          moves = value.step(dt, still) || moves;
      }
      root.rotation.set((leanX.at * Math.PI) / 180, 0, (leanZ.at * Math.PI) / 180);
      // A leaning figure is raised so its low edge stays on the desk.
      root.position.y = Math.max(0, lift.at) + Math.abs(leanX.at) * 0.85 + Math.abs(leanZ.at) * 0.8;
      turning.rotation.z = -knob.angle.at;
      turning.position.z = -knob.down.at;
      capMaterial.color.lerpColors(WHITE, CHOSEN, knob.tint.at);
      topMaterial.opacity = knob.topShown.at;
      topMesh.position.z = KNOB_TOP - knob.down.at;
      for (const { group, material, key } of moving) {
        group.position.z = -key.down.at;
        material.color.lerpColors(WHITE, CHOSEN, key.tint.at);
      }
      return moves;
    },
    rest(part, dx = 0, dy = 0) {
      const [x, y, z] = PLACE[part];
      return new Vector3(x + dx, y + dy, z).applyMatrix4(face.matrix);
    },
    dispose() {
      for (const thing of disposables) thing.dispose();
    },
  };
}
