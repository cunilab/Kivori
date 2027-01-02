import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import * as ipc from '../lib/ipc';
import { mockResetAi } from '../lib/ipc/mock-ai';
import { mockResetOnboarding } from '../lib/ipc/mock';
import type { ConnectionStatusDto, DeviceCatalogDto } from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { bobber, bobberIsSetUp, connect, nav, pageNames } from '../test/window';

const capstan = connectionFixture();
const CAPSTAN = capstan.device!.presentation!;
const BOBBER = bobber().device!.presentation!;
const list = (remembered: DeviceCatalogDto['remembered'] = null): DeviceCatalogDto => ({
  remembered,
  announced: [CAPSTAN],
});
const without = (
  connection: ConnectionStatusDto['connection'],
  more: Partial<ConnectionStatusDto> = {},
): ConnectionStatusDto => connectionFixture([], { connection, device: null, ...more });
const unplugged = without('disconnected');
const connecting = without('connecting');
/** The line is open and the device has not said what it is. */
const pending = without('connected', { connectionGeneration: 2 });
const unknown = connectionFixture([], {
  connectionGeneration: 3,
  device: {
    ...capstan.device!,
    identity: { ...capstan.device!.identity!, known: false },
    presentation: null,
  },
});

beforeEach(() => {
  history.replaceState({}, '', '/?mock=connected');
  localStorage.clear();
  mockResetAi();
  mockResetOnboarding(true, true);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** The list of devices, answered by hand. */
function lateList(): (answer: DeviceCatalogDto) => Promise<void> {
  const asked: ((answer: DeviceCatalogDto) => void)[] = [];
  vi.spyOn(ipc, 'getDeviceCatalog').mockImplementation(
    () => new Promise((resolve) => void asked.push(resolve)),
  );
  return (answer) => act(async () => asked.forEach((resolve) => resolve(answer)));
}
const setup = () => screen.queryByTestId('onboarding-progress');

describe('a guess about the device', () => {
  it('leaves Updates open and its focus alone, and redraws the page after it', async () => {
    let show = (): void => {};
    vi.spyOn(ipc, 'onUpdateDialogRequested').mockImplementation(async (handler) => {
      show = handler;
      return () => {};
    });
    connect(connecting);
    const answer = lateList();
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId('status');
    act(() => show());
    const updates = await screen.findByRole('region', { name: 'Updates' });
    const close = within(updates).getByRole('button', { name: 'Close' });
    act(() => close.focus());

    await answer(list(BOBBER));
    expect(screen.getByRole('region', { name: 'Updates' })).toBe(updates);
    expect(close).toHaveFocus();
    await user.click(close);
    await waitFor(() => expect(pageNames()).toEqual(['Bobber', 'Settings']));
  });

  it('leaves the focus in Settings alone', async () => {
    connect(connecting);
    const answer = lateList();
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId('status');
    await user.click(nav().getByRole('button', { name: 'Settings' }));
    await waitFor(() => expect(screen.getByRole('heading', { level: 1 })).toHaveFocus());
    const reset = screen.getByRole('button', { name: 'Reset everything' });
    act(() => reset.focus());
    await answer(list(BOBBER));
    await waitFor(() => expect(pageNames()).toEqual(['Bobber', 'Settings']));
    await act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
    expect(reset).toHaveFocus();
    expect(nav().getByRole('button', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');
  });
});

it('leaves Macros open when the list arrives late, and redraws the page after it', async () => {
  connect(connecting);
  const answer = lateList();
  const user = userEvent.setup();
  render(<App />);
  await user.click(await nav().findByRole('button', { name: 'Macros' }));
  await answer(list(BOBBER));
  // Nothing was ever connected, so the page has no product's name yet.
  expect(pageNames()).toEqual(['Solmarin', 'Macros', 'Settings']);
  expect(nav().getByRole('button', { name: 'Macros' })).toHaveAttribute('aria-current', 'page');
  await user.click(nav().getByRole('button', { name: 'Settings' }));
  await waitFor(() => expect(pageNames()).toEqual(BOBBER_PAGES));
});

it('moves the focus to the title when a guess takes away what had it', async () => {
  connect(connecting);
  const answer = lateList();
  render(<App />);
  const macros = await nav().findByRole('button', { name: 'Macros' });
  act(() => macros.focus());
  await answer(list(BOBBER));
  await waitFor(() => expect(screen.getByRole('heading', { level: 1 })).toHaveFocus());
});

const CAPSTAN_PAGES = ['Capstan', 'Macros', 'Settings'];
const BOBBER_PAGES = ['Bobber', 'Settings'];

/** A new macro open in Macros, with its name field in hand. */
async function newMacro(user: ReturnType<typeof userEvent.setup>): Promise<HTMLElement> {
  await user.click(await nav().findByRole('button', { name: 'Macros' }));
  await user.click(await screen.findByRole('button', { name: /new macro/i }));
  return screen.getByRole('textbox', { name: /name/i });
}

describe('resetting settings with a macro step open', () => {
  it.each(['saved step', 'step menu', 'edited saved macro', 'unfinished macro'] as const)(
    'returns to Macros after resetting with an open %s',
    async (open) => {
      await ipc.resetConfig();
      const saved = open !== 'unfinished macro';
      if (saved) {
        await ipc.saveMacro({
          id: 'standup',
          name: 'Standup',
          steps: [{ kind: 'action', action: { kind: 'shortcut', keys: 'Ctrl+C' } }],
        });
      }
      connect(capstan);
      const user = userEvent.setup();
      render(<App />);
      if (saved) await user.click(await nav().findByRole('button', { name: 'Macros' }));
      else {
        const name = await newMacro(user);
        await user.clear(name);
        await user.type(name, 'Standup');
      }
      if (open === 'saved step' || open === 'edited saved macro') {
        await user.click(await screen.findByRole('button', { name: 'Edit step 1' }));
        if (open === 'edited saved macro') {
          await user.clear(screen.getByRole('textbox', { name: 'Name' }));
        }
      } else {
        await user.click(await screen.findByRole('button', { name: 'Add step' }));
        if (!saved) {
          await user.click(await screen.findByRole('button', { name: 'Shortcut' }));
          await user.type(screen.getByRole('textbox', { name: 'Shortcut' }), 'Ctrl+V');
        }
      }

      await user.click(nav().getByRole('button', { name: 'Settings' }));
      await user.click(await screen.findByRole('button', { name: 'Reset everything' }));
      await user.click(screen.getByRole('button', { name: 'Reset' }));
      await screen.findByText('Everything is back to how it started.');
      expect((await ipc.getConfig()).macros).toEqual([]);
      await user.click(nav().getByRole('button', { name: 'Macros' }));
      await waitFor(() => expect(screen.getByRole('button', { name: 'New macro' })).toBeEnabled());

      if (saved) {
        expect(screen.queryByRole('textbox', { name: 'Name' })).not.toBeInTheDocument();
        expect(screen.queryByRole('button', { name: 'Standup' })).not.toBeInTheDocument();
      } else {
        expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Standup');
        expect(screen.getByRole('textbox', { name: 'Shortcut' })).toHaveValue('Ctrl+V');
      }
    },
  );
});

const timedUser = (): ReturnType<typeof userEvent.setup> => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  return userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
};
const pass = (ms: number): Promise<unknown> => act(() => vi.advanceTimersByTimeAsync(ms));

describe('a device that arrives', () => {
  beforeEach(bobberIsSetUp);

  it('has the unfinished macro again when its page comes back', async () => {
    const publish = connect(capstan);
    const user = timedUser();
    render(<App />);
    const name = await newMacro(user);
    await user.clear(name);
    await user.type(name, 'Standup');
    publish(bobber());
    await pass(3500);
    expect(pageNames()).toEqual(BOBBER_PAGES);
    publish(capstan);
    await user.click(await nav().findByRole('button', { name: 'Macros' }));
    expect(await screen.findByRole('textbox', { name: /name/i })).toHaveValue('Standup');
  });

  it('is drawn at once when a field only has the focus', async () => {
    const publish = connect(capstan);
    const user = userEvent.setup();
    render(<App />);
    const name = await newMacro(user);
    act(() => name.focus());
    publish(bobber());
    expect(pageNames()).toEqual(BOBBER_PAGES);
  });

  it('lets somebody finish typing first, for three seconds after the last key', async () => {
    const publish = connect(unplugged);
    const user = timedUser();
    render(<App />);
    const name = await newMacro(user);
    await user.clear(name);
    await user.type(name, 'Stand');
    publish(bobber());
    await pass(2000);
    await user.type(name, 'up');
    await pass(2000);
    expect(pageNames()).toEqual(CAPSTAN_PAGES);
    expect(name).toHaveFocus();
    expect(name).toHaveValue('Standup');
    await pass(1500);
    expect(pageNames()).toEqual(BOBBER_PAGES);
  });

  it('is not drawn under a click: it reaches its button first', async () => {
    const publish = connect(capstan);
    const user = timedUser();
    render(<App />);
    const name = await newMacro(user);
    await user.type(name, 'Standup');
    const add = screen.getByRole('button', { name: 'Add step' });
    const clicked = vi.fn();
    add.addEventListener('click', clicked);
    publish(bobber());
    await user.pointer({ keys: '[MouseLeft>]', target: add });
    await pass(5000);
    expect(add).toBeInTheDocument();
    await user.pointer({ keys: '[/MouseLeft]', target: add });
    expect(clicked).toHaveBeenCalledOnce();
    await pass(500);
    expect(pageNames()).toEqual(BOBBER_PAGES);
  });

  it('is named in a message while the page is still held', async () => {
    vi.spyOn(ipc, 'getFirmwareOffer').mockResolvedValue({
      kind: 'offerOptional',
      product: 'Solmarin',
      from: '0.1.0',
      to: '0.2.0',
      reason: null,
      key: 'next',
    });
    const publish = connect(capstan);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByText('New firmware for your Capstan');
    await user.pointer({ keys: '[MouseLeft>]', target: document.body });
    publish(bobber());
    expect(pageNames()).toEqual(CAPSTAN_PAGES);
    expect(screen.getByText('New firmware for your Bobber')).toBeVisible();
    await user.pointer({ keys: '[/MouseLeft]', target: document.body });
  });

  it('keeps a shared panel open beside the page of the other product', async () => {
    bobberIsSetUp();
    const publish = connect(capstan);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId('status'));
    await screen.findByRole('region', { name: 'Solmarin Capstan' });
    const settings = nav().getByRole('button', { name: 'Settings' });
    act(() => settings.focus());
    publish(bobber());
    expect(await screen.findByRole('region', { name: 'Solmarin Bobber' })).toBeVisible();
    expect(pageNames()).toEqual(['Bobber', 'Settings']);
    expect(settings).toHaveFocus();
  });
});

describe('the list of devices, once the setup is over', () => {
  it.each([
    ['Capstan', capstan, true],
    ['Bobber', bobber(), false],
  ] as const)('says nothing while the %s works', async (_, device, knobSetupDone) => {
    // A Bobber has its own setup; the knob's may never have been run.
    mockResetOnboarding(knobSetupDone, true);
    bobberIsSetUp();
    vi.spyOn(ipc, 'getFirmwareOffer').mockResolvedValue({
      kind: 'offerOptional',
      product: 'Solmarin',
      from: '0.1.0',
      to: '0.2.0',
      reason: null,
      key: 'next',
    });
    const publish = connect(device);
    vi.spyOn(ipc, 'getDeviceCatalog').mockRejectedValue(new Error('no'));
    const user = timedUser();
    render(<App />);
    await screen.findByTestId('status');
    await pass(20_000);
    expect(screen.queryByText('The list of devices did not load')).not.toBeInTheDocument();
    // What it would have hidden is there.
    expect(screen.getByText(/^New firmware for your/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Later' }));
    expect(screen.queryByText('The list of devices did not load')).not.toBeInTheDocument();

    publish(unplugged);
    expect(await screen.findByText('The list of devices did not load')).toBeVisible();
  });
});

describe('the first setup', () => {
  it('is still not for an unknown device once that one is unplugged', async () => {
    mockResetOnboarding(false, true);
    const publish = connect(capstan);
    vi.spyOn(ipc, 'getDeviceCatalog').mockResolvedValue(list(CAPSTAN));
    render(<App />);
    await waitFor(() => expect(setup()).toBeInTheDocument());
    publish(unplugged);
    publish(unknown);
    publish(unplugged);
    expect(setup()).not.toBeInTheDocument();
  });
});

describe('the first setup', () => {
  beforeEach(() => mockResetOnboarding(false, true));

  it('opens by itself after the list failed once', async () => {
    // Unplugged, so that no device on the line asks a second time.
    connect(unplugged);
    const ask = vi
      .spyOn(ipc, 'getDeviceCatalog')
      .mockRejectedValueOnce(new Error('not now'))
      .mockResolvedValue(list(CAPSTAN));
    render(<App />);
    await waitFor(() => expect(setup()).toBeInTheDocument(), { timeout: 2500 });
    expect(ask).toHaveBeenCalledTimes(2);
    expect(screen.queryByText('The list of devices did not load')).not.toBeInTheDocument();
  });

  it.each(['fails', 'never answers'] as const)(
    'says on the page that the list %s, and "Try again" brings the setup',
    async (how) => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      connect(capstan);
      const ask = vi
        .spyOn(ipc, 'getDeviceCatalog')
        .mockImplementation(() =>
          how === 'fails' ? Promise.reject(new Error('no')) : new Promise(() => {}),
        );
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      render(<App />);
      await screen.findByTestId('status');
      expect(screen.queryByText('The list of devices did not load')).not.toBeInTheDocument();
      await act(() => vi.advanceTimersByTimeAsync(20_000));
      expect(screen.getByText('The list of devices did not load')).toBeVisible();
      expect(setup()).not.toBeInTheDocument();
      const before = ask.mock.calls.length;
      ask.mockResolvedValue(list());
      await user.click(screen.getByRole('button', { name: 'Try again' }));
      await waitFor(() => expect(setup()).toBeInTheDocument());
      expect(ask).toHaveBeenCalledTimes(before + 1);
    },
  );

  it('asks again at once when a device is plugged in', async () => {
    const publish = connect(unplugged);
    const ask = vi.spyOn(ipc, 'getDeviceCatalog').mockRejectedValue(new Error('no'));
    render(<App />);
    await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
    ask.mockResolvedValue(list());
    publish(capstan);
    await waitFor(() => expect(setup()).toBeInTheDocument(), { timeout: 500 });
  });

  it('asks again at once when it is started again from Settings', async () => {
    mockResetOnboarding(true, true);
    connect(capstan);
    const ask = vi.spyOn(ipc, 'getDeviceCatalog').mockImplementation(() => new Promise(() => {}));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await nav().findByRole('button', { name: 'Settings' }));
    const before = ask.mock.calls.length;
    ask.mockResolvedValue(list());
    await user.click(screen.getByRole('button', { name: 'Run setup again' }));
    await waitFor(() => expect(setup()).toBeInTheDocument(), { timeout: 500 });
    expect(ask).toHaveBeenCalledTimes(before + 1);
  });

  it.each([
    ['unknown', unknown],
    ['incompatible', without('incompatible', { connectionGeneration: 3 })],
  ])('is not for an %s device that follows a Capstan', async (_, other) => {
    const publish = connect(capstan);
    vi.spyOn(ipc, 'getDeviceCatalog').mockResolvedValue(list(CAPSTAN));
    render(<App />);
    await waitFor(() => expect(setup()).toBeInTheDocument());
    publish(unplugged);
    publish(other);
    expect(setup()).not.toBeInTheDocument();
    // Nor while that one connects again: it is still not the Capstan.
    publish({ ...connecting, connectionGeneration: 4, retryCount: 1 });
    expect(setup()).not.toBeInTheDocument();
    publish({ ...capstan, connectionGeneration: 5 });
    expect(setup()).toBeInTheDocument();
  });

  it.each([
    ['remembered', unplugged],
    ['connected', capstan],
  ])('stays where it is while the %s Capstan reconnects', async (_, first) => {
    const publish = connect(first);
    vi.spyOn(ipc, 'getDeviceCatalog').mockResolvedValue(list(CAPSTAN));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: /^(Continue|Go on without it)$/ }));
    const title = await screen.findByRole('heading', { name: 'What will you use it for?' });
    for (const next of [
      unplugged,
      connecting,
      { ...connecting, retryCount: 2 },
      pending,
      { ...capstan, connectionGeneration: 2 },
    ]) {
      publish(next);
      expect(screen.getByRole('heading', { name: 'What will you use it for?' })).toBe(title);
    }
  });
});
