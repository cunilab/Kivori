import { useEffect, useRef, useState, type ReactElement } from 'react';
import { Button } from '@kivori/ui/components/button';
import { Page } from '@/components/kivori/page';
import { useAiSnapshot } from '@/hooks/use-kivori';
import { brandIconUrl } from '@/lib/brand';
import { canReadAiAccounts, hasCapability } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { searchAiAccounts, simulateUsageTap } from '@/lib/ipc';
import type { AiAccountDto, ConnectionStatusDto } from '@/lib/ipc/types';
import { usageSimulationEnabled } from '@/lib/usage-simulation';
import { AlertsQuestion } from '../ai/AlertsQuestion';
import { FirmwareUpdate } from '../device/FirmwareUpdate';
import { FirstDisplayChoice } from './DisplaysPage';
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
    <div className="grid gap-3">
      <p role="status" className="text-sm">
        {status}
      </p>
      {searchError && (
        <p role="alert" className="text-sm">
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

export function UsageSetup({
  connection,
  preferences,
  onFinish,
}: {
  connection: ConnectionStatusDto | null;
  preferences: UsageDisplaySettings;
  onFinish: () => void;
}): ReactElement {
  const [index, setIndex] = useState(0);
  const [finishError, setFinishError] = useState(false);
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
  useEffect(() => {
    document.querySelector<HTMLElement>('[data-page-title]')?.focus();
  }, [index]);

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
    <div className="min-h-svh bg-background text-foreground">
      <header className="flex items-center gap-3 border-b px-4 py-3 sm:px-6">
        <img src={brandIconUrl} alt="" className="-m-1 size-10 select-none" />
        <span className="font-semibold">{strings.appTitle}</span>
        {usageSimulationEnabled() && (
          <span className="text-xs text-muted-foreground">{strings.developer.simulated}</span>
        )}
        <Button variant="ghost" size="sm" className="ml-auto" onClick={finish}>
          {t.skip}
        </Button>
      </header>
      <main className="mx-auto max-w-2xl">
        <Page title={t[step]} description={details[step]}>
          <p className="text-sm text-muted-foreground">
            {format(t.progress, { current: index + 1, total: steps.length })}
          </p>
          {step === 'firmware' && (
            <>
              <p className="text-sm">{version ? format(t.version, { version }) : t.reconnect}</p>
              <FirmwareUpdate
                connected={connected}
                incompatible={connection?.connection === 'incompatible'}
                setup={{ installedVersion: version || null }}
              />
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
            <div className="grid justify-items-start gap-3">
              <p role="status">{tapStatus}</p>
              {usageSimulationEnabled() && (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={!frame}
                  onClick={() => void simulateUsageTap()}
                >
                  {strings.developer.simulatedTap}
                </Button>
              )}
            </div>
          )}
          {finishError && <p role="alert">{t.failed}</p>}
          <div className="flex flex-wrap items-center gap-2">
            {index > 0 && (
              <Button variant="outline" onClick={() => setIndex(index - 1)}>
                {t.back}
              </Button>
            )}
            <Button variant="ghost" className="ml-auto" onClick={next}>
              {t.skipStep}
            </Button>
            <Button onClick={next} disabled={!canContinue}>
              {step === 'tap' ? t.finish : t.next}
            </Button>
          </div>
        </Page>
      </main>
    </div>
  );
}
