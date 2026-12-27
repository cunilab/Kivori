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
import { Act, Bar, Field, Line, Panel, TextAct, Toggle } from '@/components/kivori/parts';
import { format, strings } from '@/lib/i18n/strings';
import {
  installAiHooks,
  previewAiHooks,
  removeAiAccount,
  removeAiHooks,
  updateAiAccount,
} from '@/lib/ipc';
import { AI_NAME_MAX, type AiAccountDto, type AiHookPreviewDto } from '@/lib/ipc/types';
import { AlertDetails, AlertLines, AlertRefusal } from './AlertDetails';
import { duration, outdated, percentLeft, tone, when, windowName } from './buoy';
import { errorText, lostFile, movesAnotherHook, needsRecovery } from './errors';

const t = strings.ai;

export function signInHelp(account: Pick<AiAccountDto, 'provider' | 'folder'>): string {
  return (account.folder === null ? t.add.signInDefault : t.add.signInOther)[account.provider];
}

/** What is left of each limit, and how the last reading went. */
function Usage({ account, now }: { account: AiAccountDto; now: number }): ReactElement {
  const { usage, provider, usageEnabled } = account;
  const tool = t.tool[provider];
  if (!usageEnabled) return <p className="small field">{t.usage.off}</p>;
  return (
    <>
      <ul className="limits">
        {usage.windows.map((window) => {
          const ended = outdated(window, now);
          const left = percentLeft(window.usedPercent);
          const name = windowName(window);
          return (
            <li
              key={`${window.kind}:${window.label}:${window.windowMinutes}`}
              data-tone={ended ? undefined : tone(left)}
            >
              <b>{name}</b>
              <span>
                {ended ? t.screen.outOfDate : format(t.screen.leftNext, { percent: left })}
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
      <div role="status" className="small">
        {usage.reading ? <p>{t.usage.reading}</p> : null}
        {usage.problem ? (
          <p className="warn">{format(t.usage.problem[usage.problem], { tool })}</p>
        ) : null}
        {usage.problem === 'signedOut' ? <p>{signInHelp(account)}</p> : null}
        {(usage.stale || usage.problem) && usage.readAt !== null ? (
          <p>{format(t.usage.stale, { when: when(usage.readAt, now) })}</p>
        ) : null}
        {!usage.windows.length && !usage.problem && !usage.reading ? <p>{t.usage.never}</p> : null}
      </div>
    </>
  );
}

function Alerts({
  account,
  busy,
  now,
  onAdd,
}: {
  account: AiAccountDto;
  busy: boolean;
  now: number;
  onAdd: () => void;
}): ReactElement | null {
  const { hooks, hookTrust, alertsEnabled, usageEnabled, lastEventAt, provider } = account;
  const { alertsNeedVersion } = account;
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
    <div className="small notes">
      {oldTool}
      <p>
        {message} {hooks === 'installed' && !untrusted ? heard : null}
      </p>
      {untrusted ? (
        <p>
          {t.hooks.codexTrust} {usageEnabled ? t.hooks.recheck : null}
        </p>
      ) : null}
      {hooks === 'outdated' || hooks === 'notInstalled' ? (
        <Act disabled={busy} onClick={onAdd}>
          {hooks === 'outdated' ? t.actions.updateLines : t.actions.addLines}
        </Act>
      ) : null}
    </div>
  );
}

/** One account: what is left, what Kivori does for it, its name and its removal. */
export function AccountPanel({
  account,
  now,
  refusal,
  onTryAlerts,
  onCloseRefusal,
  onSample,
  onClose,
}: {
  account: AiAccountDto;
  now: number;
  refusal: string | null;
  onTryAlerts: () => (message: string) => void;
  onCloseRefusal: () => void;
  /** Shows a sample alert for this account on the figure. */
  onSample: () => void;
  onClose: () => void;
}): ReactElement {
  const { id, name, provider, folder, usageEnabled, alertsEnabled, hooks } = account;
  const tool = t.tool[provider];
  const title = format(t.accountTitle, { tool, name });
  const [newName, setNewName] = useState(name);
  const [preview, setPreview] = useState<AiHookPreviewDto | null>(null);
  const [turningOff, setTurningOff] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removalProblem, setRemovalProblem] = useState<string | null>(null);
  const [recovery, setRecovery] = useState<{ message: string; file: string } | null>(null);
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
    run(() => change({ name: newName }));
  };

  /** Kivori cannot take its lines out of a file it cannot read. */
  const linesStay = alertsEnabled && hooks === 'unreadable';

  return (
    <Panel title={title} sub={folder ?? t.add.folderDefault} onClose={onClose}>
      <Usage account={account} now={now} />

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
      <Alerts account={account} busy={busy} now={now} onAdd={showLines} />
      {refusal ? <AlertRefusal title={title} message={refusal} onClose={onCloseRefusal} /> : null}
      <div className="acts field">
        <TextAct onClick={onSample}>{t.page.showSample}</TextAct>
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
