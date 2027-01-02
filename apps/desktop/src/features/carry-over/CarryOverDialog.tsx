import { useEffect, useState } from 'react';
import type { ReactElement, ReactNode } from 'react';
import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@solmarin/ui/components/alert-dialog';
import { Button } from '@solmarin/ui/components/button';
import { format, strings } from '@/lib/i18n/strings';
import {
  dismissCarryOver,
  forgetEarlierSettings,
  getCarryOver,
  keepCurrentSettings,
} from '@/lib/ipc';
import type { CarryOverDto } from '@/lib/ipc/types';
import { SettingsChoiceDialog } from './SettingsChoiceDialog';

const t = strings.carryOver;

const NOTICES = {
  pending: { title: t.pendingTitle, body: t.pendingBody },
  unmarked: { title: t.pendingTitle, body: t.unmarkedBody },
  switching: { title: t.switchingTitle, body: t.switchingBody },
  missing: { title: t.missingTitle, body: t.missingBody },
} as const;

const anythingToTell = (carried: CarryOverDto): CarryOverDto | null =>
  carried.settings || carried.oldAppInstalled ? carried : null;

/**
 * What is left to tell someone who came from the app under its earlier name: which of two versions
 * of the settings to use, settings that could not be copied yet, and on macOS that the old app is
 * still installed. Nothing to tell, no card.
 *
 * `children` are cards that wait until there is nothing (more) to tell: two open cards at once hide
 * each other from the keyboard and screen readers.
 */
export function CarryOverDialog({ children }: { children?: ReactNode }): ReactElement | null {
  // `undefined` until the app has answered.
  const [told, setTold] = useState<CarryOverDto | null>();
  const [refusal, setRefusal] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    getCarryOver().then(
      (carried) => {
        if (live) setTold(anythingToTell(carried));
      },
      () => live && setTold(null),
    );
    return () => {
      live = false;
    };
  }, []);

  if (told === undefined) return null;
  if (!told) return <>{children}</>;
  if (told.settings === 'ask') {
    // Answered or put off: what else there is to tell follows.
    return (
      <SettingsChoiceDialog
        told={told}
        onDone={() => setTold(told.oldAppInstalled ? { ...told, settings: null } : null)}
      />
    );
  }
  const copies = told.missingCopies.join(', ');
  const notice = copies ? NOTICES.missing : told.settings ? NOTICES[told.settings] : null;
  const values = { name: told.oldName, path: told.keptFolder, files: copies };
  const close = (): void => {
    setTold(null);
    void dismissCarryOver().catch(() => {});
  };
  const forget = (): void => {
    setRefusal(null);
    forgetEarlierSettings().then(
      (left) => {
        setTold(anythingToTell(left));
        if (left.missingCopies.length > 0) {
          setRefusal(format(t.stillMissing, { files: left.missingCopies.join(', ') }));
        }
      },
      () => setRefusal(t.notSaved),
    );
  };
  const keepCurrent = (): void => {
    setRefusal(null);
    keepCurrentSettings().then(
      (left) => setTold(anythingToTell(left)),
      () => setRefusal(t.notSaved),
    );
  };
  return (
    <AlertDialog open onOpenChange={(next) => !next && close()}>
      <AlertDialogContent data-testid="carry-over" className="data-[size=default]:sm:max-w-md">
        <AlertDialogHeader>
          <AlertDialogTitle>
            {format(notice ? notice.title : t.oldAppTitle, values)}
          </AlertDialogTitle>
          <AlertDialogDescription className="[overflow-wrap:anywhere]">
            {format(notice ? notice.body : t.oldAppBody, values)}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {notice && told.oldAppInstalled ? (
          <p className="text-sm text-muted-foreground">{format(t.oldAppBody, values)}</p>
        ) : null}
        {told.missingSettings.length > 0 ? (
          <p className="text-sm [overflow-wrap:anywhere] text-muted-foreground">
            {format(t.settingsGone, { files: told.missingSettings.join(', ') })}
          </p>
        ) : null}
        {copies ? <p className="text-sm text-muted-foreground">{t.keepCurrentNote}</p> : null}
        {refusal ? (
          <p role="alert" className="text-sm [overflow-wrap:anywhere] text-destructive">
            {refusal}
          </p>
        ) : null}
        <AlertDialogFooter>
          {copies ? (
            <>
              <Button variant="outline" onClick={keepCurrent}>
                {t.keepCurrent}
              </Button>
              <Button variant="outline" onClick={forget}>
                {t.lookAgain}
              </Button>
            </>
          ) : notice ? (
            <Button variant="outline" onClick={forget}>
              {t.forget}
            </Button>
          ) : null}
          <Button onClick={close}>{t.ok}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
