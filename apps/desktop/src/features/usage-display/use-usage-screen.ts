import { useEffect, useState } from 'react';
import { hasCapability } from '@/lib/device-support';
import { getUsageScreen, type UsageScreenFrame } from '@/lib/ipc';
import type { ConnectionStatusDto } from '@/lib/ipc/types';

const ANIMATION_MS = 1000 / 30;
const STATE_MS = 65;

/** The live picture's pixels, kept outside React: what paints them is told, the page is not. */
export interface LivePicture {
  read: () => Uint8ClampedArray | null;
  /** Calls `painted` after every new picture, until the returned function is called. */
  subscribe: (painted: () => void) => () => void;
}

/** What the device says it shows. */
export interface LiveFrame {
  taps: number;
  face: number;
  layer: number;
  /** The picture, or `null` while none of what the device shows is here. */
  picture: LivePicture | null;
}

function pictureStore() {
  let held: { generation: number; pixels: Uint8ClampedArray; revision: number | undefined } | null =
    null;
  const painters = new Set<() => void>();
  const picture: LivePicture = {
    read: () => held?.pixels ?? null,
    subscribe: (painted) => {
      painters.add(painted);
      return () => void painters.delete(painted);
    },
  };
  return {
    picture,
    clear(): void {
      held = null;
    },
    /** Takes in one answer and says whether a picture of the screen is here. */
    take(generation: number, frame: UsageScreenFrame, drawn: boolean): boolean {
      const before = held?.generation === generation ? held : null;
      const same = !drawn || before?.revision === frame.revision;
      const pixels = frame.pixels ?? (same ? (before?.pixels ?? null) : null);
      held = pixels && { generation, pixels, revision: frame.revision };
      if (pixels !== (before?.pixels ?? null)) painters.forEach((painted) => painted());
      return pixels !== null;
    },
  };
}

export function useUsageScreen(
  connection: ConnectionStatusDto | null,
  includePixels: boolean,
): LiveFrame | null {
  const generation =
    connection?.host !== 'sleeping' && hasCapability(connection, 'usageScreenV1')
      ? connection?.connectionGeneration
      : undefined;
  const [sample, setSample] = useState<{ generation: number; frame: LiveFrame | null }>();
  const [store] = useState(pictureStore);
  useEffect(() => {
    if (generation === undefined) {
      store.clear();
      setSample(undefined);
      return;
    }
    let active = true;
    let reading = false;
    let timer: number;
    let drawnRevision: number | undefined;
    const motion = window.matchMedia?.('(prefers-reduced-motion: reduce)');
    async function read(): Promise<void> {
      if (!active || reading || document.hidden || generation === undefined) return;
      reading = true;
      const started = performance.now();
      const draw = includePixels;
      // With reduced motion the picture stands still, and comes again only when it changes.
      const still = motion?.matches ?? false;
      const frame = await (
        draw && still
          ? getUsageScreen(generation, true, drawnRevision, true)
          : draw && drawnRevision !== undefined
            ? getUsageScreen(generation, true, drawnRevision)
            : getUsageScreen(generation, draw)
      ).catch(() => null);
      reading = false;
      if (!active || document.hidden) return;
      // A picture asked for under the other motion setting is not the one to show.
      if (still !== (motion?.matches ?? false)) return void read();
      if (frame?.pixels) drawnRevision = frame.revision;
      // A new revision without pixels drops the picture, so the next read asks for it whole.
      else if (frame?.revision !== drawnRevision) drawnRevision = undefined;
      if (!frame) store.clear();
      const next = frame && {
        taps: frame.taps,
        face: frame.face,
        layer: frame.layer,
        picture: store.take(generation, frame, draw) ? store.picture : null,
      };
      setSample((previous) => {
        const old = previous?.generation === generation ? previous.frame : undefined;
        const unchanged =
          old === next ||
          (old &&
            next &&
            old.taps === next.taps &&
            old.face === next.face &&
            old.layer === next.layer &&
            old.picture === next.picture);
        return previous && unchanged ? previous : { generation, frame: next };
      });
      const interval = draw && frame?.animated && frame.pixels ? ANIMATION_MS : STATE_MS;
      timer = window.setTimeout(
        () => void read(),
        Math.max(0, interval - (performance.now() - started)),
      );
    }
    const wake = (): void => {
      window.clearTimeout(timer);
      void read();
    };
    const turned = (): void => {
      drawnRevision = undefined;
      wake();
    };
    void read();
    document.addEventListener('visibilitychange', wake);
    motion?.addEventListener?.('change', turned);
    return () => {
      active = false;
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', wake);
      motion?.removeEventListener?.('change', turned);
    };
  }, [generation, includePixels, store]);
  return generation !== undefined && sample?.generation === generation ? sample.frame : null;
}
