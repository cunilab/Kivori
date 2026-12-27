import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, ReactElement } from 'react';
import { toast } from 'sonner';
import { Act, TextAct } from '@/components/kivori/parts';
import type { PuckEvents, PuckLayout, PuckState } from '@/components/live-device/puck-engine';
import { DEFAULT_SHOT } from '@/components/live-device/shot';
import { useAiSnapshot } from '@/hooks/use-kivori';
import { useMedia } from '@/hooks/use-media';
import { format, strings } from '@/lib/i18n/strings';
import { refreshAiUsage, searchAiAccounts } from '@/lib/ipc';
import { AI_ACCOUNTS_MAX, type AiAccountDto, type AiSnapshotDto } from '@/lib/ipc/types';
import { useTheme } from '@/lib/theme';
import { AccountPanel } from './AccountPanel';
import { AddAccount } from './AddAccount';
import { AlertsQuestion } from './AlertsQuestion';
import { BuoyScreen, BUOY_SCREENS, type BuoyScreenId } from './BuoyScreen';
import { FoldersPanel, HowPanel } from './InfoPanels';
import { LiveBuoy, type LiveBuoyHandle } from './LiveBuoy';
import {
  agents,
  closestToEmpty,
  displayName,
  duration,
  headline,
  isStale,
  percentLeft,
  outdated,
  suggestNext,
  tone,
  when,
  windowName,
  type BuoySnapshot,
} from './buoy';
import { errorText } from './errors';
import { useAlertAttempts } from './use-alert-attempts';
import { useNewestAlert } from './use-newest-alert';

const t = strings.ai;
const p = t.page;

type BuoyPanel = { kind: 'account'; id: string } | { kind: 'add' | 'how' | 'folders' };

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

/** What an account has left, for the list: a number, or why there is none. */
function standing(account: AiAccountDto, now: number): { text: string; tone?: string } {
  if (!account.usageEnabled) return { text: p.off };
  const found = headline(account.usage, now);
  if (!found) return { text: p.unknown };
  const text = format(t.screen.left, { percent: found.left });
  return isStale(account.usage, now) ? { text } : { text, tone: tone(found.left) };
}

/** The accounts on the left, where the other product has its profiles. */
function AccountList({
  snapshot,
  now,
  picked,
  onPick,
  onOpen,
}: {
  snapshot: AiSnapshotDto;
  now: number;
  picked: string | null;
  onPick: (id: string | null) => void;
  onOpen: (panel: BuoyPanel) => void;
}): ReactElement {
  const { accounts, search: found, sessions } = snapshot;
  const waits = (id: string): boolean =>
    sessions.some((session) => session.accountId === id && session.state === 'needsYou');
  return (
    <nav className="names" data-page="buoy" aria-label={p.accounts}>
      <ul>
        {accounts.length > 1 ? (
          <li>
            <button type="button" aria-current={picked === null} onClick={() => onPick(null)}>
              <span>{p.lowest}</span>
            </button>
          </li>
        ) : null}
        {accounts.map((account) => {
          const { text, tone: level } = standing(account, now);
          return (
            <li key={account.id}>
              <button
                type="button"
                data-testid={`account-${account.id}`}
                aria-current={picked === account.id}
                title={format(t.accountTitle, {
                  tool: t.tool[account.provider],
                  name: account.name,
                })}
                onClick={() => onPick(account.id)}
              >
                <span>{displayName(account, accounts)}</span>{' '}
                {waits(account.id) ? (
                  <>
                    <span className="dot" data-tone="wait" aria-hidden="true" />
                    <span className="sr-only">{t.screen.needsYou}</span>{' '}
                  </>
                ) : null}
                <small className="names__value" data-tone={level}>
                  {text}
                </small>
              </button>
            </li>
          );
        })}
        <li className="names__status">
          <div role="status">
            {found.state === 'done' ? null : <p className="names__none">{p.looking}</p>}
          </div>
        </li>
        {found.state === 'done' ? (
          <li>
            <button type="button" className="names__more" onClick={() => search(true)}>
              <span>{t.search.again}</span>
            </button>
          </li>
        ) : null}
        <li>
          <button type="button" className="names__more" onClick={() => onOpen({ kind: 'add' })}>
            <span>{t.add.title}</span>
          </button>
        </li>
        <li>
          <button type="button" className="names__more" onClick={() => onOpen({ kind: 'how' })}>
            <span>{t.online.title}</span>
          </button>
        </li>
      </ul>
    </nav>
  );
}

/** The big title: what Buoy is showing now, and what it means. */
function heading(
  screen: BuoyScreenId,
  snapshot: BuoySnapshot,
  account: AiAccountDto | null,
  picked: string | null,
  now: number,
): { title: string; lines: string[] } {
  const { accounts } = snapshot;
  if (!account) return { title: strings.navigation.buoy, lines: [p.what] };
  const list = agents(snapshot);
  const event =
    screen === 'need'
      ? list
          .filter(({ session }) => session.state === 'needsYou')
          .sort((a, b) => a.session.since - b.session.since)[0]
      : screen === 'done' || screen === 'stopped'
        ? list.find(({ session }) => session.state === (screen === 'done' ? 'finished' : 'failed'))
        : undefined;
  if (event) {
    const time = duration(now - event.session.since);
    return {
      title: displayName(event.account, accounts),
      lines:
        screen === 'need'
          ? [format(p.waiting, { time }), p.answer]
          : [format(screen === 'done' ? p.finished : p.stopped, { time })],
    };
  }
  switch (screen) {
    case 'all':
      return { title: t.preview.screens.all, lines: [p.all] };
    case 'agents':
      return { title: t.preview.screens.agents, lines: [list.length ? p.agents : p.noAgents] };
    case 'next': {
      const best = suggestNext(accounts, now);
      return best
        ? { title: displayName(best.account, accounts), lines: [p.next] }
        : { title: t.screen.nothingLeft, lines: [p.noNext] };
    }
    default: {
      const found = account.usageEnabled ? headline(account.usage, now) : null;
      const window = found ? windowName(found.window) : '';
      const back = found?.window.resetsAt ? when(found.window.resetsAt, now) : null;
      const line = !account.usageEnabled
        ? t.usage.off
        : !found
          ? account.usage.problem
            ? format(t.usage.problem[account.usage.problem], { tool: t.tool[account.provider] })
            : t.usage.never
          : found.left === 0
            ? back
              ? format(p.usedUp, { window, when: back })
              : format(p.usedUpPlain, { window })
            : format(back ? p.left : p.leftPlain, {
                percent: found.left,
                window,
                when: back ?? '',
              });
      const why = picked === null && accounts.length > 1 ? [p.first] : [];
      return { title: displayName(account, accounts), lines: [line, ...why] };
    }
  }
}

/** Buoy's eight screens as words around it. Each shows that screen, with what is on it now. */
function Words({
  snapshot,
  account,
  screen,
  now,
  layout,
  onScreen,
}: {
  snapshot: BuoySnapshot;
  account: AiAccountDto;
  screen: BuoyScreenId;
  now: number;
  layout: PuckLayout | null;
  onScreen: (screen: BuoyScreenId) => void;
}): ReactElement {
  const { accounts, sessions } = snapshot;
  const count = (state: string): number =>
    sessions.filter((session) => session.state === state).length;
  const some = (state: string): string =>
    count(state) ? format(p.some, { count: count(state) }) : p.none;
  const found = account.usageEnabled ? headline(account.usage, now) : null;
  const windows = account.usageEnabled
    ? account.usage.windows.filter(
        (window) =>
          (window.kind === 'fiveHour' || window.kind === 'weekly') && !outdated(window, now),
      )
    : [];
  const best = suggestNext(accounts, now);
  const values: Record<BuoyScreenId, string> = {
    level: found ? format(t.screen.leftNext, { percent: found.left }) : t.screen.noReading,
    detail: windows.length
      ? windows
          .map((window) => format(t.screen.left, { percent: percentLeft(window.usedPercent) }))
          .join(p.and)
      : t.screen.noReading,
    all: accounts.length === 1 ? p.oneAccount : format(p.accountCount, { count: accounts.length }),
    next: best ? displayName(best.account, accounts) : t.screen.nothingLeft,
    agents: count('working') ? format(p.working, { count: count('working') }) : p.none,
    need: count('needsYou') ? format(p.waitingCount, { count: count('needsYou') }) : p.none,
    done: some('finished'),
    stopped: some('failed'),
  };
  const word = (id: BuoyScreenId): ReactElement => (
    <button
      key={id}
      type="button"
      className="word"
      data-testid={`word-${id}`}
      aria-pressed={screen === id}
      onClick={() => onScreen(id)}
    >
      <small>{t.preview.screens[id]}</small> <b>{values[id]}</b>
    </button>
  );
  return (
    <div className="words" role="group" aria-label={t.preview.screenLabel}>
      <div
        className="words__knob"
        style={layout ? { left: layout.left.x - 14, top: layout.left.y } : undefined}
      >
        {(['level', 'detail', 'all', 'next'] as const).map(word)}
      </div>
      <div
        className="words__screen"
        style={layout ? { left: layout.right.x + 14, top: layout.right.y } : undefined}
      >
        {(['agents', 'need', 'done', 'stopped'] as const).map(word)}
      </div>
    </div>
  );
}

const NEXT: Partial<Record<string, BuoyScreenId>> = {
  needsYou: 'need',
  finished: 'done',
  failed: 'stopped',
};

/** Buoy's page: its screen as it will be, and the accounts and agents behind it. */
export function BuoyPage(): ReactElement {
  const snapshot = useAiSnapshot();
  const now = useNow();
  const figure = useRef<LiveBuoyHandle>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [screen, setScreen] = useState<BuoyScreenId>('level');
  const [panel, setPanel] = useState<BuoyPanel | null>(null);
  // The question was put away for as long as this page is open.
  const [later, setLater] = useState(false);
  const [sample, setSample] = useState<{ accountId: string; since: number } | null>(null);
  const [layout, setLayout] = useState<PuckLayout | null>(null);
  const small = useMedia('(width < 640px)');
  const { resolved } = useTheme();
  const attempts = useAlertAttempts(snapshot?.accounts ?? []);

  const never = snapshot?.search.state === 'never';
  // Opening this page is what starts the first search. Nothing is looked at before.
  useEffect(() => {
    if (never) search(false);
  }, [never]);

  const show = useCallback((next: BuoyScreenId): void => {
    setSample(null);
    setScreen(next);
  }, []);
  // Something happened to an agent while the page was open: show it, as Buoy will.
  useNewestAlert(snapshot?.sessions, (state) => {
    const next = NEXT[state];
    if (!next) return;
    show(next);
    figure.current?.hop();
  });

  // A sample alert is drawn like a real one, and is gone with the next screen.
  const shown = useMemo<BuoySnapshot | null>(() => {
    if (!snapshot || !sample) return snapshot;
    const { accountId, since } = sample;
    return {
      accounts: snapshot.accounts,
      sessions: [{ id: 'sample', accountId, state: 'needsYou', since, startedAt: since }],
    };
  }, [snapshot, sample]);

  const state = useMemo<PuckState>(
    () => ({
      dark: resolved === 'dark',
      shot: small
        ? { ...DEFAULT_SHOT, above: 66, distance: 560, up: 0 }
        : // A step back when a panel takes room, so the words still fit beside it.
          { ...DEFAULT_SHOT, above: 64, distance: panel ? 820 : 640, up: -0.03 },
    }),
    [resolved, small, panel],
  );

  if (!snapshot || !shown) {
    return (
      <div className="app-body" data-page="buoy">
        <main className="desk">
          <div className="desk-head">
            <p role="status">{p.loading}</p>
          </div>
        </main>
      </div>
    );
  }

  const { accounts, search: found } = snapshot;
  const chosen = accounts.find(({ id }) => id === picked);
  const account = chosen ?? closestToEmpty(accounts, now)?.account ?? accounts[0] ?? null;
  const title = heading(screen, shown, account, chosen ? chosen.id : null, now);
  const leftOut = found.unchecked.length + found.costly.length;
  const leftOutText = leftOut === 1 ? p.oneLeftOut : format(p.leftOut, { count: leftOut });

  const pick = (id: string | null): void => {
    setPicked(id);
    if (screen !== 'level' && screen !== 'detail') show('level');
    else setSample(null);
    // An open account follows the list; any other panel is about something else.
    setPanel((open) => (open?.kind === 'account' && id ? { kind: 'account', id } : null));
  };
  const events: PuckEvents = {
    onFlip: (by) => {
      const at = BUOY_SCREENS.indexOf(screen) + by + BUOY_SCREENS.length;
      show(BUOY_SCREENS[at % BUOY_SCREENS.length]!);
    },
    onAway: () => setPanel(null),
    onLayout: (next) =>
      setLayout((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next)),
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Escape' && !event.defaultPrevented) setPanel(null);
  };

  const subject = panel?.kind === 'account' ? accounts.find(({ id }) => id === panel.id) : null;
  const close = (): void => setPanel(null);
  const beside = subject ? (
    <AccountPanel
      key={subject.id}
      account={subject}
      now={now}
      refusal={attempts.refusal(subject.id, 'card')}
      onTryAlerts={() => attempts.begin(subject, 'card')}
      onCloseRefusal={() => attempts.clear(subject.id)}
      onSample={() => {
        setPicked(subject.id);
        setScreen('need');
        setSample({ accountId: subject.id, since: Date.now() });
        figure.current?.hop();
      }}
      onClose={close}
    />
  ) : panel?.kind === 'add' ? (
    <AddAccount onAdded={close} onClose={close} />
  ) : panel?.kind === 'how' ? (
    <HowPanel onClose={close} />
  ) : panel?.kind === 'folders' ? (
    <FoldersPanel
      search={found}
      onAgain={() => search(true)}
      onAdd={() => setPanel({ kind: 'add' })}
      onClose={close}
    />
  ) : null;

  const asking = later ? [] : accounts.filter((one) => one.asksAlerts);
  const refused = accounts.flatMap((one) => {
    const problem = attempts.refusal(one.id, 'question');
    return problem ? [{ account: one, problem }] : [];
  });
  const nothing = found.state === 'done' && !accounts.length;

  return (
    <div className="app-body" data-page="buoy" data-panel={beside !== null} onKeyDown={onKeyDown}>
      <AccountList
        snapshot={snapshot}
        now={now}
        picked={chosen ? chosen.id : null}
        onPick={pick}
        onOpen={setPanel}
      />
      <main className="desk">
        <div className="desk-head">
          <div>
            <h1 className="big-title" tabIndex={-1} data-page-title>
              {title.title}
            </h1>
            {accounts.length > 1 ? (
              <select
                aria-label={t.preview.account}
                value={chosen?.id ?? ''}
                onChange={(event) => pick(event.target.value || null)}
              >
                <option value="">{p.lowest}</option>
                {accounts.map((one) => (
                  <option key={one.id} value={one.id}>
                    {displayName(one, accounts)}
                  </option>
                ))}
              </select>
            ) : null}
            {title.lines.map((line) => (
              <p key={line}>{line}</p>
            ))}
          </div>
          {account ? (
            <div className="desk-head__acts">
              <TextAct
                disabled={!account.usageEnabled || account.usage.reading}
                onClick={() =>
                  void refreshAiUsage(account.id).catch((error: unknown) =>
                    toast.error(errorText(error)),
                  )
                }
              >
                {account.usage.reading ? p.reading : p.read}
              </TextAct>
              <TextAct onClick={() => setPanel({ kind: 'account', id: account.id })}>
                {p.edit}
              </TextAct>
            </div>
          ) : null}
        </div>
        <LiveBuoy
          ref={figure}
          label={p.figure}
          state={state}
          events={events}
          screen={
            <BuoyScreen
              screen={screen}
              snapshot={shown}
              accountId={sample?.accountId ?? chosen?.id ?? null}
              now={now}
            />
          }
        >
          {account ? (
            <Words
              snapshot={shown}
              account={account}
              screen={screen}
              now={now}
              layout={small ? null : layout}
              onScreen={show}
            />
          ) : null}
        </LiveBuoy>
        {asking.length || refused.length ? (
          <AlertsQuestion
            accounts={asking}
            problems={refused}
            onTryAlerts={(one) => attempts.begin(one, 'question')}
            onCloseRefusal={attempts.clear}
            onLater={() => setLater(true)}
          />
        ) : nothing ? (
          <div className="note" role="status" data-testid="note">
            <div>
              <b>{p.noneTitle}</b>
              {leftOut ? leftOutText : t.search.none}
            </div>
            <div className="note__acts">
              <Act main onClick={() => setPanel({ kind: 'add' })}>
                {t.add.title}
              </Act>
              {leftOut ? (
                <Act onClick={() => setPanel({ kind: 'folders' })}>{p.seeFolders}</Act>
              ) : null}
            </div>
          </div>
        ) : (
          <>
            <p className="hint" role="status">
              <b>{sample ? p.sampleLead : p.previewLead}</b>{' '}
              {found.full
                ? format(t.search.full, { max: AI_ACCOUNTS_MAX })
                : sample
                  ? p.sample
                  : p.preview}
            </p>
            {leftOut ? (
              <button
                type="button"
                className="quiet"
                aria-expanded={panel?.kind === 'folders'}
                onClick={() => setPanel(panel?.kind === 'folders' ? null : { kind: 'folders' })}
              >
                {leftOutText}
              </button>
            ) : null}
          </>
        )}
      </main>
      {beside}
    </div>
  );
}
