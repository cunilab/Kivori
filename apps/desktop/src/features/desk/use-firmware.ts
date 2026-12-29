import { useCallback, useEffect, useRef, useState } from 'react';
import { getFirmwareStatus } from '@/lib/ipc';
import type { ConnectionStatusDto, FirmwareStatusDto } from '@/lib/ipc/types';

export const FLASH_POLL_MS = 750;
const IDLE_POLL_MS = 4000;

const RUNNING: readonly FirmwareStatusDto['phase'][] = ['preparing', 'flashing', 'reconnecting'];

export interface FirmwareRun {
  status: FirmwareStatusDto | null;
  running: boolean;
  /** An update that ended while this window watched it. */
  ended: 'succeeded' | 'failed' | null;
  dismiss: () => void;
  /** Call right after asking for an update, so its first step shows at once. */
  refresh: () => void;
}

/**
 * Follows firmware updates wherever they were started. The native side owns the update; this only
 * reads its status: often while one runs, now and then otherwise.
 */
export function useFirmware(connection: ConnectionStatusDto | null): FirmwareRun {
  const [status, setStatus] = useState<FirmwareStatusDto | null>(null);
  const [ended, setEnded] = useState<'succeeded' | 'failed' | null>(null);
  const before = useRef<FirmwareStatusDto['phase'] | null>(null);
  const [turn, setTurn] = useState(0);
  const running = !!status && RUNNING.includes(status.phase);
  const state = connection?.connection;
  const generation = connection?.connectionGeneration;

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const read = async (): Promise<void> => {
      try {
        const next = await getFirmwareStatus();
        if (!active) return;
        setStatus(next);
        const was = before.current;
        before.current = next.phase;
        if (RUNNING.includes(next.phase)) setEnded(null);
        else if (next.phase === 'failed' && was !== 'failed') setEnded('failed');
        else if (next.phase === 'succeeded' && was !== null && RUNNING.includes(was)) {
          setEnded('succeeded');
        }
      } catch {
        // A missed read is made up by the next one; an update carries on regardless.
      }
      if (active) timer = setTimeout(() => void read(), running ? FLASH_POLL_MS : IDLE_POLL_MS);
    };
    void read();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [state, generation, running, turn]);

  return {
    status,
    running,
    ended,
    dismiss: useCallback(() => setEnded(null), []),
    refresh: useCallback(() => {
      // The same failure twice in a row is news again.
      before.current = 'preparing';
      setTurn((n) => n + 1);
    }, []),
  };
}
