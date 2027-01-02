import { useEffect, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent, ReactElement, RefObject } from 'react';
import { Act, CapIcon, Choices, Panel, TextAct } from '@/components/solmarin/parts';
import type { LiveDeviceHandle } from '@/components/live-device/LiveDevice';
import { isKey, partOf, type GestureId, type PartId } from '@/components/live-device/parts';
import { controlSupported } from '@/lib/device-support';
import type {
  AccessibilityState,
  ActionCatalogEntryDto,
  ConfigDto,
  ConnectionStatusDto,
  ProfileConfigDto,
  ProfileId,
  StartupPlatform,
} from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { ActionForm, type FormKind } from '../controls/ActionForm';
import { capsFor, formOf, isChosen, type Cap } from './caps';
import { bindingDetail, bindingName, bindingOf, isTurn, sendsKeys, siblings } from './model';
import type { BindingEditor } from './use-binding-editor';

const t = strings.desk.control;
const parts = strings.desk.parts;
const suggestions = strings.controls.picker.rotateSuggestions;

interface Preset {
  label: string;
  cw: string;
  ccw: string;
  name: string;
}
/** A knob action some profiles are good for. It is offered in the panel, never the default. */
const history = { label: 'History', cw: 'Down', ccw: 'Up', name: suggestions.history };
const PRESETS: Partial<Record<ProfileId, Preset>> = {
  browser: { label: 'Tabs', cw: 'Ctrl+Tab', ccw: 'Ctrl+Shift+Tab', name: suggestions.browser },
  premiere: { label: 'Frame', cw: 'Right', ccw: 'Left', name: suggestions.premiere },
  claudecode: history,
  codex: history,
  opencode: { label: 'Navigate', cw: 'Down', ccw: 'Up', name: suggestions.opencode },
};

/** How far the pointer moves before a press on a cap becomes a drag. */
const DRAG_DISTANCE = 7;

/** Which gesture a cap lands on when it is dropped on `part`. */
export function dropTarget(part: PartId | null, current: GestureId): GestureId | null {
  if (part === 'knob') {
    return partOf(current) === 'knob' ? current : 'press';
  }
  if (!isKey(part)) return null;
  return current.endsWith('Hold') ? `${part}Hold` : part;
}

/** Shows a cap under the pointer and names the control it is over. */
function useCapDrag(
  figure: RefObject<LiveDeviceHandle | null>,
  current: GestureId,
  onDrop: (gesture: GestureId, cap: Cap) => void,
): {
  lifted: string | null;
  grab: (event: ReactPointerEvent<HTMLButtonElement>, cap: Cap) => void;
  /** A drag ends in a click on some browsers; this says whether to ignore it. */
  dropped: () => boolean;
} {
  const [lifted, setLifted] = useState<string | null>(null);
  const latest = useRef({ current, onDrop });
  latest.current = { current, onDrop };
  const endedAt = useRef(0);
  const stop = useRef<() => void>(() => {});
  useEffect(() => () => stop.current(), []);

  const grab = (event: ReactPointerEvent<HTMLButtonElement>, cap: Cap): void => {
    if (event.button !== 0 || cap.newMacro) return;
    stop.current();
    const from = { x: event.clientX, y: event.clientY };
    const face = event.currentTarget.querySelector('i');
    const round = event.currentTarget.closest('[data-round="true"]') !== null;
    let flying: HTMLElement | null = null;
    let target: PartId | null = null;
    const turning = isTurn(latest.current.current);

    const move = (next: PointerEvent): void => {
      if (!flying) {
        if (Math.hypot(next.clientX - from.x, next.clientY - from.y) < DRAG_DISTANCE || !face) {
          return;
        }
        flying = face.cloneNode(true) as HTMLElement;
        flying.className = 'cap-flying';
        if (round) flying.dataset.round = 'true';
        document.body.append(flying);
        setLifted(cap.id);
      }
      const half = 25;
      flying.style.transform = `translate(${next.clientX - half}px, ${next.clientY - half}px)`;
      target = figure.current?.aim(next.clientX, next.clientY, turning) ?? null;
    };
    const end = (next: PointerEvent | null): void => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', cancel);
      stop.current = () => {};
      if (!flying) return;
      flying.remove();
      setLifted(null);
      figure.current?.clearAim();
      endedAt.current = performance.now();
      const gesture = next && dropTarget(target, latest.current.current);
      if (gesture) latest.current.onDrop(gesture, cap);
    };
    const cancel = (): void => end(null);
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', cancel);
    stop.current = cancel;
  };
  return { lifted, grab, dropped: () => performance.now() - endedAt.current < 60 };
}

const GESTURE_NAMES: Record<GestureId, string> = {
  rotate: parts.rotate,
  press: parts.press,
  doublePress: parts.doublePress,
  hold: parts.hold,
  heldRotate: parts.heldRotate,
  button1: parts.press,
  button2: parts.press,
  button3: parts.press,
  button1Hold: parts.hold,
  button2Hold: parts.hold,
  button3Hold: parts.hold,
};

/** The control a gesture is made on, as a title: "Left key". */
export function controlName(gesture: GestureId): string {
  const part = partOf(gesture);
  return isKey(part) ? t.names[part] : t.names.knob;
}

/**
 * One control of the shown profile: what each way of using it does, and the caps to change it
 * with. A click on a cap saves at once, and can be taken back.
 */
export function ControlPanel({
  gesture,
  profile,
  config,
  catalog,
  platform,
  connection,
  product,
  accessibility,
  editor,
  figure,
  onGesture,
  onNewMacro,
  onAllowKeys,
  onClose,
}: {
  gesture: GestureId;
  profile: ProfileConfigDto;
  config: ConfigDto;
  catalog: ActionCatalogEntryDto[] | null;
  platform: StartupPlatform | null;
  connection: ConnectionStatusDto | null;
  product: string;
  accessibility: AccessibilityState | null;
  editor: BindingEditor;
  figure: RefObject<LiveDeviceHandle | null>;
  onGesture: (gesture: GestureId) => void;
  onNewMacro: () => void;
  onAllowKeys: () => void;
  onClose: () => void;
}): ReactElement {
  const binding = bindingOf(profile, gesture);
  const { spec } = binding;
  const saying = editor.saying(gesture);
  // A form opened from a cap, for one gesture; a saved action with a form shows it when asked.
  const [open, setOpen] = useState<{ gesture: GestureId; form: FormKind; preset?: true } | null>(
    null,
  );
  const [all, setAll] = useState(false);
  const form = open?.gesture === gesture ? open.form : null;
  const preset = isTurn(gesture) ? PRESETS[profile.id] : undefined;
  // The preset that fills the open form, for the user to save or change.
  const filled = form === 'shortcuts' && open?.preset ? preset : undefined;
  const caps = capsFor(gesture, profile, config.macros, catalog, platform);
  const showRest = all || caps.rest.some((cap) => isChosen(cap, spec));
  useEffect(() => setAll(false), [gesture, profile.id]);

  const choose = (to: GestureId, cap: Cap): void => {
    if (cap.blocked) return;
    if (cap.newMacro) return onNewMacro();
    if (to !== gesture) onGesture(to);
    if (cap.form) {
      editor.clear();
      setOpen({ gesture: to, form: cap.form });
      return;
    }
    setOpen(null);
    if (cap.makes) void editor.save(to, cap.makes);
  };
  const { lifted, grab, dropped } = useCapDrag(figure, gesture, choose);

  // What is set now has a cap of its own, so the cap that opens its form stays unlit.
  const listed = [...caps.own, ...caps.any, ...caps.rest].some(
    (cap) => !cap.form && isChosen(cap, spec),
  );

  const set = (label: string, list: readonly Cap[], more: boolean): ReactElement => (
    <div className="caps" role="radiogroup" aria-label={label} data-round={caps.round || undefined}>
      {list.map((cap) => {
        const chosen = form ? cap.form === form : isChosen(cap, spec) && !(cap.form && listed);
        // A cap for "any app" takes the name of the one that is set.
        const name = chosen && !form && cap.form ? bindingName(binding, config.macros) : cap.name;
        return (
          <button
            key={cap.id}
            type="button"
            className="cap"
            role="radio"
            aria-checked={chosen}
            disabled={cap.blocked !== undefined}
            title={cap.blocked ?? cap.title}
            data-lifted={lifted === cap.id || undefined}
            onPointerDown={(event) => grab(event, cap)}
            onClick={() => !dropped() && choose(gesture, cap)}
          >
            <i>
              <CapIcon name={cap.icon} />
            </i>
            <span>{name}</span>
          </button>
        );
      })}
      {more ? (
        <button
          type="button"
          className="cap"
          data-more="true"
          aria-label={t.moreActions}
          onClick={() => setAll(true)}
        >
          <i>
            <svg viewBox="0 0 24 24" className="cap-icon" aria-hidden="true">
              <path
                d="M5 12h.01M12 12h.01M19 12h.01"
                stroke="currentColor"
                strokeWidth="3"
                strokeLinecap="round"
              />
            </svg>
          </i>
          <span>{t.more}</span>
        </button>
      ) : null}
    </div>
  );

  const supported =
    connection?.connection !== 'connected' ||
    connection.device?.identity?.known !== true ||
    controlSupported(connection, gesture);
  const hint = isTurn(gesture)
    ? t.hints[gesture]
    : gesture === 'press' || gesture === 'doublePress' || gesture === 'hold'
      ? t.hints[gesture]
      : gesture.endsWith('Hold')
        ? t.hints.buttonHold
        : t.hints.button;
  const saved = formOf(spec);
  const any = [...caps.any, ...(showRest ? caps.rest : [])];
  const detail = bindingDetail(binding);
  const waitsForKeys = accessibility === 'missing' && sendsKeys(spec, config.macros);

  const foot = (
    <>
      <p className="panel__say" role="status">
        {editor.countdown !== null ? (
          <>
            <b>{format(t.countdown, { seconds: editor.countdown })}</b> {t.countdownBody}
          </>
        ) : saying ? (
          <>
            <b className={saying.tone === 'plain' ? undefined : saying.tone}>{saying.lead}</b>{' '}
            {saying.rest} {saying.undo ? <TextAct onClick={editor.undo}>{t.undo}</TextAct> : null}
          </>
        ) : spec ? (
          <>
            <b>{bindingName(binding, config.macros)}</b>{' '}
            {detail ? <span className="small">{detail}</span> : null}
          </>
        ) : (
          format(t.empty, { product })
        )}
      </p>
      {editor.countdown !== null ? (
        <Act main onClick={editor.cancel}>
          {t.cancel}
        </Act>
      ) : spec && spec.kind !== 'profilePicker' ? (
        <Act main disabled={editor.trying} onClick={() => editor.start(gesture)}>
          {editor.trying ? t.trying : t.try}
        </Act>
      ) : null}
      {saved && !form ? (
        <TextAct
          onClick={() => {
            editor.clear();
            setOpen({ gesture, form: saved });
          }}
        >
          {strings.controls.edit}
        </TextAct>
      ) : null}
      {binding.overridden ? (
        <TextAct
          onClick={() => {
            setOpen(null);
            void editor.save(gesture, null);
          }}
        >
          {profile.custom ? t.fromGeneral : t.builtIn}
        </TextAct>
      ) : null}
      {spec && !isTurn(gesture) ? (
        <TextAct
          onClick={() => {
            setOpen(null);
            void editor.save(gesture, { spec: null, label: null });
          }}
        >
          {t.clear}
        </TextAct>
      ) : null}
    </>
  );

  return (
    <Panel
      title={controlName(gesture)}
      sub={format(t.inProfile, { profile: profile.name })}
      onClose={onClose}
      foot={foot}
    >
      <Choices
        label={t.gestures}
        options={siblings(gesture).map((id) => [id, GESTURE_NAMES[id]] as const)}
        value={gesture}
        onChange={(next) => {
          if (next === gesture) return;
          editor.clear();
          setOpen(null);
          onGesture(next);
        }}
      />
      {caps.own.length > 0 ? (
        <>
          <h3>{t.forProfile}</h3>
          {set(t.forProfile, caps.own, false)}
          <h3>{t.forAny}</h3>
        </>
      ) : null}
      {set(caps.own.length > 0 ? t.forAny : t.actions, any, !showRest && caps.rest.length > 0)}
      {preset ? (
        <div className="field knob-preset">
          <p className="small">{suggestions.hint}</p>
          <TextAct
            disabled={[...caps.own, ...caps.any, ...caps.rest].some(
              (cap) => cap.form === 'shortcuts' && cap.blocked !== undefined,
            )}
            onClick={() => {
              editor.clear();
              setOpen({ gesture, form: 'shortcuts', preset: true });
            }}
          >
            {preset.name}
          </TextAct>
        </div>
      ) : null}
      {form ? (
        <ActionForm
          key={`${profile.id}:${gesture}:${form}:${filled ? 'preset' : 'saved'}`}
          kind={form}
          spec={
            filled
              ? { kind: 'shortcuts', cw: filled.cw, ccw: filled.ccw, label: filled.label }
              : spec
          }
          label={filled ? filled.label : binding.label}
          app={profile.apps[0]}
          onSave={async (next, label) => {
            const done = await editor.save(gesture, {
              spec: next,
              label: isTurn(gesture) ? null : label,
            });
            if (done) setOpen(null);
          }}
          onCancel={() => setOpen(null)}
        />
      ) : null}
      {waitsForKeys ? (
        <div className="offer">
          <div>
            <b>{strings.desk.results.permission[1]}</b>
          </div>
          <Act main onClick={onAllowKeys}>
            {strings.desk.notice.keys.action}
          </Act>
        </div>
      ) : null}
      {!supported ? (
        <p className="small field" role="note">
          {gesture === 'heldRotate' || gesture === 'hold' ? t.needsFirmware : t.savedOnly}
        </p>
      ) : null}
      {spec?.kind === 'micMute' ? (
        <p className="small field">{strings.controls.picker.micNote}</p>
      ) : hint ? (
        <p className="small field">{hint}</p>
      ) : null}
    </Panel>
  );
}
