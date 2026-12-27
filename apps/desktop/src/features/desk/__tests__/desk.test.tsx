import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// The browser mock behind the real wrappers, so every click goes through the shipping code.
vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return {
    ...real,
    testAction: vi.fn(real.testAction),
    testRotate: vi.fn(real.testRotate),
    setBinding: vi.fn(real.setBinding),
    setRotate: vi.fn(real.setRotate),
    setDisplayMode: vi.fn(real.setDisplayMode),
    setDisplaySettings: vi.fn(real.setDisplaySettings),
    setBrightness: vi.fn(real.setBrightness),
    setBuddySettings: vi.fn(real.setBuddySettings),
  };
});
import * as ipc from '@/lib/ipc';
import { mockResetOnboarding, mockSetRecentApp } from '@/lib/ipc/mock';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import { App } from '@/App';

type User = ReturnType<typeof userEvent.setup>;
const word = (id: string) => screen.findByTestId(`word-${id}`);
const panel = (name: string) => screen.getByRole('region', { name });
const cap = (name: string | RegExp) => screen.getByRole('radio', { name });
const press = (user: User, name: string | RegExp) =>
  user.click(screen.getByRole('button', { name }));
const title = () => screen.getByRole('heading', { level: 1 });

/** Opens the app with a device, on General, and one control's panel. */
async function open(user: User, control?: string): Promise<void> {
  render(<App />);
  await word('rotate');
  if (control) await user.click(await word(control));
}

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

describe('what the controls do now', { timeout: 15_000 }, () => {
  it('says what every control does, beside the device', async () => {
    await open(userEvent.setup());
    expect(title()).toHaveTextContent('General');
    expect(await word('rotate')).toHaveTextContent(/Turn\s*Volume/);
    expect(await word('button2')).toHaveTextContent('Play/Pause');
    expect(await word('screen')).toHaveTextContent(/Screen/);
    // An empty Hold is one click further, not a line that says nothing.
    expect(screen.queryByTestId('word-hold')).not.toBeInTheDocument();
  });

  it('opens a control without running it', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    expect(panel('Left key')).toBeInTheDocument();
    expect(await word('button1')).toHaveAttribute('aria-pressed', 'true');
    expect(ipc.testAction).not.toHaveBeenCalled();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('region', { name: 'Left key' })).not.toBeInTheDocument();
  });

  it('has no axe violations with a panel open', async () => {
    const user = userEvent.setup();
    await open(user, 'press');
    const { violations } = await axe.run(document.body, {
      rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
    });
    expect(violations).toEqual([]);
  });
});

describe('changing a control', { timeout: 15_000 }, () => {
  it('saves with one click, shows it on the device, and takes it back', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    expect(cap('Previous')).toBeChecked();
    await user.click(cap('Mute'));
    expect(await within(panel('Left key')).findByText(/^Saved\./)).toBeInTheDocument();
    expect(ipc.setBinding).toHaveBeenCalledWith('general', 'button1Press', {
      action: { kind: 'systemMute' },
      label: null,
    });
    expect(cap('Mute')).toBeChecked();
    expect(await word('button1')).toHaveTextContent('Mute');

    await press(user, 'Undo');
    expect(await screen.findByText('Undone.')).toBeInTheDocument();
    expect(await word('button1')).toHaveTextContent('Previous');
    expect(screen.queryByRole('button', { name: 'Use built-in' })).not.toBeInTheDocument();
  });

  it('empties a control, and puts the built-in action back', async () => {
    const user = userEvent.setup();
    await open(user, 'button3');
    await press(user, 'Clear');
    await waitFor(async () => expect(await word('button3')).toHaveTextContent('Nothing'));
    expect(screen.queryByRole('button', { name: 'Try it' })).not.toBeInTheDocument();
    await press(user, 'Use built-in');
    await waitFor(async () => expect(await word('button3')).toHaveTextContent('Next'));
  });

  it('keeps the old action and says so when saving fails', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    vi.mocked(ipc.setBinding).mockImplementationOnce(async () => {
      throw new Error('The settings file is read-only.');
    });
    await user.click(cap('Next'));
    expect(await screen.findByText('That did not save.')).toBeInTheDocument();
    expect(screen.getByText(/read-only/)).toBeInTheDocument();
    expect(await word('button1')).toHaveTextContent('Previous');
  });

  it('edits Hold on its own', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    await press(user, 'Hold');
    await user.click(cap('Mic'));
    await waitFor(() =>
      expect(ipc.setBinding).toHaveBeenCalledWith('general', 'button1Hold', expect.anything()),
    );
    expect(await word('button1Hold')).toHaveTextContent('Mic');
    expect(await word('button1')).toHaveTextContent('Previous');
  });

  it('takes a typed shortcut with a name, and checks both', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    await user.click(cap('Shortcut'));
    const keys = screen.getByLabelText('Shortcut', { selector: 'input' });
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    await user.type(keys, 'Ctrl+Shift+M');
    await user.type(screen.getByLabelText('Name on the screen'), 'Mute me');
    await press(user, 'Save');
    await waitFor(async () => expect(await word('button1')).toHaveTextContent('Mute me'));
    expect(ipc.setBinding).toHaveBeenLastCalledWith('general', 'button1Press', {
      action: { kind: 'shortcut', keys: 'Ctrl+Shift+M' },
      label: 'Mute me',
    });
    expect(screen.getByRole('button', { name: 'Edit' })).toBeInTheDocument();
  });

  it('records a shortcut from the keyboard, and Escape only stops recording', async () => {
    const user = userEvent.setup();
    await open(user, 'button1');
    await user.click(cap('Shortcut'));
    await press(user, /^Record/);
    await user.keyboard('{Control>}{Shift>}k{/Shift}{/Control}');
    expect(screen.getByLabelText('Shortcut', { selector: 'input' })).toHaveValue('Ctrl+Shift+K');
    expect(ipc.setBinding).not.toHaveBeenCalled();
    await press(user, /Record/);
    await user.keyboard('{Escape}');
    expect(panel('Left key')).toBeInTheDocument();
    expect(screen.getByLabelText('Shortcut', { selector: 'input' })).toHaveValue('Ctrl+Shift+K');
  });

  it('gives the knob only things it can turn', async () => {
    const user = userEvent.setup();
    await open(user, 'rotate');
    expect(cap('Volume')).toBeChecked();
    expect(screen.queryByRole('radio', { name: 'Play' })).not.toBeInTheDocument();
    await user.click(cap('One app'));
    await user.type(screen.getByLabelText('App name'), 'spotify.exe');
    await press(user, 'Save');
    await waitFor(() =>
      expect(ipc.setRotate).toHaveBeenCalledWith(
        'general',
        expect.objectContaining({ kind: 'appVolume', app: 'spotify.exe' }),
      ),
    );
  });

  it('says when nothing mutes the microphones any more', async () => {
    const user = userEvent.setup();
    const none = { action: null, label: null };
    for (const { id, buttons } of (await ipc.getConfig()).profiles) {
      if (buttons[0].press.action?.kind === 'micMute') {
        await ipc.setBinding(id, 'button1Press', none);
      }
      if (id !== 'general') await ipc.setBinding(id, 'button2Hold', none);
    }
    await open(user, 'button2Hold');
    await press(user, 'Clear');
    expect(await screen.findByText(/Nothing mutes your microphones now/)).toBeInTheDocument();
  });

  it('still saves for a device that lacks the control, and says so', async () => {
    const user = userEvent.setup();
    history.replaceState({}, '', '/?mock=disconnected');
    render(<App />);
    await user.click(await word('button1'));
    await user.click(cap('Next'));
    await waitFor(async () => expect(await word('button1')).toHaveTextContent('Next'));
  });
});

describe('trying an action', { timeout: 15_000 }, () => {
  it('runs once and tells the result no better than it is', async () => {
    const user = userEvent.setup();
    await open(user, 'button2');
    vi.mocked(ipc.testAction).mockImplementationOnce(async (action) => ({
      ...(await ipc.getDeskStatus())!.lastAction!,
      action: action.kind as 'playPause',
      result: 'unverified',
      permissionRequired: false,
    }));
    await press(user, 'Try it');
    expect(await screen.findByText('Sent.')).not.toHaveClass('good');
    expect(screen.getByText(/can’t confirm what happened/)).toBeInTheDocument();
    expect(ipc.testAction).toHaveBeenCalledTimes(1);
    expect(ipc.testAction).toHaveBeenCalledWith({ kind: 'playPause' });
  });

  it('counts down before it presses keys, and can be cancelled', async () => {
    const user = userEvent.setup();
    await ipc.setBinding('general', 'button1Press', {
      action: { kind: 'shortcut', keys: 'Ctrl+K' },
      label: 'Search',
    });
    render(<App />);
    await user.click(await word('button1'));
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    await press(user, 'Try it');
    expect(screen.getByText('Runs in 3.')).toBeInTheDocument();
    await act(async () => void vi.advanceTimersByTime(1000));
    expect(screen.getByText('Runs in 2.')).toBeInTheDocument();
    await press(user, 'Cancel');
    await act(async () => void vi.advanceTimersByTime(5000));
    expect(ipc.testAction).not.toHaveBeenCalled();

    await press(user, 'Try it');
    await act(async () => void vi.advanceTimersByTime(3000));
    expect(ipc.testAction).toHaveBeenCalledTimes(1);
  });

  it('drops a countdown when another control is opened', async () => {
    const user = userEvent.setup();
    await ipc.setBinding('general', 'button1Press', {
      action: { kind: 'shortcut', keys: 'Ctrl+K' },
      label: null,
    });
    render(<App />);
    await user.click(await word('button1'));
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    await press(user, 'Try it');
    await user.click(screen.getByTestId('word-button3'));
    await act(async () => void vi.advanceTimersByTime(5000));
    expect(ipc.testAction).not.toHaveBeenCalled();
  });

  it('ignores a result that comes after the user moved on', async () => {
    const user = userEvent.setup();
    await open(user, 'button2');
    let finish!: (value: Awaited<ReturnType<typeof ipc.testAction>>) => void;
    vi.mocked(ipc.testAction).mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)),
    );
    const { lastAction } = (await ipc.getDeskStatus())!;
    await press(user, 'Try it');
    await user.click(await word('button3'));
    await act(async () => finish({ ...lastAction!, result: 'error' }));
    expect(screen.queryByText('Failed.')).not.toBeInTheDocument();
  });

  it('tries a turn as a turn', async () => {
    const user = userEvent.setup();
    await open(user, 'rotate');
    await press(user, 'Try it');
    await waitFor(() => expect(ipc.testRotate).toHaveBeenCalledWith({ kind: 'systemVolume' }));
  });
});

describe('profiles', { timeout: 15_000 }, () => {
  const names = () => screen.getByRole('navigation', { name: 'Profiles' });

  it('shows another profile without changing the one in use', async () => {
    const user = userEvent.setup();
    await open(user);
    await user.click(screen.getByTestId('profile-browser'));
    expect(title()).toHaveTextContent('Browser');
    expect(await word('button2')).toHaveTextContent('Reload');
    expect((await ipc.getDeskStatus())?.profileId).toBe('general');
    expect(screen.getByTestId('profile-general')).toHaveTextContent(/In use/i);
  });

  it('locks one and lets go again', async () => {
    const user = userEvent.setup();
    await open(user);
    await user.click(screen.getByTestId('profile-media'));
    await press(user, 'Lock');
    expect(await screen.findByRole('button', { name: 'Unlock' })).toBeInTheDocument();
    expect(await ipc.getDeskStatus()).toMatchObject({ pinned: true, profileId: 'media' });
    await press(user, 'Unlock');
    await waitFor(async () => expect((await ipc.getDeskStatus())?.pinned).toBe(false));
  });

  it('keeps the profiles that are not on the knob behind a count', async () => {
    const user = userEvent.setup();
    await open(user);
    expect(within(names()).queryByText('Photoshop')).not.toBeInTheDocument();
    await user.click(within(names()).getByRole('button', { name: /more$/ }));
    expect(within(names()).getByText('Photoshop')).toBeInTheDocument();
  });

  it('gives the app in front its own profile in one click', async () => {
    const user = userEvent.setup();
    mockSetRecentApp({ id: 'figma.exe', name: 'Figma' });
    await open(user);
    await press(user, 'Give Figma its own profile');
    await waitFor(() => expect(title()).toHaveTextContent('Figma'));
    expect(within(panel('Edit profile')).getByRole('status')).toHaveTextContent('Figma');
    const { profiles } = await ipc.getConfig();
    expect(profiles.at(-1)).toMatchObject({ custom: true, apps: ['figma.exe'] });
  });

  it('adds a running app, and says where a moved one came from', async () => {
    const user = userEvent.setup();
    await open(user);
    await user.click(screen.getByTestId('profile-media'));
    await press(user, 'Edit profile');
    await user.click(within(panel('Edit profile')).getByRole('button', { name: 'Add an app' }));
    const list = await screen.findByRole('list', { name: 'Running now' });
    await user.click(within(list).getByRole('button', { name: /Chrome/ }));
    expect(await screen.findByText(/Chrome.*Browser/)).toBeInTheDocument();
    const { profiles } = await ipc.getConfig();
    expect(profiles.find(({ id }) => id === 'media')?.apps).toContain('chrome.exe');
    expect(profiles.find(({ id }) => id === 'browser')?.apps).not.toContain('chrome.exe');
  });

  it('renames, resets and deletes a custom profile, asking before the last two', async () => {
    const user = userEvent.setup();
    const { profiles } = await ipc.addCustomProfile('figma.exe', 'Figma');
    const { id } = profiles.at(-1)!;
    await open(user);
    await user.click(screen.getByTestId(`profile-${id}`));
    await press(user, 'Edit profile');
    const field = screen.getByLabelText('Name');
    await user.clear(field);
    expect(field).toBeInvalid();
    await user.type(field, 'Design');
    await press(user, 'Save name');
    await waitFor(() => expect(title()).toHaveTextContent('Design'));

    await user.click(within(panel('Edit profile')).getByRole('button', { name: 'Delete' }));
    await press(user, 'Keep it');
    expect((await ipc.getConfig()).profiles.some((p) => p.id === id)).toBe(true);
    await user.click(within(panel('Edit profile')).getByRole('button', { name: 'Delete' }));
    await press(user, /^Delete$/);
    await waitFor(async () =>
      expect((await ipc.getConfig()).profiles.some((p) => p.id === id)).toBe(false),
    );
    await waitFor(() => expect(title()).toHaveTextContent('General'));
  });

  it('puts a profile on the knob, up to what the device holds', async () => {
    const user = userEvent.setup();
    let config = await ipc.getConfig();
    for (const { id, inPinCycle } of config.profiles) {
      const used = config.profiles.filter((p) => p.inPinCycle).length;
      if (used >= PROFILE_LIMITS.pinned) break;
      if (!inPinCycle) config = await ipc.setProfilePinCycle(id, true);
    }
    const left = config.profiles.find((p) => !p.inPinCycle)!;
    await open(user);
    await user.click(within(names()).getByRole('button', { name: /more$/ }));
    await user.click(screen.getByTestId(`profile-${left.id}`));
    await press(user, 'Edit profile');
    await user.click(screen.getByRole('switch', { name: 'Show on the knob' }));
    expect(screen.getByRole('switch', { name: 'Show on the knob' })).not.toBeChecked();
    expect(within(panel('Edit profile')).getByRole('status')).toHaveTextContent(
      String(PROFILE_LIMITS.pinned),
    );
  });

  it('removes an app with every name it is stored under', async () => {
    const user = userEvent.setup();
    await open(user);
    await user.click(screen.getByTestId('profile-browser'));
    await press(user, 'Edit profile');
    await press(user, /Remove Chrome/);
    await waitFor(() => expect(screen.queryByText('Chrome')).not.toBeInTheDocument());
    const browser = (await ipc.getConfig()).profiles.find(({ id }) => id === 'browser')!;
    expect(browser.apps.filter((id) => /chrome/i.test(id))).toEqual([]);
  });
});

describe('the screen', { timeout: 15_000 }, () => {
  it('shows a view now, following what the device reports', async () => {
    const user = userEvent.setup();
    await open(user, 'screen');
    await user.click(cap('Clock'));
    expect(ipc.setDisplayMode).toHaveBeenCalledWith('clock');
    expect(cap('Clock')).toBeChecked();
    await waitFor(async () => expect(await word('screen')).toHaveTextContent('Clock'));
  });

  it('goes back to the real view when the device refuses', async () => {
    const user = userEvent.setup();
    await open(user, 'screen');
    const now = screen
      .getAllByRole('radio')
      .find((r) => r.getAttribute('aria-checked') === 'true')!;
    vi.mocked(ipc.setDisplayMode).mockImplementationOnce(async () => {
      throw new Error('Not now.');
    });
    await user.click(screen.getAllByRole('radio').find((r) => r !== now)!);
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    expect(now).toBeChecked();
  });

  it('saves the start view, swapping it with the other one when they would match', async () => {
    const user = userEvent.setup();
    await open(user, 'screen');
    const { display } = await ipc.getConfig();
    await user.selectOptions(
      screen.getByLabelText('When it starts, show'),
      display.secondaryView === 'cycle' ? 'clock' : display.secondaryView,
    );
    await waitFor(() => expect(ipc.setDisplaySettings).toHaveBeenCalledTimes(1));
    const saved = (await ipc.getConfig()).display;
    expect(saved.defaultView).not.toBe(saved.secondaryView);
  });

  it('saves the buddy, and puts it back when that fails', async () => {
    const user = userEvent.setup();
    await open(user, 'screen');
    const reacts = screen.getByRole('switch', { name: 'Reacts by itself' });
    expect(reacts).toBeChecked();
    vi.mocked(ipc.setBuddySettings).mockImplementationOnce(async () => {
      throw new Error('disk');
    });
    await user.click(reacts);
    await waitFor(() => expect(reacts).toBeChecked());
    await user.click(reacts);
    await waitFor(() => expect(reacts).not.toBeChecked());
    expect((await ipc.getConfig()).buddy.reactions).toBe(false);
  });

  it('keeps the saved settings open without a device, but nothing to show now', async () => {
    const user = userEvent.setup();
    history.replaceState({}, '', '/?mock=disconnected');
    render(<App />);
    await user.click(await word('screen'));
    for (const view of screen.getAllByRole('radio')) expect(view).toBeDisabled();
    expect(screen.getByLabelText('When it starts, show')).toBeEnabled();
  });
});

describe('this computer', { timeout: 15_000 }, () => {
  it('opens from the corner with sound, microphones, load and the last action', async () => {
    const user = userEvent.setup();
    await open(user, 'rotate');
    await press(user, 'Try it');
    await press(user, /Open this computer/);
    const here = within(panel('This computer'));
    expect(here.getByRole('slider')).toHaveValue('42');
    expect(here.getByText('Built-in Microphone')).toBeInTheDocument();
    expect(here.getByRole('progressbar', { name: 'CPU' })).toHaveAttribute('aria-valuenow', '23');
    expect(here.getByTestId('last-action')).toHaveTextContent(
      'The new state was read back from this computer.',
    );
  });
});
