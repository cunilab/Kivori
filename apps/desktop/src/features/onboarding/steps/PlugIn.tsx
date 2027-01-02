import type { ReactElement } from 'react';
import { TextAct } from '@/components/solmarin/parts';
import { FirmwareUpdate } from '@/features/device/FirmwareUpdate';
import { ProductList } from '@/features/device/ProductList';
import { UsbAccess } from '@/features/device/UsbAccess';
import { uiConnection } from '@/hooks/use-solmarin';
import { sessionState } from '@/lib/device-support';
import type { ConnectionStatusDto, ProductPresentationDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { StepFrame } from './frame';

const t = strings.onboarding.plug;

/** Reconnect attempts after which "it is still trying" becomes "it is stuck". */
export const STUCK_AFTER_ATTEMPTS = 3;

/** Whether the person should be offered the BOOT-button restore. */
export function needsRecovery(connection: ConnectionStatusDto | null): boolean {
  const ui = uiConnection(connection);
  if (ui === 'incompatible') return true;
  return (ui === 'connecting' || ui === 'reconnecting') && connection !== null
    ? connection.retryCount >= STUCK_AFTER_ATTEMPTS
    : false;
}

/**
 * Continue requires a current usable identity, not just a transport connection. An
 * incompatible or stuck device leads to the same BOOT-button recovery the device panel has.
 */
export function PlugIn({
  connection,
  updateAvailable,
  products = [],
  onRestore,
  showFirmware = true,
}: {
  connection: ConnectionStatusDto | null;
  updateAvailable: boolean;
  products?: readonly ProductPresentationDto[] | undefined;
  /** Restores a device that does not show up at all. */
  onRestore?: (() => void) | undefined;
  showFirmware?: boolean;
}): ReactElement {
  const ui = uiConnection(connection);
  const recovery = needsRecovery(connection);
  const session = sessionState(connection);
  const warning = ui === 'incompatible' || session === 'unknown' || session === 'attention';
  const message =
    session === 'ready'
      ? t.connected
      : session === 'pending'
        ? t.pending
        : session === 'unknown'
          ? t.unknown
          : session === 'attention'
            ? t.attention
            : ui === 'incompatible'
              ? t.incompatible
              : recovery
                ? t.stuck
                : t.waiting;

  const tone = session === 'ready' ? undefined : warning ? 'bad' : 'busy';
  return (
    <StepFrame title={t.title} body={t.body}>
      <UsbAccess />
      <p role="status" aria-live="polite" data-state={ui} className="setup__status">
        <span className="dot" data-tone={tone} aria-hidden="true" />
        {message}
      </p>
      {updateAvailable && session === 'ready' ? (
        <p className="small field" role="status" data-testid="onboarding-update-hint">
          {t.updateHint}
        </p>
      ) : null}
      {showFirmware ? (
        <FirmwareUpdate connected={session === 'ready'} incompatible={recovery} recoveryOnly />
      ) : null}
      {ui !== 'connected' ? (
        <>
          <ul className="tips field" aria-label={t.tipsHeading}>
            {t.tips.map((tip) => (
              <li key={tip}>{tip}</li>
            ))}
          </ul>
          <ProductList products={products} />
          {ui === 'disconnected' && onRestore ? (
            <p className="field">
              <TextAct onClick={onRestore}>{strings.deviceMenu.recovery}</TextAct>
            </p>
          ) : null}
        </>
      ) : null}
    </StepFrame>
  );
}
