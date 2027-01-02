import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { ChevronLeft, ChevronRight, Plus, X } from 'lucide-react';
import { Act, CapIcon, TextAct } from '@/components/solmarin/parts';
import { iconFor } from '@/components/live-device/icons';
import { deleteMacro, saveMacro } from '@/lib/ipc';
import { MACRO_LIMITS } from '@/lib/ipc/types';
import type {
  ActionCatalogEntryDto,
  ActionSpec,
  ConfigDto,
  MacroSpec,
  StartupPlatform,
  StepSpec,
} from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { ActionForm, DelayForm, hasForm, type FormKind } from '../controls/ActionForm';
import { labelProblem } from '../controls/action-rules';
import { macroTemplates } from '../controls/macro-templates';
import { macroUsage } from '../controls/macro-usage';
import { bindingName, listNames, sendsKeys } from '../desk/model';
import { useTry, type Saying } from '../desk/use-try';

const t = strings.desk.macros;
const old = strings.controls.macros;
const control = strings.desk.control;

type StepAction = Extract<StepSpec, { kind: 'action' }>['action'];
type StepKind = StepAction['kind'] | 'delay';
const STEP_KINDS: readonly StepKind[] = [
  'shortcut',
  'delay',
  'launch',
  'playPause',
  'previousTrack',
  'nextTrack',
  'systemMute',
  'micMute',
  'appMute',
];

/** A readable, unique id for a new macro (`standup`, `standup-2`). Never changes once saved. */
function newId(name: string, taken: readonly MacroSpec[]): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 40) || 'macro';
  const used = new Set(taken.map(({ id }) => id));
  let id = base;
  for (let n = 2; used.has(id); n += 1) id = `${base}-${n}`;
  return id;
}

/** What a step is called under its cap. */
function stepName(step: StepSpec): string {
  if (step.kind === 'delay') return strings.controls.picker.delay;
  return bindingName({ spec: step.action, label: null }, []);
}

/** The step form that is open, with what is typed into its one field. */
interface OpenStep {
  /** The step it replaces; `null` adds at the end. */
  at: number | null;
  /** `null` while the kind of step is still being picked. */
  form: FormKind | 'delay' | null;
  typed?: string;
}

export interface Draft {
  /** `null` until the first save gives it one. */
  id: string | null;
  name: string;
  steps: StepSpec[];
  stepKeys?: string[];
  open?: OpenStep | null;
  /** Kept only for its open step: all the rest is saved. */
  stepOnly?: boolean;
}

let stepVisit = 0;
const stepKey = (): string => `macro-step-${++stepVisit}`;

/**
 * One macro: its name on top, its steps as caps in a row. Every change saves by itself as soon as
 * the macro can run, so there is nothing to remember to press.
 */
function MacroDesk({
  initial,
  config,
  catalog,
  onChanged,
  onStep,
  onSaved,
  onDeleted,
}: {
  initial: Draft;
  config: ConfigDto;
  catalog: ActionCatalogEntryDto[] | null;
  /** The person changed something that is not saved. */
  onChanged: (draft: Draft) => void;
  /** A step form opened, was typed into or closed. */
  onStep: (draft: Draft) => void;
  /** `sent` is what is saved now. */
  onSaved: (id: string, sent: Draft) => void;
  onDeleted: () => void;
}): ReactElement {
  const [draft, setDraft] = useState(initial);
  const latest = useRef(draft);
  const focusAfterMove = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    focusAfterMove.current?.focus({ preventScroll: true });
    focusAfterMove.current = null;
  }, [draft.steps]);
  const [say, setSay] = useState<Saying | null>(null);
  const [asking, setAsking] = useState(false);
  const { start, cancel, countdown, running } = useTry();
  const { macros } = config;

  const uses = draft.id ? macroUsage(config, draft.id) : [];
  const problem = draft.name.trim() ? labelProblem(draft.name.trim()) : old.nameHint;
  const hasAction = draft.steps.some((step) => step.kind === 'action');
  const full = draft.steps.length >= MACRO_LIMITS.steps;
  // The palette of steps, or the form of one.
  const adding = draft.open ?? null;
  const setAdding = (open: OpenStep | null): void => {
    latest.current = { ...latest.current, open };
    setDraft(latest.current);
    onStep(latest.current);
  };

  const change = (next: Draft): void => {
    cancel();
    setSay(null);
    latest.current = next;
    setDraft(next);
    const name = next.name.trim();
    if (!name || labelProblem(name) || !next.steps.some((step) => step.kind === 'action')) return;
    const id = next.id ?? newId(name, macros);
    // The id is taken from now on, so a second change saves over this one and not beside it.
    latest.current = { ...latest.current, id };
    setDraft(latest.current);
    saveMacro({ id, name, steps: next.steps }).then(
      () => onSaved(id, next),
      (error: unknown) => setSay({ tone: 'bad', lead: control.saveFailed, rest: errorText(error) }),
    );
  };
  const setSteps = (
    steps: StepSpec[],
    stepKeys: string[] = latest.current.stepKeys ?? [],
  ): void => {
    const next = { ...latest.current, steps, stepKeys };
    onChanged(next);
    change(next);
  };
  const move = (from: number, to: number, button: HTMLButtonElement): void => {
    const steps = [...draft.steps];
    const [moved] = steps.splice(from, 1);
    if (moved) steps.splice(to, 0, moved);
    const keys = [...(draft.stepKeys ?? [])];
    const [movedKey] = keys.splice(from, 1);
    if (movedKey) keys.splice(to, 0, movedKey);
    const opposite = to === 0 ? 'later' : to === steps.length - 1 ? 'earlier' : null;
    focusAfterMove.current = opposite
      ? (button.parentElement?.querySelector(`[data-move="${opposite}"]`) ?? null)
      : button;
    setSteps(steps, keys);
  };
  const put = (step: StepSpec): void => {
    const at = adding?.at ?? null;
    setAdding(null);
    const steps =
      at === null
        ? [...draft.steps, step]
        : draft.steps.map((other, index) => (index === at ? step : other));
    const keys = [...(draft.stepKeys ?? [])];
    if (at === null) keys.push(stepKey());
    else keys[at] = stepKey();
    setSteps(steps, keys);
  };
  const pick = (kind: StepKind): void => {
    if (kind === 'delay') setAdding({ at: null, form: 'delay' });
    else if (hasForm(kind)) setAdding({ at: null, form: kind });
    else put({ kind: 'action', action: { kind } as Exclude<StepAction, { keys: string }> });
  };
  const blocked = (kind: StepKind): string | undefined => {
    if (kind === 'delay') return undefined;
    const entry = catalog?.find(({ id }) => id === kind);
    if (!entry) return strings.controls.loading;
    return entry.availability === 'available' ? undefined : (entry.reason ?? undefined);
  };
  const editing = adding?.at != null ? draft.steps[adding.at] : undefined;

  return (
    <main className="desk">
      <div className="desk-head">
        <div>
          <label className="big-name">
            <span className="sr-only">{old.name}</span>
            <input
              data-page-title
              value={draft.name}
              autoComplete="off"
              spellCheck={false}
              aria-invalid={problem !== null}
              placeholder={old.newTitle}
              onChange={(event) => {
                latest.current = { ...latest.current, name: event.target.value };
                setDraft(latest.current);
                onChanged(latest.current);
              }}
              onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
              onBlur={() => change(latest.current)}
            />
          </label>
          <p>
            {problem ??
              (uses.length > 0
                ? format(old.usedBy, {
                    list: listNames(
                      uses.map(({ profileName, controlName }) => `${profileName}, ${controlName}`),
                    ),
                  })
                : draft.id
                  ? t.unused
                  : t.unsaved)}
          </p>
        </div>
        {draft.id ? (
          <div className="desk-head__acts">
            {asking ? (
              <>
                <TextAct
                  onClick={() => {
                    setAsking(false);
                    deleteMacro(draft.id ?? '').then(onDeleted, (error: unknown) =>
                      setSay({ tone: 'bad', lead: old.deleteFailed, rest: errorText(error) }),
                    );
                  }}
                >
                  {format(old.deleteTitle, { name: draft.name })}
                </TextAct>
                <TextAct onClick={() => setAsking(false)}>{old.keep}</TextAct>
              </>
            ) : (
              <TextAct
                disabled={uses.length > 0}
                title={uses.length > 0 ? t.inUse : undefined}
                onClick={() => setAsking(true)}
              >
                {old.delete}
              </TextAct>
            )}
          </div>
        ) : null}
      </div>
      <div className="macro-steps">
        <ol className="chain" aria-label={old.stepsLabel}>
          {draft.steps.map((step, i) => {
            const n = i + 1;
            const form =
              step.kind === 'delay' ? 'delay' : hasForm(step.action.kind) ? step.action.kind : null;
            const face =
              step.kind === 'delay' ? (
                `${step.ms / 1000}s`
              ) : (
                <CapIcon name={iconFor(step.action as ActionSpec)} />
              );
            return (
              <li key={(draft.stepKeys ?? [])[i] ?? `macro-step-${i}`}>
                {form ? (
                  <button
                    type="button"
                    className="step-cap"
                    aria-label={format(old.editStep, { n })}
                    onClick={() => setAdding(adding?.at === i ? adding : { at: i, form })}
                  >
                    {face}
                  </button>
                ) : (
                  <span className="step-cap">{face}</span>
                )}
                <b>{stepName(step)}</b>
                <span className="step-moves">
                  <button
                    type="button"
                    disabled={i === 0}
                    data-move="earlier"
                    aria-label={format(t.earlier, { n })}
                    onClick={(event) => move(i, i - 1, event.currentTarget)}
                  >
                    <ChevronLeft aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    aria-label={format(old.remove, { n })}
                    onClick={() => {
                      setAdding(null);
                      setSteps(
                        draft.steps.filter((_, index) => index !== i),
                        (draft.stepKeys ?? []).filter((_, index) => index !== i),
                      );
                    }}
                  >
                    <X aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    disabled={i === draft.steps.length - 1}
                    data-move="later"
                    aria-label={format(t.later, { n })}
                    onClick={(event) => move(i, i + 1, event.currentTarget)}
                  >
                    <ChevronRight aria-hidden="true" />
                  </button>
                </span>
              </li>
            );
          })}
          {full ? null : (
            <li>
              <button
                type="button"
                className="step-cap step-cap--add"
                aria-label={old.addStep}
                aria-expanded={adding?.at === null}
                onClick={() => setAdding(adding ? null : { at: null, form: null })}
              >
                <Plus aria-hidden="true" />
              </button>
              <b aria-hidden="true">{old.addStep}</b>
            </li>
          )}
        </ol>
        {adding ? (
          <div className="step-form">
            {adding.form === 'delay' ? (
              <DelayForm
                key={adding.at}
                typed={adding.typed}
                onTyped={(typed) => setAdding({ ...adding, typed })}
                onSave={(ms) => put({ kind: 'delay', ms })}
                onCancel={() => setAdding(null)}
              />
            ) : adding.form ? (
              <ActionForm
                key={`${adding.at}:${adding.form}`}
                kind={adding.form}
                spec={editing?.kind === 'action' ? editing.action : null}
                label={null}
                named={false}
                submit={adding.at === null ? strings.desk.add.add : control.save}
                typed={adding.typed}
                onTyped={(typed) => setAdding({ ...adding, typed })}
                onSave={(spec) => {
                  if (spec.kind !== 'appVolume' && spec.kind !== 'shortcuts') {
                    put({ kind: 'action', action: spec });
                  }
                }}
                onCancel={() => setAdding(null)}
              />
            ) : (
              <div className="inset">
                <div className="caps" role="group" aria-label={old.addStep}>
                  {STEP_KINDS.map((kind) => {
                    const why = blocked(kind);
                    return (
                      <button
                        key={kind}
                        type="button"
                        className="cap"
                        disabled={why !== undefined}
                        title={why}
                        onClick={() => pick(kind)}
                      >
                        <i>
                          <CapIcon
                            name={kind === 'delay' ? 'wait' : iconFor({ kind } as ActionSpec)}
                          />
                        </i>
                        <span>
                          {kind === 'delay' ? strings.controls.picker.delay : control.caps[kind]}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        ) : null}
      </div>
      <div className="macro-foot">
        {countdown !== null ? (
          <Act main onClick={cancel}>
            {control.cancel}
          </Act>
        ) : (
          <Act
            main
            disabled={!draft.id || !hasAction || running}
            onClick={() => {
              const spec: ActionSpec = { kind: 'macro', id: draft.id ?? '' };
              setSay(null);
              start(spec, { sendsKeys: sendsKeys(spec, macros), onDone: setSay });
            }}
          >
            {running ? control.trying : control.try}
          </Act>
        )}
        <span role={say?.tone === 'bad' ? 'alert' : 'status'}>
          {countdown !== null ? (
            <>
              <b>{format(control.countdown, { seconds: countdown })}</b> {control.countdownBody}
            </>
          ) : say ? (
            <>
              <b>{say.lead}</b> {say.rest}
            </>
          ) : full ? (
            old.tooMany
          ) : (
            t.order
          )}
        </span>
      </div>
    </main>
  );
}

/** Macros: one press, a few actions in a row. */
export function MacrosPage({
  config,
  catalog,
  platform,
  startNew,
  unfinished,
}: {
  config: ConfigDto | null;
  catalog: ActionCatalogEntryDto[] | null;
  platform: StartupPlatform | null;
  /** Opens on a new macro, as when a control asked for one. */
  startNew: boolean;
  /** What was begun here and is not saved. The window keeps it while this page is closed. */
  unfinished: { current: Draft | null };
}): ReactElement {
  const visits = useRef(0);
  const [open, setOpen] = useState<(Draft & { key: number }) | null>(null);
  const macros = config?.macros ?? [];
  const full = macros.length >= MACRO_LIMITS.macros;
  const show = (draft: Draft): void =>
    setOpen({
      ...draft,
      stepKeys: draft.stepKeys ?? draft.steps.map(() => stepKey()),
      key: ++visits.current,
    });
  const blank = (): Draft => ({
    id: null,
    name: old.newTitle,
    steps: [],
    stepKeys: [],
  });
  /** Going to another one gives up what was begun. */
  const pick = (draft: Draft): void => {
    unfinished.current = null;
    show(draft);
  };

  const ready = config !== null;
  useEffect(() => {
    if (!ready) return;
    const first = macros[0];
    const savedId = unfinished.current?.id;
    if (savedId != null && !macros.some(({ id }) => id === savedId)) unfinished.current = null;
    const begun = unfinished.current;
    // Unfinished work comes first. Asked for a new macro, only an unfinished new one does.
    if (begun && (!startNew || begun.id === null)) show(begun);
    else if (startNew) show(blank());
    else if (first) show(first);
    // Only when the page opens: later the user's own choice stands.
  }, [ready]);

  return (
    <div className="app-body" data-page="macros">
      <nav className="names" aria-label={old.title}>
        <ul>
          {macros.map((macro) => (
            <li key={macro.id}>
              <button
                type="button"
                aria-current={open?.id === macro.id}
                onClick={() => pick(macro)}
              >
                <span>{macro.name}</span>
              </button>
            </li>
          ))}
          {macros.length === 0 ? <li className="names__none">{t.none}</li> : null}
          <li>
            <button
              type="button"
              className="names__more"
              disabled={!config || full}
              onClick={() => pick(blank())}
            >
              <span>{old.create}</span>
            </button>
          </li>
          <li>
            <h2>{t.from}</h2>
          </li>
          {macroTemplates(platform).map(({ key, steps }) => (
            <li key={key}>
              <button
                type="button"
                className="names__more"
                title={old.templates[key].description}
                disabled={!config || full || platform === null}
                onClick={() => {
                  const draft = { id: null, name: old.templates[key].name, steps };
                  show(draft);
                  // Choosing one already begins a macro.
                  unfinished.current = draft;
                }}
              >
                <span>{old.templates[key].name}</span>
              </button>
            </li>
          ))}
        </ul>
      </nav>
      {config && open ? (
        <MacroDesk
          key={open.key}
          initial={open}
          config={config}
          catalog={catalog}
          onChanged={(draft) => {
            unfinished.current = { ...draft, stepOnly: false };
          }}
          onStep={(draft) => {
            const begun = unfinished.current;
            if (begun && !begun.stepOnly) unfinished.current = { ...draft, stepOnly: false };
            else unfinished.current = draft.open ? { ...draft, stepOnly: true } : null;
          }}
          onSaved={(id, sent) => {
            const begun = unfinished.current;
            // Unless it was changed again since it was sent.
            if (begun?.name === sent.name && begun.steps === sent.steps) {
              unfinished.current = begun.open ? { ...begun, id, stepOnly: true } : null;
            }
            setOpen((now) => (now ? { ...now, id } : now));
          }}
          onDeleted={() => {
            unfinished.current = null;
            const next = macros.find(({ id }) => id !== open.id);
            if (next) show(next);
            else setOpen(null);
          }}
        />
      ) : (
        <main className="desk">
          <div className="desk-head">
            <div>
              <h1 className="big-title" tabIndex={-1} data-page-title>
                {old.title}
              </h1>
              <p>{t.what}</p>
            </div>
          </div>
        </main>
      )}
    </div>
  );
}
