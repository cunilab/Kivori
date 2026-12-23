import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { AiSnapshotDto } from '../../../lib/ipc/types';
import { BuoyScreen, type BuoyScreenId } from '../BuoyScreen';
import { account, HOUR, MINUTE, NOW, session, window_ } from './fixtures';

function show(id: BuoyScreenId, snapshot: AiSnapshotDto, accountId: string | null = null) {
  render(<BuoyScreen screen={id} snapshot={snapshot} accountId={accountId} now={NOW} />);
  return screen.getByRole('img');
}

const one = (used: number): AiSnapshotDto => ({
  accounts: [account('a', [window_('fiveHour', used), window_('weekly', 10)], { name: 'Work' })],
  sessions: [],
});

const work = account('work', [window_('weekly', 44, NOW + 50 * HOUR)], { name: 'Work' });
const home = account('home', [window_('fiveHour', 80)], { name: 'Home' });
const codex = account('cx', [window_('weekly', 100, NOW + 50 * HOUR)], {
  name: 'Solo',
  provider: 'codex',
});

describe('Buddy level', () => {
  it.each([
    [79, '21%', 'green', 'calm'],
    [80, '20%', 'amber', 'worried'],
    [95, '5%', 'red', 'alarmed'],
  ])('at %i percent used shows %s in %s', (used, text, colour, expression) => {
    const art = show('level', one(used));
    expect(art).toHaveAttribute('data-tone', colour);
    expect(art).toHaveAttribute('data-face', expression);
    expect(art).toHaveAccessibleName(`Buddy level: ${text}, Claude, 5-hour`);
  });

  it('at nothing left is tired and says when it comes back', () => {
    const art = show('level', one(100));
    expect(art).toHaveAttribute('data-face', 'tired');
    expect(art.getAttribute('aria-label')).toMatch(
      /^Buddy level: Back \d\d\D\d\d, Claude, 5-hour$/,
    );
    expect(art).not.toHaveTextContent('%');
  });

  it('keeps two accounts of one tool apart', () => {
    const snapshot = { accounts: [work, home], sessions: [] };
    expect(show('level', snapshot, 'work')).toHaveAccessibleName(
      'Buddy level: 56%, Claude Work, weekly',
    );
  });

  it.each(['level', 'detail'] as const)('shows no old number on %s while reading is off', (id) => {
    const off = account('off', [window_('weekly', 44)], { usageEnabled: false });
    const art = show(id, { accounts: [off], sessions: [] }, 'off');
    expect(art).toHaveAccessibleName(/: No reading yet$/);
    expect(art).not.toHaveTextContent('%');
  });

  it('says there is no reading rather than showing a number', () => {
    expect(show('level', { accounts: [account('a', [])], sessions: [] })).toHaveAccessibleName(
      'Buddy level: No reading yet',
    );
  });
});

describe.each([
  ['claude', 'Claude'],
  ['codex', 'Codex'],
] as const)('windows that have ended (%s)', (provider, tool) => {
  const ended = NOW - 4 * HOUR;
  const gone = account('gone', [window_('fiveHour', 44, ended), window_('weekly', 100, ended)], {
    provider,
    name: 'Gone',
  });
  const mixed = account('mixed', [window_('fiveHour', 100, ended), window_('weekly', 40)], {
    provider,
    name: 'Mixed',
  });

  it('says out of date instead of a number, and is not tired', () => {
    const art = show('level', { accounts: [gone], sessions: [] });
    expect(art).toHaveAccessibleName('Buddy level: Out of date');
    expect(art).not.toHaveAttribute('data-face', 'tired');
  });

  it('leads with the window that is still current and says the reading is old', () => {
    expect(show('level', { accounts: [mixed], sessions: [] })).toHaveAccessibleName(
      `Buddy level: 60%, ${tool}, weekly, old reading`,
    );
  });

  it('draws an ended window as unknown, not as an empty ring', () => {
    const art = show('detail', { accounts: [mixed], sessions: [] }, 'mixed');
    const dashes = (radius: number) =>
      [...art.querySelectorAll(`circle[r="${radius}"]`)].map((circle) =>
        circle.getAttribute('stroke-dasharray'),
      );
    // Weekly, current: a solid track under its arc. 5-hour, ended: only a broken track.
    expect(dashes(104)).toEqual([null, expect.any(String)]);
    expect(dashes(86)).toEqual(['4 12']);
  });

  it('marks the row on All accounts and suggests nothing', () => {
    const label = show('all', { accounts: [gone], sessions: [] }).getAttribute('aria-label') ?? '';
    expect(label).toContain('Out of date');
    expect(label).not.toContain('%');
  });

  it('never offers one as the next to use', () => {
    expect(show('next', { accounts: [gone, mixed], sessions: [] })).toHaveAccessibleName(
      'Use next: Out of date',
    );
  });
});

describe('the other screens', () => {
  const snapshot: AiSnapshotDto = {
    accounts: [work, home, codex],
    sessions: [
      session('1', 'home', 'needsYou', NOW - 3 * MINUTE),
      session('2', 'cx', 'finished', NOW - MINUTE, NOW - 13 * MINUTE),
      session('3', 'work', 'failed'),
    ],
  };

  it('Detail names the window its number comes from and marks the even pace', () => {
    expect(show('detail', snapshot, 'work').getAttribute('aria-label')).toMatch(
      /^Detail: Claude, Work, 56%, left · weekly, resets \w{3}$/,
    );
    expect(screen.getByTestId('pace-mark')).toBeInTheDocument();
  });

  it('All accounts gives every row a percent and its window', () => {
    const label = show('all', snapshot).getAttribute('aria-label') ?? '';
    expect(label).toContain('Claude Work, 56%, weekly');
    expect(label).toContain('Claude Home, 20%, 5-hour');
    expect(label).toMatch(/Codex, 0%, weekly · Back \w{3}/);
  });

  it('Agents lists who is doing what, waiting first', () => {
    expect(show('agents', snapshot)).toHaveAccessibleName(
      'Agents: 3 agents, Claude Home, needs you · 3 min, Claude Work, Stopped, Codex, done',
    );
  });

  it('Needs you names the account and how long it has waited', () => {
    expect(show('need', snapshot)).toHaveAccessibleName(
      'Needs you: Claude, Home, needs you · 3 min',
    );
  });

  it('Finished names the account and how long the work took', () => {
    expect(show('done', snapshot)).toHaveAccessibleName('Finished: Done!, Codex, 12 min');
  });

  it('Stopped names the account that failed', () => {
    expect(show('stopped', snapshot)).toHaveAccessibleName('Stopped: Stopped, Claude Work');
  });

  it('Use next suggests the account with the most left, naming the window', () => {
    expect(show('next', snapshot)).toHaveAccessibleName(
      'Use next: use next, Claude, Work, 56% left, weekly',
    );
  });

  it('Use next says so when nothing is left', () => {
    expect(show('next', { accounts: [codex], sessions: [] })).toHaveAccessibleName(
      'Use next: Nothing left',
    );
  });
});
