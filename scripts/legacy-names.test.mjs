// What an installed Kivori 0.3.1 relies on to update itself into Solmarin.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { LEGACY_FIRMWARE_DIRS, renameNote } from './legacy-names.mjs';

const tauri = new URL('../apps/desktop/src-tauri/', import.meta.url);
const read = (path) => readFileSync(new URL(path, tauri), 'utf8').replace(/\r\n/g, '\n');

// The public key Kivori 0.3.1 carries. It accepts an update only when signed with its private half.
const KIVORI_PUBKEY =
  'dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEI1MzI0MkNFNzkzMDREMTcKUldRWFRUQjV6a0l5dFpzYWI4Yk45dlhBOGx5dFdZMmVPeFM1bEZ6WDhWSnRITklsZStNRnNFRGkK';

const macro = (source, name) => {
  const found = new RegExp(`!macro ${name}\\b[^\\n]*\\n([\\s\\S]*?)\\n!macroend`).exec(source);
  assert.ok(found, `macro ${name}`);
  return found[1];
};

test('the updater keeps the signing key and asks the renamed repository', () => {
  const release = JSON.parse(read('tauri.release.conf.json'));
  assert.equal(release.plugins.updater.pubkey, KIVORI_PUBKEY);
  assert.deepEqual(release.plugins.updater.endpoints, [
    'https://github.com/cunilab/Solmarin/releases/latest/download/latest.json',
  ]);
  assert.equal(release.bundle.windows.nsis.installerHooks, 'nsis/hooks.nsh');
});

test('installing Solmarin replaces an installed Kivori', () => {
  const hooks = read('nsis/hooks.nsh');
  assert.match(hooks, /!include "\$\{__FILEDIR__\}\\legacy\.nsh"/);
  assert.match(macro(hooks, 'NSIS_HOOK_PREINSTALL'), /STOP_EARLIER_APP/);
  assert.match(macro(hooks, 'NSIS_HOOK_POSTINSTALL'), /REPLACE_EARLIER_APP/);

  const legacy = read('nsis/legacy.nsh');
  const replace = macro(legacy, 'REPLACE_EARLIER_APP');
  const remove = macro(legacy, 'REMOVE_EARLIER_FILES');
  assert.match(replace, /!insertmacro REMOVE_EARLIER_FILES/);
  // Every file releases 0.1.0 to 0.3.1 installed: one left behind keeps the old folder.
  for (const file of ['${OLD_BINARY}', 'espflash.exe', 'uninstall.exe', 'THIRD_PARTY_NOTICES.md']) {
    assert.ok(remove.includes(`Delete "$R9\\${file}"`), file);
  }
  assert.match(replace, /DeleteRegKey HKCU "\$\{OLD_UNINSTKEY\}"/);
  for (const folder of ['$DESKTOP', '$SMPROGRAMS']) {
    assert.ok(replace.includes(`REPLACE_EARLIER_SHORTCUT "${folder}"`), folder);
  }
  // Never a whole folder, and never the settings or the autostart entry the app carries over:
  // only "Delete app data" in the uninstaller does that to the settings.
  const installing = [`REMOVE_TREE_KEEPING_LINK_TARGETS FOLDER`, 'REMOVE_EARLIER_APP_DATA'].reduce(
    (text, name) => text.replace(macro(legacy, name), ''),
    legacy,
  );
  assert.doesNotMatch(installing, /^\s*(RMDir \/r|nsExec::)/im);
  assert.doesNotMatch(installing, /LOCALAPPDATA\\id\./);
  assert.doesNotMatch(replace, /CurrentVersion\\Run"/);
});

// Each instruction of a macro with the LogicLib conditions it runs under.
const guarded = (body) => {
  const stack = [];
  const found = [];
  for (const raw of body.split('\n')) {
    const line = raw.trim();
    const [, keyword, rest = ''] = /^\$\{(\w+)\}\s*(.*)$/.exec(line) ?? [];
    if (keyword === 'If') stack.push([rest]);
    else if (keyword === 'IfNot') stack.push([`not ${rest}`]);
    else if (keyword === 'AndIf') stack.at(-1).push(rest);
    else if (keyword === 'AndIfNot') stack.at(-1).push(`not ${rest}`);
    else if (keyword === 'ElseIf') stack.push([rest, ...stack.pop().map((c) => `else of ${c}`)]);
    else if (keyword === 'ElseIfNot')
      stack.push([`not ${rest}`, ...stack.pop().map((c) => `else of ${c}`)]);
    else if (keyword === 'EndIf') stack.pop();
    else if (line && !line.startsWith(';')) found.push({ line, when: stack.flat() });
  }
  return found;
};
const under = (body, start) => {
  const found = guarded(body).filter(({ line }) => line.startsWith(start));
  assert.ok(found.length, start);
  return found.map(({ when }) => when);
};
// Each part, somewhere after the one before it.
const orderOf = (text, ...parts) => {
  let from = 0;
  for (const part of parts) {
    const at = text.indexOf(part, from);
    assert.ok(at >= 0, `${part} is missing, or comes too early`);
    from = at + part.length;
  }
};

test('the old program is looked for in every place that names its folder', () => {
  const legacy = read('nsis/legacy.nsh');
  orderOf(
    macro(legacy, 'READ_EARLIER_FOLDER'),
    '${OLD_UNINSTKEY}" "InstallLocation"',
    'Software\\cunilab\\${OLD_PRODUCT}',
    'Software\\immer\\${OLD_PRODUCT}',
    '$LOCALAPPDATA\\${OLD_PRODUCT}',
  );
});

test('the uninstall entry and uninstall.exe go only once the old program is gone', () => {
  const legacy = read('nsis/legacy.nsh');
  const remove = macro(legacy, 'REMOVE_EARLIER_FILES');
  orderOf(remove, 'Delete "$R9\\${OLD_BINARY}"', 'Sleep 500', 'Delete "$R9\\uninstall.exe"');
  // The program is removed from the new app's own folder too.
  for (const when of under(remove, 'Delete "$R9\\${OLD_BINARY}"')) assert.deepEqual(when, []);
  const [uninstaller] = under(remove, 'Delete "$R9\\uninstall.exe"');
  assert.ok(uninstaller.includes('else of ${FileExists} "$R9\\${OLD_BINARY}"'));
  for (const when of under(macro(legacy, 'REPLACE_EARLIER_APP'), 'DeleteRegKey')) {
    assert.deepEqual(when, ['$R6 == ""']);
  }
});

test('the new app in the folder keeps its uninstaller, however the folder is spelled', () => {
  const remove = macro(read('nsis/legacy.nsh'), 'REMOVE_EARLIER_FILES');
  // Two spellings of one folder differ as text; the new app being there does not.
  assert.doesNotMatch(remove, /\$INSTDIR/);
  for (const file of ['uninstall.exe', 'THIRD_PARTY_NOTICES.md']) {
    const [when] = under(remove, `Delete "$R9\\${file}"`);
    assert.ok(when.includes('not ${FileExists} "$R9\\${MAINBINARYNAME}.exe"'), file);
  }
});

test('no Kivori entry is left to remove the new app', () => {
  const remove = macro(read('nsis/legacy.nsh'), 'REMOVE_EARLIER_FILES');
  // With the new app in Kivori's folder, uninstall.exe there is its own: the entry goes, even while
  // Kivori's program cannot be removed.
  assert.deepEqual(under(remove, 'DeleteRegKey HKCU "${OLD_UNINSTKEY}"'), [
    ['${FileExists} "$R9\\${MAINBINARYNAME}.exe"'],
  ]);
  assert.doesNotMatch(remove, /DeleteRegKey.*Software\\(cunilab|immer)/);
});

test('a pinned icon is unpinned before its shortcut goes', () => {
  orderOf(
    macro(read('nsis/legacy.nsh'), 'REPLACE_EARLIER_SHORTCUT'),
    'UnpinShortcut "${FOLDER}\\${OLD_PRODUCT}.lnk"',
    'Delete "${FOLDER}\\${OLD_PRODUCT}.lnk"',
    'CreateShortcut',
  );
});

test('an update keeps the place chosen for the old app, and only for a first install', () => {
  const [when] = under(macro(read('nsis/legacy.nsh'), 'KEEP_EARLIER_PLACE'), 'StrCpy $INSTDIR');
  for (const condition of [
    '$UpdateMode = 1',
    '$R9 != "$LOCALAPPDATA\\${OLD_PRODUCT}"',
    '$INSTDIR == "$LOCALAPPDATA\\${PRODUCTNAME}"',
    '$R8 == ""',
    'not ${FileExists} "$R8\\${PRODUCTNAME}\\*.*"',
  ]) {
    assert.ok(when.includes(condition), condition);
  }
});

test('"Delete app data" takes the old settings too, never during an update', () => {
  const hooks = read('nsis/hooks.nsh');
  assert.match(macro(hooks, 'NSIS_HOOK_POSTUNINSTALL'), /REMOVE_EARLIER_APP_DATA/);
  const data = macro(read('nsis/legacy.nsh'), 'REMOVE_EARLIER_APP_DATA');
  const removals = under(data, '!insertmacro REMOVE_TREE_KEEPING_LINK_TARGETS');
  assert.equal(removals.length, 4);
  for (const when of removals) {
    assert.ok(when.includes('$DeleteAppDataCheckboxState = 1'));
    assert.ok(when.includes('$UpdateMode <> 1'));
    assert.ok(when.includes('not ${FileExists} "$R9\\${OLD_BINARY}"'));
  }
});

test('a real uninstall removes the install record and an empty publisher key', () => {
  const hooks = read('nsis/hooks.nsh');
  const uninstall = macro(hooks, 'NSIS_HOOK_POSTUNINSTALL');
  const product = 'DeleteRegKey HKCU "${MANUPRODUCTKEY}"';
  const publisher = 'DeleteRegKey /ifempty HKCU "${MANUKEY}"';
  orderOf(uninstall, product, publisher);
  for (const instruction of [product, publisher, '!insertmacro REMOVE_EARLIER_AUTOSTART'])
    assert.deepEqual(under(uninstall, instruction), [['$UpdateMode <> 1']]);
});

// The removal as the installer runs it, on throwaway folders. NSIS's own RMDir /r would follow the
// junction and empty the folder it points at.
test(
  'removing old app data never reaches through a junction',
  { skip: process.platform !== 'win32' && 'Windows only' },
  (t) => {
    const remove = macro(read('nsis/legacy.nsh'), 'REMOVE_TREE_KEEPING_LINK_TARGETS FOLDER');
    assert.doesNotMatch(remove, /^\s*RMDir/m);
    const command = /nsExec::Exec '"\$SYSDIR\\cmd\.exe" \/c (rd [^"]*)"\$\{FOLDER\}"'/.exec(remove);
    assert.ok(command, 'the removal command');

    const root = mkdtempSync(join(tmpdir(), 'old app data '));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const precious = join(root, 'elsewhere', 'precious.txt');
    mkdirSync(join(root, 'elsewhere'));
    writeFileSync(precious, 'keep');
    mkdirSync(join(root, 'settings', 'sub'), { recursive: true });
    writeFileSync(join(root, 'settings', 'config.json'), 'x');
    writeFileSync(join(root, 'settings', 'sub', 'read-only.txt'), 'x', { mode: 0o444 });
    symlinkSync(join(root, 'elsewhere'), join(root, 'settings', 'sub', 'link'), 'junction');
    symlinkSync(join(root, 'elsewhere'), join(root, 'moved settings'), 'junction');

    for (const folder of ['settings', 'moved settings']) {
      execFileSync(join(process.env.SystemRoot, 'System32', 'cmd.exe'), [
        '/c',
        ...command[1].trim().split(' '),
        join(root, folder),
      ]);
      assert.ok(!existsSync(join(root, folder)), folder);
      assert.equal(readFileSync(precious, 'utf8'), 'keep', folder);
    }
  },
);

// The steps as Tauri's own installer script has them, macros expanded. Needs the script and the
// makensis a local `tauri build` leaves behind; the setup it compiles is never run.
test('the compiled installer does its steps in order', (t) => {
  const makensis = join(process.env.LOCALAPPDATA ?? '', 'tauri/NSIS/makensis.exe');
  const generated = ['release', 'debug']
    .map((kind) => fileURLToPath(new URL(`../target/${kind}/nsis/x64/`, import.meta.url)))
    .find((folder) => existsSync(join(folder, 'installer.nsi')));
  if (!existsSync(makensis) || !generated) {
    const why = 'no generated installer on this machine: build one with `tauri build`';
    // A skipped test is easy to miss in a CI log.
    if (process.env.GITHUB_ACTIONS)
      console.log(`::warning::installer step order not checked, ${why}`);
    return t.skip(why);
  }

  const folder = mkdtempSync(join(tmpdir(), 'installer-steps-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  for (const file of readdirSync(generated).filter((name) => /\.ns[ih]$/.test(name))) {
    copyFileSync(join(generated, file), join(folder, file));
  }
  const listing = execFileSync(makensis, ['/V4', '/INPUTCHARSET', 'UTF8', 'installer.nsi'], {
    cwd: folder,
    encoding: 'latin1',
    maxBuffer: 64 * 1024 * 1024,
  });
  const section = (name) => {
    const from = listing.indexOf(`Section: "${name}"`);
    assert.ok(from >= 0, name);
    return listing.slice(from, listing.indexOf('SectionEnd', from));
  };
  const key = 'DeleteRegKey: HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Kivori';
  orderOf(
    section('Install'),
    '$R9\\kivori-desktop.exe', // stopped
    'File: "solmarin-desktop.exe"',
    'WriteUninstaller:',
    'Delete: "$R9\\kivori-desktop.exe"',
    'Sleep: 500 ms',
    'Delete: "$R9\\uninstall.exe"',
    'SHCreateItemFromParsingName(ws, p0, g "{43826d1e-e718-42ee-bc55-a1e261c37bfe}", *p0r1) $DESKTOP\\Kivori.lnk',
    'Delete: "$DESKTOP\\Kivori.lnk"',
    key,
  );
  orderOf(
    section('Uninstall'),
    'RMDir: /r "$LOCALAPPDATA\\id.cunilab.solmarin"',
    'rd /s /q "$LOCALAPPDATA\\id.cunilab.kivori"',
    'rd /s /q "$LOCALAPPDATA\\id.immer.kivori"',
  );
  assert.doesNotMatch(section('Uninstall'), /RMDir: \/r "[^"]*kivori"/);
});

test('the first release under the new name says what to do with the old app', () => {
  for (const before of ['0.1.0', '0.3.1']) {
    const note = renameNote(before);
    assert.match(note, /^### Kivori is now Solmarin\n/);
    assert.match(note, /On a Mac, quit Kivori and move it to the Bin/);
  }
  for (const before of ['0.4.0', '1.0.0', '']) assert.equal(renameNote(before), '');
  const script = readFileSync(new URL('./release-info.mjs', import.meta.url), 'utf8');
  assert.match(script, /renameNote\(/);
});

test('firmware history is counted from the folder it really had', () => {
  assert.ok(LEGACY_FIRMWARE_DIRS.capstan.includes('firmware/desk-buddy/'));
  assert.ok(!LEGACY_FIRMWARE_DIRS.capstan.includes('firmware/desk-companion/'));
});

test('a Linux package upgrade takes the place of the old package', () => {
  const linux = JSON.parse(read('tauri.release.linux.conf.json'));
  assert.deepEqual(linux.bundle.linux.deb.replaces, ['kivori']);
  assert.deepEqual(linux.bundle.linux.deb.conflicts, ['kivori']);
});
