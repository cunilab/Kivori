import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { toast } from 'sonner';
import { Choices, Field, Line, Panel, Toggle } from '@/components/kivori/parts';
import { ScreenPicture } from '@/components/live-device/LiveDevice';
import type { ScreenFacts } from '@/components/live-device/screen-art';
import { setBrightness, setBuddySettings, setDisplayMode, setDisplaySettings } from '@/lib/ipc';
import { BRIGHTNESS_STEPS, DISPLAY_MODES, INTENSITIES } from '@/lib/ipc/types';
import type { ConfigDto, ConnectionStatusDto, DeskStatusDto, DisplayMode } from '@/lib/ipc/types';
import { hasCapability } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';

const t = strings.desk.screen;
const modes = strings.display.modes;

/** How long a chosen view may wait for the device to report it before the page shows the truth. */
export const PENDING_TIMEOUT_MS = 4000;

type Display = ConfigDto['display'];
type Buddy = ConfigDto['buddy'];

/**
 * A setting that moves at once and is dropped when the saved settings arrive, or when saving
 * failed: the screen never keeps showing something that was not stored.
 */
function usePending<T>(saved: T | null, revision: number | undefined) {
  const [pending, setPending] = useState<T | null>(null);
  useEffect(() => setPending(null), [revision]);
  const store = (next: T, save: () => Promise<unknown>): void => {
    setPending(next);
    save().catch((error: unknown) => {
      setPending(null);
      toast.error(strings.display.settingsFailed, { description: errorText(error) });
    });
  };
  return [pending ?? saved, store] as const;
}

/** What the device's screen shows now and by itself, and how its buddy behaves. */
export function ScreenPanel({
  config,
  desk,
  connection,
  facts,
  onClose,
}: {
  config: ConfigDto | null;
  desk: DeskStatusDto | null;
  connection: ConnectionStatusDto | null;
  facts: ScreenFacts;
  onClose: () => void;
}): ReactElement {
  const revision = config?.revision;
  const [display, storeDisplay] = usePending<Display>(config?.display ?? null, revision);
  const [step, storeStep] = usePending<number>(config?.display.brightness ?? null, revision);
  const [buddy, storeBuddy] = usePending<Buddy>(config?.buddy ?? null, revision);
  const [asked, setAsked] = useState<DisplayMode | null>(null);

  const mode = desk?.mode ?? null;
  const canShow = hasCapability(connection, 'deskStatusV1');
  const known =
    connection?.connection === 'connected' && connection.device?.identity?.known === true;
  const generation = connection?.connectionGeneration;

  useEffect(() => setAsked(null), [generation, canShow]);
  useEffect(() => {
    if (asked === null) return;
    if (mode === asked) {
      setAsked(null);
      return;
    }
    const timer = setTimeout(() => setAsked(null), PENDING_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [asked, mode]);

  const show = (view: DisplayMode): void => {
    if (!canShow || view === (asked ?? mode)) return;
    setAsked(view);
    setDisplayMode(view).catch((error: unknown) => {
      setAsked(null);
      toast.error(strings.display.failed, { description: errorText(error) });
    });
  };
  const setViews = (defaultView: DisplayMode, secondaryView: Display['secondaryView']): void => {
    if (!display) return;
    storeDisplay({ ...display, defaultView, secondaryView }, () =>
      setDisplaySettings(defaultView, secondaryView),
    );
  };
  const saveBuddy = (next: Buddy): void =>
    storeBuddy(next, () => setBuddySettings(next.reactions, next.intensity));

  const savedOnly = (...needs: Parameters<typeof hasCapability>[1][]): string | undefined =>
    known && !needs.every((need) => hasCapability(connection, need))
      ? strings.savedOnly
      : undefined;
  const now = canShow ? (asked ?? mode) : null;

  return (
    <Panel title={t.title} sub={t.body} onClose={onClose}>
      <h3 id="show-now">{t.now}</h3>
      <div className="views" role="radiogroup" aria-labelledby="show-now">
        {DISPLAY_MODES.map((view) => (
          <button
            key={view}
            type="button"
            role="radio"
            aria-checked={now === view}
            aria-busy={asked === view || undefined}
            disabled={!canShow}
            onClick={() => show(view)}
          >
            <ScreenPicture facts={facts} view={view} />
            {modes[view].name}
          </button>
        ))}
      </div>
      {canShow ? null : (
        <p className="small field" role="note">
          {known ? t.nowUnsupported : t.nowOffline}
        </p>
      )}

      <h3>{t.everyDay}</h3>
      <Field id="start-view" label={t.start} hint={savedOnly('deskStatusV1')}>
        <select
          id="start-view"
          value={display?.defaultView ?? ''}
          disabled={!display}
          onChange={(event) => {
            const view = event.target.value as DisplayMode;
            if (!display) return;
            // The other view must differ, so picking it here swaps the two.
            const twice = display.secondaryView;
            setViews(view, twice === view ? display.defaultView : twice);
          }}
        >
          {DISPLAY_MODES.map((view) => (
            <option key={view} value={view}>
              {modes[view].name}
            </option>
          ))}
        </select>
      </Field>
      <Field
        id="twice-view"
        label={t.twice}
        hint={savedOnly('physicalInputV1', 'buttonInputV1', 'doublePressV1')}
      >
        <select
          id="twice-view"
          value={display?.secondaryView ?? ''}
          disabled={!display}
          onChange={(event) =>
            display && setViews(display.defaultView, event.target.value as DisplayMode | 'cycle')
          }
        >
          {DISPLAY_MODES.map((view) => (
            <option key={view} value={view} disabled={view === display?.defaultView}>
              {modes[view].name}
            </option>
          ))}
          <option value="cycle">{t.cycle}</option>
        </select>
      </Field>
      <Field id="brightness" label={t.brightness} hint={savedOnly('idleLifeV1')}>
        <input
          id="brightness"
          type="range"
          min={1}
          max={BRIGHTNESS_STEPS}
          step={1}
          value={step ?? BRIGHTNESS_STEPS}
          disabled={step === null}
          aria-valuetext={format(t.brightnessValue, { step: step ?? BRIGHTNESS_STEPS })}
          onChange={(event) => {
            const next = Number(event.target.value);
            storeStep(next, () => setBrightness(next));
          }}
        />
      </Field>

      <h3>{t.buddy}</h3>
      <Line id="buddy-reactions" title={t.reactions} hint={t.reactionsHint}>
        <Toggle
          id="buddy-reactions"
          aria-describedby="buddy-reactions-hint"
          checked={buddy?.reactions ?? false}
          disabled={!buddy}
          onChange={(reactions) => buddy && saveBuddy({ ...buddy, reactions })}
        />
      </Line>
      <div className="field">
        <span>{t.lively}</span>
        <Choices
          label={t.lively}
          options={INTENSITIES.map((level) => [level, t.livelyLevels[level]] as const)}
          value={buddy?.intensity ?? null}
          disabled={!buddy}
          onChange={(intensity) => buddy && saveBuddy({ ...buddy, intensity })}
        />
        {known &&
        !hasCapability(connection, 'mascotInteraction') &&
        !hasCapability(connection, 'idleLifeV1') ? (
          <small>{strings.savedOnly}</small>
        ) : null}
      </div>
    </Panel>
  );
}
