// Checks the file the owner flashes. Run `node uf2.mjs` first, then `node --test uf2.test.mjs`.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { BLOCK, FAMILY_RP2040, FLAG_FAMILY, FLASH, MAGIC, PAGE, RAM, toUf2 } from './uf2.mjs';

const file =
  process.env.SOLMARIN_BOBBER_UF2_TEST_PATH ?? new URL('./target/bobber.uf2', import.meta.url);

function blocks(uf2) {
  assert.equal(uf2.length % BLOCK, 0);
  return Array.from({ length: uf2.length / BLOCK }, (_, i) => {
    const block = uf2.subarray(i * BLOCK, (i + 1) * BLOCK);
    const word = (at) => block.readUInt32LE(at);
    return {
      magic: [word(0), word(4), word(BLOCK - 4)],
      flags: word(8),
      address: word(12),
      length: word(16),
      number: word(20),
      total: word(24),
      family: word(28),
      data: block.subarray(32, 32 + PAGE),
    };
  });
}

/** CRC-32/MPEG-2, the checksum the RP2040 ROM wants over the first 252 bytes of flash. */
function crc32Mpeg2(data) {
  let crc = 0xffffffff;
  for (const byte of data) {
    crc ^= byte << 24;
    for (let bit = 0; bit < 8; bit++) crc = crc & 0x80000000 ? (crc << 1) ^ 0x04c11db7 : crc << 1;
    crc >>>= 0;
  }
  return crc >>> 0;
}

test('the checksum function is CRC-32/MPEG-2', () => {
  assert.equal(crc32Mpeg2(Buffer.from('123456789')), 0x0376e6e7);
});

test('the generated Bobber UF2 contains a complete RP2040 image and Bobber identity', () => {
  assert.ok(existsSync(file), 'bobber.uf2 is missing. Run `node firmware/bobber/uf2.mjs` first.');
  const all = blocks(readFileSync(file));
  assert.ok(all.length > 1);
  all.forEach((block, i) => {
    assert.deepEqual(block.magic, [MAGIC.start0, MAGIC.start1, MAGIC.end]);
    assert.equal(block.flags, FLAG_FAMILY);
    assert.equal(block.family, FAMILY_RP2040);
    assert.equal(block.length, PAGE);
    assert.equal(block.number, i);
    assert.equal(block.total, all.length);
    // One unbroken image from the start of flash.
    assert.equal(block.address, FLASH.start + i * PAGE);
    assert.ok(block.address + PAGE <= FLASH.end);
  });
  const boot = all[0].data;
  assert.equal(crc32Mpeg2(boot.subarray(0, 252)), boot.readUInt32LE(252), 'boot2 checksum');
  // The vector table behind it: the stack starts at the top of RAM and reset points into flash.
  const vectors = all[1].data;
  assert.equal(vectors.readUInt32LE(0), RAM.start + RAM.size);
  const reset = vectors.readUInt32LE(4);
  assert.equal(reset & 1, 1, 'Thumb code');
  assert.ok(reset > FLASH.start + PAGE && reset < FLASH.start + all.length * PAGE);
  const image = Buffer.concat(all.map((block) => block.data)).toString('latin1');
  assert.match(image, /KIVORI-FW-IDENTITY:p=2;b=2;v=\d+\.\d+\.\d+;m=0\.6\0/);
});

/** A small ELF with these `[address, bytes]` segments. */
function elf(parts) {
  const header = Buffer.alloc(52 + parts.length * 32);
  header.write('\x7fELF\x01\x01', 'latin1');
  header.writeUInt16LE(40, 18);
  header.writeUInt32LE(52, 0x1c);
  header.writeUInt16LE(32, 0x2a);
  header.writeUInt16LE(parts.length, 0x2c);
  let offset = header.length;
  parts.forEach(([address, data], i) => {
    const at = 52 + i * 32;
    [1, offset, address, address, data.length].forEach((w, f) =>
      header.writeUInt32LE(w, at + f * 4),
    );
    offset += data.length;
  });
  return Buffer.concat([header, ...parts.map(([, data]) => data)]);
}

test('segments sharing a page merge and the rest of a page is zero', () => {
  const all = blocks(
    toUf2(
      elf([
        [FLASH.start + 2, Buffer.from([1, 2])],
        [FLASH.start + 250, Buffer.alloc(10, 3)],
      ]),
    ),
  );
  assert.deepEqual(
    all.map((b) => b.address),
    [FLASH.start, FLASH.start + PAGE],
  );
  assert.deepEqual([...all[0].data.subarray(0, 5)], [0, 0, 1, 2, 0]);
  assert.deepEqual([...all[1].data.subarray(0, 5)], [3, 3, 3, 3, 0]);
});

test('an image that leaves flash is refused', () => {
  assert.throws(() => toUf2(elf([[RAM.start, Buffer.from([1])]])), /outside flash/);
  assert.throws(() => toUf2(elf([])), /nothing to flash/);
});
