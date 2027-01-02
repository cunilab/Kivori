import { useEffect, useState } from 'react';
import { getStartupSettings, listActionCatalog } from '@/lib/ipc';
import type { ActionCatalogEntryDto, StartupPlatform } from '@/lib/ipc/types';

/** Which system this is, for the words and keys that differ; `null` until it is known. */
export function usePlatform(): StartupPlatform | null {
  const [platform, setPlatform] = useState<StartupPlatform | null>(null);
  useEffect(() => {
    let active = true;
    getStartupSettings()
      .then((settings) => active && setPlatform(settings.platform))
      .catch(() => active && setPlatform('other'));
    return () => {
      active = false;
    };
  }, []);
  return platform;
}

/** Every action this computer offers, and which of them it cannot do. */
export function useActionCatalog(): ActionCatalogEntryDto[] | null {
  const [catalog, setCatalog] = useState<ActionCatalogEntryDto[] | null>(null);
  useEffect(() => {
    let active = true;
    listActionCatalog()
      .then((entries) => active && setCatalog(entries))
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  return catalog;
}
