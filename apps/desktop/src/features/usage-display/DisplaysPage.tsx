import { useLayoutEffect, useRef, useState, type ReactElement } from 'react';
import { ArrowDown, ArrowUp, GripVertical } from 'lucide-react';
import { Button } from '@kivori/ui/components/button';
import { Slider } from '@kivori/ui/components/slider';
import { Switch } from '@kivori/ui/components/switch';
import { Page } from '@/components/kivori/page';
import { format, strings } from '@/lib/i18n/strings';
import {
  BUOY_CLOCK_FACES as CLOCK_FACES,
  BUOY_CLOCK_FORMATS as CLOCK_FORMATS,
  BUOY_DISPLAYS as DISPLAYS,
  BUOY_USAGE_FACES as USAGE_FACES,
  BRIGHTNESS_STEPS,
  type BuoyDisplay as Display,
  type BuoySettingsDto as DisplaySettings,
} from '@/lib/ipc/types';
import livingSeaB from './faces/living-sea-b.png';
import livingSeaA from './faces/living-sea-a.png';
import rings from './faces/rings.png';
import fuelDial from './faces/fuel-dial.png';
import allAccounts from './faces/all-accounts.png';
import willItLast from './faces/will-it-last.png';
import digital from './faces/digital.png';
import hands from './faces/hands.png';
import clockWithUsage from './faces/clock-with-usage.png';
import type { UsageDisplaySettings } from './settings';

const t = strings.usageDisplay;
const faces = {
  livingSeaB,
  livingSeaA,
  rings,
  fuelDial,
  allAccounts,
  willItLast,
  digital,
  hands,
  clockWithUsage,
};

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
    <label className="grid min-w-0 gap-1 text-sm font-medium">
      {label}
      <select
        className="min-w-0 rounded-md border bg-background px-2 py-1.5 font-normal focus-visible:outline-2 focus-visible:outline-ring"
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
    <section aria-label={strings.navigation.displays} className="space-y-2">
      <p className="text-sm text-muted-foreground">{t.oneStaysOn}</p>
      <ol className="divide-y rounded-lg border">
        {settings.order.map((display, position) => {
          const index = DISPLAYS.indexOf(display);
          const name = t.display[display];
          const shown = settings.enabled[index];
          const up = settings.order[position - 1];
          const down = settings.order[position + 1];
          return (
            <li
              key={display}
              className="flex min-w-0 flex-wrap items-center justify-between gap-2 p-2"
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
              <div className="flex flex-1 items-center gap-2">
                <span
                  draggable
                  aria-hidden="true"
                  title={format(t.drag, { display: name })}
                  className="cursor-grab text-muted-foreground active:cursor-grabbing"
                  onDragStart={(event) => {
                    drag.current = display;
                    event.dataTransfer.setData('text/plain', display);
                    event.dataTransfer.effectAllowed = 'move';
                  }}
                  onDragEnd={() => {
                    drag.current = null;
                  }}
                >
                  <GripVertical className="pointer-events-none size-4" />
                </span>
                <span className="text-sm font-medium">{name}</span>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-disabled={!up}
                  aria-label={format(t.moveUp, { display: name })}
                  className="aria-disabled:opacity-40"
                  onClick={(event) => up && move(display, up, event.currentTarget)}
                >
                  <ArrowUp aria-hidden="true" />
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-disabled={!down}
                  aria-label={format(t.moveDown, { display: name })}
                  className="aria-disabled:opacity-40"
                  onClick={(event) => down && move(display, down, event.currentTarget)}
                >
                  <ArrowDown aria-hidden="true" />
                </Button>
                <Switch
                  aria-label={name}
                  checked={shown}
                  disabled={shown && lastEnabled}
                  onCheckedChange={(checked) => toggle(index, checked)}
                />
              </div>
            </li>
          );
        })}
      </ol>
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

function FaceExample({ face, label }: { face: keyof typeof faces; label: string }): ReactElement {
  return (
    <img
      src={faces[face]}
      alt={format(t.faceExample, { face: label })}
      width={48}
      height={48}
      className="size-12 shrink-0 rounded-full"
    />
  );
}

export function FirstDisplayChoice({
  preferences: { settings, change, error },
}: {
  preferences: UsageDisplaySettings;
}): ReactElement | null {
  if (!settings) return error ? <p role="alert">{error}</p> : null;
  const first = settings.order.find((display) => settings.enabled[DISPLAYS.indexOf(display)]);
  if (!first) return null;
  return (
    <div className="grid gap-3">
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
      {first === 'usage' && (
        <div className="flex items-end gap-2">
          <FaceExample face={settings.usageFace} label={t.usageFace[settings.usageFace]} />
          <Choice
            label={t.usageFaceLabel}
            options={USAGE_FACES}
            labels={t.usageFace}
            value={settings.usageFace}
            onChange={(usageFace) => change((base) => ({ ...base, usageFace }))}
          />
        </div>
      )}
      {first === 'clock' && (
        <div className="flex items-end gap-2">
          <FaceExample face={settings.clockFace} label={t.clockFace[settings.clockFace]} />
          <Choice
            label={t.clockFaceLabel}
            options={CLOCK_FACES}
            labels={t.clockFace}
            value={settings.clockFace}
            onChange={(clockFace) => change((base) => ({ ...base, clockFace }))}
          />
        </div>
      )}
      {error && <p role="alert">{error}</p>}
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
  const [volumeDraft, setVolumeDraft] = useState<number | null>(null);
  const volume = volumeDraft ?? settings.volume;
  return (
    <>
      <section aria-label={t.sample} className="grid gap-3 rounded-lg border p-3 sm:grid-cols-2">
        <div className="flex items-end gap-2">
          <FaceExample face={settings.usageFace} label={t.usageFace[settings.usageFace]} />
          <Choice
            label={t.usageFaceLabel}
            options={USAGE_FACES}
            labels={t.usageFace}
            value={settings.usageFace}
            onChange={(value) => set('usageFace', value)}
          />
        </div>
        <div className="flex items-end gap-2">
          <FaceExample face={settings.clockFace} label={t.clockFace[settings.clockFace]} />
          <Choice
            label={t.clockFaceLabel}
            options={CLOCK_FACES}
            labels={t.clockFace}
            value={settings.clockFace}
            onChange={(value) => set('clockFace', value)}
          />
        </div>
      </section>
      <section aria-label={t.behavior} className="grid gap-4 rounded-lg border p-3">
        <div className="flex items-center justify-between gap-4">
          <div>
            <label htmlFor="display-by-itself" className="text-sm font-medium">
              {t.byItself}
            </label>
            <p id="display-by-itself-detail" className="text-sm text-muted-foreground">
              {t.byItselfDetail}
            </p>
          </div>
          <Switch
            id="display-by-itself"
            aria-describedby="display-by-itself-detail"
            checked={settings.byItself}
            onCheckedChange={(value) => set('byItself', value)}
          />
        </div>
        <div className="flex items-center justify-between gap-4">
          <div>
            <label htmlFor="display-welcome" className="text-sm font-medium">
              {t.welcome}
            </label>
            <p id="display-welcome-detail" className="text-sm text-muted-foreground">
              {t.welcomeDetail}
            </p>
          </div>
          <Switch
            id="display-welcome"
            aria-describedby="display-welcome-detail"
            checked={settings.welcome}
            onCheckedChange={(value) => set('welcome', value)}
          />
        </div>
        <Choice
          label={t.clockFormat}
          options={CLOCK_FORMATS}
          labels={t.format}
          value={settings.clockFormat}
          onChange={(value) => set('clockFormat', value)}
        />
        <div className="grid gap-2">
          <div className="flex items-center justify-between text-sm">
            <span className="font-medium">{t.brightness}</span>
            <span aria-hidden="true" className="tabular-nums">
              {settings.brightness}/{BRIGHTNESS_STEPS}
            </span>
          </div>
          <Slider
            aria-label={t.brightness}
            min={1}
            max={BRIGHTNESS_STEPS}
            value={settings.brightness}
            onValueChange={(value) => {
              if (typeof value === 'number') set('brightness', value);
            }}
          />
        </div>
        <div className="grid gap-2">
          <div className="flex items-center justify-between text-sm">
            <span className="font-medium">{t.sound}</span>
            <span aria-hidden="true" className="tabular-nums">
              {volume}%
            </span>
          </div>
          <Slider
            aria-label={t.sound}
            value={volume}
            onValueChange={(value) => {
              if (typeof value === 'number') setVolumeDraft(value);
            }}
            onValueCommitted={(value) => {
              setVolumeDraft(null);
              if (typeof value === 'number') set('volume', value);
            }}
          />
        </div>
      </section>
    </>
  );
}

export function DisplaysPage({
  preferences: { settings, error, change },
  connected,
}: {
  preferences: UsageDisplaySettings;
  connected: boolean;
}): ReactElement {
  return (
    <Page title={strings.navigation.displays} description={t.description}>
      {!connected && settings && <p className="text-sm text-muted-foreground">{t.savedOffline}</p>}
      {error && (
        <p role="alert" className="rounded-lg border border-destructive p-3 text-sm">
          {error}
        </p>
      )}
      {settings && (
        <>
          <DisplayOrder settings={settings} change={change} />
          <DisplayPreferences settings={settings} change={change} />
        </>
      )}
    </Page>
  );
}
