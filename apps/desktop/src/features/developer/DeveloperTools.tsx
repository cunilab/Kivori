import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { Choices, Line, Toggle } from '@/components/solmarin/parts';
import { setDevMode, useDevMode } from '@/lib/dev-mode';
import { setUsageSimulation, usageSimulationEnabled } from '@/lib/usage-simulation';
import type { AppInfoDto, ConnectionStatusDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { ActivityPage } from '../activity/ActivityPage';
import { DeviceInternals } from '../device/DeviceInternals';
import { Diagnostics } from '../device/Diagnostics';
import { DeviceStudio } from '../device-studio/DeviceStudio';
import { ReactionControls } from './ReactionControls';

type Tool = 'activity' | 'link' | 'internals' | 'reactions' | 'studio';
const t = strings.developer;

/** The developer switch and, while it is on, the technical tools under it. Lives on Settings. */
export function DeveloperTools({
  connection,
  appInfo,
}: {
  connection: ConnectionStatusDto | null;
  appInfo: AppInfoDto | null;
}): ReactElement {
  const devMode = useDevMode();
  const simulating = usageSimulationEnabled();
  // Keep the static build gate here: a runtime prop alone would retain Studio in production bundles.
  const showStudio = import.meta.env.DEV && appInfo?.deviceStudioEnabled === true;
  const [tool, setTool] = useState<Tool>('activity');
  const current = tool === 'studio' && !showStudio ? 'activity' : tool;
  useEffect(() => {
    if (current !== tool) setTool(current);
  }, [current, tool]);
  // Turning developer mode off resets the tools, so it always reopens on the first one.
  useEffect(() => {
    if (!devMode) setTool('activity');
  }, [devMode]);
  return (
    <section aria-label={t.title}>
      <Line id="developer-mode" title={t.title} hint={t.toggleHint}>
        <Toggle
          id="developer-mode"
          aria-describedby="developer-mode-hint"
          checked={devMode}
          onChange={setDevMode}
        />
      </Line>
      {import.meta.env.DEV && (devMode || simulating) && (
        <Line id="usage-simulation" title={t.usageSimulation} hint={t.usageSimulationHint}>
          <Toggle
            id="usage-simulation"
            aria-describedby="usage-simulation-hint"
            checked={simulating}
            onChange={setUsageSimulation}
          />
        </Line>
      )}
      {devMode ? (
        <div className="tool">
          <Choices<Tool>
            label={t.tools}
            options={[
              ['activity', strings.navigation.activity],
              ['link', t.link],
              ['internals', t.internals],
              ['reactions', strings.companion.actions],
              ...(showStudio ? ([['studio', strings.navigation.studio]] as const) : []),
            ]}
            value={current}
            onChange={setTool}
          />
          {current === 'activity' ? (
            <ActivityPage />
          ) : current === 'link' ? (
            <Diagnostics connection={connection} appInfo={appInfo} />
          ) : current === 'internals' ? (
            <DeviceInternals connection={connection} />
          ) : current === 'reactions' ? (
            <ReactionControls connection={connection} />
          ) : showStudio ? (
            <DeviceStudio connection={connection} />
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
