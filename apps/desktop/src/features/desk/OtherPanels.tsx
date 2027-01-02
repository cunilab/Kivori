import type { ReactElement } from 'react';
import { Panel } from '@/components/solmarin/parts';
import type { ConnectionStatusDto } from '@/lib/ipc/types';
import { uiConnection } from '@/hooks/use-solmarin';
import { strings } from '@/lib/i18n/strings';
import { FirmwareUpdate } from '../device/FirmwareUpdate';
import { UsbAccess } from '../device/UsbAccess';
import { AccessibilityStatus } from '../permissions/AccessibilityStatus';
import { GnomeFocusHelp } from '../permissions/GnomeFocusHelp';
import { KeyboardShortcutsStatus } from '../permissions/KeyboardShortcutsStatus';
import { AppUpdates } from '../updates/AppUpdates';

/** The app's updates and the device's, in one place. */
export function UpdatesPanel({
  connection,
  onClose,
}: {
  connection: ConnectionStatusDto | null;
  onClose: () => void;
}): ReactElement {
  const t = strings.desk.updates;
  const ui = uiConnection(connection);
  return (
    <Panel title={t.title} sub={t.body} onClose={onClose}>
      <AppUpdates />
      <FirmwareUpdate connected={ui === 'connected'} incompatible={ui === 'incompatible'} />
    </Panel>
  );
}

/** What this computer has to allow first; each part shows only where it applies. */
export function PermissionPanel({ onClose }: { onClose: () => void }): ReactElement {
  const t = strings.desk.permission;
  return (
    <Panel title={t.title} sub={t.body} onClose={onClose}>
      <UsbAccess />
      <AccessibilityStatus />
      <GnomeFocusHelp />
      <KeyboardShortcutsStatus />
    </Panel>
  );
}
