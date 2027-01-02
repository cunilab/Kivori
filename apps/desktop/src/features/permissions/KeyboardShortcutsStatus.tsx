import { Act, Line } from '@/components/solmarin/parts';
import { useKeyboardShortcuts, type KeyboardShortcuts } from './use-keyboard-shortcuts';

export function KeyboardShortcutsStatus({
  hideWhenEnabled = false,
}: {
  hideWhenEnabled?: boolean;
}): React.JSX.Element | null {
  const { status, enable } = useKeyboardShortcuts();
  if (status === 'notApplicable' || (hideWhenEnabled && status === 'enabled')) return null;
  const message: Record<Exclude<KeyboardShortcuts, 'notApplicable'>, string> = {
    disabled:
      "Enable keyboard access and approve the system prompt. You'll need to do this again after restarting Solmarin.",
    starting: 'Choose Allow in the system prompt to finish setup.',
    enabled: 'Keyboard shortcuts are enabled.',
    denied:
      'Keyboard access was not granted. Select Enable to try again, then approve the system prompt.',
    disconnected: 'Keyboard access is unavailable or was disconnected. You can try again.',
  };
  return (
    <Line title="Keyboard shortcuts" hint={message[status]}>
      {status === 'enabled' ? null : (
        <Act
          main
          aria-label="Enable keyboard shortcuts"
          disabled={status === 'starting'}
          onClick={enable}
        >
          Enable
        </Act>
      )}
    </Line>
  );
}
