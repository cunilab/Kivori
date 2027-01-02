import type { GestureId } from '@/components/live-device/parts';

/** What the panel beside the desk is about. One at a time, and `null` for none. */
export type DeskPanel =
  | { kind: 'control'; gesture: GestureId }
  | {
      kind:
        'screen' | 'device' | 'updates' | 'computer' | 'profile' | 'add' | 'addTo' | 'permission';
    };

/** The panels every product's page has; the others are about the knob and its profiles. */
export const isShared = ({ kind }: DeskPanel): boolean =>
  kind === 'device' || kind === 'updates' || kind === 'permission';

/** What the figure marks as chosen while this panel is open. */
export function chosenOf(panel: DeskPanel | null): GestureId | 'screen' | null {
  if (panel?.kind === 'control') return panel.gesture;
  return panel?.kind === 'screen' ? 'screen' : null;
}
