import { useState } from 'react';
import type { ReactElement } from 'react';
import { Act, Bar, Line, TextAct, Toggle } from '@/components/solmarin/parts';
import { useUpdateStatus } from '@/hooks/use-solmarin';
import { checkForUpdates, installUpdate, setAutoUpdateCheck, skipUpdateVersion } from '@/lib/ipc';
import type { UpdateStatusDto } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';

const t = strings.updates;
const u = strings.desk.updates;

function when(iso: string | null, time = true): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime())
    ? null
    : date.toLocaleString([], { dateStyle: 'medium', ...(time ? { timeStyle: 'short' } : {}) });
}

/** Release notes are written as Markdown; the headings and bullets read better without its marks. */
function plainNotes(notes: string): string {
  return notes
    .replace(/^#+\s*/gm, '')
    .replace(/^\s*[*-]\s+/gm, '• ')
    .replace(/\n{2,}/g, '\n')
    .trim();
}

/** Where the app stands, in one line. */
function standing(status: UpdateStatusDto): string | null {
  const version = status.update?.version ?? '';
  const checked = when(status.lastChecked);
  switch (status.state) {
    case 'disabled':
      return t.disabled[status.reason ?? 'devBuild'];
    case 'unsupported':
      return t.unsupported;
    case 'checking':
      return t.checking;
    case 'available':
      return format(u.ready, { version });
    case 'downloading':
      return format(u.downloading, { version });
    case 'readyToRestart':
      return t.dialog.restarting;
    case 'failed':
      return format(u.failed, { version });
    default:
      return checked ? format(u.upToDate, { when: checked }) : u.notChecked;
  }
}

/**
 * The app's own updates (ADR-0015): where it stands, what a new version brings, and installing it.
 * Nothing installs unasked, and a check that finds no network says nothing.
 */
export function AppUpdates(): ReactElement | null {
  const status = useUpdateStatus();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!status) return null;

  const { state, update: release, progress } = status;
  const off = state === 'disabled' || state === 'unsupported';
  const offered = release !== null && (state === 'available' || state === 'failed');
  const run = (action: () => Promise<unknown>, failed: string): void => {
    setBusy(true);
    setError(null);
    action()
      .catch(() => setError(failed))
      .finally(() => setBusy(false));
  };
  const released = release ? when(release.date, false) : null;

  return (
    <div data-testid="app-updates">
      <Line
        title={
          <>
            {u.app} <span data-testid="app-version">{status.currentVersion}</span>
          </>
        }
        hint={<span role="status">{standing(status)}</span>}
      >
        {offered ? (
          <Act main disabled={busy} onClick={() => run(installUpdate, t.dialog.failed)}>
            {state === 'failed' ? u.retry : u.install}
          </Act>
        ) : release ? null : (
          <Act
            disabled={state !== 'idle'}
            // Nothing to say on failure: the result, or its absence, arrives as the status.
            onClick={() => void checkForUpdates().catch(() => {})}
          >
            {t.checkNow}
          </Act>
        )}
      </Line>
      {state === 'downloading' ? (
        <Bar
          label={t.dialog.downloading}
          share={progress?.total ? progress.downloaded / progress.total : null}
        />
      ) : null}
      {release ? (
        <section aria-label={t.dialog.notes}>
          <h3>
            {released
              ? format(u.whatsNewDated, { version: release.version, date: released })
              : format(u.whatsNew, { version: release.version })}
          </h3>
          {/* Plain text on purpose: release notes are never rendered as HTML. */}
          <p data-testid="release-notes" className="release-notes" tabIndex={0}>
            {plainNotes(release.notes) || t.dialog.noNotes}
          </p>
          {offered ? (
            <div className="field">
              <p className="small">{u.restartNote}</p>
              <TextAct disabled={busy} onClick={() => run(skipUpdateVersion, t.failedToChange)}>
                {u.skip}
              </TextAct>
            </div>
          ) : null}
        </section>
      ) : null}
      <Line id="auto-update-check" title={t.autoCheck} hint={t.autoCheckHint}>
        <Toggle
          id="auto-update-check"
          aria-describedby="auto-update-check-hint"
          checked={status.autoCheck}
          disabled={busy || off}
          onChange={(on) => run(() => setAutoUpdateCheck(on), t.failedToChange)}
        />
      </Line>
      {error ? (
        <p role="alert" className="bad">
          {error}
        </p>
      ) : null}
    </div>
  );
}
