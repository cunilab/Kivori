import { createContext, useContext } from 'react';
import type { FirmwareStatusDto } from '@/lib/ipc/types';

/** What was asked for: the update on offer, the bundled firmware, or a restore with BOOT. */
export type FirmwareAction = 'offer' | 'update' | 'restore';

/** A product, as far as it matters to telling one piece of firmware work from another. */
export interface Subject {
  name: string;
  model: string | null;
}

/** Which product and board a restore is for, as the answer to the native question. */
export type RestoreTarget = [product?: string, board?: string, questionId?: number];

/**
 * The firmware work of this window: what runs, how it ended and what "Try again" does. Every
 * surface (the device page, setup, Updates, the messages) reads it and starts its work through it.
 */
export interface FirmwareRun {
  status: FirmwareStatusDto | null;
  /** Why the status could not be read the last time. */
  readError: string | null;
  running: boolean;
  /** Asked for and not answered yet. */
  starting: boolean;
  /** How the last run ended, until the person closes that or something newer starts. */
  outcome: 'succeeded' | 'failed' | null;
  /** What the failure is about; `null` when this window did not start it. */
  action: FirmwareAction | null;
  /** Why the start was refused, when it did not even begin. */
  error: string | null;
  /** The product the failure or success is about, by the name and model it had then. */
  about: Subject | null;
  /** Another device is connected now than the one worked on: nothing is repeated on that one. */
  elsewhere: boolean;
  /** Resolves to whether it started. A refusal is then the failure, in `error`. */
  start: (action: FirmwareAction, ...target: RestoreTarget) => Promise<boolean>;
  /** Repeats what failed. */
  retry: () => Promise<boolean>;
  /** The person closed the ending: it is closed everywhere. */
  close: () => void;
  /** Reads the status often while a page shows it in full. Returns what stops that. */
  watch: () => () => void;
}

export const FirmwareRunContext = createContext<FirmwareRun | null>(null);

export function useFirmwareRun(): FirmwareRun {
  const run = useContext(FirmwareRunContext);
  if (!run) throw new Error('Solmarin: no firmware run around this page.');
  return run;
}
