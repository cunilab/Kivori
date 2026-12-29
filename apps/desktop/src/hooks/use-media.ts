import { useSyncExternalStore } from 'react';

/** Whether a media query holds now, following the window. */
export function useMedia(query: string): boolean {
  return useSyncExternalStore(
    (listener) => {
      const media = window.matchMedia?.(query);
      media?.addEventListener?.('change', listener);
      return () => media?.removeEventListener?.('change', listener);
    },
    () => window.matchMedia?.(query).matches ?? false,
    () => false,
  );
}
