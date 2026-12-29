import { useEffect, useState } from 'react';
import type { ConnectionStatusDto, ProductPresentationDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { shortName } from './model';

const KEY = 'kivori.product';

/** The product the page is about. */
export interface Product {
  /** How the app calls it: its short name. `Kivori` until one was ever connected. */
  name: string;
  /** Its controls as drawn, or `null` for a product this app has no figure of. */
  layout: ProductPresentationDto['controlLayout'];
  art: string | null;
}

// Before anything was ever connected the page still edits the saved settings, whose controls are
// those of this layout. Its screen stays dark and it carries no product name.
const FIRST: Product = {
  name: strings.desk.anyProduct,
  layout: 'rotary-three-button',
  art: null,
};

function remembered(): Product {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof saved === 'object' && saved !== null && 'name' in saved && 'layout' in saved) {
      const { name, layout } = saved;
      if (typeof name === 'string' && name && name.length <= 40) {
        return { ...FIRST, name, layout: layout === 'rotary-three-button' ? layout : null };
      }
    }
  } catch {
    // Storage may be blocked or hold something else; the page then starts without a name.
  }
  return FIRST;
}

/**
 * The connected product, or the last one that was, so the page keeps its name and shape while the
 * cable is out. It is only how things are called and drawn: features come from capabilities.
 */
export function useProduct(connection: ConnectionStatusDto | null): Product {
  const [last, setLast] = useState(remembered);
  const known =
    connection?.connection === 'connected' && connection.device?.identity?.known === true;
  const presentation = known ? (connection.device?.presentation ?? null) : null;
  const name = presentation ? shortName(presentation.displayName) : null;
  const layout = presentation?.controlLayout ?? null;
  const art = presentation?.art ?? null;
  useEffect(() => {
    if (!name) return;
    setLast({ name, layout, art });
    try {
      localStorage.setItem(KEY, JSON.stringify({ name, layout }));
    } catch {
      // The name is then only known while the app runs.
    }
  }, [name, layout, art]);
  return name ? { name, layout, art } : last;
}
