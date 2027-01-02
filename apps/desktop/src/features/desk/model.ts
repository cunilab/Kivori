import { KEYS, type GestureId, type KeyId } from '@/components/live-device/parts';
import { iconFor } from '@/components/live-device/icons';
import type { Legend, ScreenFacts, ScreenPower } from '@/components/live-device/screen-art';
import { setBinding, setHeldRotate, setRotate } from '@/lib/ipc';
import type {
  ActionSpec,
  ConfigDto,
  ConnectionStatusDto,
  ControlRef,
  DeskStatusDto,
  MacroSpec,
  ProfileConfigDto,
  ProfileId,
  RotateSpec,
  SlotDto,
} from '@/lib/ipc/types';
import type { UiConnection } from '@/hooks/use-solmarin';
import { sessionState } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { friendlyAppName } from '../controls/app-names';

/** What one gesture does in one profile, whichever kind of control it is made on. */
export interface Binding {
  spec: ActionSpec | RotateSpec | null;
  /** The user's own label, `null` when the action names itself. */
  label: string | null;
  /** What the device shows. */
  deviceLabel: string;
  overridden: boolean;
}

export type KnobGesture = 'rotate' | 'press' | 'doublePress' | 'hold' | 'heldRotate';
export const KNOB_GESTURES: readonly KnobGesture[] = [
  'rotate',
  'press',
  'doublePress',
  'hold',
  'heldRotate',
];

/** The gestures of the control this one is made on. */
export function siblings(gesture: GestureId): readonly GestureId[] {
  const key = KEYS.find((id) => gesture === id || gesture === `${id}Hold`);
  return key ? [key, `${key}Hold`] : KNOB_GESTURES;
}

/** Whether turning makes the gesture, so it takes a rotation rather than an action. */
export function isTurn(gesture: GestureId): gesture is 'rotate' | 'heldRotate' {
  return gesture === 'rotate' || gesture === 'heldRotate';
}

const SLOTS: Record<Exclude<GestureId, 'rotate' | 'heldRotate'>, ControlRef> = {
  press: 'press',
  hold: 'hold',
  doublePress: 'doublePress',
  button1: 'button1Press',
  button2: 'button2Press',
  button3: 'button3Press',
  button1Hold: 'button1Hold',
  button2Hold: 'button2Hold',
  button3Hold: 'button3Hold',
};

function slot(profile: ProfileConfigDto, gesture: Exclude<GestureId, 'rotate' | 'heldRotate'>) {
  switch (gesture) {
    case 'press':
    case 'hold':
    case 'doublePress':
      return profile[gesture];
    case 'button1':
      return profile.buttons[0].press;
    case 'button2':
      return profile.buttons[1].press;
    case 'button3':
      return profile.buttons[2].press;
    case 'button1Hold':
      return profile.buttons[0].hold;
    case 'button2Hold':
      return profile.buttons[1].hold;
    case 'button3Hold':
      return profile.buttons[2].hold;
  }
}

export function bindingOf(profile: ProfileConfigDto, gesture: GestureId): Binding {
  if (isTurn(gesture)) {
    const { spec, deviceLabel, overridden } = profile[gesture];
    const label = spec.kind === 'shortcuts' || spec.kind === 'appVolume' ? spec.label : null;
    return { spec, label: label ?? null, deviceLabel, overridden };
  }
  const { action, label, deviceLabel, overridden }: SlotDto = slot(profile, gesture);
  return { spec: action, label, deviceLabel, overridden };
}

/** Every gesture that changes something, for a look over a whole profile. */
export const ALL_GESTURES: readonly GestureId[] = [
  ...KNOB_GESTURES,
  ...KEYS.flatMap((key) => [key, `${key}Hold`] as const),
];

export function isRotation(spec: ActionSpec | RotateSpec): spec is RotateSpec {
  return ['systemVolume', 'shortcuts', 'appVolume', 'profilePicker'].includes(spec.kind);
}

/** Saves one binding; `null` puts the built-in one back. Resolves with the saved settings. */
export function saveBinding(
  profile: ProfileId,
  gesture: GestureId,
  next: { spec: ActionSpec | RotateSpec | null; label: string | null } | null,
): Promise<ConfigDto> {
  if (isTurn(gesture)) {
    const rotate = next?.spec && isRotation(next.spec) ? next.spec : null;
    return gesture === 'rotate' ? setRotate(profile, rotate) : setHeldRotate(profile, rotate);
  }
  const action = next?.spec && !isRotation(next.spec) ? next.spec : null;
  return setBinding(profile, SLOTS[gesture], next ? { action, label: next.label } : null);
}

const entries = strings.controls.picker.entries;

/** The action's full name, for the panel: "Reload", "Open Notes", "Mute Spotify". */
export function bindingName(
  { spec, label }: Pick<Binding, 'spec' | 'label'>,
  macros: readonly MacroSpec[],
): string {
  if (!spec) return strings.desk.parts.nothing;
  if (label) return label;
  switch (spec.kind) {
    case 'shortcut':
      return spec.keys;
    case 'shortcuts':
      return spec.label;
    case 'launch':
      return format(strings.desk.control.acting.launch, { app: spec.target });
    case 'appMute':
      return format(strings.desk.control.acting.appMute, { app: friendlyAppName(spec.app) });
    case 'appVolume':
      return format(strings.desk.control.acting.appVolume, { app: friendlyAppName(spec.app) });
    case 'macro':
      return macros.find((macro) => macro.id === spec.id)?.name ?? entries.macro;
    default:
      return entries[spec.kind];
  }
}

/** What stands behind the name when the name does not say it: the keys. */
export function bindingDetail({ spec, label }: Pick<Binding, 'spec' | 'label'>): string | null {
  if (spec?.kind === 'shortcut' && label) return spec.keys;
  if (spec?.kind === 'shortcuts') return `${spec.cw} / ${spec.ccw}`;
  return null;
}

/** Whether running it makes Solmarin press keys, so it needs a window to press them into. */
export function sendsKeys(
  spec: ActionSpec | RotateSpec | null,
  macros: readonly MacroSpec[],
): boolean {
  if (spec?.kind === 'shortcut' || spec?.kind === 'shortcuts') return true;
  if (spec?.kind !== 'macro') return false;
  return !!macros
    .find((macro) => macro.id === spec.id)
    ?.steps.some((step) => step.kind === 'action' && sendsKeys(step.action, macros));
}

function legend(binding: Binding): Legend | null {
  if (!binding.spec) return null;
  return {
    label: binding.deviceLabel,
    icon: iconFor(binding.spec, binding.label ?? binding.deviceLabel),
  };
}

/** What the figure's screen and caps show: the chosen profile on this computer, as it is now. */
export function screenFacts(
  profile: ProfileConfigDto | null,
  desk: DeskStatusDto | null,
  power: ScreenPower,
  cpuHistory: readonly number[],
  volume: number | null,
): ScreenFacts {
  const at = (gesture: GestureId): Legend | null =>
    profile ? legend(bindingOf(profile, gesture)) : null;
  const each = (suffix: '' | 'Hold'): Record<KeyId, Legend | null> => ({
    button1: at(`button1${suffix}`),
    button2: at(`button2${suffix}`),
    button3: at(`button3${suffix}`),
  });
  return {
    power,
    view: desk?.mode ?? 'asa',
    volume: volume ?? desk?.volumePercent ?? null,
    muted: desk?.muted === true,
    micMuted: desk?.mic.muted === 'yes',
    media: desk?.media ?? null,
    title: desk?.mediaTitle || null,
    artist: desk?.mediaArtist || null,
    cpu: desk?.cpuPercent ?? null,
    ram: desk?.ramPercent ?? null,
    cpuHistory,
    profile: profile && profile.id !== 'general' ? profile.name : null,
    pinned: desk?.pinned === true && desk.profileId === profile?.id,
    turn: profile?.rotate.deviceLabel ?? '',
    keys: each(''),
    holds: { ...each('Hold'), knob: at('hold') },
  };
}

/** What the screen of the figure is doing as a whole. */
export function screenPower(
  connection: ConnectionStatusDto | null,
  ui: UiConnection,
  updating: boolean,
): ScreenPower {
  if (updating) return 'updating';
  if (ui === 'loading' || ui === 'disconnected') return 'dark';
  if (ui !== 'connected') return 'offline';
  const session = sessionState(connection);
  return session === 'ready' ? 'on' : session === 'pending' ? 'starting' : 'offline';
}

/** The name people use once they own one: the product's name without the brand in front. */
export function shortName(displayName: string): string {
  return displayName.replace(/^Solmarin\s+/, '') || displayName;
}

/** "Chrome, Edge and Arc", or the first three and how many more. */
export function listNames(names: readonly string[], max = 4): string {
  const t = strings.desk.profiles;
  if (names.length < 2) return names.join('');
  if (names.length <= max) {
    return format(t.apps, { first: names.slice(0, -1).join(', '), last: names.at(-1) ?? '' });
  }
  return format(t.appsMore, { list: names.slice(0, 3).join(', '), count: names.length - 3 });
}

/** A profile whose controls are held back right now, because a protected window is in front. */
export function isPaused(config: ConfigDto | null, desk: DeskStatusDto | null): boolean {
  const profile = config?.profiles.find(({ id }) => id === desk?.profileId);
  if (!desk || !profile) return false;
  return profile.buttons.some(
    ({ press }, i) => press.deviceLabel !== '' && desk.buttonLabels[i] === '',
  );
}
