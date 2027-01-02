import type { ReactElement } from 'react';
import { Act } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import type { UsageDisplaySettings } from './settings';

export function SettingsError({
  preferences: { settings, error, retrying, retryLoad },
}: {
  preferences: UsageDisplaySettings;
}): ReactElement | null {
  if (!error) return null;
  return (
    <div className="inset">
      <p role="alert" className="bad">
        {error}
      </p>
      {!settings && (
        <Act disabled={retrying} onClick={retryLoad}>
          {strings.usageDisplay.retryLoad}
        </Act>
      )}
    </div>
  );
}
