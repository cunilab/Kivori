#!/usr/bin/env node
// Bakes the printed enclosure parts into the figure the desktop app draws for the
// `rotary-three-button` control layout: one quantized binary and a small table that describes it.
//
//   cd apps/desktop && node scripts/bake-device-figure.mjs
//
// Input:  hardware/enclosure-v7/export/*.stl (each part as it lies on the print bed)
// Output: src/components/live-device/rotary-three-button.{bin,json}
//
// Every part is moved into one frame: millimetres on the slanted front face, x to the right, y up
// the face, z out of it. Positions are 16-bit and normals 8-bit, which keeps the file near 0.6 MB.

import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { MathUtils, Matrix4 } from 'three';
import { STLLoader } from 'three/examples/jsm/loaders/STLLoader.js';
import { mergeVertices, toCreasedNormals } from 'three/examples/jsm/utils/BufferGeometryUtils.js';

const HERE = dirname(fileURLToPath(import.meta.url));
const SOURCE = join(HERE, '../../../hardware/enclosure-v7/export');
const TARGET = join(HERE, '../src/components/live-device/rotary-three-button');

/** The front face leans back this much over the back plate. */
const SLANT = Math.atan(12 / 95);

/** Turns a part that was printed face down back over, then puts it where it is mounted. */
const faceDown = (x, y, z) => new Matrix4().set(1, 0, 0, x, 0, -1, 0, y, 0, 0, -1, z, 0, 0, 0, 1);

const PLACEMENT = {
  Shell: faceDown(-3.13198, 98.28077, 0),
  DisplayCowl: faceDown(14, 93, 4.5),
  DisplayBezel: faceDown(29, 92, 5.3),
  HaloDiffuser: faceDown(22, 61, 0.6),
  BackPlate: new Matrix4()
    .makeRotationX(-SLANT)
    .multiply(new Matrix4().makeTranslation(-3.13198, 0.39045, -21.65179)),
  Knob: faceDown(25, 58, 15.3),
  KnobCap: faceDown(27.5, 55.5, 16.1),
  CapLeft: faceDown(17.4, 18.6, 5),
  CapMiddle: faceDown(35.4, 18.6, 5),
  CapRight: faceDown(53.4, 18.6, 5),
};

const chunks = [];
let length = 0;
/** Appends a typed array on a 4-byte boundary and returns where it starts. */
function append(array) {
  const padding = (4 - (length % 4)) % 4;
  chunks.push(Buffer.alloc(padding), Buffer.from(array.buffer, array.byteOffset, array.byteLength));
  const start = length + padding;
  length = start + array.byteLength;
  return start;
}

const table = {};
for (const [name, placement] of Object.entries(PLACEMENT)) {
  const file = readFileSync(join(SOURCE, `${name}.stl`));
  let geometry = new STLLoader().parse(
    file.buffer.slice(file.byteOffset, file.byteOffset + file.length),
  );
  geometry.applyMatrix4(placement);
  geometry.deleteAttribute('normal');
  geometry = toCreasedNormals(mergeVertices(geometry, 1e-3).toNonIndexed(), MathUtils.degToRad(35));
  geometry.computeBoundingBox();
  const { min, max } = geometry.boundingBox;
  const size = Math.max(max.x - min.x, max.y - min.y, max.z - min.z);
  const position = geometry.attributes.position;
  const normal = geometry.attributes.normal;

  const seen = new Map();
  const positions = [];
  const normals = [];
  const indices = [];
  for (let i = 0; i < position.count; i++) {
    const p = [0, 1, 2].map((axis) =>
      Math.round(((position.array[i * 3 + axis] - min.getComponent(axis)) / size) * 32767),
    );
    const n = [0, 1, 2].map((axis) => Math.round(normal.array[i * 3 + axis] * 127));
    const key = `${p}|${n}`;
    let vertex = seen.get(key);
    if (vertex === undefined) {
      vertex = seen.size;
      seen.set(key, vertex);
      positions.push(...p);
      normals.push(...n);
    }
    indices.push(vertex);
  }
  if (seen.size > 65535) throw new Error(`${name} has too many vertices for 16-bit indices`);
  table[name] = {
    vertices: seen.size,
    indices: indices.length,
    positionAt: append(Int16Array.from(positions)),
    normalAt: append(Int8Array.from(normals)),
    indexAt: append(Uint16Array.from(indices)),
    min: min.toArray().map((value) => Number(value.toFixed(5))),
    size: Number(size.toFixed(5)),
  };
}

const binary = Buffer.concat(chunks);
writeFileSync(`${TARGET}.bin`, binary);
writeFileSync(`${TARGET}.json`, `${JSON.stringify(table, null, 2)}\n`);
console.log(`${Object.keys(table).length} parts, ${binary.length} bytes`);
