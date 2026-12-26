// Builds Buoy and writes .warren/buoy-uf2/buoy.uf2, the file for the RPI-RP2 drive.
// Run from anywhere: `node firmware/buoy/uf2.mjs`. The UF2 layout is the one
// apps/desktop/src-tauri/src/uf2.rs writes for Pip.
import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const FLASH = { start: 0x10000000, end: 0x10200000 };
export const RAM = { start: 0x20000000, size: 264 * 1024 };
export const MAGIC = { start0: 0x0a324655, start1: 0x9e5d5157, end: 0x0ab16f30 };
export const FLAG_FAMILY = 0x2000;
export const FAMILY_RP2040 = 0xe48bff56;
export const PAGE = 256;
export const BLOCK = 512;

/** The `PT_LOAD` segments with file bytes of an ELF32 little-endian ARM image. */
export function segments(elf) {
  if (elf.toString('latin1', 0, 6) !== '\x7fELF\x01\x01' || elf.readUInt16LE(18) !== 40) {
    throw new Error('not a 32-bit little-endian ARM ELF');
  }
  const [offset, size, count] = [
    elf.readUInt32LE(0x1c),
    elf.readUInt16LE(0x2a),
    elf.readUInt16LE(0x2c),
  ];
  return Array.from({ length: count }, (_, i) => offset + i * size)
    .filter((at) => elf.readUInt32LE(at) === 1 && elf.readUInt32LE(at + 16) > 0)
    .map((at) => {
      const [from, address, length] = [4, 12, 16].map((field) => elf.readUInt32LE(at + field));
      if (address < FLASH.start || address + length > FLASH.end) {
        throw new Error(`a segment at 0x${address.toString(16)} is outside flash`);
      }
      return { address, data: elf.subarray(from, from + length) };
    });
}

/** Places each segment at its load address in 256-byte pages, padded with zeros. */
export function toUf2(elf) {
  const pages = new Map();
  for (const { address, data } of segments(elf)) {
    data.forEach((byte, i) => {
      const at = address + i;
      const page = at - (at % PAGE);
      if (!pages.has(page)) pages.set(page, Buffer.alloc(PAGE));
      pages.get(page)[at - page] = byte;
    });
  }
  if (pages.size === 0) throw new Error('nothing to flash');
  const ordered = [...pages].sort(([a], [b]) => a - b);
  const out = Buffer.alloc(ordered.length * BLOCK);
  ordered.forEach(([address, page], number) => {
    const block = out.subarray(number * BLOCK, (number + 1) * BLOCK);
    [
      MAGIC.start0,
      MAGIC.start1,
      FLAG_FAMILY,
      address,
      PAGE,
      number,
      ordered.length,
      FAMILY_RP2040,
    ].forEach((word, i) => block.writeUInt32LE(word, i * 4));
    page.copy(block, 32);
    block.writeUInt32LE(MAGIC.end, BLOCK - 4);
  });
  return out;
}

/** Flash and RAM use from the section and symbol tables. */
export function sizes(elf) {
  const [table, size, count, names] = [
    elf.readUInt32LE(0x20),
    elf.readUInt16LE(0x2e),
    elf.readUInt16LE(0x30),
    elf.readUInt16LE(0x32),
  ];
  const headers = Array.from({ length: count }, (_, i) => {
    const at = table + i * size;
    const word = (field) => elf.readUInt32LE(at + field * 4);
    return {
      name: word(0),
      type: word(1),
      address: word(3),
      offset: word(4),
      size: word(5),
      link: word(6),
    };
  });
  const text = (strings, at) =>
    elf.toString('latin1', strings.offset + at, elf.indexOf(0, strings.offset + at));
  const inRam = (address) => address >= RAM.start && address < RAM.start + RAM.size;
  const sections = headers
    .filter((s) => s.size > 0 && inRam(s.address))
    .map((s) => ({ name: text(headers[names], s.name), size: s.size, end: s.address + s.size }));
  const symbols = headers.find((s) => s.type === 2);
  let largest = { name: '', size: 0 };
  for (let at = symbols.offset; at < symbols.offset + symbols.size; at += 16) {
    const [address, length] = [elf.readUInt32LE(at + 4), elf.readUInt32LE(at + 8)];
    if (inRam(address) && length > largest.size) {
      largest = { name: text(headers[symbols.link], elf.readUInt32LE(at)), size: length };
    }
  }
  const staticEnd = Math.max(RAM.start, ...sections.map((s) => s.end));
  return {
    flash: segments(elf).reduce((sum, s) => sum + s.data.length, 0),
    sections,
    largest,
    staticRam: staticEnd - RAM.start,
    // One stack, from the top of RAM down to the statics.
    stackRoom: RAM.start + RAM.size - staticEnd,
  };
}

function build(folder) {
  const cargo = spawnSync(
    'cargo',
    [
      'build',
      '--locked',
      '-j',
      '3',
      '--release',
      '--target',
      'thumbv6m-none-eabi',
      '--features',
      'embedded',
      '--message-format=json-render-diagnostics',
    ],
    { cwd: folder, stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer: 1 << 26 },
  );
  if (cargo.status !== 0) throw new Error('the firmware did not build');
  return cargo.stdout
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .findLast((message) => message.executable).executable;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const folder = fileURLToPath(new URL('.', import.meta.url));
  const elf = readFileSync(build(folder));
  const uf2 = toUf2(elf);
  const destination = new URL('../../.warren/buoy-uf2/', import.meta.url);
  mkdirSync(destination, { recursive: true });
  const out = fileURLToPath(new URL('buoy.uf2', destination));
  writeFileSync(out, uf2);
  const use = sizes(elf);
  console.log(`${out}: ${uf2.length} bytes, ${uf2.length / BLOCK} blocks`);
  console.log(`flash image ${use.flash} of ${FLASH.end - FLASH.start} bytes`);
  console.log(
    `static RAM ${use.staticRam} of ${RAM.size} bytes (${use.sections
      .map((s) => `${s.name} ${s.size}`)
      .join(', ')})`,
  );
  console.log(`largest static buffer ${use.largest.size} bytes; stack room ${use.stackRoom} bytes`);
}
