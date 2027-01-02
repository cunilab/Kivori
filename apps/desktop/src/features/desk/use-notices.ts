import { useCallback, useEffect, useRef, useState } from 'react';
import {
  useFirmwareOffer,
  useSerialAccess,
  useUpdateStatus,
  type UiConnection,
} from '@/hooks/use-solmarin';
import {
  checkForUpdates,
  dismissFirmwareOffer,
  fixSerialAccess,
  installUpdate,
  snoozeUpdate,
} from '@/lib/ipc';
import type {
  AppInfoDto,
  ConfigDto,
  ConnectionStatusDto,
  DeskStatusDto,
  FirmwareOfferDto,
  UpdateStatusDto,
} from '@/lib/ipc/types';
import { sessionState } from '@/lib/device-support';
import type { FirmwareRun } from '../device/firmware-run';
import { useFirmware } from '../device/use-firmware';
import { useAccessibilityActions } from '../permissions/AccessibilityActions';
import { useAccessibility } from '../permissions/use-accessibility';
import { useGnomeFocus } from '../permissions/use-gnome-focus';
import { useKeyboardShortcuts } from '../permissions/use-keyboard-shortcuts';
import { deskNotice, type Notice, type NoticeAct, type NoticeFacts } from './notice';
import type { DeskPanel } from './panel';
import type { DeviceCatalog } from './use-device-catalog';
import type { Product } from './use-product';

const VERSION_KEY = 'solmarin.version';

/** The version this window last ran as, when this is the first start of another one. */
function useUpdatedFrom(appInfo: AppInfoDto | null): string | null {
  const [from, setFrom] = useState<string | null>(null);
  const version = appInfo?.appVersion;
  useEffect(() => {
    if (!version) return;
    try {
      const last = localStorage.getItem(VERSION_KEY);
      if (last && last !== version) setFrom(last);
      localStorage.setItem(VERSION_KEY, version);
    } catch {
      // Without storage the app cannot tell, and says nothing.
    }
  }, [version]);
  return from;
}

export interface Notices {
  notice: Notice | null;
  setupUpdate: Notice | null;
  /** A step was asked for and has not been answered yet. */
  busy: boolean;
  act: (act: NoticeAct, notice: Notice) => void;
  /** Something can be updated and the message on the desk is not about it. */
  updateReady: boolean;
  /** Brings a postponed update back into view. */
  bringBack: () => void;
  firmware: FirmwareRun;
  offer: FirmwareOfferDto | null;
  updates: UpdateStatusDto | null;
  accessibility: ReturnType<typeof useAccessibility>;
}

/** Everything the desk may have to say, and what its buttons do. */
export function useNotices({
  device,
  controls = true,
  ui,
  connection,
  desk,
  config,
  appInfo,
  asked,
  onAsked,
  onOpen,
  onRestore,
  showingOnHome,
  inSetup,
  setupDone,
  firmwareReady,
  devices,
}: {
  /** The device on the line, which may be ahead of what the page still shows. */
  device: Pick<Product, 'name' | 'model' | 'device'>;
  /** The product has a knob and keys, so what they need from this computer is worth saying. */
  controls?: boolean;
  ui: UiConnection;
  connection: ConnectionStatusDto | null;
  desk: DeskStatusDto | null;
  config: ConfigDto | null;
  appInfo: AppInfoDto | null;
  /** Whether Solmarin ever asked to press keys; `null` until that is known. */
  asked: boolean | null;
  onAsked: () => void;
  onOpen: (panel: DeskPanel) => void;
  onRestore: () => void;
  showingOnHome: boolean;
  inSetup: boolean;
  setupDone: boolean;
  firmwareReady: boolean;
  devices: DeviceCatalog;
}): Notices {
  const liveOffer = useFirmwareOffer();
  const offer = firmwareReady ? liveOffer : null;
  const firmwareOffered = offer?.kind === 'offerOptional' || offer?.kind === 'required';
  const updates = useUpdateStatus();
  const usb = useSerialAccess();
  const firmware = useFirmware(connection, firmwareOffered, device);
  const accessibility = useAccessibility(false);
  const keys = useAccessibilityActions(accessibility);
  const { status: gnome } = useGnomeFocus();
  const { status: keyboard } = useKeyboardShortcuts();
  const updatedFrom = useUpdatedFrom(appInfo);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(new Set());
  const [usbFix, setUsbFix] = useState<'idle' | 'asking' | 'failed'>('idle');
  const [busy, setBusy] = useState(false);
  const [postponed, setPostponed] = useState(false);
  // Decided once per run: the first answer says whether the one ask by itself was still open.
  const firstAsk = useRef<boolean | null>(null);
  if (firstAsk.current === null && asked !== null) firstAsk.current = !asked;
  const askedNever = firstAsk.current === true;

  const dismiss = useCallback(
    (id: string) => setDismissed((current) => new Set(current).add(id)),
    [],
  );
  // The device came back: whatever was put aside about reaching it is over.
  useEffect(() => {
    if (ui !== 'connected') return;
    setUsbFix('idle');
    setDismissed((current) => new Set([...current].filter((id) => id !== 'required')));
  }, [ui]);

  const ended = firmwareReady ? firmware.outcome : null;
  const facts: NoticeFacts = {
    product: device.name,
    controls,
    ui,
    connection,
    desk,
    config,
    firmware: firmwareReady ? firmware.status : null,
    firmwareEnded: ended,
    offer,
    updates,
    usb,
    usbFix,
    accessibility: accessibility.state,
    firstAsk: askedNever,
    gnome,
    keyboard,
    updatedFrom,
    dismissed,
    firmwareAction: firmware.action,
    firmwareError: firmware.error,
    firmwareAbout: firmware.about,
    firmwareElsewhere: firmware.elsewhere,
    firmwareReady,
    devicesFailed: devices.failed,
    setupDone,
  };
  const aboutUpdate = ({ id }: Notice): boolean =>
    /^(app|firmware|required|updating|updated|both|ahead)/.test(id);
  const notice = deskNotice(facts);
  const setupUpdate = inSetup ? deskNotice(facts, aboutUpdate) : null;

  const showing = notice?.id;
  useEffect(() => {
    if (showing === 'keys' && askedNever && asked === false) onAsked();
  }, [showing, askedNever, asked, onAsked]);

  const work = (run: () => Promise<unknown>, onFail?: () => void): void => {
    setBusy(true);
    run()
      .catch(() => onFail?.())
      .finally(() => setBusy(false));
  };

  const act = (what: NoticeAct, about: Notice): void => {
    switch (what) {
      case 'dismiss':
        // How an update ended is news once each time, so only that ending is put away.
        if (/^(firmware-failed|updated)/.test(about.id)) firmware.close();
        else dismiss(about.id);
        return;
      case 'installApp':
        // A refusal comes back as the update's own status.
        return work(installUpdate);
      case 'laterApp':
        setPostponed(true);
        return work(snoozeUpdate, () => dismiss(about.id));
      case 'seeUpdates':
        return onOpen({ kind: 'updates' });
      case 'updateFirmware':
        return work(async () => {
          if (!(await firmware.start('offer'))) onOpen({ kind: 'updates' });
        });
      case 'laterFirmware':
        setPostponed(true);
        return work(dismissFirmwareOffer, () => dismiss(about.id));
      case 'restore':
        // Which product it is has to be picked first, and that list is with the updates.
        if (firmware.status?.failure === 'chooseProduct') return onOpen({ kind: 'updates' });
        return onRestore();
      case 'retryFirmware':
        return work(firmware.retry);
      case 'retryDevices':
        return work(devices.retry);
      case 'allowUsb':
        setUsbFix('asking');
        fixSerialAccess()
          .then(() => setUsbFix('idle'))
          .catch(() => setUsbFix('failed'));
        return;
      case 'usbByHand':
      case 'seePermissions':
        return onOpen({ kind: 'permission' });
      case 'seeComputer':
        return onOpen({ kind: 'computer' });
      case 'allowKeys':
        keys.allowAndOpen();
        return onOpen({ kind: 'permission' });
    }
  };

  const offered = updates?.update != null || firmwareOffered;
  const required =
    firmwareReady &&
    (ui === 'incompatible' ||
      sessionState(connection) === 'attention' ||
      offer?.kind === 'updateApp' ||
      firmware.status?.advice === 'deviceNewer');
  const saysSo = (showingOnHome && notice && aboutUpdate(notice)) || setupUpdate !== null;
  return {
    notice,
    setupUpdate,
    busy,
    act,
    updateReady:
      (offered || required || postponed || ended === 'failed') && !saysSo && !firmware.running,
    bringBack: () => {
      setPostponed(false);
      // "Later" put the offer away for a few days; asking for it is what brings it back.
      if (!offered) void checkForUpdates().catch(() => {});
    },
    firmware,
    offer,
    updates,
    accessibility,
  };
}
