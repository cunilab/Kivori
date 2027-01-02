import type { ReactElement } from 'react';
import type { LiveLayout } from '@/components/live-device/engine';
import { KEYS, partOf, type GestureId, type PartId } from '@/components/live-device/parts';
import type { ConfigDto, ConnectionStatusDto, ProfileConfigDto } from '@/lib/ipc/types';
import { controlSupported } from '@/lib/device-support';
import { strings } from '@/lib/i18n/strings';
import { bindingName, bindingOf, sendsKeys } from './model';

const t = strings.desk.parts;

type Chosen = GestureId | 'screen';

const KNOB_WORDS: readonly GestureId[] = ['rotate', 'press', 'doublePress', 'hold'];

/**
 * What each control does, in words beside it. This is the page's answer to "what does it do now",
 * and every word opens its control, so the page works in full without the figure.
 */
export function Words({
  profile,
  config,
  connection,
  view,
  chosen,
  lit,
  waiting,
  layout,
  onChoose,
  onHover,
}: {
  profile: ProfileConfigDto;
  config: ConfigDto;
  connection: ConnectionStatusDto | null;
  /** The name of the view on the screen, or `null` while the screen is off. */
  view: string | null;
  chosen: Chosen | null;
  /** The part the pointer is on, on the figure. */
  lit: PartId | null;
  /** Actions that press keys wait for a permission. */
  waiting: boolean;
  /** Where the figure is; `null` puts the words in a list. */
  layout: LiveLayout | null;
  onChoose: (what: Chosen) => void;
  onHover: (part: PartId | null) => void;
}): ReactElement {
  const known =
    connection?.connection === 'connected' && connection.device?.identity?.known === true;
  const word = (what: Chosen, name: string, value: string, note: string | null): ReactElement => {
    const part = partOf(what);
    return (
      <button
        key={what}
        type="button"
        className="word"
        data-testid={`word-${what}`}
        aria-pressed={chosen === what}
        data-lit={lit !== null && lit === part}
        onClick={() => onChoose(what)}
        onPointerEnter={() => onHover(part)}
        onPointerLeave={() => onHover(null)}
      >
        <small>{name}</small> <b>{value}</b>
        {note ? <small>{note}</small> : null}
      </button>
    );
  };
  const gesture = (id: GestureId, name: string): ReactElement => {
    const binding = bindingOf(profile, id);
    const value = binding.spec
      ? binding.deviceLabel || bindingName(binding, config.macros)
      : t.nothing;
    const note =
      known && !controlSupported(connection, id)
        ? t.savedOnly
        : waiting && sendsKeys(binding.spec, config.macros)
          ? t.waiting
          : null;
    return word(id, name, value, note);
  };
  /** Shown only when something is on it: an empty Hold is one click further, in the panel. */
  const isSet = (id: GestureId): boolean => bindingOf(profile, id).spec !== null;
  const place = (point: { x: number; y: number } | undefined) =>
    point ? { left: point.x, top: point.y } : undefined;

  return (
    <div className="words">
      {layout ? (
        <svg aria-hidden="true">
          <path d={`M${layout.knob.x + 6} ${layout.knob.y}H${layout.knobEdge.x - 4}`} />
          <path d={`M${layout.screenEdge.x + 4} ${layout.screen.y}H${layout.screen.x - 6}`} />
        </svg>
      ) : null}
      <div className="words__knob" style={place(layout?.knob)}>
        {KNOB_WORDS.filter((id) => id !== 'hold' || isSet(id)).map((id) =>
          gesture(id, t[id as 'rotate' | 'press' | 'doublePress' | 'hold']),
        )}
      </div>
      <div className="words__screen" style={place(layout?.screen)}>
        {word('screen', t.screen, view ?? t.screenOff, null)}
      </div>
      {KEYS.map((key) => (
        <div key={key} className="words__key" style={place(layout?.keys[key])}>
          {gesture(key, t[key])}
          {isSet(`${key}Hold`) ? gesture(`${key}Hold`, t.hold) : null}
        </div>
      ))}
    </div>
  );
}
