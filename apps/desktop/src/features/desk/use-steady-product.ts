import { useEffect, useRef, useState } from 'react';
import type { Product } from './use-product';

/** How often to look whether what held the page back is done. */
const LOOK_MS = 300;
/** Somebody is typing for this long after the last key or input in a text field. */
const TYPING_MS = 3000;

const TEXT_FIELD =
  'textarea, input:not([type]), input:is([type="text"], [type="search"], [type="number"], [type="password"], [type="url"])';
const hasPanel = (): boolean => document.querySelector('.panel') !== null;

/**
 * Whether the person's hands are busy: typing, or holding a mouse button down on something that
 * must still be there when they let go. A field that only has the focus is neither.
 */
function useBusyHands(): () => boolean {
  const typedAt = useRef(-Infinity);
  const pressed = useRef(false);
  useEffect(() => {
    const typed = ({ target }: Event): void => {
      if (target instanceof Element && target.matches(TEXT_FIELD)) typedAt.current = Date.now();
    };
    const press = (): void => void (pressed.current = true);
    const release = (): void => void (pressed.current = false);
    // A dropdown list is a window of its own and can swallow the release: a move with no button
    // down tells it was let go.
    const moved = (event: Event): void => {
      if ((event as PointerEvent).buttons === 0) release();
    };
    const heard: [EventTarget, string, (event: Event) => void, capture: boolean][] = [
      [document, 'keydown', typed, true],
      [document, 'input', typed, true],
      [document, 'pointerdown', press, true],
      [document, 'pointerup', release, true],
      [document, 'pointercancel', release, true],
      [document, 'pointermove', moved, true],
      // A menu or another window can take the release away. Not captured: a field that loses the
      // focus to the press is not the window losing it.
      [document, 'contextmenu', release, true],
      [window, 'blur', release, false],
    ];
    for (const [on, type, hear, capture] of heard) on.addEventListener(type, hear, capture);
    return () => {
      for (const [on, type, hear, capture] of heard) on.removeEventListener(type, hear, capture);
    };
  }, []);
  return () => pressed.current || Date.now() - typedAt.current < TYPING_MS;
}

const figure = ({ name, layout, art, features, model, controlSetup }: Product) => ({
  name,
  layout,
  art,
  features,
  model,
  controlSetup,
});

/**
 * The product as the window draws it. A device that answered is drawn at once. While there is only
 * a guess, another guess may redraw the home page but waits for what the person has open
 * (`occupied`, or any panel). Nothing is redrawn under somebody who types or is clicking.
 */
export function useSteadyProduct(product: Product, occupied: boolean): Product {
  const drawn = useRef(product);
  const busy = useBusyHands();
  const [, look] = useState(0);
  const changed = JSON.stringify(figure(drawn.current)) !== JSON.stringify(figure(product));
  const waits = changed && (busy() || (product.device === 'unsure' && (occupied || hasPanel())));
  if (!waits) drawn.current = product;
  useEffect(() => {
    if (!waits) return;
    const timer = setInterval(() => look((n) => n + 1), LOOK_MS);
    return () => clearInterval(timer);
  }, [waits]);
  return waits ? { ...product, ...figure(drawn.current) } : product;
}
