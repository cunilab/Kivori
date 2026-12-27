import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { toast } from 'sonner';
import { Choices, Field, Line, Toggle } from '@/components/kivori/parts';
import { setBuddySettings, setDisplaySettings } from '@/lib/ipc';
import { DISPLAY_MODES, INTENSITIES, INTENSITY_PERSONALITY } from '@/lib/ipc/types';
import type {
  ConfigDto,
  ConnectionStatusDto,
  DisplayMode,
  Intensity,
  StartupSettingsDto,
} from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { hasCapability } from '@/lib/device-support';
import { GnomeFocusHelp } from '../../permissions/GnomeFocusHelp';
import { StepFrame } from './frame';

const t = strings.onboarding.customize;

/**
 * The screen at start and the buddy's temper, saved as they are chosen and seen on the figure at
 * once. Launch at login is only a choice here: it is applied when the person finishes setup.
 */
export function Customize({
  connection,
  config,
  startup,
  launchAtLogin,
  onLaunchAtLogin,
}: {
  connection: ConnectionStatusDto | null;
  config: ConfigDto | null;
  startup: StartupSettingsDto | null;
  launchAtLogin: boolean;
  onLaunchAtLogin: (enabled: boolean) => void;
}): ReactElement {
  const [view, setView] = useState<ConfigDto['display'] | null>(null);
  const [intensity, setIntensity] = useState<Intensity | null>(null);

  // The saved config arrived: it is the truth again.
  const revision = config?.revision;
  useEffect(() => {
    setView(null);
    setIntensity(null);
  }, [revision]);

  const display = view ?? config?.display ?? null;
  const buddy = config?.buddy ?? null;
  const shownIntensity = intensity ?? buddy?.intensity ?? null;

  const chooseView = (next: DisplayMode): void => {
    if (!display || next === display.defaultView) return;
    // The double-press view must differ from the default, so picking it swaps the two.
    const settings = {
      ...display,
      defaultView: next,
      secondaryView: display.secondaryView === next ? display.defaultView : display.secondaryView,
    };
    setView(settings);
    void setDisplaySettings(settings.defaultView, settings.secondaryView).catch(() => {
      setView(null);
      toast.error(t.saveFailed);
    });
  };
  const chooseIntensity = (next: Intensity): void => {
    if (!buddy || next === shownIntensity) return;
    setIntensity(next);
    void setBuddySettings(buddy.reactions, next).catch(() => {
      setIntensity(null);
      toast.error(t.saveFailed);
    });
  };
  return (
    <StepFrame title={t.title} body={t.body}>
      <Field
        id="onboarding-view"
        label={t.viewHeading}
        hint={hasCapability(connection, 'deskStatusV1') ? undefined : strings.savedOnly}
      >
        <select
          id="onboarding-view"
          value={display?.defaultView ?? ''}
          disabled={!display}
          onChange={(event) => chooseView(event.target.value as DisplayMode)}
        >
          {DISPLAY_MODES.map((mode) => (
            <option key={mode} value={mode}>
              {strings.display.modes[mode].name}
            </option>
          ))}
        </select>
      </Field>
      <div className="field">
        <span>{t.intensityHeading}</span>
        <Choices
          label={t.intensityHeading}
          options={INTENSITIES.map(
            (level) => [level, t.personalities[INTENSITY_PERSONALITY[level]]] as const,
          )}
          value={shownIntensity}
          disabled={!buddy}
          onChange={chooseIntensity}
        />
        <small>{shownIntensity ? t.personalityBody[shownIntensity] : null}</small>
      </div>
      <Line title={t.autoHeading} hint={t.autoBody} />
      <Line
        id="onboarding-launch"
        title={t.launchLabel[startup?.platform ?? 'other']}
        hint={`${t.launchBody} ${t.launchNote}`}
      >
        <Toggle
          id="onboarding-launch"
          aria-describedby="onboarding-launch-hint"
          checked={launchAtLogin}
          onChange={onLaunchAtLogin}
        />
      </Line>
      <GnomeFocusHelp />
    </StepFrame>
  );
}
