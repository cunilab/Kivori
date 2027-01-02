// The names used before the rename may appear only where they describe history or where old
// installs, devices and releases still need them. `old-names.json` is that list.
import { execFileSync } from 'node:child_process';
import { existsSync, lstatSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

export const OLD_NAMES_LIST = 'scripts/old-names.json';
// The list, this check and its test spell the old names out.
const OWN_FILES = [OLD_NAMES_LIST, 'scripts/old-names.mjs', 'scripts/old-names.test.mjs'];

const OLD_NAME =
  /kivori|buoy|(?<![a-z])pip(?![a-z])|(?<![a-z])pala(?![a-z])|(?<![a-z0-9])kv-[a-z][0-9]/gi;

// `LifeBuoy` is an icon's name, and camelCase hides a word from the lookarounds above.
const readable = (text) => text.replace(/life-?buoy/gi, ' ').replace(/([a-z])([A-Z])/g, '$1 $2');

/** Every old name in `root` that the list does not allow, and every list entry no longer used. */
export function checkOldNames(root) {
  const list = JSON.parse(readFileSync(join(root, OLD_NAMES_LIST), 'utf8'));
  const entries = [...list.history, ...list.identifiers];
  if (entries.some((entry) => typeof entry.reason !== 'string' || !entry.reason.trim()))
    throw new Error('Each old name entry needs a reason');
  const history = list.history.map((entry) => ({ ...entry, seen: false }));
  // Longest first, so that a short identifier cannot break a longer one apart.
  const identifiers = list.identifiers
    .map((entry) => ({ ...entry, seen: false }))
    .sort((a, b) => b.text.length - a.text.length);
  const paths = execFileSync(
    'git',
    ['ls-files', '--cached', '--others', '--exclude-standard', '-z'],
    {
      cwd: root,
      maxBuffer: 16 * 1024 * 1024,
    },
  )
    .toString()
    .split('\0')
    .filter((path) => path && !OWN_FILES.includes(path));

  const violations = [];
  for (const path of paths) {
    const absolute = join(root, path);
    if (!existsSync(absolute) || !lstatSync(absolute).isFile()) continue;
    const kept = history.find((entry) =>
      entry.path.endsWith('/') ? path.startsWith(entry.path) : path === entry.path,
    );
    if (kept) {
      kept.seen = true;
      continue;
    }
    if (readable(path).match(OLD_NAME)) violations.push(`${path}: old name in the file name`);
    const data = readFileSync(absolute);
    if (data.includes(0)) continue;
    for (const [index, line] of data.toString().split('\n').entries()) {
      let rest = line;
      for (const entry of identifiers) {
        if (entry.paths && !entry.paths.includes(path)) continue;
        if (!rest.includes(entry.text)) continue;
        entry.seen = true;
        rest = rest.split(entry.text).join(' ');
      }
      const hits = readable(rest).match(OLD_NAME);
      if (hits) violations.push(`${path}:${index + 1}: ${hits.join(', ')}: ${line.trim()}`);
    }
  }
  for (const entry of history)
    if (!entry.seen) violations.push(`${entry.path}: unused history path`);
  for (const entry of identifiers)
    if (!entry.seen) violations.push(`${entry.text}: unused old identifier`);
  return violations;
}
