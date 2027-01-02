import { useEffect, useMemo, useRef, useState, type ReactElement, type ReactNode } from 'react';
import logoDay from '@brand/logo/solmarin-on-light.svg?url';
import logoNight from '@brand/logo/solmarin-on-navy.svg?url';
import { SeaDesk } from '@/components/solmarin/SeaDesk';
import { Act, TextAct } from '@/components/solmarin/parts';
import type { PuckEvents, PuckState } from '@/components/live-device/puck-engine';
import { DEFAULT_SHOT } from '@/components/live-device/shot';
import { useAiSnapshot } from '@/hooks/use-solmarin';
import { canReadAiAccounts, hasCapability } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { searchAiAccounts, simulateUsageTap } from '@/lib/ipc';
import type { AiAccountDto, ConnectionStatusDto } from '@/lib/ipc/types';
import { useTheme } from '@/lib/theme';
import { usageSimulationEnabled } from '@/lib/usage-simulation';
import { AlertsQuestion } from '../ai/AlertsQuestion';
import { LiveBobber } from '../ai/LiveBobber';
import { FirmwareUpdate } from '../device/FirmwareUpdate';
import type { Product } from '../desk/use-product';
import { StepFrame } from '../onboarding/steps/frame';
import { FrameCanvas, useDeviceScreen } from './device-screen';
import { faceExamples } from './face-examples';
import { FirstDisplayChoice } from './DisplaysPanel';
import type { UsageDisplaySettings } from './settings';
import { useUsageScreen } from './use-usage-screen';

const t = strings.usageSetup;
const steps = ['firmware', 'accounts', 'displays', 'tap'] as const;
const details = {
  firmware: t.firmwareDetail,
  accounts: t.accountsDetail,
  displays: t.displaysDetail,
  tap: t.tapDetail,
};

function AccountsStep(): ReactElement {
  const snapshot = useAiSnapshot();
  const [problems, setProblems] = useState<{ account: AiAccountDto; problem: string }[]>([]);
  const [searchError, setSearchError] = useState<string | null>(null);
  useEffect(() => {
    void searchAiAccounts(false).catch((error: unknown) => {
      setSearchError(error instanceof Error ? error.message : String(error));
    });
  }, []);
  const accounts = snapshot?.accounts ?? [];
  const status =
    snapshot?.search.state === 'running'
      ? strings.ai.search.looking
      : accounts.length
        ? format(t.found, { names: accounts.map(({ name }) => name).join(', ') })
        : snapshot?.search.state === 'done'
          ? strings.ai.search.none
          : strings.ai.search.notStarted;
  return (
    <div>
      <p role="status">{status}</p>
      {searchError && (
        <p role="alert" className="bad field">
          {searchError}
        </p>
      )}
      <AlertsQuestion
        accounts={accounts.filter(({ asksAlerts }) => asksAlerts)}
        problems={problems}
        onTryAlerts={(account) => (problem) =>
          setProblems((old) => [
            ...old.filter((entry) => entry.account.id !== account.id),
            { account, problem },
          ])
        }
        onCloseRefusal={(id) =>
          setProblems((old) => old.filter(({ account }) => account.id !== id))
        }
      />
    </div>
  );
}

const STILL: PuckEvents = { onFlip: () => {}, onAway: () => {}, onLayout: () => {} };

/** Bobber beside the questions: its own screen once it reports one, else the chosen face. */
function SetupPicture({
  connection,
  preferences,
  name,
}: {
  connection: ConnectionStatusDto | null;
  preferences: UsageDisplaySettings;
  name: string;
}): ReactElement {
  const { resolved } = useTheme();
  const device = useDeviceScreen(connection);
  const state = useMemo<PuckState>(
    () => ({
      dark: resolved === 'dark',
      shot: { ...DEFAULT_SHOT, above: 64, distance: 640, up: -0.03 },
    }),
    [resolved],
  );
  const face = preferences.settings?.usageFace ?? 'livingSeaB';
  return (
    <div className="setup__picture" data-device="bobber">
      <SeaDesk />
      <LiveBobber
        label={name}
        state={state}
        events={STILL}
        screen={
          device.picture ? (
            <FrameCanvas picture={device.picture} name={device.name} />
          ) : (
            <img src={faceExamples[face]} alt="" className="device-frame" />
          )
        }
      />
    </div>
  );
}

/** A Bobber's first setup, laid out like the knob's: the device on one side, a question on the other. */
export function UsageSetup({
  connection,
  preferences,
  product,
  updates,
  showFirmware = true,
  onFinish,
}: {
  connection: ConnectionStatusDto | null;
  preferences: UsageDisplaySettings;
  product?: Product | undefined;
  updates?: ReactNode;
  showFirmware?: boolean;
  onFinish: () => void;
}): ReactElement {
  const [index, setIndex] = useState(0);
  const [finishError, setFinishError] = useState(false);
  const { resolved } = useTheme();
  const step = steps[index]!;
  const connected =
    connection?.connection === 'connected' && connection.device?.identity?.known === true;
  const generation = connection?.connectionGeneration;
  const baseline = useRef<{ generation: number; taps: number } | null>(null);
  const frame = useUsageScreen(step === 'tap' ? connection : null, false);
  const [verifiedGeneration, setVerifiedGeneration] = useState<number | null>(null);
  useEffect(() => {
    if (step !== 'tap') {
      baseline.current = null;
      setVerifiedGeneration(null);
    } else if (frame && generation !== undefined) {
      if (baseline.current?.generation !== generation) {
        baseline.current = { generation, taps: frame.taps };
      } else if (frame.taps !== baseline.current.taps) {
        setVerifiedGeneration(generation);
      }
    }
  }, [frame, generation, step]);
  const confirmed = connected && frame !== null && verifiedGeneration === generation;
  const version = connection?.device?.firmwareVersion;
  const finish = (): void => {
    try {
      onFinish();
    } catch {
      setFinishError(true);
    }
  };
  const next = (): void => {
    if (step === 'tap') finish();
    else setIndex(index + 1);
  };
  const canContinue =
    connected &&
    (step !== 'tap' || confirmed) &&
    (step !== 'displays' || (!!preferences.settings && !preferences.saving));
  const tapStatus = !connected
    ? t.reconnect
    : confirmed
      ? t.sawTap
      : hasCapability(connection, 'usageScreenV1')
        ? t.waitingForTap
        : t.tapNeedsUpdate;
  return (
    <main className="setup" aria-label={strings.onboarding.label}>
      <SetupPicture
        connection={connection}
        preferences={preferences}
        name={product?.name ?? strings.navigation.bobber}
      />
      <div className="setup__say">
        <img
          className="setup__brand"
          src={resolved === 'dark' ? logoNight : logoDay}
          alt="Solmarin"
        />
        <p className="small">
          {format(t.progress, { current: index + 1, total: steps.length })}
          {usageSimulationEnabled() ? ` · ${strings.developer.simulated}` : null}
        </p>
        <StepFrame key={step} title={t[step]} body={details[step]}>
          {step === 'firmware' && (
            <>
              <p>{version ? format(t.version, { version }) : t.reconnect}</p>
              {showFirmware && !updates ? (
                <FirmwareUpdate
                  connected={connected}
                  incompatible={connection?.connection === 'incompatible'}
                  setup={{ installedVersion: version || null }}
                />
              ) : null}
            </>
          )}
          {step === 'accounts' &&
            (canReadAiAccounts(connection) ? (
              <AccountsStep key={generation} />
            ) : (
              <p>{t.reconnect}</p>
            ))}
          {step === 'displays' && <FirstDisplayChoice preferences={preferences} />}
          {step === 'tap' && (
            <div>
              <p role="status">{tapStatus}</p>
              {usageSimulationEnabled() && (
                <Act disabled={!frame} onClick={() => void simulateUsageTap()}>
                  {strings.developer.simulatedTap}
                </Act>
              )}
            </div>
          )}
          {finishError && (
            <p role="alert" className="bad field">
              {t.failed}
            </p>
          )}
        </StepFrame>
        {updates}
        <div className="setup__end">
          {index > 0 ? <Act onClick={() => setIndex(index - 1)}>{t.back}</Act> : <span />}
          <TextAct onClick={finish}>{t.skip}</TextAct>
          <TextAct onClick={next}>{t.skipStep}</TextAct>
          <Act main onClick={next} disabled={!canContinue}>
            {step === 'tap' ? t.finish : t.next}
          </Act>
        </div>
      </div>
    </main>
  );
}
