import * as hooks from '../hooks/use-kivori';
import * as ipc from '../lib/ipc';
import type { ConnectionStatusDto } from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { App } from '../App';
import { setBuoyPage } from '../features/ai/buoy-page';
import { setDevMode } from '../lib/dev-mode';
import { mockResetAi } from '../lib/ipc/mock-ai';

type User = ReturnType<typeof userEvent.setup>;
const DEV_MODE_KEY = 'kivori.developerMode';
const nav = () => within(screen.getByRole('navigation', { name: 'Main navigation' }));
const go = (user: User, name: string) => user.click(nav().getByRole('button', { name }));
const devSwitch = () => screen.getByRole('switch', { name: 'Developer tools' });

/** Feeds the shell connection events by hand. */
function connect(first: ConnectionStatusDto): (next: ConnectionStatusDto) => void {
  const listeners = new Set<(status: ConnectionStatusDto) => void>();
  vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(first);
  vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => listeners.delete(handler);
  });
  return (next) => act(() => listeners.forEach((handler) => handler(next)));
}

beforeEach(() => {
  history.replaceState({}, '', '/');
  localStorage.clear();
  mockResetAi();
});
afterEach(() => vi.restoreAllMocks());

describe('App shell', () => {
  it('has three pages, named after the product once one was connected', async () => {
    const publish = connect(connectionFixture());
    render(<App />);
    expect(await nav().findByRole('button', { name: 'Pip' })).toBeInTheDocument();
    expect(
      nav()
        .getAllByRole('button')
        .map((b) => b.textContent),
    ).toEqual(['Pip', 'Macros', 'Settings']);
    // The name stays while the cable is out.
    publish(connectionFixture([], { connection: 'disconnected', device: null }));
    expect(nav().getByRole('button', { name: 'Pip' })).toBeInTheDocument();
  });

  it('claims no product before one was ever connected', async () => {
    render(<App />);
    expect(await screen.findByText('Plug in your Kivori')).toBeInTheDocument();
    expect(nav().getByRole('button', { name: 'Kivori' })).toBeInTheDocument();
    expect(screen.getByTestId('status')).toHaveTextContent('Not connected');
  });

  it('looks for AI accounts only once Buoy is opened from Settings', async () => {
    const user = userEvent.setup();
    const search = vi.spyOn(ipc, 'searchAiAccounts');
    render(<App />);
    await go(user, 'Settings');
    expect(nav().queryByRole('button', { name: 'Buoy' })).not.toBeInTheDocument();
    expect(search).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Open Buoy' }));
    expect(nav().getByRole('button', { name: 'Buoy' })).toHaveAttribute('aria-current', 'page');
    await waitFor(() => expect(search).toHaveBeenCalledExactlyOnceWith(false));
    expect(await screen.findByText('No accounts found')).toBeVisible();
  });

  it('says on Buoy’s tab that an agent waits, except on its own page', async () => {
    history.replaceState({}, '', '/?ai=sample');
    setBuoyPage(true);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await nav().findByRole('button', { name: 'Buoy Needs you' }));
    expect(nav().getByRole('button', { name: 'Buoy' })).toBeInTheDocument();
    await go(user, 'Macros');
    expect(nav().getByRole('button', { name: 'Buoy Needs you' })).toBeInTheDocument();
    act(() => setBuoyPage(false));
  });

  it('marks the current page and moves the focus to its title', async () => {
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Settings');
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus(),
    );
    expect(nav().getByRole('button', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');
    expect(nav().getByRole('button', { name: 'Kivori' })).not.toHaveAttribute('aria-current');
  });

  it('opens and closes the device’s details from its status, on any page', async () => {
    const user = userEvent.setup();
    connect(connectionFixture());
    render(<App />);
    await waitFor(() => expect(screen.getByTestId('status')).toHaveTextContent('Connected'));
    await go(user, 'Settings');
    await user.click(screen.getByTestId('status'));
    const details = await screen.findByRole('region', { name: 'Kivori Pip' });
    expect(within(details).getByTestId('device-firmware')).toHaveTextContent('0.1.0');
    expect(within(details).getByTestId('device-hw-rev')).toHaveTextContent('Unknown');
    expect(within(details).queryByTestId('device-build')).not.toBeInTheDocument();
    await user.click(screen.getByTestId('status'));
    expect(screen.queryByRole('region', { name: 'Kivori Pip' })).not.toBeInTheDocument();
  });

  it('keeps the focus on the page when the thing that had it goes away', async () => {
    const publish = connect(connectionFixture());
    localStorage.setItem(DEV_MODE_KEY, 'true');
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Settings');
    await user.click(screen.getByRole('button', { name: 'Social reactions' }));
    screen.getByRole('button', { name: 'Greet' }).focus();
    publish(
      connectionFixture(['physicalInputV1', 'productIdentityV1'], { connectionGeneration: 2 }),
    );
    expect(screen.queryByRole('button', { name: 'Greet' })).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus();
  });
});

describe('the build a device runs', () => {
  const built = (sourceId: string, dirty = false): ConnectionStatusDto => {
    const status = connectionFixture();
    status.device!.build = { sourceId, dirty };
    return status;
  };
  const open = async (status: ConnectionStatusDto): Promise<void> => {
    vi.spyOn(hooks, 'useAppInfo').mockReturnValue({
      appVersion: '0.1.0',
      protocolVersion: { major: 0, minor: 1 },
      supportedMajors: [0],
      deviceStudioEnabled: false,
      sourceId: 'aaaa1111',
    });
    connect(status);
    render(<App />);
    await userEvent.click(await screen.findByTestId('status'));
    await screen.findByTestId('device-firmware');
  };

  it('warns everyone about a build with uncommitted changes', async () => {
    await open(built('aaaa1111', true));
    expect(screen.getByTestId('device-build-dirty')).toBeInTheDocument();
  });

  it('mentions another source only to a developer', async () => {
    await open(built('bbbb2222'));
    expect(screen.queryByTestId('device-build-differs')).not.toBeInTheDocument();
    act(() => setDevMode(true));
    expect(screen.getByTestId('device-build-differs')).toHaveTextContent('bbbb2222');
    act(() => setDevMode(false));
  });
});

describe('Developer tools', () => {
  it('stay behind their switch, and the choice is kept', async () => {
    const user = userEvent.setup();
    const first = render(<App />);
    await go(user, 'Settings');
    expect(devSwitch()).not.toBeChecked();
    expect(screen.queryByText('Protocol')).not.toBeInTheDocument();
    await user.click(devSwitch());
    expect(await screen.findByRole('heading', { name: 'Activity' })).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    first.unmount();
    render(<App />);
    await go(user, 'Settings');
    expect(devSwitch()).toBeChecked();
  });

  it('give the focus back when the Studio is taken away', async () => {
    localStorage.setItem(DEV_MODE_KEY, 'true');
    const info = {
      appVersion: '0.1.0',
      protocolVersion: { major: 0, minor: 1 },
      supportedMajors: [0],
      deviceStudioEnabled: true,
    };
    const availability = vi.spyOn(hooks, 'useAppInfo').mockReturnValue(info);
    const user = userEvent.setup();
    const page = render(<App />);
    await go(user, 'Settings');
    screen.getByRole('button', { name: 'Device Studio' }).focus();
    availability.mockReturnValue({ ...info, deviceStudioEnabled: false });
    page.rerender(<App />);
    expect(screen.queryByRole('button', { name: 'Device Studio' })).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus();
  });

  it('are off when storage throws', async () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage blocked');
    });
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Settings');
    expect(devSwitch()).not.toBeChecked();
  });
});

describe('updates', () => {
  it('opens them when the tray asks, on whatever page the window is', async () => {
    let show = (): void => {};
    vi.spyOn(ipc, 'onUpdateDialogRequested').mockImplementation(async (handler) => {
      show = handler;
      return () => {};
    });
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Macros');
    act(() => show());
    expect(await screen.findByRole('region', { name: 'Updates' })).toBeInTheDocument();
  });

  it('asks before new firmware, starts it on a yes, and can wait', async () => {
    const user = userEvent.setup();
    connect(connectionFixture());
    const none = await ipc.getFirmwareOffer();
    const status = await ipc.getFirmwareStatus();
    vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue({ ...status, advice: 'updateAvailable' });
    vi.spyOn(ipc, 'getFirmwareOffer').mockResolvedValue({
      ...none,
      kind: 'offerOptional',
      product: 'Kivori Pip',
      from: '0.1.0',
      to: '0.2.0',
      key: 'a',
    });
    let offer: (next: typeof none) => void = () => {};
    vi.spyOn(ipc, 'onFirmwareOffer').mockImplementation(async (handler) => {
      offer = handler;
      return () => {};
    });
    const accept = vi.spyOn(ipc, 'acceptFirmwareOffer').mockResolvedValue(undefined);
    const later = vi.spyOn(ipc, 'dismissFirmwareOffer').mockImplementation(async () => {
      offer(none);
      return none;
    });
    render(<App />);
    expect(await screen.findByText('New firmware for your Pip')).toBeInTheDocument();
    expect(screen.getByText(/0\.1\.0.*0\.2\.0/)).toBeInTheDocument();
    expect(accept).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Update now' }));
    expect(accept).toHaveBeenCalledTimes(1);
    await user.click(await screen.findByRole('button', { name: 'Later' }));
    expect(later).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.queryByText('New firmware for your Pip')).not.toBeInTheDocument(),
    );
    // Put off, not forgotten.
    expect(screen.getByRole('button', { name: 'Update ready' })).toBeInTheDocument();
  });
});
