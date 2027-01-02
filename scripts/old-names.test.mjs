import { afterEach, describe, expect, test } from 'bun:test';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { checkOldNames, OLD_NAMES_LIST } from './old-names.mjs';

const roots = [];
afterEach(() => roots.splice(0).forEach((root) => rmSync(root, { recursive: true, force: true })));

function repo(list, files) {
  const root = mkdtempSync(join(tmpdir(), 'old-names-'));
  roots.push(root);
  execFileSync('git', ['init', '--quiet'], { cwd: root });
  for (const [path, text] of Object.entries({
    [OLD_NAMES_LIST]: JSON.stringify({ history: [], identifiers: [], ...list }),
    ...files,
  })) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
}

describe('old name guard', () => {
  test('finds an old name in text, in camel case and in a file name', () => {
    const root = repo(
      {},
      { 'a.ts': "const kivoriTitle = 'oldBuoy';", 'src/pip/x.ts': 'export {};' },
    );
    const found = checkOldNames(root);
    expect(found).toHaveLength(2);
    expect(found.join('\n')).toContain('a.ts:1: kivori, Buoy');
    expect(found.join('\n')).toContain('src/pip/x.ts: old name in the file name');
  });

  test('leaves history, listed identifiers and other words alone', () => {
    const root = repo(
      {
        history: [{ path: 'docs/old/', reason: 'history' }],
        identifiers: [{ text: 'KIVORI-FW-', reason: 'marker' }],
      },
      { 'docs/old/a.md': 'Kivori', 'b.rs': 'b"KIVORI-FW-VERSION:"; LifeBuoy; pipeline' },
    );
    expect(checkOldNames(root)).toEqual([]);
  });

  test('keeps the list honest: unused entries and entries outside their paths fail', () => {
    const root = repo(
      { identifiers: [{ text: 'Kivori', paths: ['a.md'], reason: 'history' }] },
      { 'b.md': 'Kivori' },
    );
    expect(checkOldNames(root)).toEqual([
      'b.md:1: Kivori: Kivori',
      'Kivori: unused old identifier',
    ]);
  });
});
