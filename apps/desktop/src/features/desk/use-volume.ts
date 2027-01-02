import { useCallback, useEffect, useRef, useState } from 'react';
import { turnVolume } from '@/lib/ipc';
import type { DeskStatusDto, RotateSpec } from '@/lib/ipc/types';

/** The native limit for one turn. */
const MAX_DETENTS = 25;
const STEP_PERCENT = 2;
/** How long the page shows where it turned to before it goes by the computer's word again. */
const SETTLE_MS = 700;

export interface VolumeTurn {
  /** The system volume to show: where it is being turned to, else what the computer reports. */
  percent: number | null;
  /**
   * Turns a volume by `detents` and says how the system volume ends up: its new value and whether
   * the end of the range stopped it. `null` when the turn is about another volume.
   */
  turn: (rotate: RotateSpec, detents: number) => { percent: number; end: boolean } | null;
  failed: boolean;
}

/**
 * Turns the volume from the screen. A fast spin arrives as many small turns; they are added up and
 * sent one call at a time, so the calls never overtake each other. The number moves at once and
 * settles on what the computer reports.
 */
export function useVolume(desk: DeskStatusDto | null): VolumeTurn {
  const reported = desk?.volumePercent ?? null;
  const [target, setTarget] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const live = useRef({ reported, target: null as number | null });
  live.current.reported = reported;
  const queue = useRef<{ rotate: RotateSpec; detents: number }[]>([]);
  const sending = useRef(false);
  const settle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(settle.current), []);

  const aim = useCallback((percent: number | null) => {
    live.current.target = percent;
    setTarget(percent);
  }, []);

  const send = useCallback(async (): Promise<void> => {
    if (sending.current) return;
    sending.current = true;
    try {
      for (let next = queue.current.shift(); next; next = queue.current.shift()) {
        const part = Math.max(-MAX_DETENTS, Math.min(MAX_DETENTS, next.detents));
        if (part !== next.detents) {
          queue.current.unshift({ rotate: next.rotate, detents: next.detents - part });
        }
        if (part === 0) continue;
        const { result } = await turnVolume(next.rotate, part);
        setFailed(result === 'error');
        if (result === 'error') queue.current = [];
      }
    } catch {
      queue.current = [];
      setFailed(true);
    } finally {
      sending.current = false;
      clearTimeout(settle.current);
      settle.current = setTimeout(() => aim(null), SETTLE_MS);
    }
  }, [aim]);

  const turn = useCallback<VolumeTurn['turn']>(
    (rotate, detents) => {
      setFailed(false);
      const last = queue.current.at(-1);
      if (last && JSON.stringify(last.rotate) === JSON.stringify(rotate)) last.detents += detents;
      else queue.current.push({ rotate, detents });
      let shown: { percent: number; end: boolean } | null = null;
      const from = live.current.target ?? live.current.reported;
      if (rotate.kind === 'systemVolume' && from !== null) {
        const percent = Math.max(0, Math.min(100, from + detents * STEP_PERCENT));
        shown = { percent, end: percent === from };
        aim(percent);
        clearTimeout(settle.current);
      }
      void send();
      return shown;
    },
    [aim, send],
  );

  return { percent: target ?? reported, turn, failed };
}
