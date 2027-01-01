import * as hooks from '../hooks/use-kivori';
import * as ipc from '../lib/ipc';
import { mockResetAi } from '../lib/ipc/mock-ai';
import type { AiSnapshotDto, ConnectionStatusDto } from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { App } from '../App';
import { resetPageTabs } from '../components/kivori/page-tabs';
import { setDevMode } from '../lib/dev-mode';

const DEV_MODE_KEY = 'kivori.developerMode';
const navigation = () => within(screen.getByRole('navigation', { name: 'Main navigation' }));
const navLabels = (): (string | null)[] =>
  navigation()
    .getAllByRole('button')
    .map((b) => b.textContent);

function usageDisplayConnection(): ConnectionStatusDto {
  const display = connectionFixture(['buoyLinkV1', 'buoyDisplaysV1']);
  display.device!.presentation = {
    displayName: 'Kivori Buoy',
    model: 'KV-B1',
    art: null,
    controlLayout: null,
    desktopFeatures: ['usage-displays', 'ai-accounts', 'touch'],
  };
  return display;
}
const goSettings = (user: ReturnType<typeof userEvent.setup>) =>
  user.click(screen.getByRole('button', { name: 'Settings' }));
const goDeveloper = async (user: ReturnType<typeof userEvent.setup>): Promise<void> => {
  await goSettings(user);
  await user.click(screen.getByRole('tab', { name: 'Developer' }));
};

beforeEach(() => {
  resetPageTabs();
  localStorage.clear();
  history.replaceState({}, '', '/');
});
afterEach(() => vi.restoreAllMocks());

describe('App shell', () => {
  it('keeps an unknown device neutral even when it remembers a display device', async () => {
    const remembered = usageDisplayConnection().device!.presentation!;
    const unknown = connectionFixture([], {
      device: {
        ...connectionFixture().device!,
        identity: { ...connectionFixture().device!.identity!, known: false },
        presentation: null,
      },
    });
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(unknown);
    vi.spyOn(ipc, 'onConnectionStatus').mockResolvedValue(() => {});
    vi.spyOn(ipc, 'getDeviceCatalog').mockResolvedValue({ remembered, announced: [] });
    render(<App />);
    expect(await screen.findByText('This device is not supported by this app')).toBeVisible();
    expect(navLabels()).toEqual(['Home', 'Device', 'Settings']);
  });

  it('connects an empty install through the neutral page and does not name the unannounced device', async () => {
    history.replaceState({}, '', '/?mock=none');
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'Plug in your Kivori' })).toBeVisible();
    expect(navLabels()).toEqual(['Home', 'Settings']);
    expect(screen.queryByText('Kivori Buoy')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Restore firmware' })).toBeEnabled();
  });

  it('uses catalog pages, remembers them on disconnect and moves focus on a product switch', async () => {
    localStorage.setItem('kivori.device-setup.KV-B1', 'true');
    let publish: ((value: ConnectionStatusDto) => void) | undefined;
    const display = usageDisplayConnection();
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(display);
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      publish = handler;
      return () => {};
    });
    render(<App />);
    const user = userEvent.setup();
    await user.click(await navigation().findByRole('button', { name: 'AI accounts' }));
    expect(navLabels()).toEqual(['Home', 'Displays', 'AI accounts', 'Touch', 'Device', 'Settings']);
    act(() =>
      publish?.({ ...display, connection: 'disconnected', device: null, capabilities: [] }),
    );
    expect(screen.getByRole('button', { name: 'AI accounts' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    act(() => publish?.(connectionFixture()));
    await waitFor(() =>
      expect(screen.getByRole('heading', { name: 'Home', level: 1 })).toHaveFocus(),
    );
    expect(navLabels()).toEqual(['Home', 'Controls', 'Display', 'Device', 'Settings']);
  });
  it('offers the remembered device pages with Settings last in the same landmark', async () => {
    render(<App />);
    await navigation().findByRole('button', { name: 'Controls' });
    expect(navLabels()).toEqual(['Home', 'Controls', 'Display', 'Device', 'Settings']);
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Developer' })).not.toBeInTheDocument();
    expect(await screen.findByRole('heading', { level: 1, name: 'Home' })).toBeInTheDocument();
  });

  it('looks for AI tools only once the AI accounts page is opened', async () => {
    localStorage.setItem('kivori.device-setup.KV-B1', 'true');
    mockResetAi();
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(usageDisplayConnection());
    vi.spyOn(ipc, 'onConnectionStatus').mockResolvedValue(() => {});
    const search = vi.spyOn(ipc, 'searchAiAccounts');
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { level: 1, name: 'Kivori Buoy is connected' });
    expect(search).not.toHaveBeenCalled();
    await user.click(await navigation().findByRole('button', { name: 'AI accounts' }));
    await waitFor(() => expect(search).toHaveBeenCalledExactlyOnceWith(false));
  });

  it.each(['setup', 'AI accounts'] as const)(
    'requests a search for a quick reconnect in %s',
    async (page) => {
      if (page === 'AI accounts') localStorage.setItem('kivori.device-setup.KV-B1', 'true');
      const device = usageDisplayConnection();
      let publish: ((value: ConnectionStatusDto) => void) | undefined;
      vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(device);
      vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
        publish = handler;
        return () => {};
      });
      const never: AiSnapshotDto = {
        accounts: [],
        sessions: [],
        search: { state: 'never', unchecked: [], costly: [], full: false },
      };
      vi.spyOn(ipc, 'getAiSnapshot').mockResolvedValue(never);
      const search = vi.spyOn(ipc, 'searchAiAccounts').mockResolvedValue(never);
      const user = userEvent.setup();
      render(<App />);
      if (page === 'setup') {
        await user.click(await screen.findByRole('button', { name: 'Skip step' }));
      } else {
        await user.click(await navigation().findByRole('button', { name: 'AI accounts' }));
      }
      await waitFor(() => expect(search).toHaveBeenCalledExactlyOnceWith(false));
      act(() => publish?.({ ...device, connectionGeneration: 2 }));
      await waitFor(() => expect(search).toHaveBeenCalledTimes(2));
      expect(screen.getByText('No account search has finished yet.')).toBeVisible();
      expect(screen.queryByText(/Looking for Claude Code and Codex/)).not.toBeInTheDocument();
    },
  );

  it('opens the saved Buoy settings after resetting Pip controls and saves the next edit', async () => {
    localStorage.setItem('kivori.device-setup.KV-B1', 'true');
    const previous = await ipc.getBuoySettings();
    const saved = await ipc.setBuoySettings({ ...previous, volume: 35, clockFace: 'hands' });
    const reset = vi.spyOn(ipc, 'resetConfig');
    let publish: ((value: ConnectionStatusDto) => void) | undefined;
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      publish = handler;
      return () => {};
    });
    const user = userEvent.setup();
    try {
      render(<App />);
      await user.click(await navigation().findByRole('button', { name: 'Controls' }));
      await user.click(screen.getByRole('tab', { name: 'Reset & help' }));
      await user.click(await screen.findByRole('button', { name: 'Reset everything' }));
      await user.click(screen.getByRole('button', { name: 'Reset' }));
      await waitFor(() => expect(reset).toHaveBeenCalledOnce());
      act(() => publish?.({ ...usageDisplayConnection(), connectionGeneration: 2 }));
      await user.click(await navigation().findByRole('button', { name: 'Displays' }));
      expect(await screen.findByRole('radio', { name: 'Hands' })).toBeChecked();
      expect(screen.getByText('35%')).toBeVisible();
      await user.click(screen.getByRole('radio', { name: 'Digital' }));
      await waitFor(async () =>
        expect(await ipc.getBuoySettings()).toEqual({ ...saved, clockFace: 'digital' }),
      );
    } finally {
      await ipc.setBuoySettings(previous);
    }
  });

  it('starts device setup by itself and waits for a tap from the current connection', async () => {
    const device = usageDisplayConnection();
    device.capabilities.push('usageScreenV1');
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(device);
    let publish: ((value: ConnectionStatusDto) => void) | undefined;
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      publish = handler;
      return () => {};
    });
    let taps = 3;
    const read = vi.spyOn(ipc, 'getUsageScreen').mockImplementation(async () => ({
      taps,
      face: 0,
      layer: 0,
      pixels: null,
    }));
    render(<App />);
    const user = userEvent.setup();
    expect(await screen.findByRole('heading', { name: 'Check firmware' })).toHaveFocus();
    for (const heading of ['Find AI accounts', 'Choose your first display', 'Try a tap']) {
      await user.click(screen.getByRole('button', { name: 'Skip step' }));
      expect(screen.getByRole('heading', { name: heading })).toHaveFocus();
    }
    await waitFor(() => expect(read).toHaveBeenCalledWith(1, false));
    const finish = screen.getByRole('button', { name: 'Go to Home' });
    expect(finish).toBeDisabled();
    taps = 20;
    act(() => publish?.({ ...device, connectionGeneration: 2 }));
    await waitFor(() => expect(read).toHaveBeenCalledWith(2, false));
    expect(finish).toBeDisabled();
    taps = 21;
    await waitFor(() => expect(finish).toBeEnabled(), { timeout: 2000 });
    await user.click(finish);
    expect(await screen.findByRole('heading', { name: 'Kivori Buoy is connected' })).toBeVisible();
  });

  it('navigates between sections and marks the current one', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await navigation().findByRole('button', { name: 'Controls' }));
    expect(screen.getByRole('heading', { level: 1, name: 'Controls' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Controls' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    await goSettings(user);
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus(),
    );
    expect(screen.getByRole('button', { name: 'Settings' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('keeps the whole navigation on screen as an icon rail in a narrow window', async () => {
    const width = window.innerWidth;
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 400 });
    try {
      const user = userEvent.setup();
      render(<App />);
      await screen.findByRole('heading', { level: 1, name: 'Home' });
      await navigation().findByRole('button', { name: 'Controls' });
      expect(screen.queryByRole('button', { name: 'Toggle sidebar' })).not.toBeInTheDocument();
      expect(screen.queryByRole('dialog', { name: 'Sidebar' })).not.toBeInTheDocument();
      expect(navLabels()).toEqual(['Home', 'Controls', 'Display', 'Device', 'Settings']);
      expect(screen.getByRole('button', { name: 'Home' })).toHaveAttribute('aria-current', 'page');
      await user.click(screen.getByRole('button', { name: 'Device' }));
      expect(screen.getByRole('button', { name: 'Device' })).toHaveAttribute(
        'aria-current',
        'page',
      );
      expect(screen.getByRole('button', { name: 'Home' })).not.toHaveAttribute('aria-current');
      await user.click(screen.getByRole('button', { name: 'Settings' }));
      await waitFor(() =>
        expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus(),
      );
      expect(
        document.querySelector('[data-slot="sidebar"][data-collapsible="icon"]'),
      ).toBeInTheDocument();
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
    }
  });

  it('preserves configuration navigation and moves focus when a new device loses a focused live surface', async () => {
    let publish: ((status: ConnectionStatusDto) => void) | undefined;
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      publish = handler;
      return () => {};
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Display' }));
    await user.click(await screen.findByRole('tab', { name: 'Show now' }));
    const radio = within(await screen.findByRole('radiogroup', { name: 'Show now' })).getByRole(
      'radio',
      { name: /^Clock/ },
    );
    radio.focus();
    expect(radio).toHaveFocus();
    act(() =>
      publish?.(
        connectionFixture(['physicalInputV1', 'productIdentityV1'], { connectionGeneration: 2 }),
      ),
    );
    expect(screen.queryByRole('radiogroup', { name: 'Show now' })).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Display' })).toHaveFocus();
    expect(screen.getByRole('radiogroup', { name: 'Default view' })).toBeInTheDocument();
    expect(navLabels()).toEqual(['Home', 'Controls', 'Display', 'Device', 'Settings']);
    act(() => publish?.(connectionFixture([], { connection: 'disconnected', device: null })));
    expect(screen.getByRole('heading', { level: 1, name: 'Display' })).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: 'Buddy' }));
    expect(screen.getByRole('switch', { name: 'Reactions' })).not.toHaveAttribute(
      'aria-disabled',
      'true',
    );
  });

  it('shows the plug-in guidance when no Kivori is connected', async () => {
    history.replaceState({}, '', '/?mock=none');
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'Plug in your Kivori' })).toBeInTheDocument();
    expect(navLabels()).toEqual(['Home', 'Settings']);
    expect(screen.getByText('Kivori Pip')).toBeInTheDocument();
    expect(screen.queryByText('Kivori Buoy')).not.toBeInTheDocument();
  });
});

describe('Developer mode', () => {
  it('starts off and keeps technical tools away from the device and customer pages', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await navigation().findByRole('button', { name: 'Device' }));
    expect(screen.getByTestId('device-empty')).toBeInTheDocument();
    expect(screen.queryByText('Protocol')).not.toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: 'Developer mode' })).not.toBeInTheDocument();
    await goDeveloper(user);
    expect(screen.getByRole('switch', { name: 'Developer mode' })).not.toBeChecked();
    expect(screen.queryByRole('tab', { name: 'Activity' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: 'Diagnostics' }));
    expect(await screen.findAllByRole('button', { name: 'Copy diagnostics' })).toHaveLength(1);
  });

  it('keeps tools behind its switch on Settings and persists the choice', async () => {
    const user = userEvent.setup();
    const first = render(<App />);
    await goDeveloper(user);
    await user.click(screen.getByRole('switch', { name: 'Developer mode' }));
    expect(await screen.findByRole('tab', { name: 'Activity' })).toBeInTheDocument();
    expect(await screen.findByRole('tab', { name: 'Device Studio' })).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    await user.click(screen.getByRole('tab', { name: 'Social reactions' }));
    await user.click(screen.getByRole('tab', { name: 'Activity' }));
    expect(screen.getByRole('heading', { level: 2, name: 'Activity' })).toBeInTheDocument();
    first.unmount();
    render(<App />);
    await goDeveloper(user);
    expect(screen.getByRole('switch', { name: 'Developer mode' })).toBeChecked();
  });

  it('shows protocol rows and internals on Device only while developer mode is on', async () => {
    localStorage.setItem(DEV_MODE_KEY, 'true');
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      handler(connectionFixture());
      return () => {};
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole('button', { name: 'Device' }));
    await user.click(screen.getByRole('tab', { name: 'Internals' }));
    expect(await screen.findByText('Protocol')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Device internals' })).toBeInTheDocument();
    act(() => setDevMode(false));
    expect(screen.queryByText('Protocol')).not.toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Device internals' })).not.toBeInTheDocument();
  });

  it('restores focus while remaining on Settings when its active tools are removed', async () => {
    localStorage.setItem(DEV_MODE_KEY, 'true');
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(connectionFixture());
    vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
      handler(connectionFixture());
      return () => {};
    });
    const user = userEvent.setup();
    render(<App />);
    await goDeveloper(user);
    await user.click(screen.getByRole('tab', { name: 'Social reactions' }));
    const greet = screen.getByRole('button', { name: 'Greet' });
    greet.focus();
    act(() => setDevMode(false));
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus();
    expect(screen.queryByRole('button', { name: 'Greet' })).not.toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Activity' })).not.toBeInTheDocument();
    act(() => setDevMode(true));
    expect(screen.getByRole('tab', { name: 'Activity' })).toHaveAttribute('aria-selected', 'true');
  });

  it('restores focus if native Studio availability removes its focused tab', async () => {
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
    await goDeveloper(user);
    const studio = screen.getByRole('tab', { name: 'Device Studio' });
    studio.focus();
    availability.mockReturnValue({ ...info, deviceStudioEnabled: false });
    page.rerender(<App />);
    expect(screen.queryByRole('tab', { name: 'Device Studio' })).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toHaveFocus();
  });

  it('falls back to off when storage throws', async () => {
    localStorage.setItem(DEV_MODE_KEY, 'true');
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage blocked');
    });
    const user = userEvent.setup();
    render(<App />);
    await goDeveloper(user);
    expect(screen.getByRole('switch', { name: 'Developer mode' })).not.toBeChecked();
  });
});

describe('Brand art', () => {
  it('uses shared brand art without assuming an unplugged device has a mascot', async () => {
    render(<App />);
    expect(screen.getByTestId('brand-mark')).toHaveAttribute(
      'src',
      expect.stringContaining('kivori-icon.svg'),
    );
    expect(await screen.findByText('Plug in your Kivori')).toBeInTheDocument();
    expect(screen.queryByTestId('empty-mascot')).not.toBeInTheDocument();
  });
});
