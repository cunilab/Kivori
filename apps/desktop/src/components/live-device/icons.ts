import type { ActionSpec, RotateSpec } from '@/lib/ipc/types';

/** The pictures printed on the keycaps: 24×24 paths, stroked unless listed in `FILLED`. */
export const ICON_PATHS = {
  play: 'M8 5v14l11-7z',
  run: 'M7 4v16l13-8z',
  previous: 'M19 5v14L9 12zM5 5h2.4v14H5z',
  next: 'M5 5v14l10-7zM16.6 5H19v14h-2.4z',
  left: 'M20 12H5M11 5l-7 7 7 7',
  right: 'M4 12h15M13 5l7 7-7 7',
  loop: 'M19.5 12a7.5 7.5 0 1 1-2.4-5.5M19.8 3.4v4.4h-4.4',
  terminal: 'M4 6l6 6-6 6M12.5 18.5H20',
  git: 'M7 8.5v7M7 5.8m-2.4 0a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0-4.8 0M7 18.2m-2.4 0a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0-4.8 0M17 7.8m-2.4 0a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0-4.8 0M17 10.4c0 4-6 3.2-9.6 5.6',
  mic: 'M12 3.5a2.8 2.8 0 0 1 2.8 2.8v5a2.8 2.8 0 0 1-5.6 0v-5A2.8 2.8 0 0 1 12 3.5zM6 11a6 6 0 0 0 12 0M12 17v3.5M4 4l16 16',
  mute: 'M4 9.5h3.2L12 5.5v13l-4.8-4H4zM16 9.5l5 5M21 9.5l-5 5',
  volume: 'M4 9.5h3.2L12 5.5v13l-4.8-4H4zM15.5 9a4.2 4.2 0 0 1 0 6M18.2 6.4a8 8 0 0 1 0 11.2',
  screen: 'M4 5h16v14H4zM8.5 10v2.5M15.5 10v2.5',
  macro: 'M4 4h7v7H4zM13 13h7v7h-7zM11 7.5h5.5V13',
  keys: 'M3 7h18v10H3zM6.5 10.4h.01M10.2 10.4h.01M13.8 10.4h.01M17.5 10.4h.01M8 13.8h8',
  open: 'M13 4h7v7M20 4l-9 9M17 14v6H4V7h6',
  camera: 'M3.5 7h11v10h-11zM14.5 11l6-3.5v9l-6-3.5',
  leave: 'M10 4H5v16h5M11 12h9.5M17 8l4 4-4 4',
  undo: 'M8.5 5L4 9.5 8.5 14M4.5 9.5H14a5.5 5.5 0 0 1 0 11h-3',
  redo: 'M15.5 5L20 9.5 15.5 14M19.5 9.5H10a5.5 5.5 0 0 0 0 11h3',
  brush: 'M20 4L10.5 13.5M8.6 13.2c-3 .4-2.2 4-5.1 5.6 3.4 1.6 8.2.4 8-3.2a2.8 2.8 0 0 0-2.9-2.4z',
  cut: 'M6.5 6.5m-2.7 0a2.7 2.7 0 1 0 5.4 0a2.7 2.7 0 1 0-5.4 0M6.5 17.5m-2.7 0a2.7 2.7 0 1 0 5.4 0a2.7 2.7 0 1 0-5.4 0M8.8 8l11 9.5M8.8 16l11-9.5',
  find: 'M10.5 10.5m-6 0a6 6 0 1 0 12 0a6 6 0 1 0-12 0M15 15l5.5 5.5',
  text: 'M4 6h16M4 12h16M4 18h10',
  tabs: 'M3 19V8h6l1.5 3H21v8zM11.5 8H21',
  profiles: 'M4 5h16v14H4zM8 5v14M16 5v14M8 12h8',
  app: 'M5 5h14v14H5zM9 15V9.5M12 15v-3.6M15 15v-6.4',
  wait: 'M12 4a8 8 0 1 1 0 16a8 8 0 1 1 0-16M12 8v4.5l3 2',
} as const;
export type IconName = keyof typeof ICON_PATHS;

export const FILLED: ReadonlySet<IconName> = new Set<IconName>(['play', 'run', 'previous', 'next']);

/** Labels the built-in profiles give their shortcuts, and the picture that says the same. */
const BY_LABEL: Readonly<Record<string, IconName>> = {
  back: 'left',
  reload: 'loop',
  forward: 'right',
  terminal: 'terminal',
  run: 'run',
  git: 'git',
  camera: 'camera',
  video: 'camera',
  leave: 'leave',
  play: 'play',
  split: 'cut',
  undo: 'undo',
  redo: 'redo',
  brush: 'brush',
  search: 'find',
  find: 'find',
  transcript: 'text',
  'new tab': 'tabs',
  tabs: 'tabs',
  save: 'text',
};

const BY_KIND: Record<ActionSpec['kind'] | RotateSpec['kind'], IconName> = {
  playPause: 'play',
  previousTrack: 'previous',
  nextTrack: 'next',
  systemMute: 'mute',
  micMute: 'mic',
  appMute: 'mute',
  shortcut: 'keys',
  launch: 'open',
  switchView: 'screen',
  macro: 'macro',
  systemVolume: 'volume',
  appVolume: 'app',
  shortcuts: 'tabs',
  profilePicker: 'profiles',
};

/** The picture for a binding. A shortcut takes the one its label names, when there is one. */
export function iconFor(spec: ActionSpec | RotateSpec, label: string | null = null): IconName {
  const named = spec.kind === 'shortcut' ? BY_LABEL[(label ?? '').trim().toLowerCase()] : undefined;
  return named ?? BY_KIND[spec.kind];
}
