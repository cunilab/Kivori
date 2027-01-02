import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { Line, Toggle } from '@/components/solmarin/parts';
import { getStartupSettings, onStartupChanged, setLaunchAtLogin } from '@/lib/ipc';
import type { StartupSettingsDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';

const t = strings.device.startup;

/** The "Start with Windows/macOS" switch. The OS entry is the source of truth, so it is read back. */
export function StartupSetting(): ReactElement | null {
  const [settings, setSettings] = useState<StartupSettingsDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    getStartupSettings()
      .then((value) => {
        if (active) setSettings(value);
      })
      .catch(() => {
        if (active) setError(t.failed);
      });
    // The tray switch changes the same OS entry while this page is open.
    const unlisten = onStartupChanged((value) => {
      if (active) setSettings(value);
    }).catch(() => () => {});
    return () => {
      active = false;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const change = (enabled: boolean): void => {
    setBusy(true);
    setError(null);
    setLaunchAtLogin(enabled)
      .then(setSettings)
      .catch(() => setError(t.failed))
      .finally(() => setBusy(false));
  };

  if (!settings && !error) return null;
  return (
    <>
      {settings ? (
        <Line id="launch-at-login" title={t.label[settings.platform]} hint={t.hint}>
          <Toggle
            id="launch-at-login"
            aria-describedby="launch-at-login-hint"
            checked={settings.launchAtLogin}
            disabled={busy}
            onChange={change}
          />
        </Line>
      ) : null}
      {error ? (
        <p role="alert" className="small bad">
          {error}
        </p>
      ) : null}
    </>
  );
}
