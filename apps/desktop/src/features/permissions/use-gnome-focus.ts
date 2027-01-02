import { useCallback, useEffect, useState } from 'react';
import { getGnomeFocusStatus } from '@/lib/ipc/gnome';
import type { GnomeFocusStatus } from '@/lib/ipc/gnome';

/** How often the state is read again while something shows it. */
const POLL_MS = 5000;

/** Whether Solmarin can follow the app in front on GNOME Wayland. Reading never changes anything. */
export function useGnomeFocus(): {
  status: GnomeFocusStatus | null;
  readFailed: boolean;
  set: (next: GnomeFocusStatus) => void;
} {
  const [status, setStatus] = useState<GnomeFocusStatus | null>(null);
  const [readFailed, setReadFailed] = useState(false);
  useEffect(() => {
    let active = true;
    let reading = false;
    const refresh = (): void => {
      if (reading) return;
      reading = true;
      void getGnomeFocusStatus()
        .then((next) => {
          if (!active) return;
          setStatus(next);
          setReadFailed(false);
        })
        .catch(() => {
          if (!active) return;
          setStatus('unavailable');
          setReadFailed(true);
        })
        .finally(() => {
          reading = false;
        });
    };
    refresh();
    const timer = setInterval(refresh, POLL_MS);
    window.addEventListener('focus', refresh);
    return () => {
      active = false;
      clearInterval(timer);
      window.removeEventListener('focus', refresh);
    };
  }, []);
  return { status, readFailed, set: useCallback((next) => setStatus(next), []) };
}
