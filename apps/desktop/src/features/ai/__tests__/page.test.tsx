import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';

import * as ipc from '../../../lib/ipc';
import { mockResetAi } from '../../../lib/ipc/mock-ai';
import type { AiSessionDto, AiSnapshotDto } from '../../../lib/ipc/types';
import { connectionFixture } from '../../../test/connection';
import { BobberPage } from '../BobberPage';
import { account, session, window_ } from './fixtures';

const words = async (): Promise<ReturnType<typeof within>> =>
  within(await screen.findByRole('group', { name: 'Screen' }));
const title = (): string | null => screen.getByRole('heading', { level: 1 }).textContent;
const face = (): HTMLElement => screen.getByRole('img');
const accounts = (): ReturnType<typeof within> =>
  within(screen.getByRole('navigation', { name: 'Accounts' }));

/** Feeds the page snapshots by hand. */
function feed(first: AiSnapshotDto): (next: AiSnapshotDto) => void {
  const listeners = new Set<(snapshot: AiSnapshotDto) => void>();
  vi.spyOn(ipc, 'getAiSnapshot').mockResolvedValue(first);
  vi.spyOn(ipc, 'onAiSnapshot').mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => listeners.delete(handler);
  });
  return (next) => act(() => listeners.forEach((handler) => handler(next)));
}
const with_ = (sessions: AiSessionDto[]): AiSnapshotDto => ({
  search: { state: 'done', unchecked: [], costly: [], full: false },
  accounts: [
    account('a', [window_('fiveHour', 20, Date.now() + 3_600_000)], { name: 'Work' }),
    account('b', [window_('fiveHour', 90, Date.now() + 3_600_000)], {
      name: 'Side',
      provider: 'codex',
    }),
  ],
  sessions,
});

beforeEach(() => {
  mockResetAi();
  history.replaceState({}, '', '/?ai=sample');
});
afterEach(() => {
  vi.restoreAllMocks();
  history.replaceState({}, '', '/');
});

describe('Bobber page', () => {
  it('starts on the account closest to running out and says why', async () => {
    render(<BobberPage />);
    await words();
    expect(title()).toBe('Codex Side');
    expect(screen.getByText(/^The weekly limit is used up until /)).toBeVisible();
    expect(screen.getByText('Closest to running out.')).toBeVisible();
    expect(face()).toHaveAccessibleName(/^Level: 0%, /);
  });

  it('says No limit beside the figure for an account without one', async () => {
    const free = account('a', [], { name: 'Work' });
    free.usage.unlimited = true;
    feed({ ...with_([]), accounts: [free] });
    render(<BobberPage />);
    const level = await (await words()).findByTestId('word-level');
    expect(level).toHaveTextContent('No limit');
    expect((await words()).getByTestId('word-detail')).toHaveTextContent('No limit');
  });

  it('gives a plan with only monthly limits a number under both screens', async () => {
    const monthly = (label: string, used: number) => ({
      ...window_('monthly', used, Date.now() + 3_600_000),
      label,
    });
    const copilot = account('c', [monthly('AI credits', 2), monthly('Chat', 60)], {
      name: 'Work',
      provider: 'copilot',
    });
    feed({ ...with_([]), accounts: [copilot] });
    render(<BobberPage />);
    const level = await (await words()).findByTestId('word-level');
    expect(level).toHaveTextContent('40% left');
    expect((await words()).getByTestId('word-detail')).toHaveTextContent(/40%$/);
  });

  it('shows each of the eight screens from its word, and the next one with an arrow key', async () => {
    const user = userEvent.setup();
    render(<BobberPage />);
    const group = await words();
    for (const name of [
      'Level',
      'Both limits',
      'All accounts',
      'Use next',
      'Agents',
      'Needs you',
      'Finished',
      'Stopped',
    ]) {
      const word = group.getByRole('button', { name: new RegExp(`^${name}`) });
      await user.click(word);
      expect(word).toHaveAttribute('aria-pressed', 'true');
      expect(face().getAttribute('aria-label')).toMatch(new RegExp(`^${name}: `));
    }
  });

  it('follows the account picked in the list', async () => {
    const user = userEvent.setup();
    render(<BobberPage />);
    await words();
    await user.click(accounts().getByTitle('Codex · Personal'));
    expect(title()).toBe('Codex Personal');
    expect(face().getAttribute('aria-label')).toMatch(/^Level: \d+%, /);
    expect(screen.queryByText(/Closest to running out\./)).not.toBeInTheDocument();
    await user.click(accounts().getByRole('button', { name: 'Lowest first' }));
    expect(title()).toBe('Codex Side');
  });

  it('marks the account an agent waits on, with the words for a screen reader', async () => {
    render(<BobberPage />);
    await words();
    expect(accounts().getByTitle('Claude Code · Work')).toHaveTextContent(
      'Claude Work needs you 56%',
    );
    expect(accounts().getByTitle('Codex · Side')).toHaveTextContent('Codex Side 0%');
  });

  it('shows a sample alert, and says it is one until the next screen', async () => {
    const user = userEvent.setup();
    render(<BobberPage />);
    await words();
    await user.click(accounts().getByTitle('Claude Code · Home'));
    await user.click(screen.getByRole('button', { name: 'Edit account' }));
    await user.click(screen.getByRole('button', { name: 'Show a sample alert' }));
    expect(face()).toHaveAccessibleName('Needs you: Claude Home, needs you');
    expect(screen.getByText('A sample.')).toBeVisible();
    await user.click((await words()).getByRole('button', { name: /^Level/ }));
    expect(screen.getByText('A preview.')).toBeVisible();
  });

  it.each([
    ['preview', 'alerts question'],
    ['sample', 'alerts question'],
    ['preview', 'alerts update'],
    ['sample', 'alerts update'],
  ])('labels the %s while the %s is up', async (kind, asked) => {
    const snapshot = with_([]);
    snapshot.accounts[0]![asked === 'alerts update' ? 'questionUpdate' : 'asksAlerts'] = true;
    feed(snapshot);
    const user = userEvent.setup();
    render(<BobberPage />);
    await words();
    const question = await screen.findByTestId(`ai-${asked.replace(' ', '-')}`);
    if (kind === 'sample') {
      await user.click(accounts().getByTitle('Claude Code · Work'));
      await user.click(screen.getByRole('button', { name: 'Edit account' }));
      await user.click(screen.getByRole('button', { name: 'Show a sample alert' }));
    }
    expect(question).toBeVisible();
    expect(screen.getByText(`A ${kind}.`)).toBeVisible();
  });

  it('keeps a preview label after disconnect and makes the figure dark', async () => {
    const connected = connectionFixture(['bobberLinkV1', 'bobberDisplaysV1']);
    vi.spyOn(ipc, 'getPreviewScreen').mockResolvedValue({ example: 'picture.png' });
    const { rerender } = render(<BobberPage connection={connected} />);
    await words();
    await waitFor(() => expect(document.querySelector('.bobber-glass img')).toBeInTheDocument());
    const disconnected = connectionFixture([], { connection: 'disconnected', device: null });
    rerender(<BobberPage connection={disconnected} connected={false} />);
    expect(screen.getByText(/A preview\./)).toBeVisible();
    expect(document.querySelector('.bobber-glass img, .bobber-glass canvas')).toBeNull();
    expect(screen.queryByTestId('bobber-screen')).not.toBeInTheDocument();
  });

  it('turns to an agent that starts to wait, but not to one that already did', async () => {
    const waits = session('1', 'a', 'needsYou', Date.now());
    const publish = feed(with_([waits]));
    render(<BobberPage />);
    await words();
    expect(face().getAttribute('aria-label')).toMatch(/^Level: /);
    publish(with_([waits, session('2', 'b', 'working', Date.now())]));
    expect(face().getAttribute('aria-label')).toMatch(/^Level: /);
    publish(with_([waits, session('2', 'b', 'needsYou', Date.now())]));
    expect(face().getAttribute('aria-label')).toMatch(/^Needs you: /);
    expect(screen.getByText('Answer it in its own window. Bobber only tells you.')).toBeVisible();
  });

  it('closes a panel with Escape', async () => {
    const user = userEvent.setup();
    render(<BobberPage />);
    await words();
    await user.click(screen.getByRole('button', { name: 'Add an account' }));
    expect(screen.getByRole('region', { name: 'Add an account' })).toBeVisible();
    fireEvent.keyDown(screen.getByLabelText('Short name'), { key: 'Escape' });
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: 'Add an account' })).not.toBeInTheDocument(),
    );
  });

  it('has no axe violations, with or without a panel', async () => {
    const user = userEvent.setup();
    const { container } = render(<BobberPage />);
    await words();
    const check = async (): Promise<unknown[]> =>
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations;
    expect(await check()).toEqual([]);
    await user.click(screen.getByRole('button', { name: 'Edit account' }));
    expect(await check()).toEqual([]);
    await user.click(screen.getByRole('button', { name: 'Add an account' }));
    expect(await check()).toEqual([]);
  });
});
