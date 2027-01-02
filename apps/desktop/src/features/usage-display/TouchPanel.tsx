import { useEffect, useState, type ReactElement } from 'react';
import { Panel } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import { getComputerLockSupport, listActionCatalog } from '@/lib/ipc';
import type { ActionCatalogEntryDto } from '@/lib/ipc/types';
import type { UsageDisplaySettings } from './settings';
import { SettingsError } from './SettingsError';

const t = strings.usageTouch;
type LockSupport = Awaited<ReturnType<typeof getComputerLockSupport>>;

export function TouchPanel({
  preferences,
  onClose,
}: {
  preferences: UsageDisplaySettings;
  onClose: () => void;
}): ReactElement {
  const { settings, change } = preferences;
  const [lock, setLock] = useState<LockSupport | 'failed' | null>(null);
  const [mic, setMic] = useState<ActionCatalogEntryDto | 'failed' | null>(null);
  useEffect(() => {
    let active = true;
    void getComputerLockSupport().then(
      (value) => {
        if (active) setLock(value);
      },
      () => {
        if (active) setLock('failed');
      },
    );
    void listActionCatalog().then(
      (entries) => {
        if (active) setMic(entries.find(({ id }) => id === 'micMute') ?? 'failed');
      },
      () => {
        if (active) setMic('failed');
      },
    );
    return () => {
      active = false;
    };
  }, []);
  const micDetail =
    mic === 'failed'
      ? t.checkFailed
      : mic === null
        ? t.checking
        : mic.availability === 'available'
          ? t.microphoneDetail
          : (mic.reason ?? t.microphoneUnavailable);
  const lockDetail = {
    available: t.lockDetail,
    unavailable: t.lockUnavailable,
    unsupported: t.lockUnsupported,
    failed: t.checkFailed,
  };
  const choices = [
    { value: 'quiet', label: t.quiet, detail: t.quietDetail, available: true },
    {
      value: 'microphone',
      label: t.microphone,
      detail: micDetail,
      available: !!mic && mic !== 'failed' && mic.availability === 'available',
    },
    {
      value: 'lock',
      label: t.lock,
      detail: lock ? lockDetail[lock] : t.checking,
      available: lock === 'available',
    },
  ] as const;
  return (
    <Panel title={strings.navigation.touch} sub={t.description} onClose={onClose}>
      <dl className="gestures">
        <div>
          <dt>{t.tap}</dt>
          <dd>{t.tapDetail}</dd>
        </div>
        <div>
          <dt>{t.doubleTap}</dt>
          <dd>
            <dl>
              {Object.entries(t.doubleTapDetail).map(([display, detail]) => (
                <div key={display}>
                  <dt>{strings.usageDisplay.display[display as keyof typeof t.doubleTapDetail]}</dt>
                  <dd>{detail}</dd>
                </div>
              ))}
            </dl>
          </dd>
        </div>
        <div>
          <dt>{t.tripleTap}</dt>
          <dd>{t.tripleTapDetail}</dd>
        </div>
      </dl>
      <SettingsError preferences={preferences} />
      <fieldset className="holds">
        <legend>{t.hold}</legend>
        <p className="small">{t.holdDetail}</p>
        {choices.map(({ value, label, detail, available }) => (
          <div key={value}>
            <input
              id={`hold-${value}`}
              type="radio"
              name="hold"
              aria-describedby={`hold-detail-${value}`}
              checked={settings?.hold === value}
              disabled={!settings || !available}
              onChange={() => change((previous) => ({ ...previous, hold: value }))}
            />
            <div>
              <label htmlFor={`hold-${value}`}>{label}</label>
              <p id={`hold-detail-${value}`} className="small">
                {detail}
              </p>
            </div>
          </div>
        ))}
      </fieldset>
    </Panel>
  );
}
