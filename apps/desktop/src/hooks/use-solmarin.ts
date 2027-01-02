import { useEffect, useState } from 'react';
import {
  getAiSnapshot,
  getAppInfo,
  getConfig,
  getConnectionStatus,
  getDeskStatus,
  getFirmwareOffer,
  getSerialAccess,
  getFirmwareStatus,
  getUpdateStatus,
  onAiSnapshot,
  onConfigChanged,
  onConnectionStatus,
  onDeskStatus,
  onFirmwareOffer,
  onSerialAccess,
  onUpdateStatus,
  type Unlisten,
} from '@/lib/ipc';
import type {
  AiSnapshotDto,
  AppInfoDto,
  ConfigDto,
  ConnectionStatusDto,
  DeskStatusDto,
  FirmwareOfferDto,
  SerialAccessDto,
  UpdateStatusDto,
} from '@/lib/ipc/types';

/**
 * Follows the native event and seeds from a snapshot. The listener is put in place first, so no
 * change falls between the two. A pushed event always wins over a late snapshot, and nothing is
 * applied after unmount. `null` means "not known yet" (render a skeleton).
 */
function useNative<T>(
  snapshot: () => Promise<T>,
  subscribe: (handler: (value: T) => void) => Promise<Unlisten>,
): T | null {
  const [value, setValue] = useState<T | null>(null);
  useEffect(() => {
    let active = true;
    let unlisten: Unlisten = () => {};
    const seed = (): void => {
      if (!active) return;
      void snapshot()
        .then((first) => {
          if (active) setValue((current) => current ?? first);
        })
        .catch(() => {});
    };
    void subscribe((next) => {
      if (active) setValue(next);
    })
      .then((handle) => {
        if (active) unlisten = handle;
        else handle();
      })
      .catch(() => {})
      // Also without a listener: a first value is better than none.
      .finally(seed);
    return () => {
      active = false;
      unlisten();
    };
  }, [snapshot, subscribe]);
  return value;
}

export function useConnectionStatus(): ConnectionStatusDto | null {
  return useNative(getConnectionStatus, onConnectionStatus);
}

/**
 * Whether the app's bundled firmware is newer than the connected device's. Re-read whenever the
 * connection changes (a flash ends in a new connection), never polled, never acted on by itself.
 */
export function useUpdateAvailable(connection: ConnectionStatusDto | null): boolean {
  const [available, setAvailable] = useState(false);
  const generation = connection?.connectionGeneration;
  const state = connection?.connection;
  useEffect(() => {
    let active = true;
    void getFirmwareStatus()
      .then((status) => {
        if (active) setAvailable(status.advice === 'updateAvailable');
      })
      .catch(() => {
        if (active) setAvailable(false);
      });
    return () => {
      active = false;
    };
  }, [generation, state]);
  return state === 'connected' && available;
}

/** AI accounts and agent sessions, following `ai://snapshot`. */
export function useAiSnapshot(): AiSnapshotDto | null {
  return useNative(getAiSnapshot, onAiSnapshot);
}

export function useDeskStatus(): DeskStatusDto | null {
  return useNative(getDeskStatus, onDeskStatus);
}

/** The app updater's status (ADR-0015), following `updater://status`. */
export function useUpdateStatus(): UpdateStatusDto | null {
  return useNative(getUpdateStatus, onUpdateStatus);
}

/** The firmware update offer (ADR-0015, step 6), following `firmware://offer`. */
export function useFirmwareOffer(): FirmwareOfferDto | null {
  return useNative(getFirmwareOffer, onFirmwareOffer);
}

/** Whether Solmarin may open its USB device, following `serial-access://changed`. */
export function useSerialAccess(): SerialAccessDto | null {
  return useNative(getSerialAccess, onSerialAccess);
}

/** The saved settings; a stale (lower-revision) copy never replaces a newer one. */
export function useConfig(): ConfigDto | null {
  const [config, setConfig] = useState<ConfigDto | null>(null);
  useEffect(() => {
    let active = true;
    let unlisten: Unlisten = () => {};
    const adopt = (next: ConfigDto): void => {
      if (active)
        setConfig((current) => (current && current.revision > next.revision ? current : next));
    };
    void onConfigChanged(adopt)
      .then((handle) => {
        if (active) unlisten = handle;
        else handle();
      })
      .catch(() => {})
      .finally(() => {
        if (active)
          void getConfig()
            .then(adopt)
            .catch(() => {});
      });
    return () => {
      active = false;
      unlisten();
    };
  }, []);
  return config;
}

export function useAppInfo(): AppInfoDto | null {
  const [info, setInfo] = useState<AppInfoDto | null>(null);
  useEffect(() => {
    let active = true;
    void getAppInfo()
      .then((next) => {
        if (active) setInfo(next);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  return info;
}

/// The UI connection states (derived from the connection axis + retry count, FR-008).
export type UiConnection =
  'loading' | 'disconnected' | 'connecting' | 'connected' | 'reconnecting' | 'incompatible';

export function uiConnection(status: ConnectionStatusDto | null): UiConnection {
  if (!status) return 'loading';
  switch (status.connection) {
    case 'connected':
      return 'connected';
    case 'connecting':
      return status.retryCount > 0 ? 'reconnecting' : 'connecting';
    case 'incompatible':
      return 'incompatible';
    case 'error':
      return 'reconnecting';
    default:
      return status.retryCount > 0 ? 'reconnecting' : 'disconnected';
  }
}
