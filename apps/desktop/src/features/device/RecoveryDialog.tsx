import { useRef, type ReactElement } from 'react';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@solmarin/ui/components/alert-dialog';
import { format, strings } from '@/lib/i18n/strings';

/**
 * Walks the user through putting a Solmarin into download mode with the BOOT button, then asks the
 * native side to restore the bundled firmware. The native side finds the port itself.
 */
export function RecoveryDialog({
  open,
  onOpenChange,
  onRestore,
  target,
  model,
  disabled = false,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onRestore: () => void;
  target?: string | undefined;
  model?: string | null | undefined;
  disabled?: boolean;
}): ReactElement {
  const t = strings.recovery;
  const cancel = useRef<HTMLButtonElement>(null);
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent initialFocus={cancel}>
        <AlertDialogHeader>
          <AlertDialogTitle>{t.title}</AlertDialogTitle>
          <AlertDialogDescription>
            {target ? t.leaveConnected : t.description} {strings.firmwareUpdate.otherDevices}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {target ? (
          <div className="space-y-1 text-sm">
            <p className="font-medium">{format(t.target, { target })}</p>
            <p>{format(t.matchTarget, { target })}</p>
            {model && <p>{format(t.confirmModel, { model })}</p>}
          </div>
        ) : null}
        {!target && (
          <ol className="space-y-2 text-sm">
            {t.steps.map((step, index) => (
              <li key={step} className="flex items-start gap-3">
                <span
                  aria-hidden="true"
                  className="flex size-6 shrink-0 items-center justify-center rounded-full bg-primary/10 text-xs font-semibold text-primary"
                >
                  {index + 1}
                </span>
                <span className="pt-0.5">{step}</span>
              </li>
            ))}
          </ol>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel ref={cancel}>{t.cancel}</AlertDialogCancel>
          <AlertDialogAction disabled={disabled} onClick={onRestore}>
            {t.confirm}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
