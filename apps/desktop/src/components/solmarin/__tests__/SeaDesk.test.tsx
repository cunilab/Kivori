import { createRef } from 'react';
import { act, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '@/App';
import * as ipc from '@/lib/ipc';
import { connectionFixture } from '@/test/connection';
import { SeaDesk, type SeaHandle } from '../SeaDesk';

const animate = vi.fn();
let now = 0;

beforeEach(() => {
  animate.mockReset();
  animate.mockImplementation(() => ({ playState: 'finished', cancel: () => {} }));
  Object.defineProperty(SVGElement.prototype, 'animate', { configurable: true, value: animate });
  now = 1000;
  vi.spyOn(performance, 'now').mockImplementation(() => now);
});
afterEach(() => {
  Reflect.deleteProperty(SVGElement.prototype, 'animate');
  vi.restoreAllMocks();
});

const sea = () => {
  const ref = createRef<SeaHandle>();
  render(<SeaDesk ref={ref} />);
  return (direction: number) => act(() => ref.current!.wave(direction));
};

describe('the knob wave', () => {
  it('travels once the way the knob turned, longer than a second', () => {
    const wave = sea();
    wave(-1);
    const [frames, timing] = animate.mock.calls[0] as [Keyframe[], KeyframeAnimationOptions];
    expect(frames.at(-1)!.transform).toBe('translateX(-1060px) scaleY(1)');
    expect(timing.duration).toBe(1200);
  });

  it('is one wave for one turn of the hand, however many detents it has', () => {
    const wave = sea();
    for (let detent = 0; detent < 8; detent++) {
      wave(1);
      now += 200;
    }
    expect(animate).toHaveBeenCalledTimes(1);
    now += 400;
    wave(1);
    expect(animate).toHaveBeenCalledTimes(2);
  });

  it('does not start over while a wave is still on its way', () => {
    animate.mockImplementation(() => ({ playState: 'running', cancel: () => {} }));
    const wave = sea();
    wave(1);
    now += 900;
    wave(1);
    expect(animate).toHaveBeenCalledTimes(1);
  });

  it('stays still when less motion is asked for', () => {
    const media = window.matchMedia.bind(window);
    vi.spyOn(window, 'matchMedia').mockImplementation((query) =>
      query === '(prefers-reduced-motion: reduce)'
        ? { ...media(query), matches: true, addEventListener() {}, removeEventListener() {} }
        : media(query),
    );
    sea()(1);
    expect(animate).not.toHaveBeenCalled();
  });

  it('is started by the real knob', async () => {
    let turn: (direction: 1 | -1) => void = () => {};
    vi.spyOn(ipc, 'onKnobTurn').mockImplementation(async (handler) => {
      turn = handler;
      return () => {};
    });
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
    render(<App />);
    await waitFor(() => expect(ipc.onKnobTurn).toHaveBeenCalled());
    await waitFor(() => expect(document.querySelector('.desk-sea')).not.toBeNull());
    act(() => turn(1));
    expect(animate).toHaveBeenCalled();
  });
});
