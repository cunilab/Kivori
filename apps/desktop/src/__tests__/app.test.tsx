import * as hooks from '../hooks/use-solmarin';
import * as ipc from '../lib/ipc';
import { mockResetAi } from '../lib/ipc/mock-ai';
import type { AiSnapshotDto, ConnectionStatusDto, OnboardingDto } from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { bobber, bobberIsSetUp, connect, nav, pageNames } from '../test/window';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { App } from '../App';
import { setBobberPage } from '../features/ai/bobber-page';
import { setDevMode } from '../lib/dev-mode';
import { mockResetConfig, mockResetOnboarding } from '../lib/ipc/mock';

type User = ReturnType<typeof userEvent.setup>;
const DEV_MODE_KEY = 'solmarin.developerMode';
const go = (user: User, name: string) => user.click(nav().getByRole('button', { name }));
const devSwitch = () => screen.getByRole('switch', { name: 'Developer tools' });

beforeEach(() => {
  history.replaceState({}, '', '/');
  localStorage.clear();
  mockResetAi();
  mockResetOnboarding(true, true);
});
afterEach(() => vi.restoreAllMocks());

describe('App shell', () => {
  it('has three pages, named after the product once one was connected', async () => {
    const publish = connect(connectionFixture());
    render(<App />);
    expect(await nav().findByRole('button', { name: 'Capstan' })).toBeInTheDocument();
    expect(
      nav()
        .getAllByRole('button')
        .map((b) => b.textContent),
    ).toEqual(['Capstan', 'Macros', 'Settings']);
    // The name stays while the cable is out.
    publish(connectionFixture([], { connection: 'disconnected', device: null }));
    expect(nav().getByRole('button', { name: 'Capstan' })).toBeInTheDocument();
  });

  it('claims no product before one was ever connected', async () => {
    history.replaceState({}, '', '/?mock=none');
    render(<App />);
    expect(await screen.findByText('Plug in your Solmarin')).toBeInTheDocument();
    expect(nav().getByRole('button', { name: 'Solmarin' })).toBeInTheDocument();
    expect(screen.getByTestId('status')).toHaveTextContent('Not connected');
  });

  it('reads no AI accounts for Bobber’s page while no Bobber is on the line', async () => {
    const user = userEvent.setup();
    const search = vi.spyOn(ipc, 'searchAiAccounts');
    render(<App />);
    await go(user, 'Settings');
    expect(nav().queryByRole('button', { name: 'Bobber' })).not.toBeInTheDocument();
    expect(search).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Open Bobber' }));
    expect(nav().getByRole('button', { name: 'Bobber' })).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByText(/Connect your device to read AI usage/)).toBeVisible();
    expect(search).not.toHaveBeenCalled();
  });

  it('says on Bobber’s tab that an agent waits, except on its own page', async () => {
    history.replaceState({}, '', '/?ai=sample');
    setBobberPage(true);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await nav().findByRole('button', { name: 'Bobber Needs you' }));
    expect(nav().getByRole('button', { name: 'Bobber' })).toBeInTheDocument();
    await go(user, 'Macros');
    expect(nav().getByRole('button', { name: 'Bobber Needs you' })).toBeInTheDocument();
    act(() => setBobberPage(false));
  });

  it('asks about the earlier app in a card, and for key presses under it', async () => {
    vi.spyOn(ipc, 'getOnboarding').mockResolvedValue({
      completed: true,
      accessibilityAsked: false,
    });
    vi.spyOn(ipc, 'getAccessibility').mockResolvedValue('missing');
    vi.spyOn(ipc, 'getCarryOver').mockResolvedValue({
      oldName: 'Before',
      settings: 'pending',
      keptFolder: 'C:/data/before',
      missingCopies: [],
      missingSettings: [],
      oldAppInstalled: false,
    });
    const marked = vi.spyOn(ipc, 'markAccessibilityAsked');
    connect(connectionFixture());
    const user = userEvent.setup();
    render(<App />);
    const card = await screen.findByRole('alertdialog');
    expect(card).toHaveTextContent('did not come over yet');
    expect(screen.queryByText('Let Solmarin press keys for you?')).not.toBeInTheDocument();
    expect(marked).not.toHaveBeenCalled();
    await user.click(within(card).getByRole('button', { name: 'OK' }));
    // One card only, and the question for the permission is still there after it.
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(await screen.findByText('Let Solmarin press keys for you?')).toBeVisible();
    await waitFor(() => expect(marked).toHaveBeenCalled());
  });

  it('marks the current page and moves the focus to its title', async () => {
    history.replaceState({}, '', '/?mock=none');
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Settings');
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus(),
    );
    expect(nav().getByRole('button', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');
    expect(nav().getByRole('button', { name: 'Solmarin' })).not.toHaveAttribute('aria-current');
  });

  it('opens and closes the device’s details from its status, on any page', async () => {
    const user = userEvent.setup();
    connect(connectionFixture());
    render(<App />);
    await waitFor(() => expect(screen.getByTestId('status')).toHaveTextContent('Connected'));
    await go(user, 'Settings');
    await user.click(screen.getByTestId('status'));
    const details = await screen.findByRole('region', { name: 'Solmarin Capstan' });
    expect(within(details).getByTestId('device-firmware')).toHaveTextContent('0.1.0');
    expect(within(details).getByTestId('device-hw-rev')).toHaveTextContent('Unknown');
    expect(within(details).queryByTestId('device-build')).not.toBeInTheDocument();
    await user.click(screen.getByTestId('status'));
    expect(screen.queryByRole('region', { name: 'Solmarin Capstan' })).not.toBeInTheDocument();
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

describe('a connected Bobber', () => {
  it('has its own page and settings, and no knob pages', async () => {
    bobberIsSetUp();
    connect(bobber());
    render(<App />);
    expect(await nav().findByRole('button', { name: 'Bobber' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(pageNames()).toEqual(['Bobber', 'Settings']);
    expect(await screen.findByRole('button', { name: 'Displays' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Touch' })).toBeInTheDocument();
  });

  it('keeps an unknown device neutral even when it remembers a Bobber', async () => {
    const remembered = bobber().device!.presentation!;
    connect(
      connectionFixture([], {
        device: {
          ...connectionFixture().device!,
          identity: { ...connectionFixture().device!.identity!, known: false },
          presentation: null,
        },
      }),
    );
    vi.spyOn(ipc, 'getDeviceCatalog').mockResolvedValue({ remembered, announced: [] });
    render(<App />);
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Check firmware' })).not.toBeInTheDocument(),
    );
    expect(pageNames()).toEqual(['Solmarin', 'Macros', 'Settings']);
  });

  it.each(['incompatible', 'unknown', 'pending'] as const)(
    'waits for the remembered Bobber catalogue before considering setup with %s identity',
    async (state) => {
      mockResetOnboarding(false, true);
      const remembered = bobber().device!.presentation!;
      const fixture = connectionFixture();
      connect(
        connectionFixture([], {
          connection: state === 'incompatible' ? 'incompatible' : 'connected',
          device: {
            ...fixture.device!,
            identity: state === 'unknown' ? { ...fixture.device!.identity!, known: false } : null,
            presentation: null,
          },
        }),
      );
      let catalogue!: (value: Awaited<ReturnType<typeof ipc.getDeviceCatalog>>) => void;
      vi.spyOn(ipc, 'getDeviceCatalog').mockReturnValue(
        new Promise((resolve) => {
          catalogue = resolve;
        }),
      );
      render(<App />);
      await screen.findByTestId('status');
      expect(screen.queryByTestId('onboarding-progress')).not.toBeInTheDocument();
      await act(async () => catalogue({ remembered, announced: [] }));
      expect(screen.queryByTestId('onboarding-progress')).not.toBeInTheDocument();
      expect(pageNames()).toEqual(
        state === 'pending' ? ['Bobber', 'Settings'] : ['Solmarin', 'Macros', 'Settings'],
      );
    },
  );

  it('keeps the same Bobber panel while a reconnect identifies the device', async () => {
    mockResetOnboarding(false, true);
    bobberIsSetUp();
    const device = bobber();
    const publish = connect(device);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Displays' }));
    const displays = () => screen.getByRole('heading', { name: 'Displays', level: 2 });
    const panel = displays();
    for (const connection of ['connecting', 'connected'] as const) {
      publish({ ...device, connection, retryCount: 1, device: null, capabilities: [] });
      expect(displays()).toBe(panel);
      expect(pageNames()).toEqual(['Bobber', 'Settings']);
      expect(screen.queryByTestId('onboarding-progress')).not.toBeInTheDocument();
    }
    publish({ ...device, connectionGeneration: 2 });
    expect(displays()).toBe(panel);
  });

  it('opens first setup for a fresh connected Capstan when the catalogue answers', async () => {
    mockResetOnboarding(false, true);
    connect(connectionFixture());
    let catalogue!: (value: Awaited<ReturnType<typeof ipc.getDeviceCatalog>>) => void;
    vi.spyOn(ipc, 'getDeviceCatalog').mockReturnValue(
      new Promise((resolve) => {
        catalogue = resolve;
      }),
    );
    render(<App />);
    expect(await nav().findByRole('button', { name: 'Capstan' })).toBeVisible();
    expect(screen.queryByTestId('onboarding-progress')).not.toBeInTheDocument();
    await act(async () => catalogue({ remembered: null, announced: [] }));
    expect(screen.getByTestId('onboarding-progress')).toBeVisible();
  });

  it('helps an empty install tell what it has, naming only announced products', async () => {
    history.replaceState({}, '', '/?mock=none');
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId('status'));
    const details = await screen.findByRole('region', { name: 'Plug in your Solmarin' });
    expect(await within(details).findByText('Solmarin Capstan')).toBeInTheDocument();
    expect(within(details).queryByText('Solmarin Bobber')).not.toBeInTheDocument();
    expect(within(details).getByRole('button', { name: 'Restore with BOOT' })).toBeEnabled();
  });

  it('keeps its pages while unplugged and moves the focus on a product switch', async () => {
    bobberIsSetUp();
    const publish = connect(bobber());
    render(<App />);
    const tab = await nav().findByRole('button', { name: 'Bobber' });
    act(() => tab.focus());
    publish({ ...bobber(), connection: 'disconnected', device: null, capabilities: [] });
    expect(pageNames()).toEqual(['Bobber', 'Settings']);
    expect(tab).toHaveFocus();
    publish(connectionFixture());
    await waitFor(() => expect(pageNames()).toEqual(['Capstan', 'Macros', 'Settings']));
    await waitFor(() => expect(screen.getByRole('heading', { level: 1 })).toHaveFocus());
  });

  it.each(['setup', 'its page'] as const)(
    'asks for a search again after a quick reconnect in %s',
    async (place) => {
      if (place === 'its page') bobberIsSetUp();
      const publish = connect(bobber());
      const never: AiSnapshotDto = {
        accounts: [],
        sessions: [],
        search: { state: 'never', unchecked: [], costly: [], full: false },
      };
      vi.spyOn(ipc, 'getAiSnapshot').mockResolvedValue(never);
      const search = vi.spyOn(ipc, 'searchAiAccounts').mockResolvedValue(never);
      const user = userEvent.setup();
      render(<App />);
      if (place === 'setup') {
        await user.click(await screen.findByRole('button', { name: 'Skip step' }));
      }
      await waitFor(() => expect(search).toHaveBeenCalledExactlyOnceWith(false));
      publish({ ...bobber(), connectionGeneration: 2 });
      await waitFor(() => expect(search).toHaveBeenCalledTimes(2));
      expect(screen.getByText('No account search has finished yet.')).toBeVisible();
      expect(screen.queryByText(/Looking for Claude Code/)).not.toBeInTheDocument();
    },
  );

  it('opens its saved settings after the Capstan ones were reset, and saves the next edit', async () => {
    bobberIsSetUp();
    const previous = await ipc.getBobberSettings();
    const saved = await ipc.setBobberSettings({ ...previous, volume: 35, clockFace: 'hands' });
    const reset = vi.spyOn(ipc, 'resetConfig');
    const publish = connect(connectionFixture());
    const user = userEvent.setup();
    try {
      render(<App />);
      await go(user, 'Settings');
      await user.click(screen.getByRole('button', { name: 'Reset everything' }));
      await user.click(
        within(screen.getByRole('group', { name: 'Reset everything?' })).getByRole('button', {
          name: 'Reset',
        }),
      );
      await waitFor(() => expect(reset).toHaveBeenCalledOnce());
      publish({ ...bobber(), connectionGeneration: 2 });
      await go(user, 'Settings');
      await go(user, 'Bobber');
      await user.click(await screen.findByRole('button', { name: 'Displays' }));
      expect(await screen.findByRole('radio', { name: 'Hands' })).toBeChecked();
      expect(screen.getByText('35%')).toBeVisible();
      await user.click(screen.getByRole('radio', { name: 'Digital' }));
      await waitFor(async () =>
        expect(await ipc.getBobberSettings()).toEqual({ ...saved, clockFace: 'digital' }),
      );
    } finally {
      await ipc.setBobberSettings(previous);
    }
  });

  it('starts its setup by itself and waits for a tap from the current connection', async () => {
    const device = bobber();
    device.capabilities.push('usageScreenV1');
    const publish = connect(device);
    let taps = 3;
    const read = vi.spyOn(ipc, 'getUsageScreen').mockImplementation(async () => ({
      taps,
      face: 0,
      layer: 0,
      pixels: null,
    }));
    render(<App />);
    const user = userEvent.setup();
    const first = await screen.findByRole('heading', { name: 'Check firmware' });
    await waitFor(() => expect(first).toHaveFocus());
    for (const heading of ['Find AI accounts', 'Choose your first display', 'Try a tap']) {
      await user.click(screen.getByRole('button', { name: 'Skip step' }));
      expect(screen.getByRole('heading', { name: heading })).toHaveFocus();
    }
    await waitFor(() => expect(read).toHaveBeenCalledWith(1, false));
    const finish = screen.getByRole('button', { name: 'Finish' });
    expect(finish).toBeDisabled();
    taps = 20;
    publish({ ...device, connectionGeneration: 2 });
    await waitFor(() => expect(read).toHaveBeenCalledWith(2, false));
    expect(finish).toBeDisabled();
    taps = 21;
    await waitFor(() => expect(finish).toBeEnabled(), { timeout: 2000 });
    await user.click(finish);
    expect(await nav().findByRole('button', { name: 'Bobber' })).toHaveAttribute(
      'aria-current',
      'page',
    );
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
  const offerFirmware = (kind: 'offerOptional' | 'required' = 'offerOptional') =>
    vi.spyOn(ipc, 'getFirmwareOffer').mockResolvedValue({
      kind,
      product: 'Solmarin Capstan',
      from: '0.1.0',
      to: '0.2.0',
      reason: kind === 'required' ? 'protocolTooOld' : null,
      key: kind,
    });

  it.each([
    ['device', 'portBusy'],
    ['setup', 'timeout'],
    ['updates', 'writeFailed'],
    ['notice', 'portBusy'],
  ] as const)('retries a restore started from %s after %s', async (source, failure) => {
    history.replaceState({}, '', '/?mock=connected');
    if (source === 'setup') mockResetOnboarding(false, true);
    const live = connectionFixture();
    const incompatible = { ...live, connection: 'incompatible' as const };
    const publish = connect(source === 'notice' ? incompatible : live);
    let showUpdates = (): void => {};
    vi.spyOn(ipc, 'onUpdateDialogRequested').mockImplementation(async (handler) => {
      showUpdates = handler;
      return () => {};
    });
    const idle = await ipc.getFirmwareStatus();
    const status = vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(idle);
    const restore = vi.spyOn(ipc, 'restoreFirmware').mockImplementation(async () => {
      status.mockResolvedValue({ ...idle, phase: 'failed', failure });
    });
    const ordinary = vi.spyOn(ipc, 'flashFirmware').mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App />);

    if (source === 'setup') {
      await screen.findByTestId('onboarding-progress');
      publish({ ...live, connection: 'disconnected', device: null, capabilities: [] });
      await user.click(await screen.findByRole('button', { name: 'Restore firmware' }));
    } else if (source === 'notice') {
      await user.click(
        await within(await screen.findByTestId('note')).findByRole('button', {
          name: 'Restore with BOOT',
        }),
      );
    } else {
      if (source === 'updates') {
        await screen.findByTestId('status');
        publish(incompatible);
        act(() => showUpdates());
      } else {
        await user.click(await screen.findByTestId('status'));
      }
      const region = await screen.findByRole('region', {
        name: source === 'device' ? 'Solmarin Capstan' : 'Updates',
      });
      await user.click(await within(region).findByRole('button', { name: /Restore with/ }));
    }
    await user.click(await screen.findByRole('button', { name: 'Restore now' }));
    const retry = await screen.findByRole('button', { name: 'Try again' });
    expect(screen.getAllByRole('button', { name: 'Try again' })).toEqual([retry]);
    await user.click(retry);
    expect(restore).toHaveBeenCalledTimes(2);
    expect(ordinary).not.toHaveBeenCalled();
  });

  it('starts an ordinary update after cancelling the restore notice', async () => {
    history.replaceState({}, '', '/?mock=incompatible');
    offerFirmware('required');
    const start = vi.spyOn(ipc, 'acceptFirmwareOffer').mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App />);
    const note = within(await screen.findByTestId('note'));
    await user.click(await note.findByRole('button', { name: 'Restore with BOOT' }));
    await user.click(await screen.findByRole('button', { name: 'Cancel' }));
    await user.click(note.getByRole('button', { name: 'Update now' }));
    expect(start).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });

  it.each(['Macros', 'Settings'])(
    'opens an incompatible device requirement from %s without an offer',
    async (page) => {
      connect(connectionFixture([], { connection: 'incompatible' }));
      const user = userEvent.setup();
      render(<App />);
      await waitFor(() => expect(nav().getByRole('button', { name: page })).toBeVisible());
      await go(user, page);
      await user.click(await screen.findByRole('button', { name: 'Update ready' }));
      expect(await screen.findByRole('region', { name: 'Updates' })).toBeVisible();
    },
  );

  it.each(['Macros', 'Settings'])(
    'opens the visible failure through the top row on %s and clears it when dismissed',
    async (page) => {
      history.replaceState({}, '', '/?mock=flashfail');
      const show = await ipc.getFirmwareStatus();
      vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(show);
      const user = userEvent.setup();
      render(<App />);
      await user.click(await nav().findByRole('button', { name: page }));
      await user.click(await screen.findByRole('button', { name: 'Update ready' }));
      const updates = within(await screen.findByRole('region', { name: 'Updates' }));
      expect(await updates.findByText(/did not switch to update mode/)).toBeVisible();
      await user.click(updates.getByRole('button', { name: 'Close' }));
      await user.click(
        within(await screen.findByTestId('note')).getByRole('button', { name: 'OK' }),
      );
      expect(screen.queryByRole('button', { name: 'Update ready' })).not.toBeInTheDocument();
    },
  );

  it('continues to show the same firmware run when first setup opens and shows its result there', async () => {
    history.replaceState({}, '', '/?mock=update');
    offerFirmware();
    connect(connectionFixture());
    let answerSetup!: (value: OnboardingDto) => void;
    vi.spyOn(ipc, 'getOnboarding').mockReturnValue(
      new Promise((resolve) => {
        answerSetup = resolve;
      }),
    );
    const idle = await ipc.getFirmwareStatus();
    const status = vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(idle);
    const start = vi.spyOn(ipc, 'acceptFirmwareOffer').mockImplementation(async () => {
      status.mockResolvedValue({ ...idle, phase: 'flashing' });
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Update now' }));
    const phase = await screen.findByText('Copying');
    expect(phase).toHaveAttribute('aria-current', 'step');
    await act(async () => answerSetup({ completed: false, accessibilityAsked: true }));
    const setup = within(await screen.findByRole('main', { name: 'Set up Solmarin' }));
    expect(setup.getByText('Copying')).toHaveAttribute('aria-current', 'step');
    status.mockResolvedValue({ ...idle, phase: 'succeeded' });
    expect(await setup.findByText('Your Capstan is up to date')).toBeVisible();
    expect(start).toHaveBeenCalledTimes(1);
  });

  it.each(['main window', 'first setup'])(
    'holds the firmware offer until the carry-over answer in the %s',
    async (where) => {
      history.replaceState({}, '', '/?mock=update');
      offerFirmware();
      if (where === 'first setup') mockResetOnboarding(false, true);
      let answer!: (value: Awaited<ReturnType<typeof ipc.getCarryOver>>) => void;
      vi.spyOn(ipc, 'getCarryOver').mockReturnValue(
        new Promise((resolve) => {
          answer = resolve;
        }),
      );
      const user = userEvent.setup();
      render(<App />);
      await waitFor(() => {
        expect(screen.getByRole('main')).toBeVisible();
        expect(screen.queryByRole('button', { name: 'Update now' })).not.toBeInTheDocument();
      });
      await act(async () =>
        answer({
          oldName: 'Before',
          settings: 'pending',
          keptFolder: 'C:/data/before',
          missingCopies: [],
          missingSettings: [],
          oldAppInstalled: false,
        }),
      );
      expect(await screen.findByTestId('carry-over')).toBeVisible();
      expect(screen.queryByText('New firmware for your Capstan')).not.toBeInTheDocument();
      await user.click(
        within(screen.getByTestId('carry-over')).getByRole('button', { name: 'OK' }),
      );
      expect(await screen.findByRole('button', { name: 'Update now' })).toBeVisible();
    },
  );

  it.each(['Capstan', 'Bobber'])(
    'opens Updates inside %s setup when the tray asks',
    async (device) => {
      history.replaceState({}, '', '/?mock=update');
      offerFirmware();
      mockResetOnboarding(false, true);
      connect(device === 'Capstan' ? connectionFixture() : bobber());
      let show = (): void => {};
      vi.spyOn(ipc, 'onFirmwareOfferRequested').mockImplementation(async (handler) => {
        show = handler;
        return () => {};
      });
      render(<App />);
      const setup = within(await screen.findByRole('main', { name: 'Set up Solmarin' }));
      act(() => show());
      expect(await setup.findByRole('region', { name: 'Updates' })).toBeVisible();
    },
  );

  it('opens Updates when an ordinary update start is refused', async () => {
    history.replaceState({}, '', '/?mock=update');
    offerFirmware();
    vi.spyOn(ipc, 'acceptFirmwareOffer').mockRejectedValue(new Error('Port busy'));
    const user = userEvent.setup();
    render(<App />);
    const start = await screen.findByRole('button', { name: 'Update now' });
    expect(screen.queryByRole('region', { name: 'Updates' })).not.toBeInTheDocument();
    await user.click(start);
    expect(await screen.findByRole('region', { name: 'Updates' })).toBeVisible();
  });

  it('leaves no firmware failure on the desk after deciding not to identify the board', async () => {
    history.replaceState({}, '', '/?mock=connected');
    const live = connectionFixture();
    connect(live);
    const idle = await ipc.getFirmwareStatus();
    const status = vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(idle);
    vi.spyOn(ipc, 'restoreFirmware').mockImplementation(async () => {
      status.mockResolvedValue({
        ...idle,
        phase: 'failed',
        failure: 'chooseProduct',
        restoreChoices: [
          { id: 'capstan', name: 'Capstan', board: 'test', boardName: 'Board', questionId: 1 },
        ],
      });
    });
    const dismiss = vi.spyOn(ipc, 'dismissFirmwareRestoreChoice').mockImplementation(async () => {
      status.mockResolvedValue(idle);
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId('status'));
    await user.click(await screen.findByRole('button', { name: 'Restore with BOOT' }));
    await user.click(await screen.findByRole('button', { name: 'Restore now' }));
    await user.click(
      await within(await screen.findByTestId('note')).findByRole('button', { name: 'Pick it' }),
    );
    const updates = within(await screen.findByRole('region', { name: 'Updates' }));
    await user.click(await updates.findByRole('button', { name: 'I’m not sure' }));
    expect(dismiss).toHaveBeenCalledExactlyOnceWith(1);
    await user.click(updates.getByRole('button', { name: 'Close' }));
    await waitFor(() => {
      expect(document.querySelector('[data-note^="firmware-failed"]')).toBeNull();
      expect(screen.queryByRole('button', { name: 'Update ready' })).not.toBeInTheDocument();
    });
  });

  it.each(['Macros', 'Settings'])(
    'opens a firmware offer through the top row on %s',
    async (page) => {
      history.replaceState({}, '', '/?mock=update');
      offerFirmware();
      const user = userEvent.setup();
      render(<App />);
      await user.click(await nav().findByRole('button', { name: page }));
      await user.click(await screen.findByRole('button', { name: 'Update ready' }));
      expect(
        await within(await screen.findByRole('region', { name: 'Updates' })).findByText(
          /includes newer firmware/,
        ),
      ).toBeVisible();
    },
  );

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

  it('shows Update ready in the top row on Macros and Settings', async () => {
    vi.spyOn(ipc, 'getUpdateStatus').mockResolvedValue({
      state: 'available',
      reason: null,
      currentVersion: '0.3.1',
      lastChecked: null,
      autoCheck: true,
      update: {
        version: '0.4.0',
        notes: 'Test update',
        date: '2026-10-12',
      },
      progress: null,
    });
    vi.spyOn(ipc, 'onUpdateStatus').mockResolvedValue(() => {});
    const user = userEvent.setup();
    render(<App />);
    await go(user, 'Macros');
    expect(await screen.findByRole('button', { name: 'Update ready' })).toBeInTheDocument();
    await go(user, 'Settings');
    expect(screen.getByRole('button', { name: 'Update ready' })).toBeInTheDocument();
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
      product: 'Solmarin Capstan',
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
    expect(await screen.findByText('New firmware for your Capstan')).toBeInTheDocument();
    expect(screen.getByText(/0\.1\.0.*0\.2\.0/)).toBeInTheDocument();
    expect(accept).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Update now' }));
    expect(accept).toHaveBeenCalledTimes(1);
    await user.click(await screen.findByRole('button', { name: 'Later' }));
    expect(later).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.queryByText('New firmware for your Capstan')).not.toBeInTheDocument(),
    );
    // Put off, not forgotten.
    expect(screen.getByRole('button', { name: 'Update ready' })).toBeInTheDocument();
  });
});

it('keeps the sound and microphone counts and their panel when shortcuts are paused', async () => {
  history.replaceState({}, '', '/?mock=connected');
  connect(connectionFixture());
  const desk = await ipc.getDeskStatus();
  const config = mockResetConfig();
  vi.spyOn(ipc, 'getConfig').mockResolvedValue(config);
  vi.spyOn(ipc, 'onDeskStatus').mockResolvedValue(() => {});
  vi.spyOn(ipc, 'getDeskStatus').mockResolvedValue({
    ...desk,
    profileId: config.profiles.find((profile) =>
      profile.buttons.some(({ press }) => press.deviceLabel),
    )!.id,
    buttonLabels: ['', '', ''],
  });
  const user = userEvent.setup();
  render(<App />);
  const paused = await screen.findByText('Shortcuts are paused');
  const computer = screen.getByRole('button', { name: /Open this computer/ });
  expect(computer).toHaveTextContent(/Sound.*Mic/i);
  expect(within(paused.closest('.note') as HTMLElement).queryByRole('button')).toBeNull();
  await user.click(computer);
  expect(await screen.findByRole('region', { name: 'This computer' })).toBeVisible();
});
