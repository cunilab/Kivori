import { useCallback, useEffect, useRef, useState } from 'react';
import { getDeviceCatalog } from '@/lib/ipc';
import type { DeviceCatalogDto } from '@/lib/ipc/types';

/** How long one question may take before the next is asked. */
export const ANSWER_MS = 5000;
/** The pauses between questions; the last one repeats. */
export const PAUSES_MS = [1000, 2000, 4000, 8000, 16_000, 30_000] as const;
/** So many misses are worth a message. */
const SAY_AFTER = 3;

export interface DeviceCatalog {
  /** The list, or `null` until it arrived. */
  list: DeviceCatalogDto | null;
  /** Several questions in a row got no list. It is still being asked for. */
  failed: boolean;
  /** Asks again now. Resolves when that question is over, however it went. */
  retry: () => Promise<void>;
}

/**
 * The supported and the remembered devices, from the native side. Asked for until the answer is
 * there, with growing pauses, and at once when a device is plugged in (`plugged` changes).
 */
export function useDeviceCatalog(plugged: string | null): DeviceCatalog {
  const [list, setList] = useState<DeviceCatalogDto | null>(null);
  const [misses, setMisses] = useState(0);
  const [turn, setTurn] = useState(0);
  const waiting = useRef<(() => void)[]>([]);
  const missing = list === null;

  useEffect(() => {
    const over = (): void => waiting.current.splice(0).forEach((done) => done());
    if (!missing) return over();
    let active = true;
    let pause = 0;
    let timer: ReturnType<typeof setTimeout>;
    const ask = (): void => {
      let answered = false;
      const missed = (): void => {
        if (answered || !active) return;
        answered = true;
        clearTimeout(timer);
        setMisses((n) => n + 1);
        over();
        timer = setTimeout(ask, PAUSES_MS[Math.min(pause, PAUSES_MS.length - 1)]);
        pause += 1;
      };
      timer = setTimeout(missed, ANSWER_MS);
      getDeviceCatalog().then((next) => {
        // A late answer is as good as one in time.
        setList((now) => now ?? next);
      }, missed);
    };
    ask();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [missing, turn, plugged]);

  return {
    list,
    failed: missing && misses >= SAY_AFTER,
    retry: useCallback(
      () =>
        new Promise<void>((done) => {
          waiting.current.push(done);
          setTurn((n) => n + 1);
        }),
      [],
    ),
  };
}
