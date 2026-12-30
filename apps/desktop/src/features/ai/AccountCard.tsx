import { useRef, useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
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
  confirmAiHookRecovery,
  installAiHooks,
  previewAiHooks,
  refreshAiUsage,
  removeAiAccount,
  removeAiHooks,
  updateAiAccount,
} from '@/lib/ipc';
import { AI_NAME_MAX, type AiAccountDto, type AiHookPreviewDto } from '@/lib/ipc/types';
import { AlertDetails, AlertLines, AlertRefusal, HookRecovery } from './AlertDetails';
import { BuoyScreen } from './BuoyScreen';
import { duration, outdated, percentLeft, when, windowName } from './buoy';
import { errorText, lostFile, movesAnotherHook, needsRecovery } from './errors';

const t = strings.ai;

export function signInHelp(account: Pick<AiAccountDto, 'provider' | 'folder'>): string {
  return (account.folder === null ? t.add.signInDefault : t.add.signInOther)[account.provider];
}

function Usage({ account, now }: { account: AiAccountDto; now: number }): ReactElement {
  const { usage, provider, usageEnabled } = account;
  const tool = t.tool[provider];
  if (!usageEnabled) return <p className="text-sm text-muted-foreground">{t.usage.off}</p>;
  return (
    <div className="space-y-1 text-sm">
      {usage.windows.length ? (
        <ul className="space-y-0.5 tabular-nums">
          {usage.windows.map((window) => {
            const ended = outdated(window, now);
            return (
              <li key={`${window.kind}:${window.label}:${window.windowMinutes}`}>
                <span className={ended ? 'text-muted-foreground' : 'font-medium'}>
                  {ended
                    ? format(t.usage.ended, { window: windowName(window) })
                    : format(t.usage.line, {
                        window: windowName(window),
                        percent: percentLeft(window.usedPercent),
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
      <div role="status" className="space-y-1">
        {usage.reading ? <p className="text-muted-foreground">{t.usage.reading}</p> : null}
        {usage.problem ? (
          <p className="text-warning">{format(t.usage.problem[usage.problem], { tool })}</p>
        ) : null}
        {usage.problem === 'signedOut' ? (
          <p className="text-muted-foreground">{signInHelp(account)}</p>
        ) : null}
        {(usage.stale || usage.problem) && usage.readAt !== null ? (
          <p className="text-muted-foreground">
            {format(t.usage.stale, { when: when(usage.readAt, now) })}
          </p>
        ) : null}
        {!usage.windows.length && !usage.problem && !usage.reading ? (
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
  onRepaired,
}: {
  account: AiAccountDto;
  busy: boolean;
  now: number;
  onAdd: () => void;
  onRepaired: () => void;
}): ReactElement | null {
  const { hooks, hookTrust, alertsEnabled, usageEnabled, lastEventAt, provider } = account;
  const { alertsNeedVersion } = account;
  if (needsRecovery(account.hookProblem)) {
    return (
      <div className="space-y-2">
        <HookRecovery problem={account.hookProblem} />
        <Button size="sm" variant="outline" disabled={busy} onClick={onRepaired}>
          {t.recovery.confirmRepair}
        </Button>
      </div>
    );
  }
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
    return alertsNeedVersion === null ? t.hooks.on : null;
  };
  const message =
    hooks === 'installed'
      ? working()
      : hooks === 'outdated'
        ? format(t.hooks.outdated, { tool: t.tool[provider] })
        : hooks === 'unreadable'
          ? t.hooks.unreadable
          : t.hooks.missing;
  const untrusted = alertsEnabled && provider === 'codex' && hookTrust === 'needed';
  const heard =
    lastEventAt === null
      ? t.hooks.noEvent
      : format(t.hooks.lastEvent, {
          ago: format(t.time.ago, { time: duration(now - lastEventAt) }),
        });
  return (
    <div className="space-y-1 text-sm text-muted-foreground">
      {oldTool}
      {account.hookProblem ? (
        <p role="alert" className="wrap-anywhere text-destructive">
          {t.errors.hookUpdateFailed} {errorText(account.hookProblem, alertsEnabled)}
        </p>
      ) : null}
      <p>
        {message} {hooks === 'installed' && !untrusted ? heard : null}
      </p>
      {untrusted ? (
        <p>
          {t.hooks.codexTrust} {usageEnabled ? t.hooks.recheck : null}
        </p>
      ) : null}
      {hooks === 'outdated' || hooks === 'notInstalled' ? (
        <Button size="sm" variant="outline" disabled={busy} onClick={onAdd}>
          {hooks === 'outdated' ? t.actions.updateLines : t.actions.addLines}
        </Button>
      ) : null}
    </div>
  );
}

/** Shows the selected account's level and a sample alert. */
function TestResult({ account, now }: { account: AiAccountDto; now: number }): ReactElement {
  const snapshot = {
    accounts: [account],
    sessions: [
      {
        id: 'sample',
        accountId: account.id,
        state: 'needsYou' as const,
        since: now,
        startedAt: now,
      },
    ],
  };
  return (
    <div className="flex flex-wrap items-start gap-4" data-testid="test-result">
      {(['level', 'need'] as const).map((screen) => (
        <figure key={screen} className="w-32 space-y-1">
          <div className="rounded-full bg-neutral-800 p-1.5">
            <BuoyScreen screen={screen} snapshot={snapshot} accountId={account.id} now={now} />
          </div>
          <figcaption className="text-center text-xs text-muted-foreground">
            {screen === 'level' ? t.preview.screens.level : t.add.sample}
          </figcaption>
        </figure>
      ))}
    </div>
  );
}

export function AccountCard({
  account,
  now,
  refusal,
  onTryAlerts,
  onCloseRefusal,
}: {
  account: AiAccountDto;
  now: number;
  refusal: string | null;
  onTryAlerts: () => (message: string) => void;
  onCloseRefusal: () => void;
}): ReactElement {
  const { id, name, provider, folder, usageEnabled, alertsEnabled, hooks, usage } = account;
  const tool = t.tool[provider];
  const title = format(t.accountTitle, { tool, name });
  const [renaming, setRenaming] = useState<string | null>(null);
  const [preview, setPreview] = useState<AiHookPreviewDto | null>(null);
  const [turningOff, setTurningOff] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removalProblem, setRemovalProblem] = useState<string | null>(null);
  const [recovery, setRecovery] = useState<{ message: string; file: string } | null>(null);
  const [tested, setTested] = useState(false);
  const [busy, setBusy] = useState(false);
  // Lock before React has rendered the disabled controls.
  const running = useRef(false);

  const run = (action: () => Promise<unknown>, say: (text: string) => void = toast.error): void => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    action()
      .catch((error: unknown) => {
        // Stays until it is read: a passing message would take the copy's path with it.
        if (needsRecovery(error)) setRecovery({ message: errorText(error), file: lostFile(error) });
        else say(errorText(error, alertsEnabled));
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
          </div>
          <div className="flex items-center gap-2">
            <Switch
              id={`${id}-alerts`}
              aria-label={`${t.switches.alerts}: ${title}`}
              checked={alertsEnabled}
              disabled={busy || needsRecovery(account.hookProblem)}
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
          onRepaired={() => run(() => confirmAiHookRecovery(id))}
        />
        {refusal ? <AlertRefusal title={title} message={refusal} onClose={onCloseRefusal} /> : null}

        {renaming === null ? (
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              disabled={busy || usage.reading}
              aria-label={`${t.actions.test}: ${title}`}
              onClick={() => {
                setTested(true);
                if (usageEnabled) run(() => refreshAiUsage(id));
              }}
            >
              {t.actions.test}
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
              disabled={busy || needsRecovery(account.hookProblem)}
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

        {tested ? <TestResult account={account} now={now} /> : null}
      </CardContent>

      <AlertDialog open={preview !== null} onOpenChange={(open) => !open && setPreview(null)}>
        <AlertDialogContent className="max-h-[90vh] overflow-y-auto">
          <AlertDialogHeader>
            <AlertDialogTitle>
              {hooks === 'outdated' ? t.lines.updateTitle : t.turnOn.title}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {t.turnOn.what} {provider === 'codex' ? t.turnOn.codex : t.turnOn.safe}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDetails>
            {preview ? <AlertLines preview={preview} label={t.lines.label} /> : null}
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
              {format(t.turnOff.body, { file: account.hookFile })}{' '}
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

      <AlertDialog open={recovery !== null} onOpenChange={(open) => !open && setRecovery(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t.recovery.title}</AlertDialogTitle>
            <AlertDialogDescription className="wrap-anywhere">
              {recovery?.message}. {format(t.recovery.what, { file: recovery?.file ?? '' })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t.recovery.close}</AlertDialogCancel>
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
              {linesStay ? format(t.removal.linesStay, { file: account.hookFile }) : t.removal.body}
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
