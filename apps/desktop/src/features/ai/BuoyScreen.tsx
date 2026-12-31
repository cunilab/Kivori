// The round 240 x 240 screen uses the device palette. It is a
// picture of a device. Each screen lists its texts once; they are both drawn and spoken.

import { useId } from 'react';
import type { ReactElement, ReactNode } from 'react';
import { format, strings } from '@/lib/i18n/strings';
import type { AiAccountDto, AiSessionState } from '@/lib/ipc/types';
import {
  agents,
  closestToEmpty,
  displayName,
  duration,
  face,
  hasOutdated,
  headline,
  isStale,
  outdated,
  percentLeft,
  readings,
  tone,
  tokensToday,
  unmetered,
  suggestNext,
  when,
  windowName,
  type Face,
  type BuoySnapshot,
  type Reading,
  type Tone,
} from './buoy';
import './buoy.css';

export const BUOY_SCREENS = [
  'level',
  'detail',
  'all',
  'agents',
  'need',
  'done',
  'stopped',
  'next',
] as const;
export type BuoyScreenId = (typeof BUOY_SCREENS)[number];

const t = strings.ai.screen;

const WHITE = '#fff';
const GREY = '#d6d6db';
const DIM = '#8b8b93';
const BLUE = '#7db4ff';
const BLACK = '#050506';
const TRACK = '#2a2a30';
const INNER_TRACK = '#23262d';
/** Fill (water, large shapes) and line (text, rings) colour of each level. */
const TONES: Record<Tone, [fill: string, line: string]> = {
  green: ['#157a4a', '#5fd38d'],
  amber: ['#a06000', '#ffc14d'],
  red: ['#b4232a', '#ff7b80'],
};
const STATE_COLOR: Record<AiSessionState, string> = {
  needsYou: TONES.amber[1],
  failed: TONES.red[1],
  working: BLUE,
  finished: TONES.green[1],
  idle: GREY,
};

type Eyes = Face | 'happy' | 'wide';

function eyes(kind: Eyes): ReactElement {
  switch (kind) {
    case 'calm':
      return (
        <g fill={WHITE}>
          <rect x="74" y="62" width="28" height="50" rx="14" />
          <rect x="138" y="62" width="28" height="50" rx="14" />
        </g>
      );
    case 'worried':
      return (
        <>
          <g fill={WHITE}>
            <rect x="75" y="78" width="26" height="36" rx="13" />
            <rect x="139" y="78" width="26" height="36" rx="13" />
          </g>
          <path
            d="M70 68L98 56M170 68L142 56"
            stroke={WHITE}
            strokeWidth="6"
            strokeLinecap="round"
          />
        </>
      );
    case 'alarmed':
      return (
        <>
          <g fill={WHITE}>
            <circle cx="88" cy="92" r="21" />
            <circle cx="152" cy="92" r="21" />
          </g>
          <g fill={BLACK}>
            <circle cx="88" cy="96" r="7" />
            <circle cx="152" cy="96" r="7" />
          </g>
          <path d="M194 66q11 17 0 24q-11-7 0-24" fill="#8fc7ff" />
        </>
      );
    case 'tired':
      return (
        <path
          d="M72 104H102M138 104H168"
          fill="none"
          stroke={WHITE}
          strokeWidth="9"
          strokeLinecap="round"
        />
      );
    case 'happy':
      return (
        <path
          d="M68 100Q88 66 108 100M132 100Q152 66 172 100"
          fill="none"
          stroke={WHITE}
          strokeWidth="10"
          strokeLinecap="round"
        />
      );
    case 'wide':
      return (
        <>
          <g fill={WHITE}>
            <circle cx="86" cy="88" r="25" />
            <circle cx="154" cy="88" r="25" />
          </g>
          <g fill={BLACK}>
            <circle cx="86" cy="76" r="9" />
            <circle cx="154" cy="76" r="9" />
          </g>
        </>
      );
  }
}

interface Line {
  text: string;
  y: number;
  size: number;
  x?: number;
  anchor?: 'start' | 'middle' | 'end';
  color?: string;
  weight?: number;
  /** A dark edge, for text that sits on coloured water. */
  outline?: boolean;
}

interface Drawing {
  art: ReactNode;
  lines: Line[];
  face?: Eyes;
  tone?: Tone;
}

/** Keeps a long name on the round screen. */
function clip(text: string, max: number): string {
  const letters = [...text];
  return letters.length > max ? `${letters.slice(0, max - 1).join('')}…` : text;
}

/** `percent: null` is a value nobody knows: a broken track, so it does not read as "nothing left". */
function ring(radius: number, width: number, percent: number | null, color: string, track: string) {
  const length = 2 * Math.PI * radius;
  return (
    <>
      <circle
        cx="120"
        cy="120"
        r={radius}
        fill="none"
        stroke={track}
        strokeWidth={width}
        strokeDasharray={percent === null ? '4 12' : undefined}
      />
      {percent !== null && percent > 0 ? (
        <circle
          cx="120"
          cy="120"
          r={radius}
          fill="none"
          stroke={color}
          strokeWidth={width}
          strokeDasharray={`${(length * percent) / 100} ${length}`}
          transform="rotate(-90 120 120)"
        />
      ) : null}
    </>
  );
}

function empty(text: string, kind: Eyes = 'calm'): Drawing {
  return { art: eyes(kind), face: kind, lines: [{ text, y: 165, size: 19, color: GREY }] };
}

/** Why there is no number: nothing was read yet, or what was read has run out of date. */
function missing(accounts: readonly AiAccountDto[], now: number): string {
  const ended = accounts.some((account) => account.usageEnabled && hasOutdated(account.usage, now));
  return ended ? t.outOfDate : t.noReading;
}

function backLine(resetsAt: number | null, now: number): string {
  return resetsAt === null ? t.usedUp : format(t.back, { when: when(resetsAt, now) });
}

function level(
  reading: Reading | null,
  chosen: AiAccountDto | undefined,
  accounts: readonly AiAccountDto[],
  now: number,
  clipId: string,
): Drawing {
  if (!reading) return empty(missing(chosen ? [chosen] : accounts, now));
  const { account, headline: found, stale } = reading;
  const { left, window } = found;
  const [fill, line] = TONES[tone(left)];
  const surface = 240 - left * 2.4;
  let wave = `M0 ${surface}`;
  for (let x = 0; x < 360; x += 60) wave += `q30 ${(x / 60) % 2 ? 9 : -9} 60 0`;
  const low = left <= 20;
  const name = clip(displayName(account, accounts), 16);
  const lines: Line[] =
    left > 0
      ? [
          { text: format(t.left, { percent: left }), y: 174, size: 50, weight: 600 },
          { text: name, y: 201, size: 21, outline: low },
          { text: windowName(window), y: 222, size: 14, outline: low },
        ]
      : [
          { text: backLine(window.resetsAt, now), y: 164, size: 25, weight: 600 },
          { text: name, y: 194, size: 21 },
          { text: windowName(window), y: 217, size: 14, color: GREY },
        ];
  if (stale) lines.push({ text: t.old, y: 36, size: 13, color: GREY, outline: true });
  return {
    face: face(left),
    tone: tone(left),
    lines,
    art: (
      <>
        {left > 0 ? (
          <>
            <clipPath id={clipId}>
              <circle cx="120" cy="120" r="118" />
            </clipPath>
            <g clipPath={`url(#${clipId})`}>
              <g className="buoy-wave">
                <path d={`${wave}V250H0Z`} fill={fill} />
                <path d={wave} fill="none" stroke={line} strokeWidth="4" />
              </g>
            </g>
          </>
        ) : null}
        {eyes(face(left))}
      </>
    ),
  };
}

function detail(account: AiAccountDto | undefined, now: number): Drawing {
  const reading = account && readings([account], now)[0];
  if (!reading) return empty(missing(account ? [account] : [], now));
  const { headline: found, stale } = reading;
  const fresh = account.usage.windows.filter((window) => !outdated(window, now));
  const weekly = fresh.find((window) => window.kind === 'weekly');
  const short = fresh.find((window) => window.kind === 'fiveHour');
  const weeklyLeft = weekly ? percentLeft(weekly.usedPercent) : null;
  // Even pace: where the weekly ring would end if the limit were used evenly until it resets.
  const pace =
    weekly?.resetsAt && weekly.windowMinutes
      ? Math.min(1, (weekly.resetsAt - now) / (weekly.windowMinutes * 60_000))
      : null;
  const { left, window } = found;
  const lines: Line[] = [
    { text: strings.ai.short[account.provider], y: 68, size: 18, color: GREY },
    { text: clip(account.name, 16), y: 89, size: 16, color: BLUE },
    { text: format(t.left, { percent: left }), y: 137, size: 50, weight: 600 },
    {
      text: format(t.leftWindow, { window: windowName(window) }),
      y: 161,
      size: 16,
      color: GREY,
    },
    {
      text: stale
        ? t.old
        : window.resetsAt === null
          ? ''
          : format(t.resets, { when: when(window.resetsAt, now) }),
      y: 183,
      size: 16,
      color: GREY,
    },
  ];
  return {
    tone: tone(left),
    lines: lines.filter((line) => line.text),
    art: (
      <>
        {ring(104, 18, weeklyLeft, TONES[tone(weeklyLeft ?? 100)][1], TRACK)}
        {ring(86, 7, short ? percentLeft(short.usedPercent) : null, BLUE, INNER_TRACK)}
        {pace === null ? null : (
          <path
            data-testid="pace-mark"
            d="M120 3V29"
            stroke={WHITE}
            strokeWidth="6"
            strokeLinecap="round"
            transform={`rotate(${pace * 360} 120 120)`}
          />
        )}
      </>
    ),
  };
}

function tokenDisplay(account: AiAccountDto | undefined, tokens: number): Drawing {
  return {
    art: null,
    lines: [
      { text: account ? strings.ai.short[account.provider] : '', y: 79, size: 17, color: GREY },
      { text: strings.ai.usage.noLimit, y: 129, size: 30, weight: 600 },
      { text: tokensToday(tokens), y: 157, size: 16, color: GREY },
    ],
  };
}

function unavailableDisplay(account: AiAccountDto, now: number): Drawing {
  const last = headline(account.usage, now);
  const tokens = account.usage.tokensStale ? undefined : account.usage.tokensToday?.total;
  return {
    art: null,
    lines: [
      { text: strings.ai.short[account.provider], y: 75, size: 17, color: GREY },
      { text: strings.ai.usage.limitsUnavailable, y: 119, size: 20, weight: 600 },
      ...(last
        ? [{ text: format(t.left, { percent: last.left }), y: 146, size: 15, color: GREY }]
        : []),
      ...(tokens === undefined
        ? []
        : [{ text: tokensToday(tokens), y: 168, size: 15, color: GREY }]),
    ],
  };
}

function allAccounts(accounts: readonly AiAccountDto[], now: number): Drawing {
  const shown = accounts.filter((account) => account.usageEnabled);
  if (!shown.length) return empty(t.noReading);
  const rows = shown.slice(0, 4);
  const [first, gap] = rows.length > 3 ? [62, 40] : [72, 48];
  const lines: Line[] = [];
  const bars = rows.map((account, index) => {
    const y = first + index * gap;
    const found = headline(account.usage, now);
    const tokens = unmetered(account);
    const stale = isStale(account.usage, now);
    const full = displayName(account, accounts);
    const long = [...full].length > 13;
    lines.push({
      text: clip(full, long ? 17 : 13),
      x: 40,
      y,
      size: long ? 14 : 17,
      anchor: 'start',
    });
    lines.push({
      text: found
        ? format(t.left, { percent: found.left })
        : tokens === undefined
          ? strings.unknown
          : strings.ai.usage.noLimit,
      x: 200,
      y,
      size: 18,
      anchor: 'end',
      weight: 600,
      color: (found || tokens !== undefined) && !stale ? WHITE : DIM,
    });
    lines.push({
      text: account.usage.limitsUnavailable
        ? strings.ai.usage.limitsUnavailable
        : tokens !== undefined
          ? tokensToday(tokens)
          : !found
            ? missing([account], now)
            : found.left === 0
              ? `${windowName(found.window)} · ${backLine(found.window.resetsAt, now)}`
              : windowName(found.window),
      x: 200,
      y: y + 15,
      size: 11,
      anchor: 'end',
      color: GREY,
    });
    if (!found || found.left === 0) return null;
    return (
      <g key={account.id}>
        <rect x="40" y={y + 7} width="108" height="9" rx="4.5" fill={TRACK} />
        <rect
          x="40"
          y={y + 7}
          width={Math.max(9, 1.08 * found.left)}
          height="9"
          rx="4.5"
          fill={stale ? DIM : TONES[tone(found.left)][1]}
        />
      </g>
    );
  });
  if (shown.length > rows.length) {
    lines.push({
      text: format(t.more, { count: shown.length - rows.length }),
      y: 222,
      size: 13,
      color: GREY,
    });
  }
  return { art: bars, lines };
}

function agentStatus(state: AiSessionState, since: number, now: number): string {
  if (state === 'needsYou') return format(t.needsYouFor, { time: duration(now - since) });
  if (state === 'working') return format(t.working, { time: duration(now - since) });
  return state === 'failed' ? t.stopped : state === 'finished' ? t.done : t.idle;
}

function agentList(snapshot: BuoySnapshot, now: number): Drawing {
  const list = agents(snapshot);
  if (!list.length) return empty(t.noAgents);
  const rows = list.slice(0, 3);
  const lines: Line[] = [
    {
      text: list.length === 1 ? t.oneAgent : format(t.agents, { count: list.length }),
      y: 50,
      size: 20,
      color: GREY,
    },
  ];
  const dots = rows.map(({ session, account }, index) => {
    const y = 84 + index * 48;
    const color = STATE_COLOR[session.state];
    lines.push({
      text: clip(displayName(account, snapshot.accounts), 15),
      x: 60,
      y: y + 1,
      size: 20,
      anchor: 'start',
      weight: 600,
    });
    lines.push({
      text: agentStatus(session.state, session.since, now),
      x: 60,
      y: y + 20,
      size: 15,
      anchor: 'start',
      color,
    });
    return <circle key={session.id} cx="44" cy={y - 1} r="7" fill={color} />;
  });
  if (list.length > rows.length) {
    lines.push({
      text: format(t.more, { count: list.length - rows.length }),
      y: 228,
      size: 13,
      color: GREY,
    });
  }
  return { art: dots, lines };
}

function needsYou(snapshot: BuoySnapshot, now: number): Drawing {
  // The one waiting longest first.
  const waiting = agents(snapshot)
    .filter(({ session }) => session.state === 'needsYou')
    .sort((a, b) => a.session.since - b.session.since);
  const first = waiting[0];
  if (!first) return empty(t.nobodyWaiting);
  const lines: Line[] = [
    { text: strings.ai.short[first.account.provider], y: 152, size: 24, weight: 600 },
    { text: clip(first.account.name, 16), y: 175, size: 19, color: BLUE },
    {
      text: format(t.needsYouFor, { time: duration(now - first.session.since) }),
      y: 199,
      size: 16,
      color: TONES.amber[1],
    },
  ];
  if (waiting.length > 1) {
    lines.push({
      text: format(t.more, { count: waiting.length - 1 }),
      y: 218,
      size: 12,
      color: GREY,
    });
  }
  return {
    face: 'wide',
    tone: 'amber',
    lines,
    art: (
      <>
        <circle
          className="buoy-pulse"
          cx="120"
          cy="120"
          r="111"
          fill="none"
          stroke={TONES.amber[1]}
          strokeWidth="12"
        />
        {eyes('wide')}
      </>
    ),
  };
}

function ended(snapshot: BuoySnapshot, state: 'finished' | 'failed'): Drawing {
  const latest = agents(snapshot)
    .filter(({ session }) => session.state === state)
    .sort((a, b) => b.session.since - a.session.since)[0];
  const good = state === 'finished';
  if (!latest) return empty(good ? t.nothingFinished : t.nothingStopped);
  const { session, account } = latest;
  const color = good ? TONES.green[1] : TONES.red[1];
  const kind: Eyes = good ? 'happy' : 'worried';
  const name = clip(displayName(account, snapshot.accounts), 16);
  return {
    face: kind,
    tone: good ? 'green' : 'red',
    lines: [
      { text: good ? t.doneBig : t.stopped, y: 146, size: 30, weight: 600, color },
      {
        text:
          good && session.startedAt !== null
            ? format(t.doneDetail, { name, time: duration(session.since - session.startedAt) })
            : name,
        y: 175,
        size: 17,
      },
    ],
    art: (
      <>
        <circle cx="120" cy="120" r="113" fill="none" stroke={color} strokeWidth="8" />
        {eyes(kind)}
      </>
    ),
  };
}

function next(snapshot: BuoySnapshot, now: number): Drawing {
  const best = suggestNext(snapshot.accounts, now);
  if (!best) {
    const known = closestToEmpty(snapshot.accounts, now);
    if (!known) return empty(missing(snapshot.accounts, now));
    // Every current reading is used up, or there is no current reading to suggest from.
    return empty(known.stale ? t.outOfDate : t.nothingLeft, known.stale ? 'calm' : 'tired');
  }
  const { account, headline: found } = best;
  return {
    face: 'happy',
    tone: tone(found.left),
    lines: [
      { text: t.useNext, y: 101, size: 18, color: GREY },
      { text: strings.ai.short[account.provider], y: 134, size: 29, weight: 600 },
      { text: clip(account.name, 16), y: 161, size: 21, color: BLUE },
      {
        text: format(t.leftNext, { percent: found.left }),
        y: 191,
        size: 20,
        color: TONES[tone(found.left)][1],
      },
      { text: windowName(found.window), y: 213, size: 14, color: GREY },
    ],
    art: <g transform="translate(60 8) scale(0.5)">{eyes('happy')}</g>,
  };
}

export function BuoyScreen({
  screen,
  snapshot,
  accountId,
  now,
}: {
  screen: BuoyScreenId;
  snapshot: BuoySnapshot;
  /** The account on the one-account screens; `null` follows the one closest to running out. */
  accountId: string | null;
  now: number;
}): ReactElement {
  const clipId = useId();
  const { accounts } = snapshot;
  const chosen = accounts.find((account) => account.id === accountId);
  const automatic = closestToEmpty(accounts, now);
  const selected =
    chosen ??
    automatic?.account ??
    accounts.find(
      (account) =>
        account.usageEnabled &&
        (unmetered(account) !== undefined || account.usage.limitsUnavailable),
    );
  const tokens = unmetered(selected);
  const draw = (): Drawing => {
    switch (screen) {
      case 'level': {
        if (selected?.usageEnabled && selected.usage.limitsUnavailable)
          return unavailableDisplay(selected, now);
        if (tokens !== undefined) return tokenDisplay(selected, tokens);
        const reading = chosen ? (readings([chosen], now)[0] ?? null) : automatic;
        return level(reading, chosen, accounts, now, clipId);
      }
      case 'detail':
        if (selected?.usageEnabled && selected.usage.limitsUnavailable)
          return unavailableDisplay(selected, now);
        if (tokens !== undefined) return tokenDisplay(selected, tokens);
        return detail(chosen ?? automatic?.account, now);
      case 'all':
        return allAccounts(accounts, now);
      case 'agents':
        return agentList(snapshot, now);
      case 'need':
        return needsYou(snapshot, now);
      case 'done':
        return ended(snapshot, 'finished');
      case 'stopped':
        return ended(snapshot, 'failed');
      case 'next':
        return next(snapshot, now);
    }
  };
  const drawing = draw();
  const spoken = drawing.lines.map((line) => line.text).join(', ');
  return (
    <svg
      viewBox="0 0 240 240"
      role="img"
      aria-label={`${strings.ai.preview.screens[screen]}: ${spoken}`}
      data-testid="buoy-screen"
      data-screen={screen}
      data-face={drawing.face}
      data-tone={drawing.tone}
      className="block aspect-square w-full"
      fontFamily="system-ui, sans-serif"
    >
      <circle cx="120" cy="120" r="120" fill={BLACK} />
      {drawing.art}
      {drawing.lines.map((line) => (
        <text
          key={`${line.x ?? 120},${line.y}`}
          x={line.x ?? 120}
          y={line.y}
          fontSize={line.size}
          fontWeight={line.weight ?? 400}
          fill={line.color ?? WHITE}
          textAnchor={line.anchor ?? 'middle'}
          {...(line.outline
            ? { stroke: BLACK, strokeWidth: 5, paintOrder: 'stroke', strokeLinejoin: 'round' }
            : {})}
        >
          {line.text}
        </text>
      ))}
    </svg>
  );
}
