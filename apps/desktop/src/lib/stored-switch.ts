import { useSyncExternalStore } from 'react';

/**
 * A yes or no kept on this computer (localStorage), off until it is switched on. Same store pattern
 * as the theme: a module-level subscription instead of a provider.
 */
export function storedSwitch(key: string): { set: (on: boolean) => void; use: () => boolean } {
  const listeners = new Set<() => void>();
  // Used only when storage refuses a write, so the switch still works for this session.
  let sessionValue: boolean | null = null;

  const read = (): boolean => {
    if (sessionValue !== null) return sessionValue;
    try {
      return localStorage.getItem(key) === 'true';
    } catch {
      return false;
    }
  };
  const subscribe = (listener: () => void): (() => void) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  };
  return {
    set(on) {
      try {
        if (on) localStorage.setItem(key, 'true');
        else localStorage.removeItem(key);
        sessionValue = null;
      } catch {
        sessionValue = on;
      }
      for (const listener of listeners) listener();
    },
    use: () => useSyncExternalStore(subscribe, read, () => false),
  };
}
