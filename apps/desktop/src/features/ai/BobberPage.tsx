import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, ReactElement, ReactNode } from 'react';
import { toast } from 'sonner';
import sleepingAsa from '@/assets/solmarin/sleeping.svg?url';
import waitingAsa from '@/assets/solmarin/needs-you.svg?url';
import { SeaDesk } from '@/components/solmarin/SeaDesk';
import { Act, TextAct } from '@/components/solmarin/parts';
import type { PuckEvents, PuckLayout, PuckState } from '@/components/live-device/puck-engine';
import { DEFAULT_SHOT } from '@/components/live-device/shot';
import { useAiSnapshot } from '@/hooks/use-solmarin';
import { useMedia } from '@/hooks/use-media';
import { format, strings } from '@/lib/i18n/strings';
import { isTauri, refreshAiUsage, searchAiAccounts, simulateUsageTap } from '@/lib/ipc';
import {
  AI_ACCOUNTS_MAX,
  type AiAccountDto,
  type AiSnapshotDto,
  type ConnectionStatusDto,
} from '@/lib/ipc/types';
import { canApplyUsageDisplaySettings } from '@/lib/device-support';
import { useTheme } from '@/lib/theme';
import { usageSimulationEnabled } from '@/lib/usage-simulation';
import { DisplaysPanel } from '../usage-display/DisplaysPanel';
import { FrameCanvas, useDeviceScreen } from '../usage-display/device-screen';
import type { UsageDisplaySettings } from '../usage-display/settings';
import { TouchPanel } from '../usage-display/TouchPanel';
import { AccountPanel } from './AccountPanel';
import { AddAccount } from './AddAccount';
import { AlertRefusal } from './AlertDetails';
import { AlertsQuestion } from './AlertsQuestion';
import { BobberScreen, BOBBER_SCREENS, type BobberScreenId } from './BobberScreen';
import { FoldersPanel, HowPanel } from './InfoPanels';
import { LiveBobber, type LiveBobberHandle } from './LiveBobber';
import {
  agents,
  followed,
  displayName,
  duration,
  headline,
  isStale,
  percentLeft,
  outdated,
  suggestNext,
  tokensToday,
  tone,
  when,
  windowName,
  type BobberSnapshot,
} from './bobber';
import { errorText } from './errors';
import { useHookWarnings, type HookWarnings } from './use-hook-warnings';
import { useAlertAttempts } from './use-alert-attempts';
import { useNewestAlert } from './use-newest-alert';

const t = strings.ai;
const p = t.page;

type BobberPanel =
  { kind: 'account'; id: string } | { kind: 'add' | 'how' | 'folders' | 'screens' | 'touch' };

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
  if (!found) {
    if (account.usage.unlimited) return { text: t.usage.noLimit };
    const today = account.usage.tokensToday;
    return { text: today ? tokensToday(today.total) : p.unknown };
  }
  const text = format(t.screen.left, { percent: found.left });
  return isStale(account.usage, now) ? { text } : { text, tone: tone(found.left) };
}

/** The accounts on the left, where the other product has its profiles. */
function AccountList({
  snapshot,
  now,
  picked,
  connected,
  device,
  onPick,
  onOpen,
}: {
  snapshot: AiSnapshotDto;
  now: number;
  picked: string | null;
  /** Usage can be read and accounts changed: a Bobber is on the line. */
  connected: boolean;
  /** The product is a Bobber, so its own settings are listed too. */
  device: boolean;
  onPick: (id: string | null) => void;
  onOpen: (panel: BobberPanel) => void;
}): ReactElement {
  const { accounts, search: found, sessions } = snapshot;
  const waits = (id: string): boolean =>
    sessions.some((session) => session.accountId === id && session.state === 'needsYou');
  const more = (name: string, onClick: () => void): ReactElement => (
    <li>
      <button type="button" className="names__more" onClick={onClick}>
        <span>{name}</span>
      </button>
    </li>
  );
  return (
    <nav className="names" data-page="bobber" aria-label={p.accounts}>
      <ul>
        {connected && accounts.length > 1 ? (
          <li>
            <button type="button" aria-current={picked === null} onClick={() => onPick(null)}>
              <span>{p.lowest}</span>
            </button>
          </li>
        ) : null}
        {accounts.map((account) => {
          const { text, tone: level } = standing(account, now);
          if (!connected) {
            return (
              <li key={account.id} className="names__name" data-testid={`account-${account.id}`}>
                {displayName(account, accounts)}
              </li>
            );
          }
          return (
            <li key={account.id}>
              <button
                type="button"
                className="names__account"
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
        {connected ? (
          <li className="names__status">
            <div role="status">
              {found.state === 'done' ? null : (
                <p className="names__none">
                  {found.state === 'running' ? p.looking : t.search.notStarted}
                </p>
              )}
            </div>
          </li>
        ) : null}
        {device ? more(strings.navigation.displays, () => onOpen({ kind: 'screens' })) : null}
        {device ? more(strings.navigation.touch, () => onOpen({ kind: 'touch' })) : null}
        {connected && found.state !== 'running' ? more(t.search.again, () => search(true)) : null}
        {connected ? more(t.add.title, () => onOpen({ kind: 'add' })) : null}
        {more(t.online.title, () => onOpen({ kind: 'how' }))}
      </ul>
    </nav>
  );
}

/** The big title: what Bobber is showing now, and what it means. */
function heading(
  screen: BobberScreenId,
  snapshot: BobberSnapshot,
  account: AiAccountDto | null,
  picked: string | null,
  now: number,
): { title: string; lines: string[] } {
  const { accounts } = snapshot;
  if (!account) return { title: strings.navigation.bobber, lines: [p.what] };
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
      const today = account.usage.tokensToday;
      const back = found?.window.resetsAt ? when(found.window.resetsAt, now) : null;
      const line = !account.usageEnabled
        ? t.usage.off
        : !found
          ? account.usage.problem
            ? format(t.usage.problem[account.usage.problem], { tool: t.tool[account.provider] })
            : account.usage.unlimited
              ? t.usage.noLimit
              : account.usage.limitsUnavailable
                ? t.usage.limitsUnavailable
                : today
                  ? tokensToday(today.total)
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

/** Bobber's eight screens as words around it. Each shows that screen, with what is on it now. */
function Words({
  snapshot,
  account,
  screen,
  now,
  layout,
  onScreen,
}: {
  snapshot: BobberSnapshot;
  account: AiAccountDto;
  /** The preview that is shown, or `null` while the figure shows the live screen. */
  screen: BobberScreenId | null;
  now: number;
  layout: PuckLayout | null;
  onScreen: (screen: BobberScreenId) => void;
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
  // No plan limit is its own answer, not a reading that is still to come.
  const none = account.usageEnabled && account.usage.unlimited;
  const missing = none ? t.usage.noLimit : t.screen.noReading;
  const values: Record<BobberScreenId, string> = {
    level: found ? format(t.screen.leftNext, { percent: found.left }) : missing,
    // A plan with neither of the two shows the limit it leads with, as on the device.
    detail: windows.length
      ? windows
          .map((window) => format(t.screen.left, { percent: percentLeft(window.usedPercent) }))
          .join(p.and)
      : found
        ? format(t.screen.left, { percent: found.left })
        : missing,
    all: accounts.length === 1 ? p.oneAccount : format(p.accountCount, { count: accounts.length }),
    next: best ? displayName(best.account, accounts) : t.screen.nothingLeft,
    agents: count('working') ? format(p.working, { count: count('working') }) : p.none,
    need: count('needsYou') ? format(p.waitingCount, { count: count('needsYou') }) : p.none,
    done: some('finished'),
    stopped: some('failed'),
  };
  const word = (id: BobberScreenId): ReactElement => (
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

const NEXT: Partial<Record<string, BobberScreenId>> = {
  needsYou: 'need',
  finished: 'done',
  failed: 'stopped',
};

/** Bobber's page: its screen, and the accounts and agents behind it. */
export function BobberPage({
  connection = null,
  connected = true,
  identifying = false,
  preferences,
  warnings,
  aside = null,
  onAsideClose,
  notice = null,
}: {
  connection?: ConnectionStatusDto | null;
  /** A Bobber that can read usage is on the line. */
  connected?: boolean;
  /** Hold open panels while a reconnect is still identifying the device. */
  identifying?: boolean | undefined;
  /** The saved device settings, when the product is a Bobber. */
  preferences?: UsageDisplaySettings | undefined;
  warnings?: HookWarnings | undefined;
  /** A panel opened from outside the page (the device, updates), shown in place of its own. */
  aside?: ReactElement | null;
  onAsideClose?: (() => void) | undefined;
  /** The one message about the app and the device, in place of the hint. */
  notice?: ReactNode;
} = {}): ReactElement {
  const snapshot = useAiSnapshot();
  const now = useNow();
  const figure = useRef<LiveBobberHandle>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [screen, setScreen] = useState<BobberScreenId>('level');
  // A word was chosen: the figure shows that preview instead of what the device shows.
  const [preview, setPreview] = useState(false);
  const [panel, setOwnPanel] = useState<BobberPanel | null>(null);
  const device = useDeviceScreen(connection, !preview);
  const ownWarnings = useHookWarnings();
  const kept = warnings ?? ownWarnings;
  const setPanel = useCallback(
    (next: BobberPanel | null): void => {
      onAsideClose?.();
      setOwnPanel(next);
    },
    [onAsideClose],
  );
  // The question was put away for as long as this page is open.
  const [later, setLater] = useState(false);
  const [sample, setSample] = useState<{ accountId: string; since: number } | null>(null);
  const [layout, setLayout] = useState<PuckLayout | null>(null);
  // Below this the words beside the figure no longer fit next to it.
  const narrow = useMedia('(width < 760px)');
  const compactPanel = useMedia('(width < 900px)');
  const small = narrow || (compactPanel && panel !== null);
  const { resolved } = useTheme();
  const attempts = useAlertAttempts(snapshot?.accounts ?? []);

  // Opening this page is what starts the first search, and a new connection starts one that never
  // finished. Nothing is looked at before.
  const searchState = snapshot?.search.state;
  const generation = connection?.connectionGeneration;
  const asked = useRef<number | null | undefined>(null);
  useEffect(() => {
    if (!connected) {
      asked.current = null;
    } else if (searchState && asked.current !== generation) {
      asked.current = generation;
      if (searchState !== 'done') search(false);
    }
  }, [connected, generation, searchState]);

  const show = useCallback((next: BobberScreenId): void => {
    setSample(null);
    setPreview(true);
    setScreen(next);
  }, []);
  // Something happened to an agent while the page was open: show it, as Bobber will.
  useNewestAlert(snapshot?.sessions, (state) => {
    const next = NEXT[state];
    if (!next) return;
    // The live screen shows it by itself.
    if (!device.picture || preview) show(next);
    figure.current?.hop();
  });

  // A sample alert is drawn like a real one, and is gone with the next screen.
  const shown = useMemo<BobberSnapshot | null>(() => {
    if (!snapshot || !sample) return snapshot;
    const { accountId, since } = sample;
    return {
      accounts: snapshot.accounts,
      sessions: [{ id: 'sample', accountId, state: 'needsYou', since, startedAt: since }],
    };
  }, [snapshot, sample]);

  const state = useMemo<PuckState>(
    () => ({
      dark: resolved === 'dark' || !connected,
      shot: small
        ? { ...DEFAULT_SHOT, above: 66, distance: 560, up: 0 }
        : // A step back when a panel takes room, so the words still fit beside it.
          { ...DEFAULT_SHOT, above: 64, distance: panel ? 820 : 640, up: -0.03 },
    }),
    [resolved, small, panel, connected],
  );

  if (!snapshot || !shown) {
    return (
      <div className="app-body" data-page="bobber">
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
  const account = chosen ?? followed(accounts, now) ?? null;
  const title = connected
    ? heading(screen, shown, account, chosen ? chosen.id : null, now)
    : { title: strings.navigation.bobber, lines: [t.disconnected] };
  const needsYou =
    connected &&
    screen === 'need' &&
    shown.sessions.some((session) => session.state === 'needsYou');
  const live = connected && !preview && device.picture !== null;
  const leftOut = found.unchecked.length + found.costly.length;
  const leftOutText = leftOut === 1 ? p.oneLeftOut : format(p.leftOut, { count: leftOut });

  const pick = (id: string | null): void => {
    setPicked(id);
    show(screen === 'detail' ? 'detail' : 'level');
    // An open account follows the list; any other panel is about something else.
    setPanel(panel?.kind === 'account' && id ? { kind: 'account', id } : null);
  };
  const events: PuckEvents = {
    onFlip: (by) => {
      const at = BOBBER_SCREENS.indexOf(screen) + by + BOBBER_SCREENS.length;
      show(BOBBER_SCREENS[at % BOBBER_SCREENS.length]!);
    },
    onAway: () => setPanel(null),
    onLayout: (next) =>
      setLayout((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next)),
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Escape' && !event.defaultPrevented) setPanel(null);
  };
  const ready = connection?.connection === 'connected' && !!connection.device?.identity?.known;

  const subject = panel?.kind === 'account' ? accounts.find(({ id }) => id === panel.id) : null;
  const close = (): void => setPanel(null);
  const own =
    subject && (connected || identifying) ? (
      <AccountPanel
        key={subject.id}
        account={subject}
        now={now}
        refusal={attempts.refusal(subject.id, 'card')}
        onTryAlerts={() => attempts.begin(subject, 'card')}
        onCloseRefusal={() => attempts.clear(subject.id)}
        onWarning={kept.warn}
        onSample={() => {
          setPicked(subject.id);
          setPreview(true);
          setScreen('need');
          setSample({ accountId: subject.id, since: Date.now() });
          figure.current?.hop();
        }}
        onClose={close}
      />
    ) : panel?.kind === 'add' && (connected || identifying) ? (
      <AddAccount onAdded={close} onClose={close} />
    ) : panel?.kind === 'screens' && preferences ? (
      <DisplaysPanel
        preferences={preferences}
        connected={ready}
        supported={canApplyUsageDisplaySettings(connection)}
        onClose={close}
      />
    ) : panel?.kind === 'touch' && preferences ? (
      <TouchPanel preferences={preferences} onClose={close} />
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
  const beside = aside ?? own;

  const asking = later || !connected ? [] : accounts.filter((one) => one.asksAlerts);
  const updating = connected ? accounts.filter((one) => one.questionUpdate) : [];
  const refusedIn = (source: 'question' | 'update') =>
    accounts.flatMap((one) => {
      const problem = attempts.refusal(one.id, source);
      return problem ? [{ account: one, problem }] : [];
    });
  const refused = refusedIn('question');
  const updateRefused = refusedIn('update');
  const question = asking.length > 0 || refused.length > 0;
  const update = updating.length > 0 || updateRefused.length > 0;
  const nothing = connected && found.state === 'done' && !accounts.length;
  const deviceLine = live ? device.name : device.problem;

  return (
    <div className="app-body" data-page="bobber" data-panel={beside !== null} onKeyDown={onKeyDown}>
      <AccountList
        snapshot={snapshot}
        now={now}
        picked={chosen ? chosen.id : null}
        connected={connected}
        device={preferences !== undefined}
        onPick={pick}
        onOpen={setPanel}
      />
      <main className="desk" data-compact={small}>
        <SeaDesk />
        <div className="desk-head">
          <div>
            <div className="desk-head__title">
              {needsYou ? <img className="asa-notice" src={waitingAsa} alt="" /> : null}
              <div>
                <h1
                  className="big-title"
                  tabIndex={-1}
                  data-page-title
                  data-long={title.title.length > 16}
                >
                  {title.title}
                </h1>
                {title.lines.map((line) => (
                  <p key={line}>{line}</p>
                ))}
              </div>
            </div>
            {connected && accounts.length > 1 ? (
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
          </div>
          {connected && account ? (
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
        <LiveBobber
          ref={figure}
          label={p.figure}
          state={state}
          events={events}
          screen={
            !connected ? (
              <div className="aspect-square w-full" aria-hidden="true" />
            ) : live && device.picture ? (
              <FrameCanvas picture={device.picture} name={device.name} />
            ) : (
              <BobberScreen
                screen={screen}
                snapshot={shown}
                accountId={sample?.accountId ?? chosen?.id ?? null}
                now={now}
              />
            )
          }
        >
          {connected && account ? (
            <Words
              snapshot={shown}
              account={account}
              screen={live ? null : screen}
              now={now}
              layout={small ? null : layout}
              onScreen={show}
            />
          ) : null}
        </LiveBobber>
        {ready && (deviceLine || device.reporting || usageSimulationEnabled()) ? (
          <div className="device-line" data-testid="device-line">
            {deviceLine ? (
              <p role="status">
                {live ? <b>{strings.usageHome.live} </b> : null}
                <span>{deviceLine}</span>
              </p>
            ) : null}
            {preview && device.reporting ? (
              <TextAct
                onClick={() => {
                  setSample(null);
                  setPreview(false);
                }}
              >
                {strings.usageHome.showLive}
              </TextAct>
            ) : null}
            {usageSimulationEnabled() ? (
              <TextAct disabled={!device.reporting} onClick={() => void simulateUsageTap()}>
                {strings.developer.simulatedTap}
              </TextAct>
            ) : null}
          </div>
        ) : null}
        {kept.messages.length ? (
          <div className="note" data-testid="ai-warnings">
            <div>
              {kept.messages.map((message) => (
                <AlertRefusal
                  key={message}
                  title={t.hooks.checkFile}
                  message={message}
                  onClose={() => kept.close(message)}
                />
              ))}
            </div>
          </div>
        ) : null}
        {notice}
        {question ? (
          <AlertsQuestion
            accounts={asking}
            problems={refused}
            onTryAlerts={(one) => attempts.begin(one, 'question')}
            onCloseRefusal={attempts.clear}
            onWarning={kept.warn}
            onLater={() => setLater(true)}
          />
        ) : null}
        {update ? (
          <AlertsQuestion
            updating
            accounts={updating}
            problems={updateRefused}
            onTryAlerts={(one) => attempts.begin(one, 'update')}
            onCloseRefusal={attempts.clear}
            onWarning={kept.warn}
          />
        ) : null}
        {!live ? (
          <p className="hint" role="status">
            <b>{sample ? p.sampleLead : p.previewLead}</b>{' '}
            {found.full
              ? format(t.search.full, { max: AI_ACCOUNTS_MAX })
              : sample
                ? p.sample
                : p.preview}
            {isTauri() ? null : ` ${p.fixedExample}`}
          </p>
        ) : null}
        {question || update || notice ? null : nothing ? (
          <div className="note" role="status" data-testid="note">
            <img className="asa-notice" src={sleepingAsa} alt="" />
            <div className="note__copy">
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
        ) : connected && leftOut ? (
          <button
            type="button"
            className="quiet"
            aria-expanded={panel?.kind === 'folders'}
            onClick={() => setPanel(panel?.kind === 'folders' ? null : { kind: 'folders' })}
          >
            {leftOutText}
          </button>
        ) : null}
      </main>
      {beside}
    </div>
  );
}
