import { useCallback, useEffect, useRef, useState } from 'react';
import { acceptFirmwareOffer, flashFirmware, getFirmwareStatus, restoreFirmware } from '@/lib/ipc';
import type { ConnectionStatusDto, FirmwareStatusDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { shortName } from '../desk/model';
import type { Product } from '../desk/use-product';
import type { FirmwareAction, FirmwareRun, RestoreTarget, Subject } from './firmware-run';

const OFTEN_MS = 750;
const IDLE_MS = 4000;

const RUNNING: readonly FirmwareStatusDto['phase'][] = ['preparing', 'flashing', 'reconnecting'];

/** Two devices of one model cannot be told apart this way. */
const sameModel = (a: Subject, b: Subject): boolean =>
  a.model && b.model ? a.model === b.model : a.name === b.name;

/**
 * The one owner of a [`FirmwareRun`]. The native side does the work and reports its phase; what was
 * asked for, and whether its ending was closed, is remembered here and nowhere else. A failure is
 * remembered until the person closes it or something newer starts. A success keeps only the product
 * it was about, and is over as soon as another one is connected.
 */
export function useFirmware(
  connection: ConnectionStatusDto | null,
  /** An update is on offer, so that is what an update accepts. */
  offered = false,
  /** The device the window is about, as `useProduct` decides it. */
  line: Pick<Product, 'name' | 'model' | 'device'> | null = null,
): FirmwareRun {
  const [status, setStatus] = useState<FirmwareStatusDto | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [ended, setEnded] = useState<'succeeded' | 'failed' | null>(null);
  const [attempt, setAttempt] = useState<{
    action: FirmwareAction;
    about: Subject | null;
    /** A known device was connected when this was asked for. */
    known: boolean;
    error: string | null;
  } | null>(null);
  /** The product a success is about, once that is certain. */
  const [flashed, setFlashed] = useState<Subject | null>(null);
  /** The product of what was asked for, if it was certain then and not only the window's guess. */
  const certain = useRef<Subject | null>(null);
  const [starting, setStarting] = useState(false);
  const [watchers, setWatchers] = useState(0);
  const [turn, setTurn] = useState(0);
  const before = useRef<FirmwareStatusDto['phase'] | null>(null);
  const pending = useRef(false);
  // A status asked for before a start is about the run before it.
  const starts = useRef(0);
  const onOffer = useRef(offered);
  onOffer.current = offered;

  const running = !!status && RUNNING.includes(status.phase);
  const often = running || watchers > 0;
  const state = connection?.connection;
  const generation = connection?.connectionGeneration;

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const take = (next: FirmwareStatusDto): void => {
      const was = before.current;
      before.current = next.phase;
      setStatus(next);
      setReadError(null);
      if (next.phase === 'failed') {
        if (was !== 'failed') setEnded('failed');
      } else if (next.phase === 'succeeded') {
        if (was === null || !RUNNING.includes(was)) return;
        setEnded('succeeded');
        setAttempt(null);
        setFlashed(certain.current);
        certain.current = null;
      } else setEnded(null);
    };
    const read = async (): Promise<void> => {
      const asked = starts.current;
      try {
        const next = await getFirmwareStatus();
        if (active && asked === starts.current) take(next);
      } catch (error) {
        // A missed read is made up by the next one; an update carries on regardless.
        if (active) setReadError(errorText(error));
      }
      if (active) timer = setTimeout(() => void read(), often ? OFTEN_MS : IDLE_MS);
    };
    void read();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [state, generation, often, turn]);

  const succeeded = ended === 'succeeded';
  const about = attempt?.about ?? (succeeded ? flashed : null);
  // One that cannot say what it is counts as another where what was worked on could.
  const elsewhere =
    !!about &&
    (line?.device === 'known'
      ? !sameModel(about, line)
      : line?.device === 'different' && (succeeded || !!attempt?.known));

  // Nothing was certain when it started, so the first known device after it is the one.
  useEffect(() => {
    if (succeeded && !flashed && line?.device === 'known') {
      setFlashed({ name: line.name, model: line.model });
    }
  }, [succeeded, flashed, line?.device, line?.name, line?.model]);
  useEffect(() => {
    if (succeeded && elsewhere) setEnded(null);
  }, [succeeded, elsewhere]);

  const begin = async (
    action: FirmwareAction,
    about: Subject | null,
    known: boolean,
    ...target: RestoreTarget
  ): Promise<boolean> => {
    if (pending.current) return false;
    pending.current = true;
    starts.current += 1;
    setStarting(true);
    setEnded(null);
    setAttempt({ action, about, known, error: null });
    try {
      if (action === 'restore') await restoreFirmware(...target);
      // The same flash either way; an offer that is gone can no longer be accepted.
      else if (action === 'offer' && onOffer.current) await acceptFirmwareOffer();
      else await flashFirmware();
      starts.current += 1;
      // The same failure twice in a row is news again.
      before.current = 'preparing';
      setTurn((n) => n + 1);
      return true;
    } catch (error) {
      setAttempt({
        action,
        about,
        known,
        error: errorText(error) || strings.firmwareUpdate.failed,
      });
      return false;
    } finally {
      pending.current = false;
      setStarting(false);
    }
  };
  const start = (action: FirmwareAction, ...target: RestoreTarget): Promise<boolean> => {
    // A restore may name its product itself; otherwise it is about the one on the window.
    const named = status?.restoreChoices.find(
      ({ id, board }) => id === target[0] && board === target[1],
    );
    const about = named
      ? { name: shortName(named.name), model: named.model ?? null }
      : line && { name: line.name, model: line.model };
    const known = line?.device === 'known';
    certain.current = named || known ? about : null;
    return begin(action, about, known, ...target);
  };

  return {
    status,
    readError,
    running,
    starting,
    outcome: attempt?.error != null ? 'failed' : ended,
    action: attempt?.action ?? null,
    error: attempt?.error ?? null,
    about,
    elsewhere,
    start,
    // A restore asks anew which product it is: an answer is only good for the question it was for.
    retry: async () => {
      if (!attempt || elsewhere) return false;
      certain.current = attempt.known ? attempt.about : null;
      return begin(attempt.action, attempt.about, attempt.known);
    },
    close: useCallback(() => {
      setEnded(null);
      setAttempt(null);
    }, []),
    watch: useCallback(() => {
      setWatchers((n) => n + 1);
      return () => setWatchers((n) => n - 1);
    }, []),
  };
}
