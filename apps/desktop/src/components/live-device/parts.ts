import type { DeviceControl } from '@/components/solmarin/device-visual';

/** The three buttons, left to right. */
export const KEYS = ['button1', 'button2', 'button3'] as const;
export type KeyId = (typeof KEYS)[number];

/** Everything on the figure a pointer can be on. */
export type PartId = DeviceControl | 'screen';

/** What the panel beside the figure can be about: one gesture of one control, or the screen. */
export type GestureId =
  'rotate' | 'heldRotate' | 'press' | 'doublePress' | 'hold' | KeyId | `${KeyId}Hold`;

export function isKey(part: PartId | null | undefined): part is KeyId {
  return !!part && (KEYS as readonly string[]).includes(part);
}

/** The control a gesture is made on. */
export function partOf(gesture: GestureId | 'screen' | null): PartId | null {
  if (gesture === null) return null;
  if (gesture === 'screen') return 'screen';
  const key = KEYS.find((id) => gesture === id || gesture === `${id}Hold`);
  return key ?? 'knob';
}
