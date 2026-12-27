import { DEFAULT_SHOT, type Shot } from '@/components/live-device/shot';
import { isKey, partOf, type GestureId } from '@/components/live-device/parts';

/** Where the figure is seen from: a little closer to what is being changed, further for a message. */
export function deskShot(
  chosen: GestureId | 'screen' | null,
  { message, small }: { message: boolean; small: boolean },
): Shot {
  if (small) return { ...DEFAULT_SHOT, above: 62, distance: 600, up: 0 };
  if (message) return { ...DEFAULT_SHOT, distance: 850, up: 0.035 };
  const part = partOf(chosen);
  if (!part) return DEFAULT_SHOT;
  const side = part === 'button1' ? -6 : part === 'button3' ? 6 : part === 'screen' ? 3 : 0;
  const depth = isKey(part) ? 4.2 : part === 'screen' ? -3 : 0;
  return {
    ...DEFAULT_SHOT,
    around: -side / 2,
    distance: 700,
    x: side,
    z: DEFAULT_SHOT.z + depth,
  };
}
