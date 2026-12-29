import type { ActionSpec, ProfileId, RotateSpec, StartupPlatform } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';

const p = strings.controls.picker;
const names = strings.desk.control.suggestions;

/** The device label limit (`MediaText::CAPACITY`) and the width that reads without fading. */
export const LABEL_MAX = 32;
export const LABEL_COMFORTABLE = 10;

/** The catalog id of a saved binding (a knob shortcut pair is `knobShortcuts` in the catalog). */
export function catalogId(spec: Pick<ActionSpec | RotateSpec, 'kind'>): string {
  return spec.kind === 'shortcuts' ? 'knobShortcuts' : spec.kind;
}

/** `null` when the label is acceptable, else the reason. Empty is fine (the device picks one). */
export function labelProblem(label: string): string | null {
  if ([...label].length > LABEL_MAX) return p.labelTooLong;
  const latin1 = [...label].every((c) => {
    const code = c.codePointAt(0) ?? 0;
    return (code >= 0x20 && code <= 0x7e) || (code >= 0xa0 && code <= 0xff);
  });
  return latin1 ? null : p.labelCharset;
}

type Pair = Extract<RotateSpec, { kind: 'shortcuts' }>;
const pair = (label: string, cw: string, ccw: string): Pair => ({
  kind: 'shortcuts',
  cw,
  ccw,
  label,
});

/** What turning is good for in an app, one click away. Volume stays every profile's default. */
export const TURN_SUGGESTIONS: Partial<Record<ProfileId, Pair>> = {
  browser: pair(names.browser, 'Ctrl+Tab', 'Ctrl+Shift+Tab'),
  premiere: pair(names.premiere, 'Right', 'Left'),
  claudecode: pair(names.history, 'Down', 'Up'),
  codex: pair(names.history, 'Down', 'Up'),
  opencode: pair(names.opencode, 'Down', 'Up'),
};

export interface KeySuggestion {
  label: string;
  keys: string;
}

const find = [names.find, 'F'] as const;
const save = [names.save, 'S'] as const;
const LETTERS: Partial<Record<ProfileId, readonly (readonly [string, string])[]>> = {
  browser: [[names.newTab, 'T'], find],
  code: [save, find],
  photoshop: [save],
  aftereffects: [save],
  premiere: [save],
  blender: [save],
  capcut: [[names.undo, 'Z']],
};

/** Shortcuts nearly everyone uses in a built-in profile's apps, with this system's main key. */
export function keySuggestions(
  profile: ProfileId,
  platform: StartupPlatform | null,
): KeySuggestion[] {
  // Command is stored as `Meta`, as the recorder and the built-in profiles do.
  const mod = platform === 'macos' ? 'Meta' : 'Ctrl';
  return (LETTERS[profile] ?? []).map(([label, letter]) => ({ label, keys: `${mod}+${letter}` }));
}
