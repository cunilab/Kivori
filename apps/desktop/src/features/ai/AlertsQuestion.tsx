import { useRef, useState } from 'react';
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
import { installAiHooks, previewAiHooks } from '@/lib/ipc';
import type { AiAccountDto, AiHookPreviewDto } from '@/lib/ipc/types';
import { AlertDetails, AlertLines, AlertRefusal, alertSetup } from './AlertDetails';
import { errorText, namesSettingsFile, needsRecovery } from './errors';

const t = strings.ai;

type Step = { account: AiAccountDto; refuse: (problem: string) => void } & (
  { preview: AiHookPreviewDto } | { problem: string }
);

const problemOf = (account: AiAccountDto, error: unknown, file = account.hookFile): string => {
  const message = errorText(error, account.alertsEnabled);
  return namesSettingsFile(error) || needsRecovery(error)
    ? message
    : format(t.ask.failed, { file, error: message });
};

async function look(account: AiAccountDto, refuse: Step['refuse']): Promise<Step> {
  try {
    return { account, refuse, preview: await previewAiHooks(account.id) };
  } catch (error) {
    return { account, refuse, problem: problemOf(account, error) };
  }
}

/** One review and confirmation for adding or updating alerts across multiple accounts. */
export function AlertsQuestion({
  accounts,
  problems,
  onTryAlerts,
  onCloseRefusal,
  onWarning,
  updating = false,
}: {
  accounts: AiAccountDto[];
  problems: { account: AiAccountDto; problem: string }[];
  onTryAlerts: (account: AiAccountDto) => Step['refuse'];
  onCloseRefusal: (id: string) => void;
  onWarning?: ((error: unknown) => boolean) | undefined;
  updating?: boolean;
}): ReactElement | null {
  const [review, setReview] = useState<{ steps: Step[]; detailsOpen: boolean } | null>(null);
  const steps = review?.steps;
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  if (updating && review) {
    const eligible = review.steps.filter((step) =>
      accounts.some(({ id }) => id === step.account.id),
    );
    if (eligible.length !== review.steps.length) {
      setReview(eligible.length ? { ...review, steps: eligible } : null);
    }
  }
  if (!accounts.length && !problems.length && !review) return null;
  const button = updating ? t.updateAlerts.button : t.turnOn.button;

  const see = (detailsOpen: boolean): void => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    void Promise.all(accounts.map((account) => look(account, onTryAlerts(account))))
      .then((steps) => {
        for (const step of steps) {
          if ('problem' in step) step.refuse(step.problem);
        }
        setReview({ steps, detailsOpen });
      })
      .finally(() => {
        running.current = false;
        setBusy(false);
      });
  };

  // One file at a time, and a failed one does not stop the others.
  const yes = async (shown: Step[]): Promise<void> => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    for (const step of shown) {
      if ('problem' in step) continue;
      try {
        if (updating) await installAiHooks(step.account.id, step.preview.fingerprint, true);
        else await installAiHooks(step.account.id, step.preview.fingerprint);
      } catch (error) {
        if (!onWarning?.(error)) step.refuse(problemOf(step.account, error, step.preview.file));
      }
    }
    running.current = false;
    setBusy(false);
  };

  const names = accounts.map((account) => account.name).join(', ');
  const ready = steps?.some((step) => !('problem' in step)) ?? false;
  const tools = [
    ...new Set(steps?.flatMap((step) => ('preview' in step ? [step.account.provider] : []))),
  ];
  const titleOf = ({ provider, name }: AiAccountDto): string =>
    format(t.accountTitle, { tool: t.tool[provider], name });

  return (
    <Card size="sm" data-testid={updating ? 'ai-alerts-update' : 'ai-alerts-question'}>
      <CardContent className="flex flex-col gap-2">
        {accounts.length ? (
          <>
            <p className="font-medium">{updating ? t.updateAlerts.title : t.ask.question}</p>
            <p className="text-sm text-muted-foreground">
              {updating ? t.updateAlerts.body : format(t.ask.accounts, { names })}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" disabled={busy} onClick={() => see(false)}>
                {button}
              </Button>
              {updating ? (
                <Button size="sm" variant="outline" disabled={busy} onClick={() => see(true)}>
                  {t.turnOn.details}
                </Button>
              ) : null}
            </div>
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
      </CardContent>

      <AlertDialog open={review !== null} onOpenChange={(open) => !open && setReview(null)}>
        <AlertDialogContent className="max-h-[90vh] overflow-y-auto data-[size=default]:sm:max-w-lg">
          <AlertDialogHeader>
            <AlertDialogTitle>{updating ? t.updateAlerts.review : t.turnOn.title}</AlertDialogTitle>
            <AlertDialogDescription>
              {updating ? t.updateAlerts.what : t.turnOn.what}{' '}
              {tools
                .filter((tool) => tool !== 'claude' || tools.length === 1)
                .map(alertSetup)
                .join(' ')}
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
          <AlertDetails open={review?.detailsOpen}>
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
                      provider={step.account.provider}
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
                setReview(null);
                if (shown) void yes(shown);
              }}
            >
              {button}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
