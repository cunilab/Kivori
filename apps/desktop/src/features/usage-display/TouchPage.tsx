import { useEffect, useState, type ReactElement } from 'react';
import { Page } from '@/components/kivori/page';
import { strings } from '@/lib/i18n/strings';
import { getComputerLockSupport, listActionCatalog } from '@/lib/ipc';
import type { ActionCatalogEntryDto } from '@/lib/ipc/types';
import type { UsageDisplaySettings } from './settings';

const t = strings.usageTouch;
type LockSupport = Awaited<ReturnType<typeof getComputerLockSupport>>;

export function TouchPage({
  preferences: { settings, error, change },
}: {
  preferences: UsageDisplaySettings;
}): ReactElement {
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
    <Page title={strings.navigation.touch} description={t.description}>
      <dl className="grid gap-4 rounded-lg border p-3 text-sm">
        <div>
          <dt className="font-medium">{t.tap}</dt>
          <dd className="text-muted-foreground">{t.tapDetail}</dd>
        </div>
        <div>
          <dt className="font-medium">{t.doubleTap}</dt>
          <dd>
            <dl className="mt-1 grid gap-1">
              {Object.entries(t.doubleTapDetail).map(([display, detail]) => (
                <div key={display} className="grid gap-0.5 min-[540px]:grid-cols-[8rem_1fr]">
                  <dt>{strings.usageDisplay.display[display as keyof typeof t.doubleTapDetail]}</dt>
                  <dd className="text-muted-foreground">{detail}</dd>
                </div>
              ))}
            </dl>
          </dd>
        </div>
        <div>
          <dt className="font-medium">{t.tripleTap}</dt>
          <dd className="text-muted-foreground">{t.tripleTapDetail}</dd>
        </div>
      </dl>
      {error && (
        <p role="alert" className="rounded-lg border border-destructive p-3 text-sm">
          {error}
        </p>
      )}
      <fieldset className="grid gap-3 rounded-lg border p-3">
        <legend className="px-1 text-sm font-medium">{t.hold}</legend>
        <p className="text-sm text-muted-foreground">{t.holdDetail}</p>
        {choices.map(({ value, label, detail, available }) => (
          <div key={value} className="flex items-start gap-3 rounded-md border p-3">
            <input
              id={`hold-${value}`}
              type="radio"
              name="hold"
              aria-describedby={`hold-detail-${value}`}
              className="mt-1 size-4 shrink-0 accent-primary"
              checked={settings?.hold === value}
              disabled={!settings || !available}
              onChange={() => change((previous) => ({ ...previous, hold: value }))}
            />
            <div className="text-sm">
              <label htmlFor={`hold-${value}`} className="font-medium">
                {label}
              </label>
              <p id={`hold-detail-${value}`} className="text-muted-foreground">
                {detail}
              </p>
            </div>
          </div>
        ))}
      </fieldset>
    </Page>
  );
}
