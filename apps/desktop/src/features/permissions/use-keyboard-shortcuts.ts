import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { isTauri } from '@/lib/ipc';

/** Solmarin's keyboard session on Linux desktops that ask for one; `notApplicable` elsewhere. */
export type KeyboardShortcuts =
  'notApplicable' | 'disabled' | 'starting' | 'enabled' | 'denied' | 'disconnected';

/** Reads once a second. Asking only ever happens from `enable`. */
export function useKeyboardShortcuts(): { status: KeyboardShortcuts; enable: () => void } {
  const [status, setStatus] = useState<KeyboardShortcuts>('notApplicable');
  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    const refresh = (): void => {
      void invoke<KeyboardShortcuts>('keyboard_shortcuts_status')
        .then((value) => {
          if (active) setStatus(value);
        })
        .catch(() => {});
    };
    refresh();
    const timer = setInterval(refresh, 1000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, []);
  const enable = useCallback(() => {
    setStatus('starting');
    void invoke('enable_keyboard_shortcuts').catch(() => setStatus('disconnected'));
  }, []);
  return { status, enable };
}
