import { useEffect, useRef, type ReactElement } from 'react';
import { blitRgba } from '@/lib/canvas/blit';
import { hasCapability } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { PREVIEW_DIM, type ConnectionStatusDto } from '@/lib/ipc/types';
import { useUsageScreen, type LivePicture } from './use-usage-screen';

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

export interface DeviceScreen {
  /** The picture the connected device shows, drawn by the renderer it runs. */
  picture: LivePicture | null;
  /** The device says what it shows, also while no picture of it is asked for. */
  reporting: boolean;
  name: string | null;
  /** Why there is no live frame, or `null` when there is one or nothing is to be said. */
  problem: string | null;
}

export function useDeviceScreen(connection: ConnectionStatusDto | null, draw = true): DeviceScreen {
  const frame = useUsageScreen(connection, draw);
  const picture = frame?.picture ?? null;
  const reporting = frame !== null;
  const name = frame
    ? (layerNames[frame.layer] ?? faceNames[frame.face] ?? strings.unknownValue)
    : null;
  const problem =
    picture || (reporting && !draw) || !connection
      ? null
      : connection.connection === 'connected'
        ? hasCapability(connection, 'usageScreenV1')
          ? t.missingFrame
          : t.oldFirmware
        : t.offline;
  return { picture, reporting, name, problem };
}

/** The live picture, sized to whatever holds it. It paints itself: nothing above is rendered. */
export function FrameCanvas({
  picture,
  name,
}: {
  picture: LivePicture;
  name: string | null;
}): ReactElement {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const context = canvas.current?.getContext('2d');
    if (!context) return;
    const paint = (): void => {
      const pixels = picture.read();
      if (pixels) blitRgba(context, pixels, PREVIEW_DIM);
    };
    paint();
    return picture.subscribe(paint);
  }, [picture]);
  return (
    <canvas
      ref={canvas}
      width={PREVIEW_DIM}
      height={PREVIEW_DIM}
      role="img"
      aria-label={format(t.frameLabel, { state: name ?? strings.unknownValue })}
      className="device-frame"
    />
  );
}
