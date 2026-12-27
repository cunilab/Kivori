import { useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { Act, Line } from '@/components/kivori/parts';
import { useFirmwareOffer } from '@/hooks/use-kivori';
import { flashFirmware, getFirmwareStatus, restoreFirmware } from '@/lib/ipc';
import type { FirmwareStatusDto } from '@/lib/ipc/types';
import { failureMessage, failureTitle, needsRestore } from './firmware-copy';
import { RecoveryDialog } from './RecoveryDialog';
import { format, strings } from '@/lib/i18n/strings';

const PHASES = ['preparing', 'flashing', 'reconnecting', 'succeeded'] as const;

/** The firmware part of Updates. Native state keeps an update observable when it is reopened. */
export function FirmwareUpdate({
  connected,
  incompatible = false,
  recoveryOnly = false,
}: {
  connected: boolean;
  incompatible?: boolean;
  /** Setup shows recovery when needed, with native progress, rather than normal flash controls. */
  recoveryOnly?: boolean;
}): ReactElement | null {
  const [status, setStatus] = useState<FirmwareStatusDto | null>(null);
  const [requesting, setRequesting] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [recovering, setRecovering] = useState(false);
  const [recoveryChoice, setRecoveryChoice] = useState<
    FirmwareStatusDto['restoreChoices'][number] | null
  >(null);
  const [requestError, setRequestError] = useState<string | null>(null);
  const [pollError, setPollError] = useState<string | null>(null);
  const pending = useRef(false);
  const mounted = useRef(false);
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
  const canFlash =
    (incompatible || (connected && status?.bundledVersion != null)) &&
    status?.available &&
    !busy &&
    !pollError;
  const canRestore = status?.available && !busy && !pollError;
  const choiceValid =
    recoveryChoice === null ||
    (status?.phase === 'failed' &&
      status.failure === 'chooseProduct' &&
      status.restoreChoices.some(
        (choice) => choice.id === recoveryChoice.id && choice.board === recoveryChoice.board,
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

  const restore = async (product?: string, board?: string): Promise<void> => {
    if (!canRestore || pending.current) return;
    pending.current = true;
    setRequesting(true);
    setRequestError(null);
    try {
      await restoreFirmware(product, board);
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

  // A device newer than this app, by firmware version or (incompatible) by protocol major.
  const advice =
    status?.advice === 'deviceNewer' || offerKind === 'updateApp'
      ? 'deviceNewer'
      : (status?.advice ?? null);

  const phase = status?.phase ?? 'idle';
  const stepIndex = PHASES.indexOf(phase as (typeof PHASES)[number]);
  const showRestore =
    incompatible ||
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
        {!recoveryOnly ? (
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
        {requesting
          ? t.preparing
          : phase === 'failed'
            ? `${failureTitle(status?.failure ?? null, t.device)}. ${failureMessage(status?.failure ?? null, status?.wrongProduct ?? null)}`
            : (status?.message ?? t.checking)}
      </p>
      {!connected && !incompatible && !busy ? <p className="small field">{t.connect}</p> : null}
      <p id="firmware-caution" className="small field">
        {t.caution}
      </p>
      {confirming ? (
        <div className="inset" role="group" aria-label={t.confirmTitle}>
          <b>{t.confirmTitle}</b>
          <div className="acts field">
            <Act
              main
              disabled={!canFlash}
              onClick={() => {
                setConfirming(false);
                void start();
              }}
            >
              {t.confirm}
            </Act>
            <Act onClick={() => setConfirming(false)}>{t.cancel}</Act>
          </div>
        </div>
      ) : null}
      {phase === 'failed' && status?.failure === 'chooseProduct' ? (
        <ul className="field" aria-label={t.failures.chooseProduct}>
          {status.restoreChoices.map((choice) => (
            <li key={`${choice.id}/${choice.board}`} className="field">
              <Act
                disabled={!canRestore}
                onClick={() => {
                  setRecoveryChoice(choice);
                  setRecovering(true);
                }}
              >
                {format(t.chooseProductAction, { product: choice.name, board: choice.boardName })}
              </Act>
            </li>
          ))}
        </ul>
      ) : null}
      {showRestore ? (
        <div className="field">
          <Act
            disabled={!canRestore}
            aria-describedby="firmware-restore-hint"
            onClick={() => {
              setRecoveryChoice(null);
              setRecovering(true);
            }}
          >
            {t.restore}
          </Act>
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
        disabled={!canRestore || !choiceValid}
        onRestore={() => {
          if (!choiceValid) return;
          setRecovering(false);
          void restore(recoveryChoice?.id, recoveryChoice?.board);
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
