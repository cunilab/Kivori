import { useEffect, useId, useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { Act, Field } from '@/components/solmarin/parts';
import { listRunningApps } from '@/lib/ipc';
import { getGnomeShortcutPolicy } from '@/lib/ipc/gnome';
import { MACRO_LIMITS } from '@/lib/ipc/types';
import type { ActionSpec, AppRefDto, RotateSpec } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { LABEL_COMFORTABLE, labelProblem } from './action-rules';
import { ShortcutInput } from './ShortcutInput';

const p = strings.controls.picker;
const t = strings.desk.control;

/** Actions that need something filled in before they can be saved. */
export const FORM_KINDS = ['shortcut', 'launch', 'appMute', 'appVolume', 'shortcuts'] as const;
export type FormKind = (typeof FORM_KINDS)[number];

export function hasForm(kind: string): kind is FormKind {
  return (FORM_KINDS as readonly string[]).includes(kind);
}

export type FormSpec =
  | Extract<ActionSpec, { kind: 'shortcut' | 'launch' | 'appMute' }>
  | Extract<RotateSpec, { kind: 'appVolume' | 'shortcuts' }>;

/** The first reason one of these shortcuts cannot be sent here, once the native side answered. */
function useShortcutPolicy(shortcuts: readonly string[]): {
  checking: boolean;
  why: string | null;
} {
  const input = JSON.stringify(shortcuts);
  const [result, setResult] = useState({ input: '[]', why: null as string | null });
  useEffect(() => {
    let active = true;
    const values = JSON.parse(input) as string[];
    void Promise.all(values.map((keys) => getGnomeShortcutPolicy(keys)))
      .then((answers) => active && setResult({ input, why: answers.find(Boolean) ?? null }))
      .catch(() => active && setResult({ input, why: p.shortcutPolicyUnavailable }));
    return () => {
      active = false;
    };
  }, [input]);
  return { checking: result.input !== input, why: result.input === input ? result.why : null };
}

/** Fills in one action: which app, which keys, and what the device's screen calls it. */
export function ActionForm({
  kind,
  spec,
  label: savedLabel,
  app: suggestedApp = '',
  named = true,
  submit = t.save,
  typed,
  onTyped,
  onSave,
  onCancel,
}: {
  kind: FormKind;
  /** What is saved now; its values fill the form when it is the same kind of action. */
  spec: ActionSpec | RotateSpec | null;
  label: string | null;
  /** The app to start with, for an action on one app. */
  app?: string | undefined;
  /** A macro's step has no name of its own. */
  named?: boolean;
  submit?: string;
  /** What was typed before into the one field a macro's step has, and who keeps it. */
  typed?: string | undefined;
  onTyped?: ((text: string) => void) | undefined;
  onSave: (spec: FormSpec, label: string | null) => Promise<unknown> | void;
  onCancel?: (() => void) | undefined;
}): ReactElement {
  const id = useId();
  const now = spec?.kind === kind ? spec : null;
  const needsApp = kind === 'appMute' || kind === 'appVolume';
  /** What the field of this kind starts with: the typed text before the saved value. */
  const first = (mine: boolean, saved: string): string => (mine ? (typed ?? saved) : saved);
  const [app, setApp] = useState(first(needsApp, now && 'app' in now ? now.app : suggestedApp));
  const [keys, setKeys] = useState(
    first(kind === 'shortcut', now?.kind === 'shortcut' ? now.keys : ''),
  );
  const [cw, setCw] = useState(now?.kind === 'shortcuts' ? now.cw : '');
  const [ccw, setCcw] = useState(now?.kind === 'shortcuts' ? now.ccw : '');
  const [target, setTarget] = useState(
    first(kind === 'launch', now?.kind === 'launch' ? now.target : ''),
  );
  const [label, setLabel] = useState(now ? (savedLabel ?? '') : '');
  const [saving, setSaving] = useState(false);
  const [apps, setApps] = useState<AppRefDto[]>([]);
  const type = (set: (text: string) => void, text: string): void => {
    set(text);
    onTyped?.(text);
  };

  useEffect(() => {
    if (!needsApp) return;
    let active = true;
    listRunningApps()
      .then((found) => active && setApps(found))
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [needsApp]);

  const policy = useShortcutPolicy(
    kind === 'shortcut' ? [keys] : kind === 'shortcuts' ? [cw, ccw] : [],
  );
  const pair = kind === 'shortcuts';
  const problem = named ? labelProblem(label) : null;
  const missing = {
    shortcut: !keys.trim(),
    launch: !target.trim(),
    appMute: !app.trim(),
    appVolume: !app.trim(),
    shortcuts: !cw.trim() || !ccw.trim() || !label.trim(),
  }[kind];
  const ready = !saving && !missing && !problem && !policy.checking && !policy.why;

  const save = (event: FormEvent): void => {
    event.preventDefault();
    if (!ready) return;
    const text = label.trim();
    const made: Record<FormKind, FormSpec> = {
      shortcut: { kind: 'shortcut', keys },
      launch: { kind: 'launch', target },
      appMute: { kind: 'appMute', app },
      appVolume: text ? { kind: 'appVolume', app, label: text } : { kind: 'appVolume', app },
      shortcuts: { kind: 'shortcuts', cw, ccw, label: text },
    };
    setSaving(true);
    void Promise.resolve(onSave(made[kind], text || null)).finally(() => setSaving(false));
  };

  const recorder = (
    name: string,
    title: string,
    value: string,
    placeholder: string,
    set: (value: string) => void,
  ): ReactElement => (
    <Field id={`${id}-${name}`} label={title}>
      <ShortcutInput
        id={`${id}-${name}`}
        label={title}
        value={value}
        placeholder={placeholder}
        onChange={set}
      />
    </Field>
  );

  return (
    <form onSubmit={save} className="inset" aria-label={p.entries[pair ? 'knobShortcuts' : kind]}>
      {needsApp ? (
        <Field id={`${id}-app`} label={p.app} hint={p.appHint}>
          <input
            id={`${id}-app`}
            list={`${id}-apps`}
            value={app}
            placeholder={p.appPlaceholder}
            maxLength={128}
            autoComplete="off"
            aria-describedby={`${id}-app-hint`}
            onChange={(event) => type(setApp, event.target.value)}
          />
          <datalist id={`${id}-apps`}>
            {apps.map((running) => (
              <option key={running.id} value={running.id}>
                {running.name}
              </option>
            ))}
          </datalist>
        </Field>
      ) : null}
      {kind === 'shortcut'
        ? recorder('keys', p.shortcut, keys, p.shortcutPlaceholder, (text) => type(setKeys, text))
        : null}
      {pair ? (
        <>
          {recorder('cw', t.form.turningRight, cw, 'Ctrl+Tab', setCw)}
          {recorder('ccw', t.form.turningLeft, ccw, 'Ctrl+Shift+Tab', setCcw)}
        </>
      ) : null}
      {kind === 'launch' ? (
        <Field id={`${id}-target`} label={p.target}>
          <input
            id={`${id}-target`}
            value={target}
            placeholder={p.targetPlaceholder}
            autoComplete="off"
            onChange={(event) => type(setTarget, event.target.value)}
          />
        </Field>
      ) : null}
      {named ? (
        <Field
          id={`${id}-label`}
          label={t.nameOnScreen}
          bad={problem !== null}
          hint={
            problem ??
            (label.length > LABEL_COMFORTABLE ? p.labelFade : pair ? undefined : p.labelOptional)
          }
        >
          <input
            id={`${id}-label`}
            value={label}
            autoComplete="off"
            aria-invalid={problem !== null}
            aria-describedby={`${id}-label-hint`}
            onChange={(event) => setLabel(event.target.value)}
          />
        </Field>
      ) : null}
      {policy.why ? (
        <p role="alert" className="small bad">
          {policy.why}
        </p>
      ) : null}
      <div className="acts field">
        <Act type="submit" main disabled={!ready}>
          {saving ? t.saving : submit}
        </Act>
        {onCancel ? <Act onClick={onCancel}>{t.cancel}</Act> : null}
      </div>
    </form>
  );
}

/** A pause between two steps of a macro. */
export function DelayForm({
  typed,
  onTyped,
  onSave,
  onCancel,
}: {
  typed?: string | undefined;
  onTyped: (text: string) => void;
  onSave: (ms: number) => void;
  onCancel: () => void;
}): ReactElement {
  const id = useId();
  const [text, setText] = useState(typed ?? '500');
  const ms = Number(text);
  const { delayMin, delayMax } = MACRO_LIMITS;
  const good = Number.isInteger(ms) && ms >= delayMin && ms <= delayMax;
  return (
    <form
      className="inset"
      aria-label={p.delay}
      onSubmit={(event) => {
        event.preventDefault();
        if (good) onSave(ms);
      }}
    >
      <Field id={id} label={p.delayMs} hint={good ? undefined : p.delayRange} bad={!good}>
        <input
          id={id}
          type="number"
          inputMode="numeric"
          value={text}
          aria-invalid={!good}
          aria-describedby={`${id}-hint`}
          onChange={(event) => {
            setText(event.target.value);
            onTyped(event.target.value);
          }}
        />
      </Field>
      <div className="acts field">
        <Act type="submit" main disabled={!good}>
          {p.add}
        </Act>
        <Act onClick={onCancel}>{t.cancel}</Act>
      </div>
    </form>
  );
}
