import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  useFirmwareOffer,
  useSerialAccess,
  useUpdateStatus,
  type UiConnection,
} from '@/hooks/use-kivori';
import {
  acceptFirmwareOffer,
  checkForUpdates,
  dismissFirmwareOffer,
  fixSerialAccess,
  flashFirmware,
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
import { useAccessibilityActions } from '../permissions/AccessibilityActions';
import { useAccessibility } from '../permissions/use-accessibility';
import { useGnomeFocus } from '../permissions/use-gnome-focus';
import { useKeyboardShortcuts } from '../permissions/use-keyboard-shortcuts';
import { deskNotice, type Notice, type NoticeAct } from './notice';
import type { DeskPanel } from './panel';
import { useFirmware, type FirmwareRun } from './use-firmware';

const VERSION_KEY = 'kivori.version';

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
  product,
  ui,
  connection,
  desk,
  config,
  appInfo,
  asked,
  onAsked,
  onOpen,
  onRestore,
}: {
  product: string;
  ui: UiConnection;
  connection: ConnectionStatusDto | null;
  desk: DeskStatusDto | null;
  config: ConfigDto | null;
  appInfo: AppInfoDto | null;
  /** Whether Kivori ever asked to press keys; `null` until that is known. */
  asked: boolean | null;
  onAsked: () => void;
  onOpen: (panel: DeskPanel) => void;
  onRestore: () => void;
}): Notices {
  const offer = useFirmwareOffer();
  const updates = useUpdateStatus();
  const usb = useSerialAccess();
  const firmware = useFirmware(connection);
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

  const notice = useMemo(
    () =>
      deskNotice({
        product,
        ui,
        connection,
        desk,
        config,
        firmware: firmware.status,
        firmwareEnded: firmware.ended,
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
      }),
    [
      product,
      ui,
      connection,
      desk,
      config,
      firmware.status,
      firmware.ended,
      offer,
      updates,
      usb,
      usbFix,
      accessibility.state,
      askedNever,
      gnome,
      keyboard,
      updatedFrom,
      dismissed,
    ],
  );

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
        if (/^(firmware-failed|updated)/.test(about.id)) firmware.dismiss();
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
      case 'updateFirmware': {
        const offered = offer?.kind === 'offerOptional' || offer?.kind === 'required';
        firmware.dismiss();
        return work(
          async () => {
            await (offered ? acceptFirmwareOffer() : flashFirmware());
            firmware.refresh();
          },
          () => onOpen({ kind: 'updates' }),
        );
      }
      case 'laterFirmware':
        setPostponed(true);
        return work(dismissFirmwareOffer, () => dismiss(about.id));
      case 'restore':
        // Which product it is has to be picked first, and that list is with the updates.
        if (firmware.status?.failure === 'chooseProduct') return onOpen({ kind: 'updates' });
        return onRestore();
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

  const offered =
    updates?.update != null || offer?.kind === 'offerOptional' || offer?.kind === 'required';
  const saysSo = !!showing && /^(app|firmware|required|updating|both)/.test(showing);
  return {
    notice,
    busy,
    act,
    updateReady: (offered || postponed) && !saysSo && !firmware.running,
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
