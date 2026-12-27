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
import { Act } from '@/components/kivori/parts';
import { format, strings } from '@/lib/i18n/strings';
import { installAiHooks, previewAiHooks } from '@/lib/ipc';
import type { AiAccountDto, AiHookPreviewDto } from '@/lib/ipc/types';
import { AlertDetails, AlertLines, AlertRefusal } from './AlertDetails';
import { errorText, lostFile, namesSettingsFile, needsRecovery } from './errors';

const t = strings.ai;

type Step = { account: AiAccountDto; refuse: (problem: string) => void } & (
  { preview: AiHookPreviewDto } | { problem: string }
);

const problemOf = (account: AiAccountDto, error: unknown): string => {
  if (namesSettingsFile(error)) return errorText(error, account.alertsEnabled);
  const said = format(t.ask.failed, { file: account.hookFile, error: errorText(error) });
  return needsRecovery(error)
    ? `${said}. ${format(t.recovery.what, { file: lostFile(error) })}`
    : said;
};

async function look(account: AiAccountDto, refuse: Step['refuse']): Promise<Step> {
  try {
    return { account, refuse, preview: await previewAiHooks(account.id) };
  } catch (error) {
    return { account, refuse, problem: problemOf(account, error) };
  }
}

/** The one question about alerts for the accounts Kivori found. Nothing changes without the yes. */
export function AlertsQuestion({
  accounts,
  problems,
  onTryAlerts,
  onCloseRefusal,
  onLater,
}: {
  accounts: AiAccountDto[];
  problems: { account: AiAccountDto; problem: string }[];
  onTryAlerts: (account: AiAccountDto) => Step['refuse'];
  onCloseRefusal: (id: string) => void;
  /** Puts the question away until the page is opened again. */
  onLater?: () => void;
}): ReactElement | null {
  const [steps, setSteps] = useState<Step[] | null>(null);
  const [busy, setBusy] = useState(false);
  if (!accounts.length && !problems.length) return null;

  const see = (): void => {
    setBusy(true);
    void Promise.all(accounts.map((account) => look(account, onTryAlerts(account))))
      .then(setSteps)
      .finally(() => setBusy(false));
  };

  // One file at a time, and a failed one does not stop the others.
  const yes = async (shown: Step[]): Promise<void> => {
    setBusy(true);
    for (const step of shown) {
      if ('problem' in step) {
        step.refuse(step.problem);
        continue;
      }
      try {
        await installAiHooks(step.account.id, step.preview.fingerprint);
      } catch (error) {
        step.refuse(problemOf(step.account, error));
      }
    }
    setBusy(false);
  };

  const names = accounts.map((account) => account.name).join(', ');
  const ready = steps?.some((step) => !('problem' in step)) ?? false;
  const codex = steps?.some((step) => 'preview' in step && step.account.provider === 'codex');
  const titleOf = ({ provider, name }: AiAccountDto): string =>
    format(t.accountTitle, { tool: t.tool[provider], name });

  return (
    <div className="note" data-testid="ai-alerts-question">
      <div>
        {accounts.length ? (
          <>
            <b>{t.ask.question}</b>
            {format(t.ask.accounts, { names })}
          </>
        ) : null}
        {problems.map(({ account, problem }) => (
          <AlertRefusal
            key={account.id}
            title={titleOf(account)}
            message={problem}
            onClose={() => onCloseRefusal(account.id)}
          />
        ))}
      </div>
      {accounts.length ? (
        <div className="note__acts">
          <Act main disabled={busy} onClick={see}>
            {t.turnOn.button}
          </Act>
          {onLater ? <Act onClick={onLater}>{strings.desk.notice.later}</Act> : null}
        </div>
      ) : null}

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
                  {step.preview.lines ? (
                    <AlertLines
                      preview={step.preview}
                      label={`${t.lines.label}: ${titleOf(step.account)}`}
                    />
                  ) : (
                    <p className="wrap-anywhere text-muted-foreground">
                      {format(t.ask.installed, {
                        account: step.account.name,
                        file: step.preview.file,
                      })}
                    </p>
                  )}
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
    </div>
  );
}
