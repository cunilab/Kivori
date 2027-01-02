import { useState } from 'react';
import type { AiAccountDto } from '@/lib/ipc/types';

type Source = 'card' | 'question' | 'update';
type Attempt = Pick<AiAccountDto, 'id' | 'alertsEnabled'> & {
  source: Source;
  problem: string | null;
};

export interface AlertAttempts {
  /** Why the last try to turn alerts on was refused, shown where it was made. */
  refusal: (id: string, source: Source) => string | null;
  /** Notes a new try and answers with how to say that it was refused. */
  begin: (account: AiAccountDto, source: Source) => (problem: string) => void;
  clear: (id: string) => void;
}

/** One try per account to turn alerts on, from its own panel or from the question for all. */
export function useAlertAttempts(accounts: readonly AiAccountDto[]): AlertAttempts {
  const [attempts, setAttempts] = useState<Attempt[]>([]);
  // Remove old refusals when the account goes away, its switch changes or its update is done.
  const current = attempts.filter((attempt) =>
    accounts.some(
      ({ id, alertsEnabled, questionUpdate }) =>
        id === attempt.id &&
        alertsEnabled === attempt.alertsEnabled &&
        (attempt.source !== 'update' || questionUpdate),
    ),
  );
  if (current.length !== attempts.length) setAttempts(current);
  return {
    refusal: (id, source) =>
      current.find((attempt) => attempt.id === id && attempt.source === source)?.problem ?? null,
    begin: ({ id, alertsEnabled }, source) => {
      const started: Attempt = { id, alertsEnabled, source, problem: null };
      setAttempts((before) => [...before.filter((attempt) => attempt.id !== id), started]);
      return (problem) => {
        // A retry from either place replaces this attempt, so its late answer is dropped.
        setAttempts((before) =>
          before.map((attempt) => (attempt === started ? { ...started, problem } : attempt)),
        );
      };
    },
    clear: (id) => setAttempts((before) => before.filter((attempt) => attempt.id !== id)),
  };
}
