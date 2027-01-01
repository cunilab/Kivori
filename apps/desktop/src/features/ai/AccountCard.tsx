import { useRef, useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { RefreshCw } from 'lucide-react';
import { toast } from 'sonner';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@kivori/ui/components/alert-dialog';
import { Button } from '@kivori/ui/components/button';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@kivori/ui/components/card';
import { Input } from '@kivori/ui/components/input';
import { Label } from '@kivori/ui/components/label';
import { Switch } from '@kivori/ui/components/switch';
import { format, strings } from '@/lib/i18n/strings';
import {
  getBuoySettings,
  installAiHooks,
  previewAiHooks,
  refreshAiUsage,
  removeAiAccount,
  removeAiHooks,
  retryAiHookTrust,
  testAiAlert,
  updateAiAccount,
} from '@/lib/ipc';
import {
  AI_NAME_MAX,
  type AiAccountDto,
  type AiHookPreviewDto,
  type AiTestAlertResult,
} from '@/lib/ipc/types';
import { AlertDetails, AlertLines, AlertRefusal, alertFile, alertSetup } from './AlertDetails';
import { duration, headline, outdated, percentLeft, tokensToday, when, windowName } from './buoy';
import { errorText, movesAnotherHook } from './errors';

const t = strings.ai;

export function signInHelp(account: Pick<AiAccountDto, 'provider' | 'folder'>): string {
  return (account.folder === null ? t.add.signInDefault : t.add.signInOther)[account.provider];
}

function Usage({ account, now }: { account: AiAccountDto; now: number }): ReactElement {
  const { usage, provider, usageEnabled } = account;
  const tool = t.tool[provider];
  if (!usageEnabled) return <p className="text-sm text-muted-foreground">{t.usage.off}</p>;
  const main = provider === 'antigravity' ? headline(usage, now)?.window : undefined;
  const windows = main
    ? [main, ...usage.windows.filter((window) => window !== main)]
    : usage.windows;
  const tokens = usage.tokensToday;
  return (
    <div className="space-y-1 text-sm">
      {usage.windows.length ? (
        <ul className="space-y-0.5 tabular-nums">
          {windows.map((window, index) => {
            const ended = outdated(window, now);
            return (
              <li key={`${window.kind}:${window.label}:${index}`}>
                <span className={ended ? 'text-muted-foreground' : 'font-medium'}>
                  {ended
                    ? format(t.usage.ended, { window: windowName(window) })
                    : format(window.kind === 'budget' ? t.usage.spent : t.usage.line, {
                        window: windowName(window),
                        percent:
                          window.kind === 'budget'
                            ? Math.floor(window.usedPercent)
                            : percentLeft(window.usedPercent),
                      })}
                </span>
                {window.resetsAt === null ? null : (
                  <span className="text-muted-foreground">
                    {' · '}
                    {format(ended ? t.usage.resetPassed : t.usage.resets, {
                      when: when(window.resetsAt, now),
                    })}
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      ) : null}
      {usage.unlimited ? <p className="font-medium">{t.usage.noLimit}</p> : null}
      {tokens ? (
        <div className="space-y-0.5 tabular-nums">
          <p>{tokensToday(tokens.total)}</p>
          {usage.tokensReadAt === undefined ? null : (
            <p className="text-muted-foreground">
              {format(t.usage.tokensRead, { time: when(usage.tokensReadAt, now) })}
            </p>
          )}
          <p className="text-muted-foreground">
            {format(t.usage.cache, {
              read: tokens.cacheRead.toLocaleString(),
              write: tokens.cacheWrite.toLocaleString(),
            })}
          </p>
        </div>
      ) : null}
      <div role="status" className="space-y-1">
        {usage.reading ? <p className="text-muted-foreground">{t.usage.reading}</p> : null}
        {usage.copilotSignIn === 'ghCli' ? (
          <p className="text-muted-foreground">{t.usage.copilotSignInGhCli}</p>
        ) : null}
        {usage.limitsUnavailable ? (
          <p className="text-warning">{t.usage.limitsUnavailable}</p>
        ) : null}
        {usage.problem ? (
          <p className="text-warning">{format(t.usage.problem[usage.problem], { tool })}</p>
        ) : null}
        {usage.problem === 'signedOut' ? (
          <p className="text-muted-foreground">{signInHelp(account)}</p>
        ) : null}
        {(usage.stale || usage.problem || usage.limitsUnavailable) && usage.readAt !== null ? (
          <p className="text-muted-foreground">
            {format(t.usage.stale, { when: when(usage.readAt, now) })}
          </p>
        ) : null}
        {!usage.windows.length &&
        !tokens &&
        !usage.unlimited &&
        !usage.limitsUnavailable &&
        !usage.problem &&
        !usage.reading ? (
          <p className="text-muted-foreground">{t.usage.never}</p>
        ) : null}
      </div>
    </div>
  );
}

function Alerts({
  account,
  busy,
  now,
  onAdd,
  onCheckTrust,
  checkingTrust,
}: {
  account: AiAccountDto;
  busy: boolean;
  now: number;
  onAdd: () => void;
  onCheckTrust: () => void;
  checkingTrust: boolean;
}): ReactElement | null {
  const { hooks, hookTrust, alertsEnabled, lastEventAt, provider, questionUpdate } = account;
  const { alertsNeedVersion, questionVersionUnknown } = account;
  // Said before alerts are turned on too.
  const oldTool =
    alertsNeedVersion === null ? null : (
      <p>{format(t.hooks.oldTool, { tool: t.tool[provider], version: alertsNeedVersion })}</p>
    );
  if (!alertsEnabled && hooks === 'notInstalled') {
    return <div className="text-sm text-muted-foreground">{oldTool}</div>;
  }
  /** What stands between these lines and an alert, or that nothing does. */
  const working = (): string | null => {
    if (!alertsEnabled) return t.hooks.installed;
    if (provider === 'codex') {
      if (hookTrust === 'needed') return t.hooks.untrusted;
      if (hookTrust === 'off') return t.hooks.switchedOff;
      if (hookTrust !== 'trusted') return t.hooks.unchecked;
    }
    return alertsNeedVersion === null && !questionVersionUnknown ? t.hooks.on : null;
  };
  const message =
    hooks === 'installed'
      ? working()
      : hooks === 'outdated'
        ? questionUpdate
          ? t.hooks.older
          : format(t.hooks.outdated, { tool: t.tool[provider] })
        : hooks === 'unreadable'
          ? t.hooks.unreadable
          : t.hooks.missing;
  const untrusted = alertsEnabled && provider === 'codex' && hookTrust === 'needed';
  const canCheck =
    alertsEnabled &&
    provider === 'codex' &&
    (untrusted || (hooks === 'installed' && hookTrust === null));
  const heard =
    lastEventAt === null
      ? t.hooks.noEvent
      : format(t.hooks.lastEvent, {
          ago: format(t.time.ago, { time: duration(now - lastEventAt) }),
        });
  return (
    <div className="space-y-1 text-sm text-muted-foreground">
      {oldTool}
      {alertsEnabled && questionVersionUnknown ? <p>{t.hooks.questionVersionUnknown}</p> : null}
      <p>
        {message} {hooks === 'installed' && !untrusted ? heard : null}
      </p>
      {untrusted ? <p>{t.hooks.codexTrust}</p> : null}
      {canCheck ? (
        <Button size="sm" variant="outline" disabled={busy || checkingTrust} onClick={onCheckTrust}>
          {checkingTrust ? t.hooks.rechecking : t.hooks.recheck}
        </Button>
      ) : null}
      {(hooks === 'outdated' && !questionUpdate) || hooks === 'notInstalled' ? (
        <Button size="sm" variant="outline" disabled={busy} onClick={onAdd}>
          {hooks === 'outdated' ? t.actions.updateLines : t.actions.addLines}
        </Button>
      ) : null}
    </div>
  );
}

export function AccountCard({
  account,
  now,
  refusal,
  onTryAlerts,
  onCloseRefusal,
  onWarning,
}: {
  account: AiAccountDto;
  now: number;
  refusal: string | null;
  onTryAlerts: () => (message: string) => void;
  onCloseRefusal: () => void;
  onWarning: (error: unknown) => boolean;
}): ReactElement {
  const { id, name, provider, folder, usageEnabled, alertsEnabled, hooks, usage } = account;
  const tool = t.tool[provider];
  const title = format(t.accountTitle, { tool, name });
  const kind = alertFile(provider);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [preview, setPreview] = useState<AiHookPreviewDto | null>(null);
  const [turningOff, setTurningOff] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removalProblem, setRemovalProblem] = useState<string | null>(null);
  const [checkingTrust, setCheckingTrust] = useState(false);
  const [test, setTest] = useState<{ result: AiTestAlertResult; quietHold: boolean } | null>(null);
  const [testing, setTesting] = useState(false);
  const [busy, setBusy] = useState(false);
  // Lock before React has rendered the disabled controls.
  const running = useRef(false);

  const run = (action: () => Promise<unknown>, say: (text: string) => void = toast.error): void => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    action()
      .catch((error: unknown) => {
        if (!onWarning(error)) say(errorText(error, alertsEnabled));
      })
      .finally(() => {
        running.current = false;
        setBusy(false);
      });
  };
  /** Switching alerts on and "Update lines": a refusal stays on the card. */
  const tryAlerts = (action: () => Promise<unknown>): void => {
    if (!running.current) run(action, onTryAlerts());
  };
  const change = (next: Partial<{ name: string; usageEnabled: boolean; alertsEnabled: boolean }>) =>
    updateAiAccount({ id, name, usageEnabled, alertsEnabled, ...next });
  const showLines = (): void => {
    if (!preview) tryAlerts(async () => setPreview(await previewAiHooks(id)));
  };

  const sendTest = async (): Promise<void> => {
    setTest(null);
    setTesting(true);
    try {
      const result = await testAiAlert(id);
      const settings = result === 'received' ? await getBuoySettings().catch(() => null) : null;
      setTest({ result, quietHold: settings?.hold === 'quiet' });
    } catch {
      setTest({ result: 'notReceived', quietHold: false });
    } finally {
      setTesting(false);
    }
  };

  const removeFromDialog = (action: () => Promise<unknown>, close: () => void): void => {
    run(async () => {
      setRemovalProblem(null);
      try {
        await action();
      } catch (error) {
        if (movesAnotherHook(error)) {
          setRemovalProblem(errorText(error, alertsEnabled));
          return;
        }
        close();
        throw error;
      }
      close();
    });
  };

  const rename = (event: FormEvent): void => {
    event.preventDefault();
    const next = renaming ?? name;
    run(async () => {
      await change({ name: next });
      setRenaming(null);
    });
  };

  /** Kivori cannot take its lines out of a file it cannot read. */
  const linesStay = alertsEnabled && hooks === 'unreadable';

  return (
    <Card size="sm" data-testid={`ai-account-${id}`}>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription className="wrap-anywhere">{folder ?? t.add.folderDefault}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <Usage account={account} now={now} />

        <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
          <div className="flex items-center gap-2">
            <Switch
              id={`${id}-usage`}
              aria-label={`${t.switches.usage}: ${title}`}
              checked={usageEnabled}
              disabled={busy}
              onCheckedChange={(checked) => run(() => change({ usageEnabled: checked }))}
            />
            <Label htmlFor={`${id}-usage`}>{t.switches.usage}</Label>
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={`${t.actions.readAgain}: ${title}`}
              title={t.actions.readAgain}
              disabled={busy || !usageEnabled || usage.reading}
              onClick={() => run(() => refreshAiUsage(id))}
            >
              <RefreshCw aria-hidden />
            </Button>
          </div>
          <div className="flex items-center gap-2">
            <Switch
              id={`${id}-alerts`}
              aria-label={`${t.switches.alerts}: ${title}`}
              checked={alertsEnabled}
              disabled={busy}
              onCheckedChange={(checked) => {
                if (running.current) return;
                if (checked) {
                  // Codex has to be asked to trust the lines, even ones that are already there.
                  if (hooks === 'installed' && provider !== 'codex') {
                    tryAlerts(() => change({ alertsEnabled: true }));
                  } else showLines();
                } else if (hooks === 'notInstalled') run(() => change({ alertsEnabled: false }));
                else setTurningOff(true);
              }}
            />
            <Label htmlFor={`${id}-alerts`}>{t.switches.alerts}</Label>
          </div>
        </div>
        {provider === 'claude' ? (
          <p className="text-sm text-muted-foreground">{t.usage.cost}</p>
        ) : null}

        <Alerts
          account={account}
          busy={busy}
          now={now}
          onAdd={showLines}
          checkingTrust={checkingTrust}
          onCheckTrust={() => {
            setCheckingTrust(true);
            retryAiHookTrust(id)
              .catch((error: unknown) => toast.error(errorText(error)))
              .finally(() => setCheckingTrust(false));
          }}
        />
        {refusal ? <AlertRefusal title={title} message={refusal} onClose={onCloseRefusal} /> : null}

        {renaming === null ? (
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              disabled={busy || testing}
              aria-label={`${t.actions.testAlert}: ${title}`}
              aria-describedby="ai-test-alert-help"
              onClick={() => void sendTest()}
            >
              {t.actions.testAlert}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              aria-label={`${t.actions.rename}: ${title}`}
              disabled={busy}
              onClick={() => setRenaming(name)}
            >
              {t.actions.rename}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              aria-label={`${t.actions.remove}: ${title}`}
              disabled={busy}
              onClick={() => setRemoving(true)}
            >
              {t.actions.remove}
            </Button>
          </div>
        ) : (
          <form className="flex flex-wrap items-center gap-2" onSubmit={rename}>
            <Input
              aria-label={t.add.name}
              value={renaming}
              maxLength={AI_NAME_MAX}
              required
              autoFocus
              className="w-44"
              onChange={(event) => setRenaming(event.target.value)}
            />
            <Button size="sm" type="submit" disabled={busy}>
              {t.actions.save}
            </Button>
            <Button size="sm" type="button" variant="ghost" onClick={() => setRenaming(null)}>
              {t.actions.cancel}
            </Button>
          </form>
        )}

        <div role="status" className="space-y-1 text-sm text-muted-foreground">
          {testing ? <p>{t.testAlert.sending}</p> : null}
          {test ? <p>{t.testAlert[test.result]}</p> : null}
          {test?.result === 'received' ? (
            <p>
              {t.testAlert.quiet} {test.quietHold ? t.testAlert.leaveQuiet : null}
            </p>
          ) : null}
        </div>
      </CardContent>

      <AlertDialog open={preview !== null} onOpenChange={(open) => !open && setPreview(null)}>
        <AlertDialogContent className="max-h-[90vh] overflow-y-auto">
          <AlertDialogHeader>
            <AlertDialogTitle>
              {hooks === 'outdated' ? t.lines.updateTitle : t.turnOn.title}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {t.turnOn.what} {alertSetup(provider)}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDetails>
            {preview ? (
              <AlertLines preview={preview} label={t.lines.label} provider={provider} />
            ) : null}
          </AlertDetails>
          <AlertDialogFooter>
            <AlertDialogCancel>{t.actions.cancel}</AlertDialogCancel>
            <AlertDialogAction
              disabled={busy}
              onClick={() => {
                if (!preview) return;
                tryAlerts(async () => {
                  setPreview(null);
                  await installAiHooks(id, preview.fingerprint);
                });
              }}
            >
              {hooks === 'outdated' ? t.actions.updateLines : t.turnOn.button}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog
        open={turningOff}
        onOpenChange={(open) => {
          if (busy) return;
          setRemovalProblem(null);
          setTurningOff(open);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t.turnOff.title}</AlertDialogTitle>
            <AlertDialogDescription className="wrap-anywhere">
              {format(t.turnOff[kind === 'lines' ? 'body' : kind], { file: account.hookFile })}{' '}
              {provider === 'codex' ? t.turnOff.codex : null}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {removalProblem ? (
            <p role="alert" className="text-sm wrap-anywhere text-destructive">
              {removalProblem}
            </p>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>{t.actions.cancel}</AlertDialogCancel>
            <Button
              disabled={busy}
              onClick={() =>
                removeFromDialog(
                  () => removeAiHooks(id),
                  () => setTurningOff(false),
                )
              }
            >
              {t.actions.turnOff}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog
        open={removing}
        onOpenChange={(open) => {
          if (busy) return;
          setRemovalProblem(null);
          setRemoving(open);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{format(t.removal.title, { account: title })}</AlertDialogTitle>
            <AlertDialogDescription>
              {linesStay
                ? format(t.removal[kind === 'lines' ? 'linesStay' : (`${kind}Stays` as const)], {
                    file: account.hookFile,
                  })
                : t.removal.body}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {removalProblem ? (
            <p role="alert" className="text-sm wrap-anywhere text-destructive">
              {removalProblem}
            </p>
          ) : null}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>{t.actions.cancel}</AlertDialogCancel>
            <Button
              variant="destructive"
              disabled={busy}
              onClick={() =>
                removeFromDialog(
                  () => removeAiAccount(id, linesStay),
                  () => setRemoving(false),
                )
              }
            >
              {t.removal.confirm}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
