import { useEffect, useState } from 'react';
import { uiConnection } from '@/hooks/use-solmarin';
import { sessionState } from '@/lib/device-support';
import type { ConnectionStatusDto, DesktopFeature, ProductPresentationDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { shortName } from './model';
import { useDeviceCatalog, type DeviceCatalog } from './use-device-catalog';

const KEY = 'solmarin.product';

/** How a product is called and drawn. */
export interface ProductFigure {
  /** How the app calls it: its short name. `Solmarin` until one was ever connected. */
  name: string;
  /** Its controls as drawn, or `null` for a product this app has no figure of. */
  layout: ProductPresentationDto['controlLayout'];
  art: string | null;
  /** The pages it has. */
  features: readonly DesktopFeature[];
  model: string | null;
}

/** The product the page is about. */
export interface Product extends ProductFigure {
  /** The supported products, for someone who has not connected one yet. */
  announced: readonly ProductPresentationDto[];
  /**
   * Which device is on the line: `unsure` while nothing answered (what is shown is then a guess),
   * `known`, or `different` from every product this app can name.
   */
  device: 'unsure' | 'known' | 'different';
  /** The list and the device, or the one remembered from before, say that the knob's setup applies. */
  controlSetup: boolean;
  /** A device is on the line and has not said yet which it is. */
  identifying: boolean;
  catalog: DeviceCatalog;
}

// Before anything was ever connected the page still edits the saved settings, whose controls are
// those of this layout. Its screen stays dark and it carries no product name.
const FIRST: ProductFigure = {
  name: strings.desk.anyProduct,
  layout: 'rotary-three-button',
  art: null,
  features: [],
  model: null,
};

const of = (presentation: ProductPresentationDto): ProductFigure => ({
  name: shortName(presentation.displayName),
  layout: presentation.controlLayout,
  art: presentation.art,
  features: presentation.desktopFeatures ?? [],
  model: presentation.model,
});

function stored(): ProductFigure {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof saved === 'object' && saved !== null && 'name' in saved && 'layout' in saved) {
      const { name, layout } = saved;
      const features = 'features' in saved ? saved.features : null;
      const model = 'model' in saved ? saved.model : null;
      if (typeof name === 'string' && name && name.length <= 40) {
        return {
          ...FIRST,
          name,
          layout: layout === 'rotary-three-button' ? layout : null,
          features: Array.isArray(features) ? (features as DesktopFeature[]) : [],
          model: typeof model === 'string' ? model : null,
        };
      }
    }
  } catch {
    // Storage may be blocked or hold something else; the page then starts without a name.
  }
  return FIRST;
}

/**
 * The one place that decides which device the window is about. It is only how things are called,
 * drawn and listed: what can be changed on the device comes from its capabilities.
 *
 * A connected product speaks for itself. While nothing has answered, the last one that did stands
 * in for it, so the page keeps its name, shape and pages while the cable is out. A device that
 * answered and is no known product takes nothing over from the one before it.
 */
export function useProduct(connection: ConnectionStatusDto | null): Product {
  const ui = uiConnection(connection);
  const answered = ui === 'connected' || ui === 'incompatible';
  const catalog = useDeviceCatalog(answered ? String(connection?.connectionGeneration) : null);
  const [before] = useState(stored);
  /** The last known product of this run, and whether a different device has answered since. */
  const [seen, setSeen] = useState<ProductFigure | null>(null);
  const [replaced, setReplaced] = useState(false);
  const [begun, setBegun] = useState(false);

  const identifying =
    ui === 'connecting' || ui === 'reconnecting' || sessionState(connection) === 'pending';
  const presentation =
    ui === 'connected' && connection?.device?.identity?.known === true
      ? (connection.device.presentation ?? null)
      : null;
  const device = presentation ? 'known' : answered && !identifying ? 'different' : 'unsure';

  const key = presentation ? JSON.stringify(of(presentation)) : null;
  useEffect(() => {
    if (!key) return;
    setSeen(JSON.parse(key) as ProductFigure);
    try {
      localStorage.setItem(KEY, key);
    } catch {
      // The name is then only known while the app runs.
    }
  }, [key]);
  useEffect(() => {
    if (device !== 'unsure') setReplaced(device === 'different');
  }, [device]);

  const remembered = catalog.list?.remembered ? of(catalog.list.remembered) : null;
  const guess = seen ?? remembered ?? before;
  // An incompatible device cannot say what it is. Most likely it is the remembered one with old
  // firmware, so that keeps its name, but a display's pages need a device that is one.
  const nameless = ui === 'connected' || guess.features.includes('usage-displays') === true;
  const product = presentation
    ? of(presentation)
    : device === 'different' && nameless
      ? FIRST
      : guess;

  // The knob's setup is for a device that is known to have a knob. Until one answered in this run,
  // the remembered one counts while it is unplugged, and a setup begun that way stays while it
  // connects.
  const setupLayout =
    device === 'different' || (device === 'unsure' && replaced)
      ? null
      : presentation
        ? presentation.controlLayout
        : seen
          ? seen.layout
          : ui === 'disconnected' || begun
            ? (remembered?.layout ?? null)
            : null;
  const controlSetup = catalog.list !== null && setupLayout === 'rotary-three-button';
  useEffect(() => {
    if (controlSetup) setBegun(true);
  }, [controlSetup]);

  return {
    ...product,
    device,
    identifying,
    controlSetup,
    announced: catalog.list?.announced ?? [],
    catalog,
  };
}
