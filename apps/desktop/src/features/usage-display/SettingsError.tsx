import type { ReactElement } from 'react';
import { Button } from '@kivori/ui/components/button';
import { strings } from '@/lib/i18n/strings';
import type { UsageDisplaySettings } from './settings';

export function SettingsError({
  preferences: { settings, error, retrying, retryLoad },
}: {
  preferences: UsageDisplaySettings;
}): ReactElement | null {
  if (!error) return null;
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-destructive p-3 text-sm">
      <p role="alert" className="min-w-0 break-words">
        {error}
      </p>
      {!settings && (
        <Button variant="outline" size="sm" disabled={retrying} onClick={retryLoad}>
          {strings.usageDisplay.retryLoad}
        </Button>
      )}
    </div>
  );
}
