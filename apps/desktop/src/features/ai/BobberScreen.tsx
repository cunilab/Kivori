// The preview in Bobber's figure is the picture a Bobber would draw itself, made by its renderer.
// The words here say what is in that picture, for a screen reader.

import { useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { blitRgba } from '@/lib/canvas/blit';
import { format, strings } from '@/lib/i18n/strings';
import { getPreviewScreen } from '@/lib/ipc';
import {
  PREVIEW_DIM,
  type AiAccountDto,
  type AiSessionState,
  type AiWindowKind,
  type BobberScreenId,
  type ScreenPreview,
} from '@/lib/ipc/types';
import {
  agents,
  followed,
  displayName,
  duration,
  hasOutdated,
  headline,
  isStale,
  outdated,
  percentLeft,
  readings,
  suggestNext,
  tokensToday,
  unmetered,
  when,
  windowName,
  type Agent,
  type BobberSnapshot,
} from './bobber';

export type { BobberScreenId };

export const BOBBER_SCREENS: readonly BobberScreenId[] = [
  'level',
  'detail',
  'all',
  'agents',
  'need',
  'done',
  'stopped',
  'next',
];

const t = strings.ai.screen;
/** Rows on one page of the device's account and agent lists. */
const PAGE = 3;
const MINUTE = 60_000;

/** What one screen shows: the account the renderer is asked for, and the words in the picture. */
interface Shown {
  account: string | null;
  words: string[];
}

/** Why there is no number: nothing was read yet, or what was read has run out of date. */
function missing(accounts: readonly AiAccountDto[], now: number): string {
  const ended = accounts.some((account) => account.usageEnabled && hasOutdated(account.usage, now));
  return ended ? t.outOfDate : t.noReading;
}

/** An account whose sign-in has no limits to show, or does not report them. */
function limitless(
  account: AiAccountDto,
  accounts: readonly AiAccountDto[],
  now: number,
): string[] | null {
  const name = displayName(account, accounts);
  if (account.usageEnabled && account.usage.limitsUnavailable) {
    const last = headline(account.usage, now);
    const today = account.usage.tokensStale ? undefined : account.usage.tokensToday?.total;
    return [
      name,
      strings.ai.usage.limitsUnavailable,
      ...(last ? [format(t.left, { percent: last.left })] : []),
      ...(today === undefined ? [] : [tokensToday(today)]),
    ];
  }
  const tokens = unmetered(account);
  return tokens === undefined ? null : [name, strings.ai.usage.noLimit, tokensToday(tokens)];
}

function sea(
  account: AiAccountDto | undefined,
  accounts: readonly AiAccountDto[],
  now: number,
): string[] {
  if (!account) return [t.noReading];
  const special = limitless(account, accounts, now);
  if (special) return special;
  const reading = readings([account], now)[0];
  if (!reading) return [missing([account], now)];
  const { window, left } = reading.headline;
  const words = [
    format(t.left, { percent: left }),
    displayName(account, accounts),
    windowName(window),
  ];
  if (reading.stale) return [...words, t.old];
  // The picture names the other of the two limits under the account.
  const pair = { weekly: 'fiveHour', fiveHour: 'weekly' } as Partial<Record<AiWindowKind, string>>;
  const other = account.usage.windows.find(
    (next) => next.kind === pair[window.kind] && !outdated(next, now),
  );
  return other
    ? [
        ...words,
        `${windowName(other)} ${format(t.left, { percent: percentLeft(other.usedPercent) })}`,
      ]
    : words;
}

function rings(
  account: AiAccountDto | undefined,
  accounts: readonly AiAccountDto[],
  now: number,
): string[] {
  if (!account) return [t.noReading];
  const special = limitless(account, accounts, now);
  if (special) return special;
  const reading = readings([account], now)[0];
  if (!reading) return [missing([account], now)];
  const { left, window } = reading.headline;
  return [
    displayName(account, accounts),
    format(t.left, { percent: left }),
    format(t.leftWindow, { window: windowName(window) }),
    reading.stale
      ? t.old
      : window.resetsAt === null
        ? ''
        : format(t.resets, { when: when(window.resetsAt, now) }),
  ].filter(Boolean);
}

/** The device's list, three accounts to a page, on the page of the chosen one. */
function allAccounts(
  accounts: readonly AiAccountDto[],
  chosen: string | null,
  now: number,
): string[] {
  if (!accounts.length) return [t.noReading];
  const at = Math.max(
    0,
    accounts.findIndex(({ id }) => id === chosen),
  );
  const page = Math.floor(at / PAGE);
  const words = accounts.slice(page * PAGE, (page + 1) * PAGE).flatMap((account) => {
    const found = account.usageEnabled ? headline(account.usage, now) : null;
    const tokens = unmetered(account);
    const value = found
      ? format(t.left, { percent: found.left })
      : tokens === undefined
        ? missing([account], now)
        : strings.ai.usage.noLimit;
    const note = account.usage.limitsUnavailable
      ? strings.ai.usage.limitsUnavailable
      : tokens !== undefined
        ? tokensToday(tokens)
        : found && isStale(account.usage, now)
          ? t.old
          : '';
    return [displayName(account, accounts), value, note].filter(Boolean);
  });
  if (accounts.length > PAGE) words.push(`${page + 1} / ${Math.ceil(accounts.length / PAGE)}`);
  return words;
}

function agentStatus(state: AiSessionState, since: number, now: number): string {
  if (state === 'needsYou') return format(t.needsYouFor, { time: duration(now - since) });
  if (state === 'working') return format(t.working, { time: duration(now - since) });
  return state === 'failed' ? t.stopped : state === 'finished' ? t.done : t.idle;
}

function agentList(
  list: readonly Agent[],
  accounts: readonly AiAccountDto[],
  page: number,
  now: number,
): string[] {
  if (!list.length) return [t.noAgents];
  const words = [
    list.length === 1 ? t.oneAgent : format(t.agents, { count: list.length }),
    ...list
      .slice(page * PAGE, (page + 1) * PAGE)
      .flatMap(({ session, account }) => [
        displayName(account, accounts),
        agentStatus(session.state, session.since, now),
      ]),
  ];
  const more = list.length - (page + 1) * PAGE;
  return more > 0 ? [...words, format(t.more, { count: more })] : words;
}

/**
 * What the device shows for a word beside the figure. It has no screen of its own for stopped work
 * or for the next account: stopped work is on its agent list, the next account is its sea.
 */
function describe(
  screen: BobberScreenId,
  snapshot: BobberSnapshot,
  accountId: string | null,
  now: number,
): Shown {
  const { accounts } = snapshot;
  const chosen = accounts.find((account) => account.id === accountId);
  const selected = chosen ?? followed(accounts, now);
  const list = agents(snapshot);
  const listed = (page: number): Shown => ({
    account: null,
    words: agentList(list, accounts, page, now),
  });
  const alert = (found: Agent | undefined, word: string): Shown =>
    found
      ? { account: found.account.id, words: [displayName(found.account, accounts), word] }
      : listed(0);

  switch (screen) {
    case 'level':
      return { account: selected?.id ?? null, words: sea(selected, accounts, now) };
    case 'detail':
      return { account: selected?.id ?? null, words: rings(selected, accounts, now) };
    case 'all':
      return {
        account: chosen?.id ?? null,
        words: allAccounts(accounts, chosen?.id ?? null, now),
      };
    case 'agents':
      return listed(0);
    case 'need':
      // The one waiting longest first.
      return alert(
        list
          .filter(({ session }) => session.state === 'needsYou')
          .sort((a, b) => a.session.since - b.session.since)[0],
        t.needsYou,
      );
    case 'done':
      return alert(
        list.find(({ session }) => session.state === 'finished'),
        t.done,
      );
    case 'stopped': {
      const at = list.findIndex(({ session }) => session.state === 'failed');
      return listed(at < 0 ? 0 : Math.floor(at / PAGE));
    }
    case 'next': {
      const best = suggestNext(accounts, now);
      return best
        ? { account: best.account.id, words: sea(best.account, accounts, now) }
        : { account: null, words: allAccounts(accounts, null, now) };
    }
  }
}

/** Asks for the picture again when what it shows can have changed. */
function usePicture(
  screen: BobberScreenId,
  account: string | null,
  snapshot: BobberSnapshot,
  minute: number,
): ScreenPreview | null {
  const [picture, setPicture] = useState<ScreenPreview | null>(null);
  useEffect(() => {
    let current = true;
    getPreviewScreen(screen, account).then(
      (next) => {
        if (current) setPicture(next);
      },
      (error: unknown) => {
        if (current) setPicture(null);
        console.warn('The preview picture could not be drawn.', error);
      },
    );
    return () => {
      current = false;
    };
  }, [screen, account, snapshot, minute]);
  return picture;
}

function Pixels({ pixels }: { pixels: Uint8ClampedArray }): ReactElement {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const context = canvas.current?.getContext('2d');
    if (context) blitRgba(context, pixels, PREVIEW_DIM);
  }, [pixels]);
  return (
    <canvas
      ref={canvas}
      width={PREVIEW_DIM}
      height={PREVIEW_DIM}
      aria-hidden="true"
      className="device-frame"
    />
  );
}

export function BobberScreen({
  screen,
  snapshot,
  accountId,
  now,
}: {
  screen: BobberScreenId;
  snapshot: BobberSnapshot;
  /** The account on the one-account screens; `null` follows the one closest to running out. */
  accountId: string | null;
  now: number;
}): ReactElement {
  const { account, words } = describe(screen, snapshot, accountId, now);
  const picture = usePicture(screen, account, snapshot, Math.floor(now / MINUTE));
  return (
    <div
      role="img"
      aria-label={`${strings.ai.preview.screens[screen]}: ${words.join(', ')}`}
      data-testid="bobber-screen"
      data-screen={screen}
      className="aspect-square w-full"
    >
      {picture === null ? null : 'pixels' in picture ? (
        <Pixels pixels={picture.pixels} />
      ) : (
        <img className="device-frame" src={picture.example} alt="" />
      )}
    </div>
  );
}
