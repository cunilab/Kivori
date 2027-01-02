import { useState } from 'react';
import type { ReactElement } from 'react';
import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@solmarin/ui/components/alert-dialog';
import { Button } from '@solmarin/ui/components/button';
import { toast } from 'sonner';
import { format, strings } from '@/lib/i18n/strings';
import { chooseSettings } from '@/lib/ipc';
import type { CarryOverDto } from '@/lib/ipc/types';

const t = strings.carryOver;

/**
 * Asks once which settings to use, those of the app under its earlier name or the current ones.
 * Closing it is not an answer: the next start asks again. Choosing the earlier ones restarts the app,
 * which puts them in place before anything reads them.
 */
export function SettingsChoiceDialog({
  told,
  onDone,
}: {
  told: CarryOverDto;
  onDone: () => void;
}): ReactElement {
  const [sending, setSending] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const values = { name: told.oldName, path: told.keptFolder };
  const answer = (useEarlier: boolean | null): void => {
    setSending(true);
    chooseSettings(useEarlier).then(
      () => (useEarlier ? setRestarting(true) : onDone()),
      () => {
        setSending(false);
        toast.error(t.notSaved);
      },
    );
  };
  return (
    <AlertDialog open onOpenChange={(next) => !next && !sending && answer(null)}>
      <AlertDialogContent data-testid="settings-choice" className="data-[size=default]:sm:max-w-lg">
        <AlertDialogHeader>
          <AlertDialogTitle>{t.askTitle}</AlertDialogTitle>
          <AlertDialogDescription>{format(t.askBody, values)}</AlertDialogDescription>
        </AlertDialogHeader>
        <p className="text-sm [overflow-wrap:anywhere] text-muted-foreground">
          {format(t.askKept, values)}
        </p>
        {restarting ? (
          <p role="status" className="text-sm">
            {t.restarting}
          </p>
        ) : null}
        <AlertDialogFooter>
          <Button variant="ghost" disabled={sending} onClick={() => answer(null)}>
            {t.askLater}
          </Button>
          <Button variant="outline" disabled={sending} onClick={() => answer(false)}>
            {t.keepOwn}
          </Button>
          <Button disabled={sending} onClick={() => answer(true)}>
            {format(t.useEarlier, values)}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
