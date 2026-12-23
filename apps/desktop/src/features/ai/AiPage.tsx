import { useEffect, useState } from 'react';
import type { ReactElement } from 'react';
import { Bot, CircleDot } from 'lucide-react';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@kivori/ui/components/card';
import { Skeleton } from '@kivori/ui/components/skeleton';
import { Page } from '@/components/kivori/page';
import { PageTabs } from '@/components/kivori/page-tabs';
import { useAiSnapshot } from '@/hooks/use-kivori';
import { strings } from '@/lib/i18n/strings';
import type { AiSnapshotDto } from '@/lib/ipc/types';
import { AccountCard } from './AccountCard';
import { AddAccount } from './AddAccount';
import { BuoyPreview } from './BuoyPreview';

const t = strings.ai;

/** The time, refreshed often enough for "waiting 3 min" and "resets 14:30" to stay right. */
function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 15_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

function Accounts({ snapshot, now }: { snapshot: AiSnapshotDto; now: number }): ReactElement {
  return (
    <>
      <Card size="sm">
        <CardHeader>
          <CardTitle>{t.online.title}</CardTitle>
          <CardDescription>{t.online.body}</CardDescription>
        </CardHeader>
      </Card>
      {snapshot.accounts.length ? (
        <div className="grid items-start gap-4 lg:grid-cols-2">
          {snapshot.accounts.map((account) => (
            <AccountCard key={account.id} account={account} now={now} />
          ))}
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">{t.empty}</p>
      )}
      <div className="grid items-start gap-4 lg:grid-cols-2">
        <AddAccount />
        <Card size="sm">
          <CardHeader>
            <CardTitle>{t.limits.title}</CardTitle>
          </CardHeader>
          <CardContent>
            <ul className="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
              <li>{t.limits.question}</li>
              <li>{t.limits.approval}</li>
              <li>{t.limits.parallel}</li>
              <li>{t.limits.folders}</li>
              <li>{t.limits.headless}</li>
            </ul>
          </CardContent>
        </Card>
      </div>
    </>
  );
}

/** AI accounts: whose usage and alerts Kivori follows, and what Buoy will show for them. */
export function AiPage(): ReactElement {
  const snapshot = useAiSnapshot();
  const now = useNow();
  return (
    <Page title={t.title} description={t.description}>
      {snapshot ? (
        <PageTabs
          id="ai"
          label={t.tabsLabel}
          tabs={[
            {
              value: 'accounts',
              label: t.tabs.accounts,
              Icon: Bot,
              content: <Accounts snapshot={snapshot} now={now} />,
            },
            {
              value: 'preview',
              label: t.tabs.preview,
              Icon: CircleDot,
              content: <BuoyPreview snapshot={snapshot} now={now} />,
            },
          ]}
        />
      ) : (
        <Skeleton className="h-40 w-full" />
      )}
    </Page>
  );
}
