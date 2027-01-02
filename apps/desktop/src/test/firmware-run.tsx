import type { ReactElement, ReactNode } from 'react';
import { FirmwareRunContext } from '@/features/device/firmware-run';
import { useFirmware } from '@/features/device/use-firmware';

/** The firmware work around a page under test, as the window provides it. */
export function FirmwareRunProvider({ children }: { children: ReactNode }): ReactElement {
  return <FirmwareRunContext value={useFirmware(null)}>{children}</FirmwareRunContext>;
}
