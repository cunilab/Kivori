import { useEffect, useRef, type ReactElement } from 'react';
import { ArrowRight, Monitor, Unplug } from 'lucide-react';
import { Button } from '@kivori/ui/components/button';
import { Page } from '@/components/kivori/page';
import { blitRgba } from '@/lib/canvas/blit';
import { hasCapability } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { simulateUsageTap } from '@/lib/ipc';
import { PREVIEW_DIM, type ConnectionStatusDto } from '@/lib/ipc/types';
import { usageSimulationEnabled } from '@/lib/usage-simulation';
import { useUsageScreen } from './use-usage-screen';

const t = strings.usageHome;
const displays = strings.usageDisplay;
const faceNames = [
  displays.usageFace.livingSeaB,
  displays.usageFace.livingSeaA,
  displays.usageFace.rings,
  displays.usageFace.fuelDial,
  displays.usageFace.allAccounts,
  displays.usageFace.willItLast,
  displays.clockFace.digital,
  displays.clockFace.hands,
  displays.clockFace.clockWithUsage,
  displays.display.agents,
  displays.display.focus,
  displays.display.music,
  displays.display.load,
];
const layerNames = [null, strings.usageTouch.quiet, t.notice, t.alert, displays.welcome];
type Action = keyof typeof t.actions;

export function UsageHome({
  productName,
  connection,
  actions,
  onNavigate,
}: {
  productName: string;
  connection: ConnectionStatusDto | null;
  actions: readonly Action[];
  onNavigate: (page: Action) => void;
}): ReactElement {
  const live = connection?.connection === 'connected';
  const frame = useUsageScreen(connection, true);
  const pixels = frame?.pixels;
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!pixels) return;
    const context = canvas.current?.getContext('2d');
    if (context) blitRgba(context, pixels, PREVIEW_DIM);
  }, [pixels]);
  const screenName = frame
    ? (layerNames[frame.layer] ?? faceNames[frame.face] ?? strings.unknownValue)
    : null;
  const status = live
    ? hasCapability(connection, 'usageScreenV1')
      ? t.missingFrame
      : t.oldFirmware
    : t.offline;
  const title = format(live ? t.connected : t.unplugged, { product: productName });
  return (
    <Page title={title} description={pixels ? '' : status}>
      <figure className="mx-auto flex max-w-full flex-col items-center gap-2">
        <div className="grid aspect-square w-52 max-w-full place-items-center rounded-full border bg-muted p-2 shadow-sm">
          {pixels ? (
            <canvas
              ref={canvas}
              width={PREVIEW_DIM}
              height={PREVIEW_DIM}
              role="img"
              aria-label={format(t.frameLabel, { state: screenName ?? strings.unknownValue })}
              className="aspect-square w-full rounded-full"
            />
          ) : live ? (
            <Monitor className="size-9 text-muted-foreground" aria-hidden="true" />
          ) : (
            <Unplug className="size-9 text-muted-foreground" aria-hidden="true" />
          )}
        </div>
        {screenName && (
          <figcaption className="text-sm text-muted-foreground">{screenName}</figcaption>
        )}
        {usageSimulationEnabled() && (
          <Button size="sm" variant="outline" onClick={() => void simulateUsageTap()}>
            {strings.developer.simulatedTap}
          </Button>
        )}
      </figure>
      <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
        {actions.map((action) => (
          <Button
            key={action}
            variant="outline"
            className="h-auto min-w-0 justify-between p-3 text-left whitespace-normal"
            onClick={() => onNavigate(action)}
          >
            <span className="min-w-0">
              <span className="block">{strings.navigation[action]}</span>
              <span className="block font-normal text-muted-foreground">{t.actions[action]}</span>
            </span>
            <ArrowRight aria-hidden="true" />
          </Button>
        ))}
      </div>
    </Page>
  );
}
