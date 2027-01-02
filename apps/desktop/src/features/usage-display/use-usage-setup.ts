import { useEffect, useState } from 'react';

function completed(key: string): boolean {
  try {
    return localStorage.getItem(key) === 'true';
  } catch {
    return false;
  }
}

/** Each catalog model has its own setup flag, separate from the original app setup. */
export function useUsageSetup(
  model: string | null,
  connected: boolean,
): { open: boolean; reopen: () => void; finish: () => void } {
  const key = model ? `solmarin.device-setup.${model}` : null;
  const [opened, setOpened] = useState<string | null>(null);
  const firstConnection = key !== null && connected && !completed(key);
  useEffect(() => {
    if (firstConnection) setOpened(key);
  }, [firstConnection, key]);

  return {
    open: key !== null && (opened === key || firstConnection),
    reopen: () => setOpened(key),
    finish: () => {
      if (key) localStorage.setItem(key, 'true');
      setOpened(null);
    },
  };
}
