import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactElement } from 'react';
import { ArrowDown, ArrowUp, GripVertical } from 'lucide-react';
import { Field, Line, Panel, Toggle } from '@/components/solmarin/parts';
import { format, strings } from '@/lib/i18n/strings';
import {
  BOBBER_CLOCK_FACES as CLOCK_FACES,
  BOBBER_CLOCK_FORMATS as CLOCK_FORMATS,
  BOBBER_DISPLAYS as DISPLAYS,
  BOBBER_USAGE_FACES as USAGE_FACES,
  BRIGHTNESS_STEPS,
  type BobberDisplay as Display,
  type BobberSettingsDto as DisplaySettings,
} from '@/lib/ipc/types';
import { faceExamples as faces } from './face-examples';
import { SettingsError } from './SettingsError';
import type { UsageDisplaySettings } from './settings';

const t = strings.usageDisplay;
function Choice<T extends string>({
  label,
  options,
  labels,
  value,
  onChange,
}: {
  label: string;
  options: readonly T[];
  labels: Record<T, string>;
  value: T;
  onChange: (value: T) => void;
}): ReactElement {
  return (
    <label className="field">
      <span>{label}</span>
      <select
        value={value}
        onChange={(event) => {
          const next = options.find((option) => option === event.currentTarget.value);
          if (next) onChange(next);
        }}
      >
        {options.map((option) => (
          <option key={option} value={option}>
            {labels[option]}
          </option>
        ))}
      </select>
    </label>
  );
}

function DisplayOrder({
  settings,
  change,
}: {
  settings: DisplaySettings;
  change: UsageDisplaySettings['change'];
}): ReactElement {
  const drag = useRef<Display | null>(null);
  const focus = useRef<HTMLButtonElement | null>(null);
  const [moved, setMoved] = useState<Display | null>(null);
  const lastEnabled = settings.enabled.filter(Boolean).length === 1;

  useLayoutEffect(() => {
    focus.current?.focus();
    focus.current = null;
  }, [settings.order]);

  const move = (display: Display, destination: Display, control?: HTMLButtonElement): void => {
    if (display === destination) return;
    focus.current = control ?? null;
    setMoved(display);
    change((base) => {
      const order: DisplaySettings['order'] = [...base.order];
      order.splice(order.indexOf(display), 1);
      order.splice(base.order.indexOf(destination), 0, display);
      return { ...base, order };
    });
  };

  const toggle = (index: number, checked: boolean): void => {
    change((base) => {
      const enabled: DisplaySettings['enabled'] = [...base.enabled];
      enabled[index] = checked;
      return enabled.includes(true) ? { ...base, enabled } : base;
    });
  };

  return (
    <section aria-label={strings.navigation.displays}>
      <h3>{t.order}</h3>
      <p className="small">{t.oneStaysOn}</p>
      <ol className="order">
        {settings.order.map((display, position) => {
          const index = DISPLAYS.indexOf(display);
          const name = t.display[display];
          const shown = settings.enabled[index]!;
          const up = settings.order[position - 1];
          const down = settings.order[position + 1];
          return (
            <li
              key={display}
              onDragOver={(event) => {
                if (drag.current) event.preventDefault();
              }}
              onDrop={(event) => {
                if (!drag.current) return;
                event.preventDefault();
                move(drag.current, display);
                drag.current = null;
              }}
            >
              <span
                draggable
                aria-hidden="true"
                title={format(t.drag, { display: name })}
                className="order__grip"
                onDragStart={(event) => {
                  drag.current = display;
                  event.dataTransfer.setData('text/plain', display);
                  event.dataTransfer.effectAllowed = 'move';
                }}
                onDragEnd={() => {
                  drag.current = null;
                }}
              >
                <GripVertical />
              </span>
              <b>{name}</b>
              <button
                type="button"
                className="icon-act"
                aria-disabled={!up}
                aria-label={format(t.moveUp, { display: name })}
                onClick={(event) => up && move(display, up, event.currentTarget)}
              >
                <ArrowUp aria-hidden="true" />
              </button>
              <button
                type="button"
                className="icon-act"
                aria-disabled={!down}
                aria-label={format(t.moveDown, { display: name })}
                onClick={(event) => down && move(display, down, event.currentTarget)}
              >
                <ArrowDown aria-hidden="true" />
              </button>
              <Toggle
                aria-label={name}
                checked={shown}
                disabled={shown && lastEnabled}
                onChange={(checked) => toggle(index, checked)}
              />
            </li>
          );
        })}
      </ol>
      <p className="small">{t.musicPrivacy}</p>
      <p role="status" className="sr-only">
        {moved &&
          format(t.moved, {
            display: t.display[moved],
            position: settings.order.indexOf(moved) + 1,
            total: settings.order.length,
          })}
      </p>
    </section>
  );
}

function FaceGroup<T extends keyof typeof faces>({
  label,
  options,
  labels,
  value,
  onChange,
}: {
  label: string;
  options: readonly T[];
  labels: Record<T, string>;
  value: T;
  onChange: (value: T) => void;
}): ReactElement {
  const name = useId();
  const heading = `${name}-heading`;
  return (
    <fieldset role="radiogroup" aria-labelledby={heading} className="faces">
      <legend id={heading}>{label}</legend>
      <div>
        {options.map((option) => (
          <label key={option}>
            <input
              type="radio"
              name={name}
              value={option}
              checked={value === option}
              onChange={() => onChange(option)}
              className="sr-only"
            />
            <img src={faces[option]} alt="" width={64} height={64} />
            <span>{labels[option]}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function FaceChoices({
  settings,
  change,
}: {
  settings: DisplaySettings;
  change: UsageDisplaySettings['change'];
}): ReactElement {
  return (
    <div className="faces-all">
      <FaceGroup
        label={t.usageFaceLabel}
        options={USAGE_FACES}
        labels={t.usageFace}
        value={settings.usageFace}
        onChange={(usageFace) => change((base) => ({ ...base, usageFace }))}
      />
      <FaceGroup
        label={t.clockFaceLabel}
        options={CLOCK_FACES}
        labels={t.clockFace}
        value={settings.clockFace}
        onChange={(clockFace) => change((base) => ({ ...base, clockFace }))}
      />
    </div>
  );
}

export function FirstDisplayChoice({
  preferences,
}: {
  preferences: UsageDisplaySettings;
}): ReactElement | null {
  const { settings, change } = preferences;
  if (!settings) return <SettingsError preferences={preferences} />;
  const first = settings.order.find((display) => settings.enabled[DISPLAYS.indexOf(display)]);
  if (!first) return null;
  return (
    <div className="first-display">
      <Choice
        label={strings.usageSetup.first}
        options={DISPLAYS}
        labels={t.display}
        value={first}
        onChange={(value) => {
          change((base) => {
            const order: DisplaySettings['order'] = [...base.order];
            order.unshift(...order.splice(order.indexOf(value), 1));
            const enabled: DisplaySettings['enabled'] = [...base.enabled];
            enabled[DISPLAYS.indexOf(value)] = true;
            return { ...base, order, enabled };
          });
        }}
      />
      <FaceChoices settings={settings} change={change} />
      <SettingsError preferences={preferences} />
    </div>
  );
}

function DisplayPreferences({
  settings,
  change,
}: {
  settings: DisplaySettings;
  change: UsageDisplaySettings['change'];
}): ReactElement {
  const set = <K extends keyof DisplaySettings>(key: K, value: DisplaySettings[K]): void => {
    change((base) => (base[key] === value ? base : { ...base, [key]: value }));
  };
  // The volume is saved when the drag ends, so the device does not chirp at every step.
  const [volumeDraft, setVolumeDraft] = useState<number | null>(null);
  const volume = volumeDraft ?? settings.volume;
  const volumeRef = useRef<HTMLInputElement>(null);
  const commit = useRef<(value: number) => void>(() => {});
  commit.current = (value) => {
    setVolumeDraft(null);
    set('volume', value);
  };
  useEffect(() => {
    // React's onChange fires on every step; the native `change` only on release or a key.
    const input = volumeRef.current;
    if (!input) return;
    const done = (): void => commit.current(Number(input.value));
    input.addEventListener('change', done);
    return () => input.removeEventListener('change', done);
  }, []);
  return (
    <>
      <section aria-label={t.sample}>
        <FaceChoices settings={settings} change={change} />
      </section>
      <section aria-label={t.behavior}>
        <Line id="display-by-itself" title={t.byItself} hint={t.byItselfDetail}>
          <Toggle
            id="display-by-itself"
            aria-describedby="display-by-itself-hint"
            checked={settings.byItself}
            onChange={(value) => set('byItself', value)}
          />
        </Line>
        <Line id="display-welcome" title={t.welcome} hint={t.welcomeDetail}>
          <Toggle
            id="display-welcome"
            aria-describedby="display-welcome-hint"
            checked={settings.welcome}
            onChange={(value) => set('welcome', value)}
          />
        </Line>
        <Choice
          label={t.clockFormat}
          options={CLOCK_FORMATS}
          labels={t.format}
          value={settings.clockFormat}
          onChange={(value) => set('clockFormat', value)}
        />
        <Field
          id="display-brightness"
          label={t.brightness}
          hint={<span aria-hidden="true">{`${settings.brightness}/${BRIGHTNESS_STEPS}`}</span>}
        >
          <input
            id="display-brightness"
            type="range"
            min={1}
            max={BRIGHTNESS_STEPS}
            value={settings.brightness}
            onChange={(event) => set('brightness', Number(event.target.value))}
          />
        </Field>
        <Field id="display-sound" label={t.sound} hint={<span aria-hidden="true">{volume}%</span>}>
          <input
            ref={volumeRef}
            id="display-sound"
            type="range"
            min={0}
            max={100}
            value={volume}
            onChange={(event) => setVolumeDraft(Number(event.target.value))}
          />
        </Field>
      </section>
    </>
  );
}

export function DisplaysPanel({
  preferences,
  connected,
  supported = connected,
  onClose,
}: {
  preferences: UsageDisplaySettings;
  connected: boolean;
  supported?: boolean;
  onClose: () => void;
}): ReactElement {
  const { settings, change } = preferences;
  return (
    <Panel title={strings.navigation.displays} sub={t.description} onClose={onClose}>
      {!connected && settings && <p className="small">{t.savedOffline}</p>}
      {connected && !supported && settings && <p className="small">{t.savedForUpdate}</p>}
      <SettingsError preferences={preferences} />
      {settings && (
        <>
          <DisplayOrder settings={settings} change={change} />
          <DisplayPreferences settings={settings} change={change} />
        </>
      )}
    </Panel>
  );
}
