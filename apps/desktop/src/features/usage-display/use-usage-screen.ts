import { useEffect, useState } from 'react';
import { hasCapability } from '@/lib/device-support';
import { getUsageScreen, type UsageScreenFrame } from '@/lib/ipc';
import type { ConnectionStatusDto } from '@/lib/ipc/types';

export function useUsageScreen(
  connection: ConnectionStatusDto | null,
  includePixels: boolean,
): UsageScreenFrame | null {
  const generation =
    connection?.host !== 'sleeping' && hasCapability(connection, 'usageScreenV1')
      ? connection?.connectionGeneration
      : undefined;
  const [sample, setSample] = useState<{ generation: number; frame: UsageScreenFrame | null }>();
  useEffect(() => {
    if (generation === undefined) {
      setSample(undefined);
      return;
    }
    let active = true;
    let timer: number;
    async function read(): Promise<void> {
      if (generation === undefined) return;
      const frame = await getUsageScreen(generation, includePixels).catch(() => null);
      if (!active) return;
      setSample({ generation, frame });
      timer = window.setTimeout(() => void read(), 500);
    }
    void read();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [generation, includePixels]);
  return generation !== undefined && sample?.generation === generation ? sample.frame : null;
}
