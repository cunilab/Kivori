import { useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { Download, LifeBuoy, LoaderCircle, Plug, TriangleAlert } from 'lucide-react';
import { Alert, AlertDescription } from '@kivori/ui/components/alert';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@kivori/ui/components/alert-dialog';
import { Button } from '@kivori/ui/components/button';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@kivori/ui/components/card';
import { useFirmwareOffer, useUpdateStatus } from '@/hooks/use-kivori';
import {
  dismissFirmwareRestoreChoice,
  flashFirmware,
  getFirmwareStatus,
  getProductArt,
  restoreFirmware,
} from '@/lib/ipc';
import type { FirmwareStatusDto } from '@/lib/ipc/types';
import { failureMessage, needsRestore } from './firmware-copy';
import { RecoveryDialog } from './RecoveryDialog';
import { requestUpdateDialog } from '../updates/dialog-request';
import { format, strings } from '@/lib/i18n/strings';
import { cn } from '@kivori/ui/lib/utils';

const PHASES = ['preparing', 'flashing', 'reconnecting', 'succeeded'] as const;

function RecoveryPicture({ art, name }: { art: string; name: string }): ReactElement | null {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void getProductArt(art)
      .then((value) => {
        if (active) setUrl(value);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [art]);
  return url ? (
    <img
      src={url}
      alt={format(strings.recovery.picture, { product: name })}
      className="size-12 shrink-0 object-contain"
    />
  ) : null;
}

/** Native state keeps an update observable when Overview is left and reopened. */
export function FirmwareUpdate({
  connected,
  incompatible = false,
  recoveryOnly = false,
  setup,
}: {
  connected: boolean;
  incompatible?: boolean;
  /** Setup shows recovery when needed, with native progress, rather than normal flash controls. */
  recoveryOnly?: boolean;
  setup?: { installedVersion: string | null };
}): ReactElement | null {
  const [status, setStatus] = useState<FirmwareStatusDto | null>(null);
  const [requesting, setRequesting] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [recovering, setRecovering] = useState(false);
  const [dismissedQuestion, setDismissedQuestion] = useState<number | null>(null);
  const [recoveryChoice, setRecoveryChoice] = useState<
    FirmwareStatusDto['restoreChoices'][number] | null
  >(null);
  const [requestError, setRequestError] = useState<string | null>(null);
  const [pollError, setPollError] = useState<string | null>(null);
  const pending = useRef(false);
  const restoreButton = useRef<HTMLButtonElement>(null);
  const mounted = useRef(false);
  const appUpdate = useUpdateStatus()?.update ?? null;
  const offerKind = useFirmwareOffer()?.kind ?? null;
  const t = strings.firmwareUpdate;

  useEffect(() => {
    mounted.current = true;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async (): Promise<void> => {
      try {
        const snapshot = await getFirmwareStatus();
        if (active) {
          setStatus(snapshot);
          setPollError(null);
        }
      } catch (error) {
        if (active) setPollError(error instanceof Error ? error.message : String(error));
      } finally {
        if (active) timer = setTimeout(() => void poll(), 750);
      }
    };
    void poll();
    return () => {
      mounted.current = false;
      active = false;
      clearTimeout(timer);
    };
  }, []);

  const busy =
    requesting ||
    status?.phase === 'preparing' ||
    status?.phase === 'flashing' ||
    status?.phase === 'reconnecting';
  const advice =
    status?.advice === 'deviceNewer' || offerKind === 'updateApp'
      ? 'deviceNewer'
      : (status?.advice ?? null);
  const showFlash =
    !recoveryOnly &&
    (!setup ||
      (incompatible
        ? advice !== 'deviceNewer' && offerKind === 'required'
        : connected &&
          (advice === 'updateAvailable' ||
            (advice === 'unknown' &&
              setup.installedVersion === null &&
              status?.bundledVersion != null))));
  const canFlash =
    showFlash &&
    (incompatible || (connected && status?.bundledVersion != null)) &&
    status?.available &&
    !busy &&
    !pollError;
  const canRestore = status?.available && !busy && !pollError;
  const questionId =
    status?.failure === 'chooseProduct' ? status.restoreChoices[0]?.questionId : undefined;
  const choiceValid =
    recoveryChoice === null ||
    (status?.phase === 'failed' &&
      status.failure === 'chooseProduct' &&
      status.restoreChoices.some(
        (choice) =>
          choice.questionId === recoveryChoice.questionId &&
          choice.id === recoveryChoice.id &&
          choice.board === recoveryChoice.board,
      ));
  useEffect(() => {
    if (connected) {
      setRecovering(false);
      setRecoveryChoice(null);
      if (recoveryOnly) setRequestError(null);
    }
  }, [connected, recoveryOnly]);
  useEffect(() => {
    if (!choiceValid) {
      setRecovering(false);
      setRecoveryChoice(null);
    }
  }, [choiceValid]);
  const error = requestError ?? pollError;

  const dismissChoice = (id: number): void => {
    setDismissedQuestion(id);
    setRequestError(null);
    void dismissFirmwareRestoreChoice(id).catch((failure: unknown) => {
      if (mounted.current) {
        setDismissedQuestion((dismissed) => (dismissed === id ? null : dismissed));
        setRequestError(failure instanceof Error ? failure.message : String(failure));
      }
    });
  };

  const start = async (): Promise<void> => {
    if (!canFlash || pending.current) return;
    pending.current = true;
    setRequesting(true);
    setRequestError(null);
    try {
      await flashFirmware();
      const snapshot = await getFirmwareStatus();
      if (mounted.current) setStatus(snapshot);
    } catch (failure) {
      if (mounted.current) {
        setRequestError(failure instanceof Error ? failure.message : String(failure || t.failed));
      }
    } finally {
      pending.current = false;
      if (mounted.current) setRequesting(false);
    }
  };

  const restore = async (product?: string, board?: string, questionId?: number): Promise<void> => {
    if (!canRestore || pending.current) return;
    pending.current = true;
    setRequesting(true);
    setRequestError(null);
    try {
      await restoreFirmware(product, board, questionId);
      const snapshot = await getFirmwareStatus();
      if (mounted.current) setStatus(snapshot);
    } catch (failure) {
      if (mounted.current) {
        setRequestError(failure instanceof Error ? failure.message : String(failure || t.failed));
      }
    } finally {
      pending.current = false;
      if (mounted.current) setRequesting(false);
    }
  };

  const phase = status?.phase ?? 'idle';
  const stepIndex = PHASES.indexOf(phase as (typeof PHASES)[number]);
  const showRestore =
    (incompatible && (!setup || showFlash)) ||
    (!setup && !connected && !recoveryOnly) ||
    needsRestore(status) ||
    (recoveryOnly &&
      (busy ||
        requestError !== null ||
        (phase === 'failed' && status?.failure !== 'chooseProduct')));

  if (
    recoveryOnly &&
    !incompatible &&
    !busy &&
    !recovering &&
    (connected || (phase !== 'failed' && !error))
  )
    return null;

  if (setup && connected && advice === 'upToDate' && !busy && !error)
    return (
      <p role="status" className="text-sm">
        {t.advice.upToDate}
      </p>
    );

  return (
    <Card>
      <CardHeader>
        <CardTitle id="firmware-heading" role="heading" aria-level={2}>
          {t.heading}
        </CardTitle>
        <CardDescription>{t.description}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {stepIndex >= 0 || phase === 'failed' ? (
          <ol className="grid grid-cols-4 gap-2" aria-label={t.heading}>
            {PHASES.map((step, index) => {
              const done = phase === 'succeeded' || index < stepIndex;
              const current = index === stepIndex && phase !== 'succeeded';
              return (
                <li
                  key={step}
                  aria-current={current ? 'step' : undefined}
                  className="flex flex-col gap-1.5 text-xs"
                >
                  <span
                    className={cn(
                      'h-1.5 rounded-full bg-muted transition-colors',
                      done && 'bg-success',
                      current && 'bg-primary motion-safe:animate-pulse',
                    )}
                  />
                  <span
                    className={cn('text-muted-foreground', (done || current) && 'text-foreground')}
                  >
                    {t.phases[step]}
                  </span>
                </li>
              );
            })}
          </ol>
        ) : null}

        <p
          aria-live="polite"
          className={cn(
            'text-sm',
            phase === 'failed' ? 'text-destructive' : 'text-muted-foreground',
          )}
        >
          {requesting
            ? t.preparing
            : phase === 'failed'
              ? failureMessage(status?.failure ?? null, status?.wrongProduct ?? null)
              : (status?.message ?? t.checking)}
        </p>
        {status ? (
          <dl className="flex flex-wrap gap-2 text-xs">
            <div className="flex items-center gap-1.5 rounded-full bg-muted px-3 py-1">
              <dt className="text-muted-foreground">{t.bundled}</dt>
              <dd className="font-medium" data-testid="bundled-version">
                {status.bundledVersion ?? t.unknownVersion}
              </dd>
            </div>
          </dl>
        ) : null}
        {advice && t.advice[advice] ? (
          <p
            className={cn(
              'text-sm',
              advice === 'updateAvailable' ? 'font-medium' : 'text-muted-foreground',
            )}
            data-testid="update-advice"
          >
            {t.advice[advice]}
          </p>
        ) : null}
        {/* A device newer than this app is told to update the app, and can go straight to it. */}
        {advice === 'deviceNewer' && appUpdate ? (
          <Button size="sm" variant="outline" onClick={requestUpdateDialog}>
            {strings.updates.view}
          </Button>
        ) : null}
        {!connected && !incompatible && !busy ? (
          <p className="text-sm text-muted-foreground">{t.connect}</p>
        ) : null}

        {showFlash ? (
          <AlertDialog open={confirming} onOpenChange={setConfirming}>
            <AlertDialogTrigger
              render={
                <Button
                  variant={setup ? 'outline' : 'default'}
                  disabled={!canFlash}
                  aria-describedby="firmware-caution"
                />
              }
            >
              {busy ? (
                <LoaderCircle aria-hidden="true" className="animate-spin" />
              ) : (
                <Download aria-hidden="true" />
              )}
              {busy ? t.working : t.action}
            </AlertDialogTrigger>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>{t.confirmTitle}</AlertDialogTitle>
                <AlertDialogDescription>
                  {t.caution} {t.otherDevices}
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>{t.cancel}</AlertDialogCancel>
                <AlertDialogAction
                  onClick={() => {
                    setConfirming(false);
                    void start();
                  }}
                >
                  {t.confirm}
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        ) : null}
        {(!setup || showFlash || busy) && (
          <p id="firmware-caution" className="flex items-start gap-2 text-xs text-muted-foreground">
            <Plug className="mt-px size-3.5 shrink-0" aria-hidden="true" />
            {t.caution}
          </p>
        )}
        {phase === 'failed' &&
        status?.failure === 'chooseProduct' &&
        questionId !== undefined &&
        dismissedQuestion !== questionId ? (
          <div className="space-y-2">
            <p className="text-sm text-muted-foreground">{strings.recovery.identify}</p>
            <ul className="grid gap-2" aria-label={t.failures.chooseProduct}>
              {status.restoreChoices.map((choice) => {
                const label = format(t.chooseProductAction, {
                  product: choice.name,
                  board: choice.boardName,
                });
                return (
                  <li key={`${choice.id}/${choice.board}`}>
                    <Button
                      variant="outline"
                      aria-label={label}
                      disabled={!canRestore}
                      className="h-auto w-full justify-start p-2 text-left whitespace-normal"
                      onClick={() => {
                        setRecoveryChoice(choice);
                        setRecovering(true);
                      }}
                    >
                      {choice.art && (
                        <RecoveryPicture key={choice.art} art={choice.art} name={choice.name} />
                      )}
                      <span>
                        <span className="block">{label}</span>
                        {choice.model && <span className="block font-normal">{choice.model}</span>}
                        {choice.recognitionHint && (
                          <span className="block font-normal text-muted-foreground">
                            {choice.recognitionHint}
                          </span>
                        )}
                      </span>
                    </Button>
                  </li>
                );
              })}
            </ul>
            <Button
              variant="ghost"
              onClick={() => {
                dismissChoice(questionId);
                setRecoveryChoice(null);
                setRecovering(false);
                restoreButton.current?.focus();
              }}
            >
              {strings.recovery.unsure}
            </Button>
          </div>
        ) : null}
        {showRestore ? (
          <div className="space-y-2">
            <Button
              ref={restoreButton}
              variant="outline"
              disabled={!canRestore}
              onClick={() => {
                setRecoveryChoice(null);
                setRecovering(true);
              }}
              aria-describedby="firmware-restore-hint"
            >
              <LifeBuoy aria-hidden="true" />
              {t.restore}
            </Button>
            <p id="firmware-restore-hint" className="text-xs text-muted-foreground">
              {t.restoreHint}
            </p>
          </div>
        ) : null}
        <RecoveryDialog
          open={recovering}
          onOpenChange={(open) => {
            setRecovering(open);
            if (!open) setRecoveryChoice(null);
          }}
          target={
            recoveryChoice ? `${recoveryChoice.name} / ${recoveryChoice.boardName}` : undefined
          }
          model={recoveryChoice?.model}
          disabled={!canRestore || !choiceValid}
          onRestore={() => {
            if (!choiceValid) return;
            setRecovering(false);
            void restore(recoveryChoice?.id, recoveryChoice?.board, recoveryChoice?.questionId);
          }}
        />
        {error ? (
          <Alert variant="destructive">
            <TriangleAlert aria-hidden="true" />
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}
      </CardContent>
    </Card>
  );
}
