import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { mockGrantAccessibility, mockResetOnboarding } from '@/lib/ipc/mock';
import { strings } from '@/lib/i18n/strings';
import { connectionFixture } from '@/test/connection';
import { App } from '../../../App';

const { title, action, later } = strings.desk.notice.keys;
const asked = async (): Promise<boolean> => (await ipc.getOnboarding()).accessibilityAsked;
const settle = (): Promise<void> =>
  act(() => new Promise<void>((resolve) => setTimeout(resolve, 60)));
const open = async (): Promise<() => void> => {
  const { unmount } = render(<App />);
  await screen.findByRole('navigation', { name: 'Main navigation' });
  await settle();
  return unmount;
};

// An existing install: setup finished long ago, and Solmarin has never asked for Accessibility.
beforeEach(() => {
  history.replaceState({}, '', '/?mock=mac');
  mockResetOnboarding(true, false);
  vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
  vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async () => () => {});
});
afterEach(() => {
  vi.restoreAllMocks();
  history.replaceState({}, '', '/');
});

describe('the one automatic Accessibility ask (setup already finished)', () => {
  it('asks once, records it, and never comes back by itself after Not now', async () => {
    const user = userEvent.setup();
    const close = await open();
    expect(screen.getByText(title)).toBeInTheDocument();
    await waitFor(async () => expect(await asked()).toBe(true));
    await user.click(screen.getByRole('button', { name: later }));
    expect(screen.queryByText(title)).not.toBeInTheDocument();
    close();
    await open();
    expect(screen.queryByText(title)).not.toBeInTheDocument();
  });

  it('waits behind a connection problem, without counting as asked', async () => {
    vi.mocked(ipc.getConnectionStatus).mockResolvedValue(
      connectionFixture([], { connection: 'disconnected', device: null }),
    );
    await open();
    expect(screen.queryByText(title)).not.toBeInTheDocument();
    expect(await asked()).toBe(false);
  });

  it('goes away by itself once macOS allows it', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(screen.getByRole('button', { name: action }));
    mockGrantAccessibility();
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => expect(screen.queryByText(title)).not.toBeInTheDocument());
  });

  it('says nothing when it is already allowed, not needed here, or was asked before', async () => {
    mockGrantAccessibility();
    let close = await open();
    expect(screen.queryByText(title)).not.toBeInTheDocument();
    expect(await asked()).toBe(false);
    close();

    history.replaceState({}, '', '/?mock=connected');
    mockResetOnboarding(true, false);
    close = await open();
    expect(screen.queryByText(title)).not.toBeInTheDocument();
    expect(await asked()).toBe(false);
    close();

    history.replaceState({}, '', '/?mock=mac');
    mockResetOnboarding(true, true);
    await open();
    expect(screen.queryByText(title)).not.toBeInTheDocument();
  });
});
