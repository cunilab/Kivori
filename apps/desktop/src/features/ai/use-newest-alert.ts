import { useEffect, useRef } from 'react';
import type { AiSessionDto, AiSessionState } from '@/lib/ipc/types';

const LOUD: readonly AiSessionState[] = ['needsYou', 'failed', 'finished'];

/**
 * Calls `onAlert` when a session starts to need the person, stops or finishes. What stood there when
 * the page opened is not news. Of several at once, the most pressing counts.
 */
export function useNewestAlert(
  sessions: readonly AiSessionDto[] | undefined,
  onAlert: (state: AiSessionState) => void,
): void {
  const seen = useRef<Map<string, AiSessionState> | null>(null);
  const latest = useRef(onAlert);
  latest.current = onAlert;
  useEffect(() => {
    if (!sessions) return;
    const before = seen.current;
    seen.current = new Map(sessions.map(({ id, state }) => [id, state]));
    if (!before) return;
    const news = sessions.filter(({ id, state }) => before.get(id) !== state);
    const loudest = LOUD.find((state) => news.some((session) => session.state === state));
    if (loudest) latest.current(loudest);
  }, [sessions]);
}
