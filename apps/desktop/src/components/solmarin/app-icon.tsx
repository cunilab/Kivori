import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { getAppIcon } from '@/lib/ipc';
import { friendlyAppName } from '@/features/controls/app-names';

/** The app's icon, or a neutral letter while there is none (or when this OS gives none). */
export function AppIcon({ id }: { id: string }): ReactElement {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void getAppIcon(id).then((found) => active && setUrl(found));
    return () => {
      active = false;
    };
  }, [id]);
  return url ? (
    <img src={url} alt="" data-testid={`app-icon-${id}`} className="size-5 shrink-0 rounded" />
  ) : (
    <span
      aria-hidden="true"
      data-testid={`app-avatar-${id}`}
      className="flex size-5 shrink-0 items-center justify-center rounded bg-muted text-[11px] font-semibold uppercase text-muted-foreground"
    >
      {[...friendlyAppName(id)][0] ?? '?'}
    </span>
  );
}
