import { useEffect, useImperativeHandle, useRef, useState } from 'react';
import type { ReactElement, ReactNode, Ref } from 'react';
import { DeviceVisual, type DeviceControl } from '@/components/solmarin/device-visual';
import type { DisplayMode } from '@/lib/ipc/types';
import type { LiveEngine, LiveEvents, LiveLayout, LiveState } from './engine';
import { partOf, type GestureId, type PartId } from './parts';
import { drawScreen, type ResultMark, type ScreenFacts } from './screen-art';

/** What the page can ask the figure to do. Every call is safe where the figure is flat. */
export interface LiveDeviceHandle {
  /** Makes the gesture on the figure, then calls `done`. */
  perform: (gesture: GestureId, done: () => void) => void;
  stopPerforming: () => void;
  result: (mark: ResultMark) => void;
  tap: (gesture: GestureId | 'screen') => void;
  ripple: () => void;
  arrive: () => void;
  show: (view: DisplayMode) => void;
  glow: (part: PartId | null) => void;
  aim: (x: number, y: number, knobOnly: boolean) => PartId | null;
  clearAim: () => void;
}

/**
 * The device in 3D, to look at, turn and press. Where the web view cannot draw it (no WebGL), the
 * flat figure takes its place with the same controls as plain buttons. `children` are the words
 * around it; `onLayout` says where they belong, and is never called for the flat figure.
 */
export function LiveDevice({
  ref,
  label,
  state,
  events,
  availableControls,
  children,
}: {
  ref?: Ref<LiveDeviceHandle>;
  /** What a screen reader calls the figure, with the keys that work on it. */
  label: string;
  state: LiveState;
  events: LiveEvents;
  availableControls: DeviceControl[];
  children?: ReactNode;
}): ReactElement {
  const host = useRef<HTMLDivElement>(null);
  const engine = useRef<LiveEngine | null>(null);
  const [flat, setFlat] = useState(false);
  // The engine lives as long as the figure: it reads the newest props through these.
  const latest = useRef({ state, events });
  latest.current = { state, events };

  useEffect(() => {
    const box = host.current;
    if (!box) return;
    const canvas = document.createElement('canvas');
    canvas.className = 'live-device__canvas';
    canvas.tabIndex = 0;
    canvas.setAttribute('role', 'application');
    if (!canvas.getContext('webgl2')) {
      setFlat(true);
      return;
    }
    box.prepend(canvas);
    const forward: LiveEvents = {
      onChoose: (gesture) => latest.current.events.onChoose(gesture),
      onTurn: (detents) => latest.current.events.onTurn(detents),
      onKnobTurn: (detents) => latest.current.events.onKnobTurn?.(detents),
      onPickProfile: (index) => latest.current.events.onPickProfile(index),
      onHover: (part) => latest.current.events.onHover(part),
      onSay: (line) => latest.current.events.onSay(line),
      onAway: () => latest.current.events.onAway(),
      onLayout: (layout: LiveLayout) => latest.current.events.onLayout(layout),
    };
    let alive = true;
    const fit = new ResizeObserver(() =>
      engine.current?.resize(canvas.clientWidth, canvas.clientHeight),
    );
    // The 3D code is only read when there is something to draw it on.
    void Promise.all([import('./engine'), document.fonts?.load('700 20px Silkscreen')])
      .then(([{ createLiveEngine }]) => createLiveEngine(canvas, latest.current.state, forward))
      .then((made) => {
        if (!alive) return made.dispose();
        engine.current = made;
        made.resize(canvas.clientWidth, canvas.clientHeight);
        made.update(latest.current.state);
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

  useImperativeHandle(
    ref,
    () => ({
      perform: (gesture, done) => {
        if (engine.current) engine.current.perform(gesture, done);
        else done();
      },
      stopPerforming: () => engine.current?.stopPerforming(),
      result: (mark) => engine.current?.result(mark),
      tap: (gesture) => engine.current?.tap(gesture),
      ripple: () => engine.current?.ripple(),
      arrive: () => engine.current?.arrive(),
      show: (view) => engine.current?.show(view),
      glow: (part) => engine.current?.glow(part),
      aim: (x, y, knobOnly) => engine.current?.aim(x, y, knobOnly) ?? null,
      clearAim: () => engine.current?.clearAim(),
    }),
    [],
  );

  const chosen = partOf(state.chosen);
  return (
    <div ref={host} className="live-device" data-flat={flat || undefined}>
      {flat ? (
        <div className="live-device__flat">
          <DeviceVisual
            selectedControl={chosen && chosen !== 'screen' ? chosen : undefined}
            availableControls={availableControls}
            onSelectControl={(control) => events.onChoose(control === 'knob' ? 'press' : control)}
            onPreviewControl={(control) => events.onHover(control ?? null)}
            screen={<ScreenPicture facts={state.facts} />}
          />
        </div>
      ) : null}
      {children}
    </div>
  );
}

const AT_REST = {
  now: 0,
  eyes: { x: 0, y: 0, blink: 0 },
  over: null,
  picker: null,
  hold: null,
  pressed: false,
  happy: false,
  lit: false,
  mark: null,
  still: true,
} as const;

/** One view of the device's screen as a still picture. Decoration: its name stands beside it. */
export function ScreenPicture({
  facts,
  view,
  size = 240,
}: {
  facts: ScreenFacts;
  /** Shows this view as if the screen were on; without it, what the screen shows now. */
  view?: DisplayMode;
  size?: number;
}): ReactElement {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let alive = true;
    const paint = (): void => {
      const context = canvas.current?.getContext('2d');
      if (!alive || !context) return;
      drawScreen(context, view ? { ...facts, power: 'on', view } : facts, AT_REST, size);
    };
    paint();
    void document.fonts?.load('700 20px Silkscreen').then(paint);
    return () => {
      alive = false;
    };
  }, [facts, view, size]);
  return (
    <canvas ref={canvas} width={size} height={size} className="screen-picture" aria-hidden="true" />
  );
}
