import { useEffect, useRef, useState } from 'react';
import { getDiagnostics } from '@/lib/ipc';
import type { ConnectionStatusDto } from '@/lib/ipc/types';
import { useDevMode } from '@/lib/dev-mode';
import { internalsForBundle } from './internals-latest';

/**
 * Copies the support report: versions, link and status, with no port, path or raw device id. It is
 * read when asked for, and refused when the device changed meanwhile, so a report never mixes two
 * sessions. Developer mode adds internals that were already measured; it never asks for new ones.
 */
export function useReport(connection: ConnectionStatusDto | null): {
  state: 'idle' | 'copied' | 'failed';
  copy: () => Promise<void>;
} {
  const [state, setState] = useState<'idle' | 'copied' | 'failed'>('idle');
  const devMode = useDevMode();
  const mounted = useRef(true);
  const context = useRef({ connection, devMode });
  context.current = { connection, devMode };
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      clearTimeout(timer.current);
    };
  }, []);

  const copy = async (): Promise<void> => {
    const started = context.current.connection;
    if (!started) return;
    let next: 'copied' | 'failed' = 'copied';
    try {
      const base = await getDiagnostics();
      const { generation, ...link } = base.connection;
      const exported = { ...base, connection: link };
      const current = context.current;
      if (
        !mounted.current ||
        current.connection?.connectionGeneration !== started.connectionGeneration ||
        current.connection.connection !== started.connection ||
        generation !== started.connectionGeneration ||
        base.connection.state !== started.connection
      ) {
        throw new Error('Diagnostics session changed.');
      }
      const report = current.devMode
        ? {
            ...exported,
            internals: internalsForBundle(generation, base.connection.state === 'connected'),
          }
        : exported;
      await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
    } catch {
      next = 'failed';
    }
    if (!mounted.current) return;
    setState(next);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setState('idle'), 2000);
  };
  return { state, copy };
}
