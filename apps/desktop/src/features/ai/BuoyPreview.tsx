import { useState } from 'react';
import type { ReactElement } from 'react';
import { Button } from '@kivori/ui/components/button';
import { Card, CardContent } from '@kivori/ui/components/card';
import { format, strings } from '@/lib/i18n/strings';
import type { AiSnapshotDto } from '@/lib/ipc/types';
import { BUOY_SCREENS, BuoyScreen, type BuoyScreenId } from './BuoyScreen';

const t = strings.ai.preview;

/** The screens that are about one account. */
const ONE_ACCOUNT: readonly BuoyScreenId[] = ['level', 'detail'];

export function BuoyPreview({
  snapshot,
  now,
}: {
  snapshot: AiSnapshotDto;
  now: number;
}): ReactElement {
  const [screen, setScreen] = useState<BuoyScreenId>('level');
  const [accountId, setAccountId] = useState<string | null>(null);

  if (!snapshot.accounts.length) {
    return (
      <Card size="sm">
        <CardContent>
          <p className="text-sm text-muted-foreground">{t.empty}</p>
        </CardContent>
      </Card>
    );
  }

  // A removed account falls back to the automatic choice.
  const chosen = snapshot.accounts.some((account) => account.id === accountId) ? accountId : null;
  const choices = [
    { id: null, label: t.automatic },
    ...snapshot.accounts.map((account) => ({
      id: account.id,
      label: format(strings.ai.accountTitle, {
        tool: strings.ai.short[account.provider],
        name: account.name,
      }),
    })),
  ];

  return (
    <Card size="sm">
      <CardContent className="grid items-start gap-5 md:grid-cols-[minmax(0,18rem)_minmax(0,1fr)]">
        <div className="mx-auto w-full max-w-72 rounded-full bg-neutral-800 p-3 shadow-lg">
          <BuoyScreen screen={screen} snapshot={snapshot} accountId={chosen} now={now} />
        </div>
        <div className="flex flex-col gap-4">
          <div role="group" aria-label={t.screenLabel} className="flex flex-wrap gap-2">
            {BUOY_SCREENS.map((id) => (
              <Button
                key={id}
                size="sm"
                variant={screen === id ? 'default' : 'outline'}
                aria-pressed={screen === id}
                onClick={() => setScreen(id)}
              >
                {t.screens[id]}
              </Button>
            ))}
          </div>
          {ONE_ACCOUNT.includes(screen) ? (
            <div role="group" aria-label={t.account} className="flex flex-wrap gap-2">
              {choices.map(({ id, label }) => (
                <Button
                  key={id ?? 'automatic'}
                  size="sm"
                  variant={chosen === id ? 'secondary' : 'ghost'}
                  aria-pressed={chosen === id}
                  onClick={() => setAccountId(id)}
                >
                  {label}
                </Button>
              ))}
            </div>
          ) : null}
          <p className="text-sm text-muted-foreground">{t.note}</p>
        </div>
      </CardContent>
    </Card>
  );
}
