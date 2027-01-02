// Derives the display data from a snapshot independently of React.

import { format, strings } from '@/lib/i18n/strings';
import type {
  AiAccountDto,
  AiSessionDto,
  AiSnapshotDto,
  AiUsageDto,
  AiWindowDto,
} from '@/lib/ipc/types';

const t = strings.ai;

/** The part of the snapshot used by the usage display. */
export type BobberSnapshot = Pick<AiSnapshotDto, 'accounts' | 'sessions'>;

/**
 * Whole percent left. Rounded down so a screen never promises more than there is, but never down to
 * 0 while something is left: 0 means "used up".
 */
export function percentLeft(usedPercent: number): number {
  const left = Math.min(100, Math.max(0, 100 - usedPercent));
  return left > 0 && left < 1 ? 1 : Math.floor(left);
}

/**
 * A window whose reset time has passed describes a limit that no longer applies: what is left of it
 * is not known, so it is neither shown as current nor taken to be unused. A kept reading can get
 * there.
 */
export function outdated(window: AiWindowDto, now: number): boolean {
  return window.resetsAt !== null && window.resetsAt <= now;
}

export function hasOutdated(usage: AiUsageDto, now: number): boolean {
  return usage.windows.some((window) => outdated(window, now));
}

export interface Headline {
  left: number;
  window: AiWindowDto;
}

/**
 * The one number a screen leads with: the tighter of the 5-hour and the all-models weekly limit.
 * This is the only place that choice is made. Narrower (`scoped`) limits are not used, and `other`
 * windows only when a plan has neither of the two.
 */
export function headline(usage: AiUsageDto, now: number): Headline | null {
  const fresh = usage.windows.filter((window) => !outdated(window, now));
  const main = fresh.filter((window) =>
    ['fiveHour', 'weekly', 'monthly', 'budget'].includes(window.kind),
  );
  const candidates = main.length ? main : fresh.filter((window) => window.kind === 'other');
  let best: Headline | null = null;
  for (const window of candidates) {
    const left = percentLeft(window.usedPercent);
    // On a tie, the one that comes back later is the one you are waiting for.
    const order = !best
      ? -1
      : main.length && window.label && best.window.label
        ? best.window.usedPercent - window.usedPercent
        : left - best.left;
    if (
      order < 0 ||
      (order === 0 && best && (window.resetsAt ?? 0) > (best.window.resetsAt ?? 0))
    ) {
      best = { left, window };
    }
  }
  return best;
}

/** True when the numbers are not from a successful, current read. */
export function isStale(usage: AiUsageDto, now: number): boolean {
  return usage.stale || usage.problem !== null || hasOutdated(usage, now);
}

export function windowName(window: AiWindowDto): string {
  if (window.kind === 'fiveHour' || window.kind === 'weekly' || window.kind === 'monthly') {
    const label = t.window[window.kind];
    return window.label ? format(t.window.group, { name: window.label, window: label }) : label;
  }
  if (window.kind === 'budget') return t.window.budget;
  if (window.kind === 'scoped') return format(t.window.scoped, { name: window.label ?? '?' });
  const minutes = window.windowMinutes;
  if (!minutes) return t.window.other;
  if (minutes % 1440 === 0) return format(t.window.days, { count: minutes / 1440 });
  if (minutes % 60 === 0) return format(t.window.hours, { count: minutes / 60 });
  return format(t.window.minutes, { count: minutes });
}

export function tokensToday(count: number): string {
  return format(t.usage.tokensToday, { count: count.toLocaleString() });
}

export function unmetered(account: AiAccountDto | undefined): number | undefined {
  return account?.usageEnabled &&
    account.usage.unlimited &&
    !account.usage.stale &&
    !account.usage.tokensStale
    ? account.usage.tokensToday?.total
    : undefined;
}

export type Tone = 'green' | 'amber' | 'red';

export function tone(left: number): Tone {
  return left <= 5 ? 'red' : left <= 20 ? 'amber' : 'green';
}

const DAY = 24 * 60 * 60 * 1000;

/** When a limit comes back: a clock time today, a weekday this week, a date after that. */
export function when(at: number, now: number): string {
  const date = new Date(at);
  const distance = Math.abs(at - now);
  if (distance < DAY) {
    return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
  }
  if (distance < 7 * DAY) return date.toLocaleDateString('en-GB', { weekday: 'short' });
  return date.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
}

export function duration(milliseconds: number): string {
  const minutes = Math.floor(Math.max(0, milliseconds) / 60_000);
  if (minutes < 1) return t.time.underMinute;
  if (minutes < 60) return format(t.time.minutes, { minutes });
  return format(t.time.hours, { hours: Math.floor(minutes / 60), minutes: minutes % 60 });
}

/** The name on screens: the tool, plus the account's own name when there are two of that tool. */
export function displayName(account: AiAccountDto, accounts: readonly AiAccountDto[]): string {
  const tool = t.short[account.provider];
  const twins = accounts.filter((other) => other.provider === account.provider).length > 1;
  return twins ? `${tool} ${account.name}` : tool;
}

export interface Reading {
  account: AiAccountDto;
  headline: Headline;
  stale: boolean;
}

/** Accounts that have a number to show, in their listed order. */
export function readings(accounts: readonly AiAccountDto[], now: number): Reading[] {
  return accounts.flatMap((account) => {
    const found = account.usageEnabled ? headline(account.usage, now) : null;
    return found ? [{ account, headline: found, stale: isStale(account.usage, now) }] : [];
  });
}

/** Current readings before old ones. */
function preferred(list: Reading[]): Reading[] {
  const current = list.filter((reading) => !reading.stale);
  return current.length ? current : list;
}

export function closestToEmpty(accounts: readonly AiAccountDto[], now: number): Reading | null {
  return preferred(readings(accounts, now)).reduce<Reading | null>(
    (best, next) => (!best || next.headline.left < best.headline.left ? next : best),
    null,
  );
}

/**
 * The account shown while nobody has picked one: the one closest to running out. Without any number
 * it is the first with something to show, else the first. The device's firmware follows the same
 * rule itself, and both are tested with one set of cases.
 */
export function followed(accounts: readonly AiAccountDto[], now: number): AiAccountDto | undefined {
  return (
    closestToEmpty(accounts, now)?.account ??
    accounts.find(
      (account) =>
        account.usageEnabled &&
        (unmetered(account) !== undefined || account.usage.limitsUnavailable),
    ) ??
    accounts[0]
  );
}

/**
 * The account with the most left, from current readings only. It is a suggestion to show; nothing
 * switches accounts.
 */
export function suggestNext(accounts: readonly AiAccountDto[], now: number): Reading | null {
  return readings(accounts, now)
    .filter((reading) => !reading.stale && reading.headline.left > 0)
    .reduce<Reading | null>(
      (best, next) => (!best || next.headline.left > best.headline.left ? next : best),
      null,
    );
}

export interface Agent {
  session: AiSessionDto;
  account: AiAccountDto;
}

const URGENCY = { needsYou: 0, failed: 1, working: 2, finished: 3, idle: 4 } as const;

/** Sessions with their accounts, what needs attention first. */
export function agents(snapshot: BobberSnapshot): Agent[] {
  const accounts = new Map(snapshot.accounts.map((account) => [account.id, account]));
  return snapshot.sessions
    .flatMap((session) => {
      const account = accounts.get(session.accountId);
      return account ? [{ session, account }] : [];
    })
    .sort(
      (a, b) =>
        URGENCY[a.session.state] - URGENCY[b.session.state] || b.session.since - a.session.since,
    );
}
