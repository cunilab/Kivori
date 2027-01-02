import { useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { Act, Line, TextAct } from '@/components/solmarin/parts';
import { useFirmwareOffer, useUpdateStatus } from '@/hooks/use-solmarin';
import { dismissFirmwareRestoreChoice, getProductArt } from '@/lib/ipc';
import type { FirmwareStatusDto } from '@/lib/ipc/types';
import { failureMessage, failureTitle, needsRestore } from './firmware-copy';
import { useFirmwareRun } from './firmware-run';
import { RecoveryDialog } from './RecoveryDialog';
import { AppUpdates } from '../updates/AppUpdates';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';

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
      width={48}
      height={48}
    />
  ) : null;
}

/** The firmware part of Updates and setup. What runs or failed is the window's one firmware run. */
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
  const run = useFirmwareRun();
  const { status, starting, watch } = run;
  // Native status can outlast the window's result or belong to another device.
  const closed =
    (status?.phase === 'failed' || status?.phase === 'succeeded') &&
    (run.outcome !== status.phase || run.elsewhere);
  const runError = run.elsewhere ? null : run.error;
  const phase = closed ? 'idle' : (status?.phase ?? 'idle');
  const [confirming, setConfirming] = useState(false);
  const [recovering, setRecovering] = useState(false);
  const [dismissedQuestion, setDismissedQuestion] = useState<number | null>(null);
  const [recoveryChoice, setRecoveryChoice] = useState<
    FirmwareStatusDto['restoreChoices'][number] | null
  >(null);
  const [dismissError, setDismissError] = useState<string | null>(null);
  const restoreButton = useRef<HTMLButtonElement>(null);
  const mounted = useRef(false);
  const appUpdate = useUpdateStatus()?.update ?? null;
  const offerKind = useFirmwareOffer()?.kind ?? null;
  const t = strings.firmwareUpdate;

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => watch(), [watch]);

  const busy = starting || run.running;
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
    !run.readError;
  const canRestore = status?.available && !busy && !run.readError;
  const asksProduct = phase === 'failed' && status?.failure === 'chooseProduct';
  const questionId = asksProduct ? status.restoreChoices[0]?.questionId : undefined;
  const choiceValid =
    recoveryChoice === null ||
    (asksProduct &&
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
    }
  }, [connected]);
  useEffect(() => {
    if (!choiceValid) {
      setRecovering(false);
      setRecoveryChoice(null);
    }
  }, [choiceValid]);
  const error = dismissError ?? runError ?? run.readError;

  const dismissChoice = (id: number): void => {
    setDismissedQuestion(id);
    setDismissError(null);
    dismissFirmwareRestoreChoice(id).then(run.close, (failure: unknown) => {
      if (mounted.current) {
        setDismissedQuestion((dismissed) => (dismissed === id ? null : dismissed));
        setDismissError(errorText(failure));
      }
    });
  };

  const stepIndex = PHASES.indexOf(phase as (typeof PHASES)[number]);
  const failed = runError !== null || (phase === 'failed' && !asksProduct);
  const retryRestore = failed && run.action === 'restore' && !run.elsewhere;
  const showRestore =
    (incompatible && (!setup || showFlash)) ||
    (!setup && !connected && !recoveryOnly) ||
    (phase === 'failed' && needsRestore(status)) ||
    (recoveryOnly && (busy || failed));

  if (
    recoveryOnly &&
    !incompatible &&
    !busy &&
    !recovering &&
    (connected || (phase !== 'failed' && !error))
  )
    return null;

  if (setup && connected && advice === 'upToDate' && phase === 'idle' && !busy && !error)
    return (
      <p role="status" className="small">
        {t.advice.upToDate}
      </p>
    );

  const askWhich = asksProduct && questionId !== undefined && dismissedQuestion !== questionId;

  return (
    <section aria-labelledby="firmware-heading" data-testid="firmware">
      <h3 id="firmware-heading">{t.heading}</h3>
      <Line
        title={
          <>
            {t.bundled}{' '}
            <span className="num" data-testid="bundled-version">
              {status?.bundledVersion ?? t.unknownVersion}
            </span>
          </>
        }
        hint={
          advice && t.advice[advice] ? (
            <span data-testid="update-advice">{t.advice[advice]}</span>
          ) : null
        }
      >
        {showFlash ? (
          <Act
            main={advice === 'updateAvailable'}
            disabled={!canFlash}
            aria-describedby="firmware-caution"
            onClick={() => setConfirming(true)}
          >
            {busy ? t.working : t.action}
          </Act>
        ) : null}
      </Line>
      {/* Setup has no app updates beside it, so a device that is ahead brings them along. */}
      {setup && advice === 'deviceNewer' && appUpdate ? <AppUpdates /> : null}
      {stepIndex >= 0 || phase === 'failed' ? (
        <ol className="phases phases--plain" aria-label={t.heading}>
          {PHASES.map((step, index) => (
            <li
              key={step}
              aria-current={index === stepIndex && phase !== 'succeeded' ? 'step' : undefined}
              data-on={phase === 'succeeded' || index <= stepIndex}
            >
              {t.phases[step]}
            </li>
          ))}
        </ol>
      ) : null}
      <p aria-live="polite" className={phase === 'failed' ? 'bad field' : 'small field'}>
        {starting
          ? t.preparing
          : phase === 'failed'
            ? `${failureTitle(status?.failure ?? null, t.device)}. ${failureMessage(status?.failure ?? null, status?.wrongProduct ?? null)}`
            : closed
              ? // With no firmware in this copy there is nothing ready, whatever was closed.
                status?.failure === 'imageUnavailable'
                ? null
                : t.ready
              : (status?.message ?? t.checking)}
      </p>
      {!connected && !incompatible && !busy ? <p className="small field">{t.connect}</p> : null}
      {!setup || showFlash || busy ? (
        <p id="firmware-caution" className="small field">
          {t.caution}
        </p>
      ) : null}
      {confirming ? (
        <div className="inset" role="group" aria-label={t.confirmTitle}>
          <b>{t.confirmTitle}</b>
          <div className="acts field">
            <Act
              main
              disabled={!canFlash}
              onClick={() => {
                setConfirming(false);
                if (canFlash) void run.start('update');
              }}
            >
              {t.confirm}
            </Act>
            <Act onClick={() => setConfirming(false)}>{t.cancel}</Act>
          </div>
        </div>
      ) : null}
      {askWhich ? (
        <div className="field">
          <p className="small">{strings.recovery.identify}</p>
          <ul className="restore-choices" aria-label={t.failures.chooseProduct}>
            {status.restoreChoices.map((choice) => {
              const label = format(t.chooseProductAction, {
                product: choice.name,
                board: choice.boardName,
              });
              return (
                <li key={`${choice.id}/${choice.board}`}>
                  <button
                    type="button"
                    className="restore-choice"
                    aria-label={label}
                    disabled={!canRestore}
                    onClick={() => {
                      setRecoveryChoice(choice);
                      setRecovering(true);
                    }}
                  >
                    {choice.art ? (
                      <RecoveryPicture key={choice.art} art={choice.art} name={choice.name} />
                    ) : null}
                    <span>
                      <b>{label}</b>
                      {choice.model ? <span>{choice.model}</span> : null}
                      {choice.recognitionHint ? <small>{choice.recognitionHint}</small> : null}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
          <TextAct
            onClick={() => {
              dismissChoice(questionId);
              setRecoveryChoice(null);
              setRecovering(false);
              restoreButton.current?.focus();
            }}
          >
            {strings.recovery.unsure}
          </TextAct>
        </div>
      ) : null}
      {showRestore || retryRestore ? (
        <div className="field">
          <button
            ref={restoreButton}
            type="button"
            className="act"
            disabled={!canRestore}
            aria-describedby="firmware-restore-hint"
            onClick={() => {
              if (retryRestore) {
                void run.retry();
                return;
              }
              setRecoveryChoice(null);
              setRecovering(true);
            }}
          >
            {retryRestore ? strings.desk.notice.firmwareFailed.retry : t.restore}
          </button>
          <p id="firmware-restore-hint" className="small">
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
        target={recoveryChoice ? `${recoveryChoice.name} / ${recoveryChoice.boardName}` : undefined}
        model={recoveryChoice?.model}
        disabled={!canRestore || !choiceValid}
        onRestore={() => {
          if (!choiceValid || !canRestore) return;
          setRecovering(false);
          void run.start(
            'restore',
            recoveryChoice?.id,
            recoveryChoice?.board,
            recoveryChoice?.questionId,
          );
        }}
      />
      {error ? (
        <p role="alert" className="bad field">
          {error}
        </p>
      ) : null}
    </section>
  );
}
