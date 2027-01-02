import { useEffect, useImperativeHandle, useRef, useState } from 'react';
import type { ReactElement, ReactNode, Ref } from 'react';
import type { PuckEngine, PuckEvents, PuckState } from '@/components/live-device/puck-engine';

export interface LiveBobberHandle {
  /** One hop, for something that wants to be seen. */
  hop: () => void;
}

/** The screen's own size on the page, before it is laid on the figure. */
const SCREEN = 360;

/**
 * Bobber in 3D with its screen live on top. Where the web view cannot draw it (no WebGL) the screen
 * stands in a flat round body. `children` are the words around it.
 */
export function LiveBobber({
  ref,
  label,
  state,
  events,
  screen,
  children,
}: {
  ref?: Ref<LiveBobberHandle>;
  label: string;
  state: PuckState;
  events: PuckEvents;
  screen: ReactNode;
  children?: ReactNode;
}): ReactElement {
  const host = useRef<HTMLDivElement>(null);
  const glass = useRef<HTMLDivElement>(null);
  const engine = useRef<PuckEngine | null>(null);
  const [flat, setFlat] = useState(false);
  // The engine lives as long as the figure: it reads the newest props through these.
  const latest = useRef({ state, events });
  latest.current = { state, events };

  useEffect(() => {
    const box = host.current;
    const pane = glass.current;
    if (!box || !pane) return;
    const canvas = document.createElement('canvas');
    canvas.className = 'live-device__canvas';
    canvas.tabIndex = 0;
    canvas.setAttribute('role', 'application');
    if (!canvas.getContext('webgl2')) {
      setFlat(true);
      return;
    }
    box.prepend(canvas);
    let alive = true;
    const fit = new ResizeObserver(() =>
      engine.current?.resize(canvas.clientWidth, canvas.clientHeight),
    );
    void import('@/components/live-device/puck-engine')
      .then(({ PuckEngine: Engine }) => {
        if (!alive) return;
        const made = new Engine(canvas, pane, SCREEN, latest.current.state, {
          onFlip: (by) => latest.current.events.onFlip(by),
          onAway: () => latest.current.events.onAway(),
          onLayout: (layout) => latest.current.events.onLayout(layout),
        });
        engine.current = made;
        made.resize(canvas.clientWidth, canvas.clientHeight);
        fit.observe(canvas);
      })
      .catch((error: unknown) => {
        console.warn('The 3D figure is not available here.', error);
        if (!alive) return;
        canvas.remove();
        setFlat(true);
      });
    return () => {
      alive = false;
      fit.disconnect();
      engine.current?.dispose();
      engine.current = null;
      canvas.remove();
    };
  }, []);

  useEffect(() => engine.current?.update(state), [state]);
  useEffect(() => {
    host.current?.querySelector('canvas')?.setAttribute('aria-label', label);
  }, [label, flat]);
  useImperativeHandle(ref, () => ({ hop: () => engine.current?.hop() }), []);

  return (
    <div ref={host} className="live-device live-bobber" data-flat={flat || undefined}>
      <div ref={glass} className="bobber-glass">
        {screen}
      </div>
      {children}
    </div>
  );
}
