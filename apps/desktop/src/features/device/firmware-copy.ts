import type { FirmwareStatusDto, FlashFailure } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';

/** Failures where the device itself likely needs the BOOT-button restore. */
const NEEDS_RESTORE: readonly FlashFailure[] = [
  'noDownloadMode',
  'unknown',
  'writeInterrupted',
  'recoveryChanged',
  'usbSocketUnavailable',
  'bootDriveUnconfirmed',
];

/** What went wrong, as a title. */
export function failureTitle(failure: FlashFailure | null, product: string): string {
  const { title, ...titles } = strings.desk.notice.firmwareFailed;
  const known: Partial<Record<FlashFailure, string>> = titles;
  return format((failure && known[failure]) || title, { product });
}

/**
 * What to do about a failed attempt, under its title; an unrecognized or missing token reads as
 * unknown. A wrong-product refusal names the device and the image it was refused for.
 */
export function failureMessage(
  failure: FlashFailure | null,
  wrongProduct: FirmwareStatusDto['wrongProduct'] = null,
): string {
  const message = strings.firmwareUpdate.failures[failure ?? 'unknown'];
  return failure === 'wrongProduct'
    ? format(message, {
        device: wrongProduct?.device ?? strings.unknown,
        image: wrongProduct?.image ?? strings.unknown,
      })
    : message;
}

/** Whether a status asks for the BOOT-button restore call to action. */
export function needsRestore(status: Pick<FirmwareStatusDto, 'phase' | 'failure'> | null): boolean {
  return status?.phase === 'failed' && NEEDS_RESTORE.includes(status.failure ?? 'unknown');
}
