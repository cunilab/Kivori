import { Fragment, useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { Bot, CircleDot } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@kivori/ui/components/button';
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
import { format, strings } from '@/lib/i18n/strings';
import { searchAiAccounts } from '@/lib/ipc';
import { AI_ACCOUNTS_MAX, type AiAccountDto, type AiSnapshotDto } from '@/lib/ipc/types';
import { AccountCard } from './AccountCard';
import { AddAccount } from './AddAccount';
import { AlertRefusal } from './AlertDetails';
import { AlertsQuestion } from './AlertsQuestion';
import { BuoyPreview } from './BuoyPreview';
import { errorText, needsRecovery } from './errors';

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

const search = (again: boolean): void => {
  searchAiAccounts(again).catch((error: unknown) => toast.error(errorText(error)));
};

/** How the search for signed-in tools stands, and "Look again". */
function Search({ snapshot }: { snapshot: AiSnapshotDto }): ReactElement {
  const { state, unchecked, costly, full } = snapshot.search;
  const done = state === 'done';
  const unclear = [
    { folders: unchecked, why: t.search.unchecked },
    { folders: costly, why: t.search.costly },
  ].filter((group) => group.folders.length);
  return (
    <div className="space-y-2 text-sm text-muted-foreground">
      <div role="status" className="space-y-1">
        {state === 'running' ? <p>{t.search.looking}</p> : null}
        {state === 'never' ? <p>{t.search.notStarted}</p> : null}
        {done && !snapshot.accounts.length && !unclear.length ? <p>{t.search.none}</p> : null}
        {done
          ? unclear.map(({ folders, why }) => (
              <Fragment key={why}>
                <p className="text-warning">{why}</p>
                <ul className="list-disc pl-5 wrap-anywhere">
                  {folders.map((folder) => (
                    <li key={folder}>{folder}</li>
                  ))}
                </ul>
              </Fragment>
            ))
          : null}
        {done && full ? (
          <p className="text-warning">{format(t.search.full, { max: AI_ACCOUNTS_MAX })}</p>
        ) : null}
      </div>
      {state !== 'running' ? (
        <Button size="sm" variant="outline" onClick={() => search(true)}>
          {t.search.again}
        </Button>
      ) : null}
    </div>
  );
}

type AlertAttempt = Pick<AiAccountDto, 'id' | 'alertsEnabled'> & {
  source: 'card' | 'question' | 'update';
  problem: string | null;
};

function Accounts({
  snapshot,
  now,
  onWarning,
}: {
  snapshot: AiSnapshotDto;
  now: number;
  onWarning: (error: unknown) => boolean;
}): ReactElement {
  const { accounts } = snapshot;
  const [byHand, setByHand] = useState(false);
  const [attempts, setAttempts] = useState<AlertAttempt[]>([]);
  // Drop attempts once the account or the operation they belong to is gone.
  const current = attempts.filter((attempt) =>
    accounts.some(
      ({ id, alertsEnabled, questionUpdate }) =>
        id === attempt.id &&
        alertsEnabled === attempt.alertsEnabled &&
        (attempt.source !== 'update' || questionUpdate),
    ),
  );
  if (current.length !== attempts.length) setAttempts(current);

  const clearAttempt = (id: string): void => {
    setAttempts((previous) => previous.filter((attempt) => attempt.id !== id));
  };
  const beginAttempt = (
    { id, alertsEnabled }: AiAccountDto,
    source: AlertAttempt['source'],
  ): ((problem: string) => void) => {
    const started: AlertAttempt = { id, alertsEnabled, source, problem: null };
    setAttempts((previous) => [...previous.filter((attempt) => attempt.id !== id), started]);
    return (problem) => {
      // A retry from either place replaces this attempt, so its late answer is dropped.
      setAttempts((previous) =>
        previous.map((attempt) => (attempt === started ? { ...started, problem } : attempt)),
      );
    };
  };

  return (
    <>
      <Card size="sm">
        <CardHeader>
          <CardTitle>{t.online.title}</CardTitle>
          <CardDescription>{t.online.body}</CardDescription>
        </CardHeader>
      </Card>
      <Search snapshot={snapshot} />
      {(['question', 'update'] as const).map((source) => (
        <AlertsQuestion
          key={source}
          updating={source === 'update'}
          accounts={accounts.filter((account) =>
            source === 'update' ? account.questionUpdate : account.asksAlerts,
          )}
          problems={accounts.flatMap((account) => {
            const problem = current.find(
              (attempt) => attempt.id === account.id && attempt.source === source,
            )?.problem;
            return problem ? [{ account, problem }] : [];
          })}
          onTryAlerts={(account) => beginAttempt(account, source)}
          onCloseRefusal={clearAttempt}
          onWarning={onWarning}
        />
      ))}
      {accounts.length ? (
        <p id="ai-test-alert-help" className="text-sm text-muted-foreground">
          {t.testAlert.help}
        </p>
      ) : null}
      {accounts.length ? (
        <div className="grid items-start gap-4 lg:grid-cols-2">
          {accounts.map((account) => (
            <AccountCard
              key={account.id}
              account={account}
              now={now}
              refusal={
                current.find(({ id, source }) => id === account.id && source === 'card')?.problem ??
                null
              }
              onTryAlerts={() => beginAttempt(account, 'card')}
              onCloseRefusal={() => clearAttempt(account.id)}
              onWarning={onWarning}
            />
          ))}
        </div>
      ) : null}
      <div className="grid items-start gap-4 lg:grid-cols-2">
        {byHand ? (
          <AddAccount />
        ) : (
          <Button
            size="sm"
            variant="ghost"
            className="justify-self-start"
            onClick={() => setByHand(true)}
          >
            {t.search.byHand}
          </Button>
        )}
        <Card size="sm">
          <CardHeader>
            <CardTitle>{t.limits.title}</CardTitle>
          </CardHeader>
          <CardContent>
            <ul className="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
              <li>{t.limits.question}</li>
              <li>{t.limits.approval}</li>
              <li>{t.limits.antigravity}</li>
              <li>{t.limits.copilot}</li>
              <li>{t.limits.programExit}</li>
              <li>{t.limits.parallel}</li>
              <li>{t.limits.folders}</li>
              <li>{t.limits.headless}</li>
              <li>{t.limits.restartAgents}</li>
            </ul>
          </CardContent>
        </Card>
      </div>
    </>
  );
}

/** Keep replacement warnings for this app session, even if the account or page is closed. */
export function useHookWarnings(): {
  messages: string[];
  warn: (error: unknown) => boolean;
  close: (message: string) => void;
} {
  const [messages, setMessages] = useState<string[]>([]);
  return {
    messages,
    warn: (error) => {
      if (!needsRecovery(error)) return false;
      const message = errorText(error);
      setMessages((previous) => (previous.includes(message) ? previous : [...previous, message]));
      return true;
    },
    close: (message) => setMessages((previous) => previous.filter((part) => part !== message)),
  };
}

/** AI accounts and a preview of the usage and alerts Kivori follows. */
export function AiPage({
  connected = true,
  generation,
  warnings,
}: {
  connected?: boolean;
  generation?: number | undefined;
  warnings?: ReturnType<typeof useHookWarnings>;
} = {}): ReactElement {
  const localWarnings = useHookWarnings();
  const { messages, warn, close } = warnings ?? localWarnings;
  const snapshot = useAiSnapshot();
  const now = useNow();
  const asked = useRef<number | null | undefined>(null);
  const searchState = snapshot?.search.state;
  // Opening this page is what starts the first search. Nothing is looked at before.
  useEffect(() => {
    if (!connected) {
      asked.current = null;
    } else if (searchState && asked.current !== generation) {
      asked.current = generation;
      if (searchState !== 'done') search(false);
    }
  }, [connected, generation, searchState]);
  return (
    <Page title={t.title} description={t.description}>
      {messages.length ? (
        <Card size="sm">
          <CardContent className="space-y-2">
            {messages.map((message) => (
              <AlertRefusal
                key={message}
                title={t.hooks.checkFile}
                message={message}
                onClose={() => close(message)}
              />
            ))}
          </CardContent>
        </Card>
      ) : null}
      {!connected ? (
        <Card>
          <CardHeader>
            <CardDescription>{t.disconnected}</CardDescription>
          </CardHeader>
          {snapshot?.accounts.length ? (
            <CardContent>
              <ul className="space-y-2 text-sm">
                {snapshot.accounts.map((account) => (
                  <li key={account.id}>{account.name}</li>
                ))}
              </ul>
            </CardContent>
          ) : null}
        </Card>
      ) : snapshot ? (
        <PageTabs
          id="ai"
          label={t.tabsLabel}
          tabs={[
            {
              value: 'accounts',
              label: t.tabs.accounts,
              Icon: Bot,
              content: <Accounts snapshot={snapshot} now={now} onWarning={warn} />,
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
