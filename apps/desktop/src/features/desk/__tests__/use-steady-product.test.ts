import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Product } from '../use-product';
import { useSteadyProduct } from '../use-steady-product';

const product = (name: string): Product => ({
  name,
  layout: 'rotary-three-button',
  art: null,
  features: [],
  model: name,
  announced: [],
  device: 'known',
  identifying: false,
  controlSetup: false,
  catalog: { list: null, failed: false, retry: async () => {} },
});

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const pass = (ms: number): void => act(() => void vi.advanceTimersByTime(ms));
const hear = (on: EventTarget, type: string, buttons = 0): void =>
  act(() => void on.dispatchEvent(new MouseEvent(type, { bubbles: true, buttons })));

/** The page with a Capstan, pressed on, and a Bobber that arrives under the finger. */
function pressedWhileAnotherArrives() {
  const drawn = renderHook((now) => useSteadyProduct(now, false), {
    initialProps: product('Capstan'),
  });
  hear(document, 'pointerdown', 1);
  drawn.rerender(product('Bobber'));
  return drawn;
}

describe('the page under a held mouse button', () => {
  it.each([
    ['the button is let go', () => hear(document, 'pointerup')],
    ['the window loses focus', () => hear(window, 'blur')],
    ['a menu opens', () => hear(document, 'contextmenu')],
    ['touch or a drag cancels the press', () => hear(document, 'pointercancel')],
    ['the pointer moves with no button down', () => hear(document, 'pointermove')],
  ])('is drawn again once %s', (_, end) => {
    const { result } = pressedWhileAnotherArrives();
    pass(900);
    expect(result.current.name).toBe('Capstan');
    end();
    pass(300);
    expect(result.current.name).toBe('Bobber');
  });

  it('stays while the pointer moves with the button down', () => {
    const { result } = pressedWhileAnotherArrives();
    hear(document, 'pointermove', 1);
    pass(900);
    expect(result.current.name).toBe('Capstan');
  });

  it('stops looking again once the page is drawn', () => {
    const { result } = pressedWhileAnotherArrives();
    expect(vi.getTimerCount()).toBe(1);
    hear(document, 'pointerup');
    pass(300);
    expect(result.current.name).toBe('Bobber');
    expect(vi.getTimerCount()).toBe(0);
  });
});
