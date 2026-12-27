import type { IconName } from '@/components/live-device/icons';
import { iconFor } from '@/components/live-device/icons';
import type {
  ActionCatalogEntryDto,
  ActionSpec,
  MacroSpec,
  ProfileConfigDto,
  RotateSpec,
  StartupPlatform,
} from '@/lib/ipc/types';
import type { GestureId } from '@/components/live-device/parts';
import { strings } from '@/lib/i18n/strings';
import { TURN_SUGGESTIONS, catalogId, keySuggestions } from '../controls/action-rules';
import { hasForm, type FormKind } from '../controls/ActionForm';
import { ALL_GESTURES, bindingOf, isTurn } from './model';

const t = strings.desk.control;

/** One keycap: an action to click, or to drop on a control. */
export interface Cap {
  id: string;
  name: string;
  icon: IconName;
  title?: string | undefined;
  /** Why it cannot be used on this computer. */
  blocked?: string | undefined;
  /** What it saves; a cap without it opens a form, or makes a macro. */
  makes?: { spec: ActionSpec | RotateSpec; label: string | null };
  form?: FormKind;
  newMacro?: true;
}

export interface CapSets {
  round: boolean;
  /** Shortcuts that belong to this profile's apps. */
  own: Cap[];
  /** What works in any app. */
  any: Cap[];
  /** Everything else, behind "More". */
  rest: Cap[];
}

type Plain = Exclude<
  ActionSpec['kind'] | RotateSpec['kind'],
  'shortcut' | 'launch' | 'appMute' | 'appVolume' | 'shortcuts' | 'macro'
>;

const OWN_SHOWN = 4;

/** Whether this cap is what the gesture does now. */
export function isChosen(cap: Cap, spec: ActionSpec | RotateSpec | null): boolean {
  if (!spec) return false;
  if (cap.form) return cap.form === spec.kind;
  const made = cap.makes?.spec;
  if (!made || made.kind !== spec.kind) return false;
  if (made.kind === 'shortcut' && spec.kind === 'shortcut') return made.keys === spec.keys;
  if (made.kind === 'shortcuts' && spec.kind === 'shortcuts') {
    return made.cw === spec.cw && made.ccw === spec.ccw;
  }
  if (made.kind === 'macro' && spec.kind === 'macro') return made.id === spec.id;
  return true;
}

export function capsFor(
  gesture: GestureId,
  profile: ProfileConfigDto,
  macros: readonly MacroSpec[],
  catalog: readonly ActionCatalogEntryDto[] | null,
  platform: StartupPlatform | null,
): CapSets {
  const blocked = (kind: ActionSpec['kind'] | RotateSpec['kind']): string | undefined => {
    // The picker is the device's own and is not in the catalog.
    if (kind === 'profilePicker') return undefined;
    const entry = catalog?.find(({ id }) => id === catalogId({ kind }));
    if (!entry) return strings.controls.loading;
    return entry.availability === 'available'
      ? undefined
      : (entry.reason ?? strings.controls.picker.entries[entry.id as 'launch']);
  };
  const plain = (kind: Plain): Cap => ({
    id: kind,
    name: t.caps[kind],
    icon: iconFor({ kind }),
    blocked: blocked(kind),
    makes: { spec: { kind }, label: null },
  });
  const form = (kind: FormKind, icon: IconName, name: string): Cap => ({
    id: `form:${kind}`,
    name,
    icon,
    blocked: blocked(kind),
    form: kind,
  });

  if (isTurn(gesture)) {
    const offer = gesture === 'rotate' ? TURN_SUGGESTIONS[profile.id] : undefined;
    return {
      round: true,
      own: [],
      any: [
        ...(gesture === 'heldRotate' ? [plain('profilePicker')] : []),
        plain('systemVolume'),
        ...(offer
          ? [
              {
                id: 'suggested',
                name: offer.label,
                icon: 'tabs' as const,
                title: `${offer.cw} / ${offer.ccw}`,
                blocked: blocked('shortcuts'),
                makes: { spec: offer, label: null },
              },
            ]
          : []),
        form('appVolume', 'app', t.caps.appVolume),
        form('shortcuts', 'keys', t.caps.knobShortcuts),
      ],
      rest: [],
    };
  }

  // Shortcuts already on this profile's controls come first, so moving one takes a click.
  const keys = new Map<string, Cap>();
  const add = (label: string, shortcut: string): void => {
    const id = shortcut.toLowerCase();
    if (keys.has(id)) return;
    const spec = { kind: 'shortcut', keys: shortcut } as const;
    keys.set(id, {
      id: `keys:${id}`,
      name: label,
      icon: iconFor(spec, label),
      title: shortcut,
      blocked: blocked('shortcut'),
      makes: { spec, label },
    });
  };
  for (const at of ALL_GESTURES) {
    const { spec, label, deviceLabel } = bindingOf(profile, at);
    if (spec?.kind === 'shortcut') add(label ?? (deviceLabel || spec.keys), spec.keys);
  }
  for (const { label, keys: shortcut } of keySuggestions(profile.id, platform)) {
    add(label, shortcut);
  }
  const own = [...keys.values()];
  const saved = macros.map<Cap>((macro) => ({
    id: `macro:${macro.id}`,
    name: macro.name,
    icon: 'macro',
    makes: { spec: { kind: 'macro', id: macro.id }, label: null },
  }));
  const tracks = [plain('previousTrack'), plain('nextTrack')];
  const busy = own.length > 0;
  return {
    round: false,
    own: own.slice(0, OWN_SHOWN),
    any: [
      ...(busy ? [] : [tracks[0]!]),
      plain('playPause'),
      ...(busy ? [] : [tracks[1]!]),
      plain('systemMute'),
      plain('micMute'),
      ...saved.slice(0, 1),
      form('shortcut', 'keys', t.caps.shortcut),
      form('launch', 'open', t.caps.launch),
    ],
    rest: [
      ...own.slice(OWN_SHOWN),
      ...(busy ? tracks : []),
      plain('switchView'),
      form('appMute', 'mute', t.caps.appMute),
      ...saved.slice(1),
      { id: 'new-macro', name: t.caps.newMacro, icon: 'macro', newMacro: true },
    ],
  };
}

/** The form a saved action is edited in, when it has one. */
export function formOf(spec: ActionSpec | RotateSpec | null): FormKind | null {
  return spec && hasForm(spec.kind) ? spec.kind : null;
}
