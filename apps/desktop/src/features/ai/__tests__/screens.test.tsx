import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import * as ipc from '../../../lib/ipc';

import type { BobberSnapshot } from '../bobber';
import { BobberScreen, type BobberScreenId } from '../BobberScreen';
import { account, HOUR, MINUTE, NOW, session, window_ } from './fixtures';

function show(id: BobberScreenId, snapshot: BobberSnapshot, accountId: string | null = null) {
  render(<BobberScreen screen={id} snapshot={snapshot} accountId={accountId} now={NOW} />);
  return screen.getByRole('img');
}

const one = (used: number): BobberSnapshot => ({
  accounts: [account('a', [window_('fiveHour', used), window_('weekly', 10)], { name: 'Work' })],
  sessions: [],
});

const work = account('work', [window_('weekly', 44, NOW + 50 * HOUR)], { name: 'Work' });
const home = account('home', [window_('fiveHour', 80)], { name: 'Home' });
const codex = account('cx', [window_('weekly', 100, NOW + 50 * HOUR)], {
  name: 'Solo',
  provider: 'codex',
});

/** The account the device renderer was last asked to draw. */
const drawn = (): string | null | undefined => vi.mocked(ipc.getPreviewScreen).mock.lastCall?.[1];

beforeEach(() => {
  vi.spyOn(ipc, 'getPreviewScreen').mockResolvedValue({ example: 'picture.png' });
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('Level', () => {
  it('clears the previous account picture when the new preview is refused', async () => {
    const snapshot = { accounts: [work, home], sessions: [] };
    const { container, rerender } = render(
      <BobberScreen screen="level" snapshot={snapshot} accountId="work" now={NOW} />,
    );
    expect(await screen.findByRole('presentation')).toHaveAttribute('src', 'picture.png');
    const warning = vi.spyOn(console, 'warn').mockImplementation(() => {});
    vi.mocked(ipc.getPreviewScreen).mockRejectedValueOnce(new Error('Preview unavailable'));
    rerender(<BobberScreen screen="level" snapshot={snapshot} accountId="home" now={NOW} />);
    await waitFor(() => expect(warning).toHaveBeenCalled());
    expect(drawn()).toBe('home');
    expect(container.querySelector('img, canvas')).toBeNull();
  });

  it.each([
    [79, '21%'],
    [80, '20%'],
    [100, '0%'],
  ])('at %i percent used says %s and asks for that account', async (used, text) => {
    const art = show('level', one(used));
    expect(art).toHaveAccessibleName(`Level: ${text}, Claude, 5-hour, weekly 90%`);
    expect(ipc.getPreviewScreen).toHaveBeenLastCalledWith('level', 'a');
    expect(await screen.findByRole('presentation')).toHaveAttribute('src', 'picture.png');
  });

  it('keeps two accounts of one tool apart', () => {
    const snapshot = { accounts: [work, home], sessions: [] };
    expect(show('level', snapshot, 'work')).toHaveAccessibleName('Level: 56%, Claude Work, weekly');
    expect(drawn()).toBe('work');
  });

  it.each(['level', 'detail'] as const)('shows no old number on %s while reading is off', (id) => {
    const off = account('off', [window_('weekly', 44)], { usageEnabled: false });
    const art = show(id, { accounts: [off], sessions: [] }, 'off');
    expect(art).toHaveAccessibleName(/: No reading yet$/);
  });

  it('says there is no reading rather than showing a number', () => {
    expect(show('level', { accounts: [account('a', [])], sessions: [] })).toHaveAccessibleName(
      'Level: No reading yet',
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

  it('says out of date instead of a number', () => {
    expect(show('level', { accounts: [gone], sessions: [] })).toHaveAccessibleName(
      'Level: Out of date',
    );
  });

  it('leads with the window that is still current and says the reading is old', () => {
    expect(show('level', { accounts: [mixed], sessions: [] })).toHaveAccessibleName(
      `Level: 60%, ${tool}, weekly, old reading`,
    );
  });

  it('marks the row on All accounts and suggests nothing', () => {
    const label = show('all', { accounts: [gone], sessions: [] }).getAttribute('aria-label') ?? '';
    expect(label).toContain('Out of date');
    expect(label).not.toContain('%');
  });

  it('never offers one as the next to use, and lists all of them instead', () => {
    expect(show('next', { accounts: [gone, mixed], sessions: [] })).toHaveAccessibleName(
      'Use next: Claude Gone, Out of date, Claude Mixed, 60%, old reading'.replaceAll(
        'Claude',
        tool,
      ),
    );
    expect(drawn()).toBeNull();
  });
});

describe('the other screens', () => {
  const snapshot: BobberSnapshot = {
    accounts: [work, home, codex],
    sessions: [
      session('1', 'home', 'needsYou', NOW - 3 * MINUTE),
      session('2', 'cx', 'finished', NOW - MINUTE, NOW - 13 * MINUTE),
      session('3', 'work', 'failed'),
    ],
  };

  it('Both limits names the window its number comes from', () => {
    expect(show('detail', snapshot, 'work').getAttribute('aria-label')).toMatch(
      /^Both limits: Claude Work, 56%, left · weekly, resets \w{3}$/,
    );
  });

  it('All accounts lists the page of the chosen account, as the device does', () => {
    expect(show('all', snapshot)).toHaveAccessibleName(
      'All accounts: Claude Work, 56%, Claude Home, 20%, Codex, 0%',
    );
    const more = account('more', [window_('weekly', 50)], { name: 'More', provider: 'codex' });
    const four = { accounts: [work, home, codex, more], sessions: [] };
    cleanup();
    expect(show('all', four, 'more')).toHaveAccessibleName('All accounts: Codex More, 50%, 2 / 2');
    expect(drawn()).toBe('more');
  });

  it('Agents lists who is doing what, waiting first', () => {
    expect(show('agents', snapshot)).toHaveAccessibleName(
      'Agents: 3 agents, Claude Home, needs you · 3 min, Claude Work, Stopped, Codex, done',
    );
  });

  it('Needs you is the alert for the account that has waited longest', () => {
    const two = {
      ...snapshot,
      sessions: [...snapshot.sessions, session('4', 'work', 'needsYou', NOW - 9 * MINUTE)],
    };
    expect(show('need', two)).toHaveAccessibleName('Needs you: Claude Work, needs you');
    expect(drawn()).toBe('work');
  });

  it('Finished is the alert for the account that finished last', () => {
    expect(show('done', snapshot)).toHaveAccessibleName('Finished: Codex, done');
    expect(drawn()).toBe('cx');
  });

  it.each(['need', 'done'] as const)('%s with no such agent shows the agent list', (id) => {
    const quiet = { accounts: [work], sessions: [] };
    expect(show(id, quiet)).toHaveAccessibleName(/: No agents yet$/);
    expect(drawn()).toBeNull();
  });

  it('Stopped shows the agent list, where the device says which one stopped', () => {
    expect(show('stopped', snapshot).getAttribute('aria-label')).toMatch(
      /^Stopped: 3 agents, .*Claude Work, Stopped/,
    );
  });

  it('Use next shows the account with the most left', () => {
    expect(show('next', snapshot)).toHaveAccessibleName('Use next: 56%, Claude Work, weekly');
    expect(drawn()).toBe('work');
  });

  it('Use next lists all accounts when nothing is left', () => {
    expect(show('next', { accounts: [codex], sessions: [] })).toHaveAccessibleName(
      'Use next: Codex, 0%',
    );
  });
});
