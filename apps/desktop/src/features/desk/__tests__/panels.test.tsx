import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useCallback, useState, type ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// The browser mock behind the real wrappers, so every click goes through the shipping code.
vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return {
    ...real,
    setBrightness: vi.fn(real.setBrightness),
    setDisplayMode: vi.fn(real.setDisplayMode),
  };
});
import * as ipc from '@/lib/ipc';
import { mockResetOnboarding } from '@/lib/ipc/mock';
import { strings } from '@/lib/i18n/strings';
import { PROFILE_LIMITS, type ConfigDto } from '@/lib/ipc/types';
import { App } from '@/App';
import { connectionFixture } from '../../../test/connection';
import { ShortcutInput } from '../../controls/ShortcutInput';
import { AddAppPanel } from '../AddAppPanel';
import { ComputerPanel } from '../ComputerPanel';
import { Panel } from '../../../components/solmarin/parts';

const word = (id: string) => screen.findByTestId(`word-${id}`);
const title = () => screen.getByRole('heading', { level: 1 });

beforeEach(async () => {
  history.replaceState({}, '', '/?mock=connected');
  localStorage.clear();
  mockResetOnboarding(true, true);
  await ipc.resetConfig();
  await ipc.pinProfile(null);
  vi.clearAllMocks();
});
afterEach(() => {
  vi.useRealTimers();
  history.replaceState({}, '', '/');
});

describe('the screen panel', { timeout: 15_000 }, () => {
  const openScreen = async () => {
    const view = render(<App />);
    await userEvent.setup().click(await word('screen'));
    return view;
  };

  it('saves the brightness at once, and shows the saved step next time', async () => {
    const first = await openScreen();
    const slider = await screen.findByRole('slider', { name: 'Brightness' });
    await waitFor(() => expect(slider).toBeEnabled());
    fireEvent.change(slider, { target: { value: '2' } });
    expect(ipc.setBrightness).toHaveBeenCalledWith(2);
    await waitFor(async () => expect((await ipc.getConfig()).display.brightness).toBe(2));
    first.unmount();

    await openScreen();
    const again = await screen.findByRole('slider', { name: 'Brightness' });
    await waitFor(() => expect(again).toHaveValue('2'));
  });

  it('falls back to the view the device reports when it never confirms a new one', async () => {
    await openScreen();
    const clock = screen.getByRole('radio', { name: 'Clock' });
    await waitFor(() => expect(clock).toBeEnabled());
    const before = screen
      .getAllByRole('radio')
      .find((radio) => radio.getAttribute('aria-checked') === 'true')!;
    vi.mocked(ipc.setDisplayMode).mockImplementationOnce(async () => {});
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    fireEvent.click(clock);
    expect(clock).toBeChecked();
    await act(async () => void vi.advanceTimersByTime(60_000));
    expect(clock).not.toBeChecked();
    expect(before).toBeChecked();
  });
});

describe('profiles and apps', { timeout: 15_000 }, () => {
  it('adds an app by name to a built-in profile', async () => {
    const user = userEvent.setup();
    render(<App />);
    await word('rotate');
    await user.click(screen.getByTestId('profile-media'));
    await user.click(screen.getByRole('button', { name: 'Edit profile' }));
    await user.click(
      within(screen.getByRole('region', { name: 'Edit profile' })).getByRole('button', {
        name: 'Add an app',
      }),
    );
    await user.type(screen.getByRole('textbox'), 'Winamp.EXE');
    await user.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(async () =>
      expect((await ipc.getConfig()).profiles.find(({ id }) => id === 'media')?.apps).toContain(
        'winamp.exe',
      ),
    );
    expect(title()).toHaveTextContent('Media');
  });

  it('offers no new profile once the limit of custom profiles is reached', async () => {
    const config = await ipc.getConfig();
    const full: ConfigDto = {
      ...config,
      profiles: [
        ...config.profiles,
        ...Array.from({ length: PROFILE_LIMITS.customProfiles }, (_, index) => ({
          ...config.profiles[0]!,
          id: `custom-${index}` as const,
          custom: true,
          apps: [],
        })),
      ],
    };
    render(<AddAppPanel config={full} into={null} onGiven={() => {}} onClose={() => {}} />);
    expect(screen.getByRole('note')).toBeVisible();
    await userEvent.setup().type(screen.getByRole('textbox'), 'one-more.exe');
    expect(screen.getByRole('button', { name: 'Add' })).toBeDisabled();
  });
});

describe('the computer panel', () => {
  it('says unknown, never zero, while nothing is reported', () => {
    render(
      <ComputerPanel
        desk={null}
        product="Capstan"
        volume={null}
        onTurn={() => {}}
        onClose={() => {}}
      />,
    );
    for (const id of ['desk-volume', 'desk-muted', 'desk-title', 'desk-media']) {
      expect(screen.getByTestId(id)).toHaveTextContent('Unknown');
    }
    expect(screen.getByRole('slider')).toBeDisabled();
    expect(screen.getByRole('progressbar', { name: 'CPU' })).not.toHaveAttribute('aria-valuenow');
    expect(document.body).not.toHaveTextContent('0%');
  });

  it('shows what each microphone is doing', async () => {
    const desk = (await ipc.getDeskStatus())!;
    render(
      <ComputerPanel
        desk={{
          ...desk,
          mic: {
            ...desk.mic,
            live: true,
            devices: [
              { name: 'Desk mic', state: 'cannotMuteLive' },
              { name: 'Headset', state: 'muted' },
            ],
          },
        }}
        product="Capstan"
        volume={40}
        onTurn={() => {}}
        onClose={() => {}}
      />,
    );
    const [first, second] = within(screen.getByTestId('mic-devices')).getAllByRole('listitem');
    expect(first).toHaveTextContent('Desk micCan’t be muted · in use');
    expect(second).toHaveTextContent('HeadsetMuted');
  });
});

describe('the device panel', { timeout: 15_000 }, () => {
  it('names the board of the connected device', async () => {
    const user = userEvent.setup();
    render(<App />);
    await word('rotate');
    const board = (await ipc.getConnectionStatus()).device!.identity!.board!;
    await user.click(screen.getByTestId('status'));
    expect(screen.getByTestId('device-board')).toHaveTextContent(board);
  });

  it('says why a device cannot be used', async () => {
    history.replaceState({}, '', '/?mock=incompatible');
    const reason = (await ipc.getConnectionStatus()).incompatibleReason!;
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId('status'));
    await waitFor(() => expect(document.body).toHaveTextContent(reason));
  });
});

describe('knob presets', { timeout: 15_000 }, () => {
  it('fills in the profile’s preset without changing anything until it is saved', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await word('rotate'));
    // General has no preset.
    expect(screen.queryByRole('button', { name: /^Use / })).not.toBeInTheDocument();
    await user.click(screen.getByTestId('profile-browser'));
    await user.click(await word('rotate'));
    const saved = await ipc.getConfig();
    await user.click(screen.getByRole('button', { name: 'Use tab switching' }));
    expect(screen.getByDisplayValue('Ctrl+Tab')).toBeVisible();
    expect(screen.getByDisplayValue('Ctrl+Shift+Tab')).toBeVisible();
    expect(await ipc.getConfig()).toEqual(saved);

    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(async () =>
      expect(
        (await ipc.getConfig()).profiles.find(({ id }) => id === 'browser')?.rotate.spec,
      ).toEqual({ kind: 'shortcuts', cw: 'Ctrl+Tab', ccw: 'Ctrl+Shift+Tab', label: 'Tabs' }),
    );
  });
});

describe('older firmware', { timeout: 15_000 }, () => {
  it('says a Hold it cannot use yet is saved for after an update', async () => {
    vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(
      connectionFixture(['physicalInputV1', 'buttonInputV1', 'productIdentityV1']),
    );
    vi.spyOn(ipc, 'onConnectionStatus').mockResolvedValue(() => {});
    const user = userEvent.setup();
    render(<App />);
    await user.click(await word('press'));
    await user.click(screen.getByRole('button', { name: 'Hold' }));
    expect(screen.getByRole('note')).toHaveTextContent(strings.desk.control.needsFirmware);
    vi.restoreAllMocks();
  });
});

describe('recording a shortcut', () => {
  function Recorder(): ReactElement {
    const [keys, setKeys] = useState('Ctrl+K');
    return <ShortcutInput id="keys" label="Keys" value={keys} placeholder="" onChange={setKeys} />;
  }

  it('refuses a key it cannot send, keeps the old one, and lets you try again', async () => {
    const user = userEvent.setup();
    render(<Recorder />);
    await user.click(screen.getByRole('button', { name: /^Record/ }));
    await user.keyboard('{CapsLock}');
    expect(screen.getByRole('status')).toBeVisible();
    expect(screen.getByRole('textbox')).toHaveValue('Ctrl+K');
    await user.keyboard('{Control>}j{/Control}');
    expect(screen.getByRole('textbox')).toHaveValue('Ctrl+J');
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('records a shifted digit as the digit under it', async () => {
    render(<Recorder />);
    await userEvent.setup().click(screen.getByRole('button', { name: /^Record/ }));
    fireEvent.keyDown(screen.getByRole('textbox'), { key: '!', code: 'Digit1', shiftKey: true });
    expect(screen.getByRole('textbox')).toHaveValue('Shift+1');
  });
});

describe('shared panel focus', () => {
  function Example({
    removeOpener = false,
    dialog,
    initiallyOpen = false,
  }: {
    removeOpener?: boolean;
    dialog?: 'dialog' | 'alertdialog';
    initiallyOpen?: boolean;
  }): ReactElement {
    const [open, setOpen] = useState(initiallyOpen);
    const focusAnswer = useCallback((node: HTMLButtonElement | null) => node?.focus(), []);
    return (
      <>
        <h1 tabIndex={-1} data-page-title>
          Test page
        </h1>
        {open && removeOpener ? null : (
          <button type="button" onClick={() => setOpen(true)}>
            Open panel
          </button>
        )}
        {dialog ? (
          <div role={dialog} aria-label="Question">
            <button type="button" ref={focusAnswer}>
              Answer
            </button>
          </div>
        ) : null}
        {open ? (
          <Panel title="Test panel" onClose={() => setOpen(false)}>
            <button type="button">Inside</button>
          </Panel>
        ) : null}
      </>
    );
  }

  it('focuses the title and restores the opener using the keyboard', async () => {
    const user = userEvent.setup();
    render(<Example />);
    await user.tab();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { name: 'Test panel' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Close' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('button', { name: 'Open panel' })).toHaveFocus();
  });

  it('restores the page title after a panel closes if its opener disappeared on open', async () => {
    const user = userEvent.setup();
    render(<Example removeOpener />);
    await user.tab();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('heading', { name: 'Test panel' })).toHaveFocus();
    await user.tab();
    await user.keyboard('{Enter}');
    expect(title()).toHaveFocus();
  });

  it.each(['dialog', 'alertdialog'] as const)(
    'does not take focus from an open %s when a panel appears',
    (dialog) => {
      render(<Example dialog={dialog} initiallyOpen />);
      const answer = screen.getByRole('button', { name: 'Answer' });
      expect(answer).toHaveFocus();
    },
  );

  it.each(['dialog', 'alertdialog'] as const)(
    'does not take focus from an open %s when a panel closes',
    async (dialog) => {
      const user = userEvent.setup();
      const { rerender } = render(<Example />);
      await user.tab();
      await user.keyboard('{Enter}');
      rerender(<Example dialog={dialog} />);
      const answer = screen.getByRole('button', { name: 'Answer' });
      expect(answer).toHaveFocus();
      const close = screen.getByRole('button', { name: 'Close' });
      act(() => close.click());
      expect(answer).toHaveFocus();
      expect(screen.queryByRole('heading', { name: 'Test panel' })).not.toBeInTheDocument();
    },
  );
});
