import { useState } from 'react';
import type { ReactElement } from 'react';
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
import { Card, CardContent } from '@kivori/ui/components/card';
import { Label } from '@kivori/ui/components/label';
import { Switch } from '@kivori/ui/components/switch';
import { format, strings } from '@/lib/i18n/strings';
import { installAiHooks, previewAiHooks, updateAiAccount } from '@/lib/ipc';
import type { AiAccountDto, AiHookPreviewDto } from '@/lib/ipc/types';
import { errorText, lostFile, needsRecovery } from './errors';

const t = strings.ai;

/** What the one yes does for one account: `lines` is `null` when its file already has them. */
type Step =
  | { account: AiAccountDto; lines: AiHookPreviewDto | null }
  | { account: AiAccountDto; problem: string };

const problemOf = (account: AiAccountDto, error: unknown): string => {
  const said = format(t.ask.failed, { file: account.hookFile, error: errorText(error) });
  return needsRecovery(error)
    ? `${said}. ${format(t.recovery.what, { file: lostFile(error) })}`
    : said;
};

async function look(account: AiAccountDto): Promise<Step> {
  if (account.hooks === 'installed') return { account, lines: null };
  try {
    return { account, lines: await previewAiHooks(account.id) };
  } catch (error) {
    return { account, problem: problemOf(account, error) };
  }
}

/** Turns alerts on for one account, adding the lines the person saw. */
async function turnOn(account: AiAccountDto, lines: AiHookPreviewDto | null): Promise<void> {
  if (lines) {
    await installAiHooks(account.id, lines.fingerprint);
    return;
  }
  const { id, name, usageEnabled } = account;
  await updateAiAccount({ id, name, usageEnabled, alertsEnabled: true });
}

/** The one question about alerts for the accounts Kivori found. Nothing changes without the yes. */
export function AlertsQuestion({ accounts }: { accounts: AiAccountDto[] }): ReactElement | null {
  const [steps, setSteps] = useState<Step[] | null>(null);
  const [problems, setProblems] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  if (!accounts.length && !problems.length) return null;

  const see = (): void => {
    setBusy(true);
    setProblems([]);
    void Promise.all(accounts.map(look))
      .then(setSteps)
      .finally(() => setBusy(false));
  };

  // One file at a time, and a failed one does not stop the others.
  const yes = async (shown: Step[]): Promise<void> => {
    setBusy(true);
    const failed: string[] = [];
    for (const step of shown) {
      if ('problem' in step) {
        failed.push(step.problem);
        continue;
      }
      try {
        await turnOn(step.account, step.lines);
      } catch (error) {
        failed.push(problemOf(step.account, error));
      }
    }
    setProblems(failed);
    setBusy(false);
  };

  const names = accounts.map((account) => account.name).join(', ');
  const ready = steps?.some((step) => !('problem' in step)) ?? false;
  const codex = steps?.some((step) => 'lines' in step && step.account.provider === 'codex');

  return (
    <Card size="sm" data-testid="ai-alerts-question">
      <CardContent className="flex flex-col gap-2">
        {accounts.length ? (
          <>
            <div className="flex items-center gap-2">
              <Switch id="ai-ask-alerts" checked={false} disabled={busy} onCheckedChange={see} />
              <Label htmlFor="ai-ask-alerts">{t.ask.question}</Label>
            </div>
            <p className="text-sm text-muted-foreground">{format(t.ask.accounts, { names })}</p>
            <Button
              size="sm"
              variant="outline"
              className="self-start"
              disabled={busy}
              onClick={see}
            >
              {t.ask.see}
            </Button>
          </>
        ) : null}
        {problems.length ? (
          <ul role="alert" className="space-y-1 text-sm wrap-anywhere text-destructive">
            {problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        ) : null}
      </CardContent>

      <AlertDialog open={steps !== null} onOpenChange={(open) => !open && setSteps(null)}>
        <AlertDialogContent className="max-h-[90vh] overflow-y-auto">
          <AlertDialogHeader>
            <AlertDialogTitle>{t.ask.title}</AlertDialogTitle>
            <AlertDialogDescription>{t.lines.what}</AlertDialogDescription>
          </AlertDialogHeader>
          {steps?.map((step) => {
            const { account } = step;
            const title = format(t.accountTitle, {
              tool: t.tool[account.provider],
              name: account.name,
            });
            return (
              <section key={account.id} aria-label={title} className="space-y-2 text-sm">
                <h3 className="font-medium">{title}</h3>
                {'problem' in step ? (
                  <p className="wrap-anywhere text-destructive">{step.problem}</p>
                ) : step.lines === null ? (
                  <p className="wrap-anywhere text-muted-foreground">
                    {format(t.ask.installed, { account: account.name, file: account.hookFile })}
                  </p>
                ) : (
                  <>
                    <p className="wrap-anywhere text-muted-foreground">
                      {format(t.lines.body, { file: step.lines.file })}{' '}
                      {step.lines.backup
                        ? format(t.lines.backup, { backup: step.lines.backup })
                        : t.lines.newFile}
                    </p>
                    <pre
                      tabIndex={0}
                      aria-label={`${t.lines.label}: ${title}`}
                      className="max-h-40 overflow-auto rounded-md bg-muted p-3 text-xs wrap-anywhere whitespace-pre-wrap"
                    >
                      {step.lines.lines}
                    </pre>
                    {account.alertsNeedVersion === null ? null : (
                      <p className="text-muted-foreground">
                        {format(t.hooks.oldTool, {
                          tool: t.tool[account.provider],
                          version: account.alertsNeedVersion,
                        })}
                      </p>
                    )}
                  </>
                )}
              </section>
            );
          })}
          {codex ? <p className="text-sm text-muted-foreground">{t.hooks.codexTrust}</p> : null}
          <AlertDialogFooter>
            <AlertDialogCancel>{t.actions.cancel}</AlertDialogCancel>
            <AlertDialogAction
              disabled={!ready}
              onClick={() => {
                const shown = steps;
                setSteps(null);
                if (shown) void yes(shown);
              }}
            >
              {t.ask.yes}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
