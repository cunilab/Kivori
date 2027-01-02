import { useEffect, useMemo, useRef, useState } from 'react';
import type { ReactElement, ReactNode } from 'react';
import logoDay from '@brand/logo/solmarin-on-light.svg?url';
import logoNight from '@brand/logo/solmarin-on-navy.svg?url';
import { SeaDesk } from '@/components/solmarin/SeaDesk';
import { toast } from 'sonner';
import { Act, TextAct } from '@/components/solmarin/parts';
import { ProductArt } from '@/components/solmarin/product-art';
import { LiveDevice, type LiveDeviceHandle } from '@/components/live-device/LiveDevice';
import type { LiveEvents, LiveState } from '@/components/live-device/engine';
import { DEFAULT_SHOT, type Shot } from '@/components/live-device/shot';
import { uiConnection } from '@/hooks/use-solmarin';
import { getStartupSettings, markAccessibilityAsked, setLaunchAtLogin } from '@/lib/ipc';
import type {
  ConfigDto,
  ConnectionStatusDto,
  DeskStatusDto,
  StartupSettingsDto,
} from '@/lib/ipc/types';
import { sessionState } from '@/lib/device-support';
import { useTheme } from '@/lib/theme';
import { format, strings } from '@/lib/i18n/strings';
import { screenFacts, screenPower } from '../desk/model';
import type { Product } from '../desk/use-product';
import { useVolume } from '../desk/use-volume';
import { useAccessibility } from '../permissions/use-accessibility';
import { Customize } from './steps/Customize';
import { Permissions } from './steps/Permissions';
import { PlugIn } from './steps/PlugIn';
import { TryIt } from './steps/TryIt';
import { UseCase } from './steps/UseCase';

const t = strings.onboarding;

type StepId = 'plug' | 'permissions' | 'usecase' | 'customize' | 'try';
const ALL_STEPS: readonly StepId[] = ['plug', 'permissions', 'usecase', 'customize', 'try'];

/** How long the permission step stays green before it moves on by itself. */
export const PERMISSION_ADVANCE_MS = 900;

const seen = (around: number, above: number, distance: number): Shot => ({
  ...DEFAULT_SHOT,
  around,
  above,
  distance,
  up: 0,
  field: 17,
});
/** Each step looks at the device from where its question makes sense. */
const SHOTS: Record<StepId, Shot> = {
  plug: seen(-26, 38, 640),
  permissions: seen(-10, 44, 650),
  usecase: seen(18, 48, 660),
  customize: seen(-8, 56, 600),
  try: seen(0, 60, 640),
};

const NO_HISTORY: readonly number[] = [];

/** The device beside the questions: it wakes up when it connects and changes with the answers. */
function SetupPicture({
  step,
  connection,
  config,
  desk,
  product,
}: {
  step: StepId;
  connection: ConnectionStatusDto | null;
  config: ConfigDto | null;
  desk: DeskStatusDto | null;
  product: Product;
}): ReactElement {
  const figure = useRef<LiveDeviceHandle>(null);
  const { resolved } = useTheme();
  const volume = useVolume(desk);
  const profile = config?.profiles.find(({ id }) => id === 'general') ?? null;
  const power = screenPower(connection, uiConnection(connection), false);
  const on = power === 'on';
  // Here the screen shows what it will start with, so the answer is seen as it is given.
  const view = config?.display.defaultView;
  const facts = useMemo(() => {
    const now = screenFacts(profile, desk, power, NO_HISTORY, volume.percent);
    return view ? { ...now, view } : now;
  }, [profile, desk, power, volume.percent, view]);
  const state = useMemo<LiveState>(
    () => ({
      facts,
      shot: SHOTS[step],
      chosen: null,
      brightness: config?.display.brightness ?? 5,
      dark: resolved === 'dark',
      profiles: [],
      profileAt: 0,
      knobHolds: false,
    }),
    [facts, step, config?.display.brightness, resolved],
  );
  const wasOn = useRef(on);
  useEffect(() => {
    if (!wasOn.current && on) figure.current?.arrive();
    wasOn.current = on;
  }, [on]);

  const quiet = (): void => {};
  const events: LiveEvents = {
    onChoose: quiet,
    onTurn: (detents) => {
      if (!on || step !== 'try' || profile?.rotate.spec.kind !== 'systemVolume') return null;
      const now = volume.turn(profile.rotate.spec, detents);
      figure.current?.show('volume');
      return now?.end ? 'end' : null;
    },
    onPickProfile: quiet,
    onHover: quiet,
    onSay: quiet,
    onAway: quiet,
    onLayout: quiet,
  };
  return (
    <div className="setup__picture">
      <SeaDesk />
      {product.layout === 'rotary-three-button' ? (
        <LiveDevice
          ref={figure}
          label={product.name}
          state={state}
          events={events}
          availableControls={[]}
        />
      ) : (
        <div className="live-device__flat">
          <ProductArt connection={connection} showCaption={false} />
        </div>
      )}
    </div>
  );
}

/**
 * First-run setup, shown instead of the pages until it is finished or skipped: the device on one
 * side, one question on the other. The Accessibility step (macOS) is the one time setup asks by
 * itself: it is only there while macOS reports the permission off. Launch at login is the one
 * setting held back until Finish.
 */
export function Onboarding({
  connection,
  config,
  desk,
  product,
  updateAvailable,
  onRestore,
  updates,
  showFirmware = true,
  onComplete,
}: {
  connection: ConnectionStatusDto | null;
  config: ConfigDto | null;
  desk: DeskStatusDto | null;
  product: Product;
  updateAvailable: boolean;
  onRestore?: (() => void) | undefined;
  updates?: ReactNode;
  showFirmware?: boolean;
  /** Marks setup finished (Finish and Skip setup both call it). Rejects when it cannot be saved. */
  onComplete: () => Promise<void>;
}): ReactElement {
  const [step, setStep] = useState<StepId>('plug');
  const [busy, setBusy] = useState(false);
  const [finishError, setFinishError] = useState<string | null>(null);
  const [startup, setStartup] = useState<StartupSettingsDto | null>(null);
  // Explicit consent, on by default; nothing is changed until Finish.
  const [launch, setLaunch] = useState(true);

  const deviceReady = sessionState(connection) === 'ready';
  const accessibility = useAccessibility(step === 'permissions');
  // The step is in the list only while macOS says the permission is off (or while it is the open
  // step, so it can turn green before moving on): never when it is already on, never elsewhere.
  const steps = ALL_STEPS.filter(
    (id) => id !== 'permissions' || step === 'permissions' || accessibility.state === 'missing',
  );

  useEffect(() => {
    let active = true;
    getStartupSettings()
      .then((value) => {
        if (active) setStartup(value);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const index = steps.indexOf(step);
  const go = (to: number): void => setStep(steps[Math.min(Math.max(to, 0), steps.length - 1)]!);

  // Recorded when the step first shows with the permission off, so nothing asks by itself again.
  const recorded = useRef(false);
  useEffect(() => {
    if (step !== 'permissions' || accessibility.state !== 'missing' || recorded.current) return;
    recorded.current = true;
    markAccessibilityAsked().catch(() => {});
  }, [step, accessibility.state]);
  // Switched on while the step is open: show it green for a moment, then move on by itself.
  useEffect(() => {
    if (step !== 'permissions' || accessibility.state === null) return;
    if (accessibility.state === 'missing') return;
    const timer = setTimeout(
      () => setStep('usecase'),
      accessibility.state === 'granted' ? PERMISSION_ADVANCE_MS : 0,
    );
    return () => clearTimeout(timer);
  }, [step, accessibility.state]);

  const skipSetup = (): void => {
    setBusy(true);
    onComplete().catch(() => {
      setBusy(false);
      toast.error(t.done.failed);
    });
  };

  const finish = async (): Promise<void> => {
    setBusy(true);
    setFinishError(null);
    try {
      // Sent also when nothing seems to change: it is the person's answer, and an entry of the
      // earlier app that could not be read just now must not override it later.
      try {
        await setLaunchAtLogin(launch);
      } catch {
        // Not a reason to keep the person in setup; Settings can change it.
        toast.error(t.done.launchFailed);
      }
      await onComplete();
    } catch {
      setBusy(false);
      setFinishError(t.done.failed);
    }
  };

  // A step that waits for something can be left behind; the last one then says what is open.
  const ready =
    step === 'plug'
      ? deviceReady
      : step === 'permissions'
        ? accessibility.state === 'granted'
        : true;
  const { resolved } = useTheme();
  const open = [
    ...(deviceReady ? [] : (['plug'] as const)),
    ...(accessibility.state === 'missing' ? (['permissions'] as const) : []),
  ];

  return (
    <main className="setup" aria-label={t.label}>
      <SetupPicture
        step={step}
        connection={connection}
        config={config}
        desk={desk}
        product={product}
      />
      <div className="setup__say">
        <img
          className="setup__brand"
          src={resolved === 'dark' ? logoNight : logoDay}
          alt="Solmarin"
        />
        <p className="small" data-testid="onboarding-progress">
          {format(t.progress, { current: index + 1, total: steps.length })}
        </p>
        {step === 'plug' ? (
          <PlugIn
            connection={connection}
            updateAvailable={updateAvailable}
            products={product.announced}
            onRestore={onRestore}
            showFirmware={showFirmware && !updates}
          />
        ) : step === 'permissions' ? (
          <Permissions accessibility={accessibility} />
        ) : step === 'usecase' ? (
          <UseCase config={config} />
        ) : step === 'customize' ? (
          <Customize
            connection={connection}
            config={config}
            startup={startup}
            launchAtLogin={launch}
            onLaunchAtLogin={setLaunch}
          />
        ) : (
          <TryIt connection={connection} open={open} error={finishError} />
        )}
        {updates}
        <div className="setup__end">
          {index > 0 ? (
            <Act disabled={busy} onClick={() => go(index - 1)}>
              {t.back}
            </Act>
          ) : (
            <TextAct disabled={busy} onClick={skipSetup}>
              {t.skipSetup}
            </TextAct>
          )}
          {step === 'try' ? (
            <Act main disabled={busy} onClick={() => void finish()}>
              {busy ? t.done.finishing : t.done.finish}
            </Act>
          ) : ready ? (
            <Act main disabled={busy} onClick={() => go(index + 1)}>
              {t.continue}
            </Act>
          ) : (
            <Act disabled={busy} onClick={() => go(index + 1)}>
              {step === 'permissions' ? t.permissions.notNow : t.skipStep}
            </Act>
          )}
        </div>
      </div>
    </main>
  );
}
