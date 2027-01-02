import { describe, expect, it } from 'vitest';

import cases from '../../../../../../firmware/bobber/tests/followed-account.txt?raw';
import {
  agents,
  closestToEmpty,
  followed,
  displayName,
  duration,
  headline,
  isStale,
  percentLeft,
  readings,
  suggestNext,
  tone,
  windowName,
} from '../bobber';
import { account, HOUR, MINUTE, NOW, session, window_ } from './fixtures';

describe('percent left', () => {
  it('is what remains, rounded down', () => {
    expect(percentLeft(44)).toBe(56);
    expect(percentLeft(79.2)).toBe(20);
    expect(percentLeft(0)).toBe(100);
  });

  it('reads 0 only when nothing is left, and never leaves the 0 to 100 range', () => {
    expect(percentLeft(99.6)).toBe(1);
    expect(percentLeft(100)).toBe(0);
    expect(percentLeft(130)).toBe(0);
    expect(percentLeft(-5)).toBe(100);
  });
});

describe('colour', () => {
  it.each([
    [21, 'green'],
    [20, 'amber'],
    [6, 'amber'],
    [5, 'red'],
    [0, 'red'],
  ])('at %i percent left is %s', (left, colour) => {
    expect(tone(left)).toBe(colour);
  });
});

describe('headline', () => {
  const usage = (...windows: ReturnType<typeof window_>[]) => account('a', windows).usage;

  it('is the tighter of the 5-hour and weekly limits, and says which', () => {
    const short = headline(usage(window_('fiveHour', 90), window_('weekly', 40)), NOW);
    expect([short?.left, short?.window.kind]).toEqual([10, 'fiveHour']);
    const weekly = headline(usage(window_('fiveHour', 10), window_('weekly', 40)), NOW);
    expect([weekly?.left, weekly?.window.kind]).toEqual([60, 'weekly']);
  });

  it('ignores narrower limits', () => {
    const found = headline(usage(window_('weekly', 40), window_('scoped', 99)), NOW);
    expect(found?.window.kind).toBe('weekly');
  });

  it('falls back to another limit only when a plan has neither', () => {
    const monthly = window_('other', 70, NOW + HOUR, 43_200);
    expect(headline(usage(monthly), NOW)?.left).toBe(30);
    expect(headline(usage(monthly, window_('weekly', 10)), NOW)?.window.kind).toBe('weekly');
  });

  it('on a tie shows the limit that comes back later', () => {
    const found = headline(
      usage(window_('fiveHour', 100, NOW + HOUR), window_('weekly', 100, NOW + 50 * HOUR)),
      NOW,
    );
    expect(found?.window.kind).toBe('weekly');
  });

  it('drops a limit whose reset has passed and marks the reading old', () => {
    const reading = usage(window_('fiveHour', 100, NOW - MINUTE), window_('weekly', 40));
    expect(headline(reading, NOW)?.left).toBe(60);
    expect(isStale(reading, NOW)).toBe(true);
    expect(headline(usage(window_('weekly', 40, NOW - MINUTE)), NOW)).toBeNull();
  });

  it('names windows', () => {
    expect(windowName(window_('fiveHour', 0))).toBe('5-hour');
    expect(windowName(window_('weekly', 0))).toBe('weekly');
    expect(windowName(window_('scoped', 0))).toBe('weekly, Opus');
    expect(windowName(window_('other', 0, null, 43_200))).toBe('30-day');
    expect(windowName(window_('other', 0, null, 90))).toBe('90-minute');
    expect(windowName(window_('other', 0, null, null))).toBe('limit');
  });
});

describe('choosing an account', () => {
  const low = account('low', [window_('weekly', 95)]);
  const high = account('high', [window_('weekly', 20)]);
  const spent = account('spent', [window_('weekly', 100)]);
  const old = account('old', [window_('weekly', 0)]);
  old.usage.stale = true;
  const signedOut = account('out', [window_('weekly', 1)]);
  signedOut.usage.problem = 'signedOut';
  const off = account('off', [window_('weekly', 0)], { usageEnabled: false });

  it('suggests the most left among current readings only', () => {
    expect(suggestNext([low, old, signedOut, off, high, spent], NOW)?.account.id).toBe('high');
    expect(suggestNext([spent, old], NOW)).toBeNull();
  });

  it('follows the current account closest to running out', () => {
    expect(closestToEmpty([high, low], NOW)?.account.id).toBe('low');
    expect(closestToEmpty([high, old], NOW)?.account.id).toBe('high');
    expect(closestToEmpty([old], NOW)?.stale).toBe(true);
    expect(closestToEmpty([off], NOW)).toBeNull();
  });
});

/** One account of the cases Bobber is tested with, as the app has it. */
function listed(text: string, id: string) {
  const [first, second] = text.split(' ');
  const number = Number(first === 'unavailable' ? second : first);
  const found = account(id, Number.isNaN(number) ? [] : [window_('weekly', 100 - number)], {
    usageEnabled: text !== 'off',
  });
  if (second === 'old') found.usage.stale = true;
  if (first === 'unavailable') found.usage.limitsUnavailable = true;
  if (text === 'unlimited') {
    found.usage.unlimited = true;
    found.usage.tokensToday = { total: 7, cacheRead: 0, cacheWrite: 0 };
  }
  return found;
}

describe('the account Bobber shows by itself', () => {
  const rows = cases
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'))
    .map((line) => {
      const [name = '', accounts = '', shown = ''] = line.split('|').map((field) => field.trim());
      return [name, accounts.split(', '), Number(shown)] as const;
    });

  it.each(rows)('%s', (_name, accounts, shown) => {
    const list = accounts.map((text, at) => listed(text, String(at + 1)));
    expect(followed(list, NOW)?.id).toBe(String(shown));
  });
});

describe.each(['claude', 'codex'] as const)('a window that has already ended (%s)', (provider) => {
  const ended = NOW - 4 * HOUR;
  // The report seen in practice: 44% used, reset four hours ago.
  const mixed = account('mixed', [window_('fiveHour', 44, ended), window_('weekly', 90)], {
    provider,
  });
  const gone = account('gone', [window_('fiveHour', 0, ended), window_('weekly', 0, NOW)], {
    provider,
  });
  const current = account('current', [window_('weekly', 70)], { provider });

  it('never sets the headline, and marks the reading old', () => {
    expect(headline(mixed.usage, NOW)?.window.kind).toBe('weekly');
    expect(headline(mixed.usage, NOW)?.left).toBe(10);
    expect(isStale(mixed.usage, NOW)).toBe(true);
    // Not 100% left, and not 0% either: there is no number.
    expect(headline(gone.usage, NOW)).toBeNull();
    expect(readings([gone], NOW)).toEqual([]);
  });

  it('never sets Use next', () => {
    expect(suggestNext([mixed, gone], NOW)).toBeNull();
    expect(suggestNext([mixed, gone, current], NOW)?.account.id).toBe('current');
    expect(closestToEmpty([mixed, current], NOW)?.account.id).toBe('current');
  });
});

describe('names and agents', () => {
  const work = account('work', [], { name: 'Work' });
  const home = account('home', [], { name: 'Home' });
  const codex = account('cx', [], { name: 'Solo', provider: 'codex' });

  it('adds the account name only when a tool has two accounts', () => {
    expect(displayName(work, [work, codex])).toBe('Claude');
    expect(displayName(work, [work, home, codex])).toBe('Claude Work');
    expect(displayName(codex, [work, home, codex])).toBe('Codex');
  });

  it('keeps each session with its own account and puts waiting ones first', () => {
    const list = agents({
      accounts: [work, home],
      sessions: [
        session('1', 'home', 'working'),
        session('2', 'work', 'needsYou'),
        session('3', 'gone', 'finished'),
      ],
    });
    expect(list.map((entry) => [entry.session.id, entry.account.name])).toEqual([
      ['2', 'Work'],
      ['1', 'Home'],
    ]);
  });

  it('counts time in words', () => {
    expect(duration(20_000)).toBe('under 1 min');
    expect(duration(12 * MINUTE)).toBe('12 min');
    expect(duration(2 * HOUR + 5 * MINUTE)).toBe('2 h 5 min');
  });
});
