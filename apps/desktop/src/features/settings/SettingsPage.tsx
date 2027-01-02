import { useState } from 'react';
import type { ReactElement } from 'react';
import { Act, Choices, Line } from '@/components/solmarin/parts';
import { resetConfig } from '@/lib/ipc';
import type { AppInfoDto, ConnectionStatusDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { setTheme, useTheme, type ThemeChoice } from '@/lib/theme';
import { errorText } from '@/lib/utils';
import { setBobberPage, useBobberPage } from '../ai/bobber-page';
import { DeveloperTools } from '../developer/DeveloperTools';
import { useReport } from '../device/use-report';
import { AccessibilityStatus } from '../permissions/AccessibilityStatus';
import { KeyboardShortcutsStatus } from '../permissions/KeyboardShortcutsStatus';
import { AppUpdates } from '../updates/AppUpdates';
import { StartupSetting } from './StartupSetting';

const t = strings.settings;

const THEMES: readonly (readonly [ThemeChoice, string])[] = [
  ['light', strings.theme.light],
  ['dark', strings.theme.dark],
  ['system', strings.theme.system],
];

/** Puts every setting back. It asks once, in place, and says when it did not work. */
function ResetEverything(): ReactElement {
  const [state, setState] = useState<'rest' | 'asking' | 'busy' | 'done'>('rest');
  const [error, setError] = useState<string | null>(null);
  const r = t.reset;
  if (state === 'asking' || state === 'busy') {
    return (
      <Line title={r.ask} hint={r.askBody}>
        <div className="acts" role="group" aria-label={r.ask}>
          <Act
            danger
            disabled={state === 'busy'}
            onClick={() => {
              setState('busy');
              setError(null);
              resetConfig().then(
                () => setState('done'),
                (reason: unknown) => {
                  setState('rest');
                  setError(errorText(reason) || r.failed);
                },
              );
            }}
          >
            {r.confirm}
          </Act>
          <Act autoFocus disabled={state === 'busy'} onClick={() => setState('rest')}>
            {r.keep}
          </Act>
        </div>
      </Line>
    );
  }
  return (
    <>
      <Line title={r.title} hint={state === 'done' ? <span role="status">{r.done}</span> : r.body}>
        <Act aria-label={r.title} onClick={() => setState('asking')}>
          {r.action}
        </Act>
      </Line>
      {error ? (
        <p role="alert" className="small bad">
          {error}
        </p>
      ) : null}
    </>
  );
}

/** The display for AI usage: its page is opened from here, and can be put away again. */
function BobberSetting({ onOpen }: { onOpen: () => void }): ReactElement {
  const shown = useBobberPage();
  const b = t.bobber;
  return (
    <section aria-labelledby="settings-bobber">
      <h2 id="settings-bobber">{strings.navigation.bobber}</h2>
      <Line title={b.title} hint={shown ? b.shown : b.body}>
        <div className="acts">
          {shown ? (
            <Act aria-label={b.hideLabel} onClick={() => setBobberPage(false)}>
              {b.hide}
            </Act>
          ) : null}
          <Act aria-label={b.openLabel} onClick={onOpen}>
            {b.open}
          </Act>
        </div>
      </Line>
    </section>
  );
}

/** Settings: what belongs to this computer and not to a control: one page, no tabs. */
export function SettingsPage({
  connection,
  appInfo,
  onOpenBobber,
  onRunSetupAgain,
}: {
  connection: ConnectionStatusDto | null;
  appInfo: AppInfoDto | null;
  onOpenBobber: () => void;
  onRunSetupAgain: () => void;
}): ReactElement {
  const { theme } = useTheme();
  const report = useReport(connection);
  const again = strings.onboarding.runAgain;
  return (
    <main className="sheet" data-page="settings">
      <div>
        <h1 className="big-title" tabIndex={-1} data-page-title>
          {t.title}
        </h1>
        <section aria-labelledby="settings-computer">
          <h2 id="settings-computer">{t.computer}</h2>
          <Line title={t.look}>
            <Choices label={t.look} options={THEMES} value={theme} onChange={setTheme} />
          </Line>
          <StartupSetting />
          <AccessibilityStatus />
          <KeyboardShortcutsStatus />
        </section>
        <section aria-labelledby="settings-updates">
          <h2 id="settings-updates">{t.updates}</h2>
          <AppUpdates />
        </section>
        <BobberSetting onOpen={onOpenBobber} />
        <section aria-labelledby="settings-help">
          <h2 id="settings-help">{t.help}</h2>
          <Line
            title={t.report.title}
            hint={
              <span role="status">
                {report.state === 'failed' ? t.report.failed : t.report.body}
              </span>
            }
          >
            <Act
              aria-label={report.state === 'copied' ? undefined : t.report.title}
              disabled={!connection}
              onClick={() => void report.copy()}
            >
              {report.state === 'copied' ? t.report.copied : t.report.action}
            </Act>
          </Line>
          <Line title={again.title} hint={again.body}>
            <Act aria-label={again.title} onClick={onRunSetupAgain}>
              {again.action}
            </Act>
          </Line>
          <ResetEverything />
        </section>
        <DeveloperTools connection={connection} appInfo={appInfo} />
      </div>
    </main>
  );
}
