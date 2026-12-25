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
import { format, strings } from '@/lib/i18n/strings';
import { installAiHooks, previewAiHooks, updateAiAccount } from '@/lib/ipc';
import type { AiAccountDto, AiHookPreviewDto } from '@/lib/ipc/types';
import { AlertDetails, AlertLines } from './AlertDetails';
import { errorText, lostFile, namesSettingsFile, needsRecovery } from './errors';

const t = strings.ai;

/**
 * What the one yes does for one account: `lines` is `null` when its file already has them and there
 * is nothing left to do but turn alerts on. Codex is asked to trust them even then.
 */
type Step =
  | { account: AiAccountDto; lines: AiHookPreviewDto | null }
  | { account: AiAccountDto; problem: string };

const problemOf = (account: AiAccountDto, error: unknown): string => {
  if (namesSettingsFile(error)) return errorText(error);
  const said = format(t.ask.failed, { file: account.hookFile, error: errorText(error) });
  return needsRecovery(error)
    ? `${said}. ${format(t.recovery.what, { file: lostFile(error) })}`
    : said;
};

async function look(account: AiAccountDto): Promise<Step> {
  if (account.hooks === 'installed' && account.provider !== 'codex') {
    return { account, lines: null };
  }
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
  const titleOf = ({ provider, name }: AiAccountDto): string =>
    format(t.accountTitle, { tool: t.tool[provider], name });

  return (
    <Card size="sm" data-testid="ai-alerts-question">
      <CardContent className="flex flex-col gap-2">
        {accounts.length ? (
          <>
            <p className="font-medium">{t.ask.question}</p>
            <p className="text-sm text-muted-foreground">{format(t.ask.accounts, { names })}</p>
            <Button size="sm" className="self-start" disabled={busy} onClick={see}>
              {t.turnOn.button}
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
            <AlertDialogTitle>{t.turnOn.title}</AlertDialogTitle>
            <AlertDialogDescription>
              {t.turnOn.what} {codex ? t.turnOn.codex : t.turnOn.safe}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {/* What the person must know before the yes stays in sight. */}
          {steps?.map((step) =>
            'problem' in step ? (
              <p key={step.account.id} className="text-sm wrap-anywhere text-destructive">
                {step.problem}
              </p>
            ) : step.account.alertsNeedVersion === null ? null : (
              <p key={step.account.id} className="text-sm text-muted-foreground">
                {format(t.hooks.oldTool, {
                  tool: t.tool[step.account.provider],
                  version: step.account.alertsNeedVersion,
                })}
              </p>
            ),
          )}
          <AlertDetails>
            {steps?.map((step) =>
              'problem' in step ? null : (
                <section
                  key={step.account.id}
                  aria-label={titleOf(step.account)}
                  className="space-y-2"
                >
                  <h3 className="font-medium">{titleOf(step.account)}</h3>
                  {step.account.hooks === 'installed' ? (
                    <p className="wrap-anywhere text-muted-foreground">
                      {format(t.ask.installed, {
                        account: step.account.name,
                        file: step.account.hookFile,
                      })}
                    </p>
                  ) : step.lines ? (
                    <AlertLines
                      preview={step.lines}
                      label={`${t.lines.label}: ${titleOf(step.account)}`}
                    />
                  ) : null}
                </section>
              ),
            )}
          </AlertDetails>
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
              {t.turnOn.button}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
