import { useState } from 'react';
import { errorText, needsRecovery } from './errors';

export interface HookWarnings {
  messages: string[];
  /** Keeps a warning that has to stay until it is closed; `false` for an ordinary failure. */
  warn: (error: unknown) => boolean;
  close: (message: string) => void;
}

/** Warnings about a replaced settings file last for this app session, whatever page is open. */
export function useHookWarnings(): HookWarnings {
  const [messages, setMessages] = useState<string[]>([]);
  return {
    messages,
    warn: (error) => {
      if (!needsRecovery(error)) return false;
      const message = errorText(error);
      setMessages((previous) => (previous.includes(message) ? previous : [...previous, message]));
      return true;
    },
    close: (message) => setMessages((previous) => previous.filter((part) => part !== message)),
  };
}
