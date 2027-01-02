import { useCallback, useEffect, useRef, useState } from 'react';
import type { ResultMark } from '@/components/live-device/screen-art';
import { testAction, testRotate } from '@/lib/ipc';
import type { ActionSpec, DeskActionDto, DeskResult, RotateSpec } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { isRotation } from './model';

/** How long trying a shortcut waits, so the user can click the app that should get the keys. */
export const TRY_COUNTDOWN_SECONDS = 3;

/** A result or a change, in words. */
export interface Saying {
  tone: 'plain' | 'good' | 'bad';
  lead: string;
  rest: string;
  /** The change it reports can be taken back. */
  undo?: boolean;
}

const MARKS: Record<Exclude<DeskResult, 'processing'>, ResultMark> = {
  stateConfirmed: 'confirmed',
  executionConfirmed: 'started',
  unverified: 'unverified',
  error: 'failed',
};

const r = strings.desk.results;

/** What came of it, as far as the native side can vouch for it and no further. */
function sayingOf({ result, permissionRequired }: DeskActionDto): Saying {
  if (permissionRequired) return { tone: 'bad', lead: r.permission[0]!, rest: r.permission[1]! };
  if (result === 'processing')
    return { tone: 'plain', lead: strings.desk.control.trying, rest: '' };
  const [lead = '', rest = ''] = r[result];
  const tone = result === 'error' ? 'bad' : result === 'unverified' ? 'plain' : 'good';
  return { tone, lead, rest };
}

export interface Try {
  /** Runs an action once; one that presses keys waits for the countdown first. */
  start: (
    spec: ActionSpec | RotateSpec,
    options: {
      sendsKeys: boolean;
      onRun?: () => void;
      onDone: (saying: Saying, mark: ResultMark | null) => void;
    },
  ) => void;
  cancel: () => void;
  /** Seconds left before the keys are sent. */
  countdown: number | null;
  running: boolean;
}

/** Trying an action from the page. A result that arrives after `cancel` is dropped. */
export function useTry(): Try {
  const [countdown, setCountdown] = useState<number | null>(null);
  const [running, setRunning] = useState(false);
  const timer = useRef<ReturnType<typeof setInterval> | undefined>(undefined);
  const attempt = useRef(0);

  const cancel = useCallback(() => {
    attempt.current += 1;
    clearInterval(timer.current);
    setCountdown(null);
    setRunning(false);
  }, []);
  useEffect(
    () => () => {
      attempt.current += 1;
      clearInterval(timer.current);
    },
    [],
  );

  const start = useCallback<Try['start']>(
    (spec, { sendsKeys, onRun, onDone }) => {
      cancel();
      const mine = attempt.current;
      const run = (): void => {
        setRunning(true);
        onRun?.();
        (isRotation(spec) ? testRotate(spec) : testAction(spec)).then(
          (outcome) => {
            if (mine !== attempt.current) return;
            setRunning(false);
            const { result } = outcome;
            onDone(sayingOf(outcome), result === 'processing' ? null : MARKS[result]);
          },
          (error: unknown) => {
            if (mine !== attempt.current) return;
            setRunning(false);
            const [lead = '', rest = ''] = r.error;
            onDone({ tone: 'bad', lead, rest: errorText(error) || rest }, 'failed');
          },
        );
      };
      if (!sendsKeys) return run();
      let left = TRY_COUNTDOWN_SECONDS;
      setCountdown(left);
      timer.current = setInterval(() => {
        left -= 1;
        if (left > 0) return setCountdown(left);
        clearInterval(timer.current);
        setCountdown(null);
        run();
      }, 1000);
    },
    [cancel],
  );

  return { start, cancel, countdown, running };
}
