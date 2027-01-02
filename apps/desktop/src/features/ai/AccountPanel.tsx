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
} from '@solmarin/ui/components/alert-dialog';
import { Button } from '@solmarin/ui/components/button';
import { Act, Bar, Field, Line, Panel, TextAct, Toggle } from '@/components/solmarin/parts';
import { format, strings } from '@/lib/i18n/strings';
import {
  getBobberSettings,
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
import {
  duration,
  headline,
  outdated,
  percentLeft,
  tokensToday,
  tone,
  when,
  windowName,
} from './bobber';
import { errorText, movesAnotherHook } from './errors';

const t = strings.ai;

export function signInHelp(account: Pick<AiAccountDto, 'provider' | 'folder'>): string {
  return (account.folder === null ? t.add.signInDefault : t.add.signInOther)[account.provider];
}

/** What is left of each limit, the tokens of today and how the last reading went. */
function Usage({ account, now }: { account: AiAccountDto; now: number }): ReactElement {
  const { usage, provider, usageEnabled } = account;
  const tool = t.tool[provider];
  if (!usageEnabled) return <p className="small field">{t.usage.off}</p>;
  // Antigravity reports many limits: the one that leads comes first.
  const main = provider === 'antigravity' ? headline(usage, now)?.window : undefined;
  const windows = main
    ? [main, ...usage.windows.filter((window) => window !== main)]
    : usage.windows;
  const tokens = usage.tokensToday;
  return (
    <>
      <ul className="limits">
        {windows.map((window, index) => {
          const ended = outdated(window, now);
          const left = percentLeft(window.usedPercent);
          const name = windowName(window);
          return (
            <li
              key={`${window.kind}:${window.label}:${index}`}
              data-tone={ended ? undefined : tone(left)}
            >
              <b>{name}</b>
              <span>
                {ended
                  ? t.screen.outOfDate
                  : window.kind === 'budget'
                    ? format(t.usage.spentShort, { percent: Math.floor(window.usedPercent) })
                    : format(t.screen.leftNext, { percent: left })}
              </span>
              <Bar label={name} share={ended ? null : left / 100} />
              {window.resetsAt === null ? null : (
                <small>
                  {format(ended ? t.usage.resetPassed : t.usage.resets, {
                    when: when(window.resetsAt, now),
                  })}
                </small>
              )}
            </li>
          );
        })}
      </ul>
      {usage.unlimited ? (
        <p className="field">
          <b>{t.usage.noLimit}</b>
        </p>
      ) : null}
      {tokens ? (
        <div className="small notes">
          <p>{tokensToday(tokens.total)}</p>
          {usage.tokensReadAt === undefined ? null : (
            <p>{format(t.usage.tokensRead, { time: when(usage.tokensReadAt, now) })}</p>
          )}
          <p>
            {format(t.usage.cache, {
              read: tokens.cacheRead.toLocaleString(),
              write: tokens.cacheWrite.toLocaleString(),
            })}
          </p>
        </div>
      ) : null}
      <div role="status" className="small">
        {usage.reading ? <p>{t.usage.reading}</p> : null}
        {usage.copilotSignIn === 'ghCli' ? <p>{t.usage.copilotSignInGhCli}</p> : null}
        {usage.limitsUnavailable ? <p className="warn">{t.usage.limitsUnavailable}</p> : null}
        {usage.problem ? (
          <p className="warn">{format(t.usage.problem[usage.problem], { tool })}</p>
        ) : null}
        {usage.problem === 'signedOut' ? <p>{signInHelp(account)}</p> : null}
        {(usage.stale || usage.problem || usage.limitsUnavailable) && usage.readAt !== null ? (
          <p>{format(t.usage.stale, { when: when(usage.readAt, now) })}</p>
        ) : null}
        {!usage.windows.length &&
        !tokens &&
        !usage.unlimited &&
        !usage.limitsUnavailable &&
        !usage.problem &&
        !usage.reading ? (
          <p>{t.usage.never}</p>
        ) : null}
      </div>
    </>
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
    return oldTool ? <div className="small">{oldTool}</div> : null;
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
    <div className="small notes">
      {oldTool}
      {alertsEnabled && questionVersionUnknown ? <p>{t.hooks.questionVersionUnknown}</p> : null}
      <p>
        {message} {hooks === 'installed' && !untrusted ? heard : null}
      </p>
      {untrusted ? <p>{t.hooks.codexTrust}</p> : null}
      {canCheck ? (
        <Act disabled={busy || checkingTrust} onClick={onCheckTrust}>
          {checkingTrust ? t.hooks.rechecking : t.hooks.recheck}
        </Act>
      ) : null}
      {(hooks === 'outdated' && !questionUpdate) || hooks === 'notInstalled' ? (
        <Act disabled={busy} onClick={onAdd}>
          {hooks === 'outdated' ? t.actions.updateLines : t.actions.addLines}
        </Act>
      ) : null}
    </div>
  );
}

/** One account: what is left, what Solmarin does for it, its name and its removal. */
export function AccountPanel({
  account,
  now,
  refusal,
  onTryAlerts,
  onCloseRefusal,
  onWarning,
  onSample,
  onClose,
}: {
  account: AiAccountDto;
  now: number;
  refusal: string | null;
  onTryAlerts: () => (message: string) => void;
  onCloseRefusal: () => void;
  /** Takes a warning that has to stay on the page; `false` when it is an ordinary failure. */
  onWarning: (error: unknown) => boolean;
  /** Shows a sample alert for this account on the figure. */
  onSample: () => void;
  onClose: () => void;
}): ReactElement {
  const { id, name, provider, folder, usageEnabled, alertsEnabled, hooks, usage } = account;
  const tool = t.tool[provider];
  const title = format(t.accountTitle, { tool, name });
  const kind = alertFile(provider);
  const [newName, setNewName] = useState(name);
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
      const settings = result === 'received' ? await getBobberSettings().catch(() => null) : null;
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
    run(() => change({ name: newName }));
  };

  /** Solmarin cannot take its lines out of a file it cannot read. */
  const linesStay = alertsEnabled && hooks === 'unreadable';

  return (
    <Panel title={title} sub={folder ?? t.add.folderDefault} onClose={onClose}>
      <Usage account={account} now={now} />
      <div className="acts field">
        <TextAct
          aria-label={`${t.actions.readAgain}: ${title}`}
          disabled={busy || !usageEnabled || usage.reading}
          onClick={() => run(() => refreshAiUsage(id))}
        >
          {t.actions.readAgain}
        </TextAct>
      </div>

      <Line title={t.switches.usage} hint={provider === 'claude' ? t.usage.cost : null}>
        <Toggle
          aria-label={`${t.switches.usage}: ${title}`}
          checked={usageEnabled}
          disabled={busy}
          onChange={(checked) => run(() => change({ usageEnabled: checked }))}
        />
      </Line>
      <Line title={t.switches.alerts} hint={t.page.alertsHint}>
        <Toggle
          aria-label={`${t.switches.alerts}: ${title}`}
          checked={alertsEnabled}
          disabled={busy}
          onChange={(checked) => {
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
      </Line>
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
      <div className="acts field">
        <Act
          disabled={busy || testing}
          aria-label={`${t.actions.testAlert}: ${title}`}
          aria-describedby="ai-test-alert-help"
          onClick={() => void sendTest()}
        >
          {t.actions.testAlert}
        </Act>
        <TextAct onClick={onSample}>{t.page.showSample}</TextAct>
      </div>
      <p id="ai-test-alert-help" className="small">
        {t.testAlert.help}
      </p>
      <div role="status" className="small notes">
        {testing ? <p>{t.testAlert.sending}</p> : null}
        {test ? <p>{t.testAlert[test.result]}</p> : null}
        {test?.result === 'received' ? (
          <p>
            {t.testAlert.quiet} {test.quietHold ? t.testAlert.leaveQuiet : null}
          </p>
        ) : null}
      </div>

      <form className="field" onSubmit={rename}>
        <Field id={`${id}-name`} label={t.add.name}>
          <div className="field__pair">
            <input
              id={`${id}-name`}
              className="field-input"
              value={newName}
              maxLength={AI_NAME_MAX}
              required
              autoComplete="off"
              onChange={(event) => setNewName(event.target.value)}
            />
            <Act type="submit" disabled={busy || !newName.trim() || newName === name}>
              {t.actions.save}
            </Act>
          </div>
        </Field>
      </form>
      <div className="acts field">
        <Act danger disabled={busy} onClick={() => setRemoving(true)}>
          {t.removal.confirm}
        </Act>
      </div>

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
            <p role="alert" className="small bad wrap-anywhere">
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
            <p role="alert" className="small bad wrap-anywhere">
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
    </Panel>
  );
}
