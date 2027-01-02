import { useEffect, useRef, useState } from 'react';
import { getBobberSettings as readSettings, setBobberSettings as saveSettings } from '@/lib/ipc';
import type { BobberSettingsDto as DisplaySettings } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';

type Edit = (settings: DisplaySettings) => DisplaySettings;

export interface UsageDisplaySettings {
  settings: DisplaySettings | null;
  error: string | null;
  saving?: boolean;
  retrying: boolean;
  retryLoad: () => void;
  change: (edit: Edit) => void;
}

function reason(error: unknown, fallback: string): string {
  return (
    (typeof error === 'string' ? error : error instanceof Error ? error.message : '') || fallback
  );
}

export function useUsageDisplaySettings(enabled: boolean): UsageDisplaySettings {
  const [settings, setSettings] = useState<DisplaySettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [retrying, setRetrying] = useState(false);
  const saved = useRef<DisplaySettings | null>(null);
  const pending = useRef<Edit[]>([]);
  const writing = useRef(false);

  useEffect(() => {
    if (!enabled || saved.current) return;
    let active = true;
    void readSettings()
      .then((initial) => {
        if (!active) return;
        saved.current = initial;
        setSettings(initial);
        setError(null);
      })
      .catch((failure: unknown) => {
        if (active) setError(reason(failure, strings.usageDisplay.loadFailed));
      })
      .finally(() => {
        if (active) setRetrying(false);
      });
    return () => {
      active = false;
    };
  }, [enabled, loadAttempt]);

  const retryLoad = (): void => {
    if (!enabled || saved.current || retrying) return;
    setRetrying(true);
    setLoadAttempt((attempt) => attempt + 1);
  };

  const showPending = (base: DisplaySettings): void => {
    setSettings(pending.current.reduce((next, edit) => edit(next), base));
  };

  async function savePending(): Promise<void> {
    if (writing.current || !saved.current) return;
    writing.current = true;
    setSaving(true);
    try {
      let base = saved.current;
      for (let edit = pending.current[0]; edit; edit = pending.current[0]) {
        try {
          const next = edit(base);
          if (next !== base) base = await saveSettings(next);
          saved.current = base;
        } catch (failure: unknown) {
          setError(reason(failure, strings.usageDisplay.saveFailed));
        }
        pending.current.shift();
        showPending(base);
      }
    } finally {
      writing.current = false;
      setSaving(false);
    }
  }

  const change = (edit: Edit): void => {
    if (!enabled || !saved.current) return;
    setError(null);
    pending.current.push(edit);
    showPending(saved.current);
    void savePending();
  };

  return { settings, error, saving, retrying, retryLoad, change };
}
