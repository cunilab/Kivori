import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import * as ipc from '../lib/ipc';
import type { CapabilityName, ConnectionStatusDto } from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { parseConnectionStatus } from '../lib/ipc/validate';
import { strings } from '../lib/i18n/strings';

// Synthetic products enter through connection events only, never shipping catalog discovery.
function dial(capabilities: CapabilityName[], generation = 2): ConnectionStatusDto {
  const status = connectionFixture(capabilities, { connectionGeneration: generation });
  status.device!.identity!.product = 'Acceptance dial';
  status.device!.identity!.board = 'Test board';
  status.device!.presentation = {
    displayName: 'Acceptance dial',
    model: 'SLM-T2',
    art: null,
    controlLayout: null,
    desktopFeatures: ['controls', 'display'],
  };
  return status;
}

function connect(initial: ConnectionStatusDto): (next: ConnectionStatusDto) => void {
  const listeners = new Set<(status: ConnectionStatusDto) => void>();
  vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(parseConnectionStatus(initial));
  vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => {
      listeners.delete(handler);
    };
  });
  return (next) =>
    act(() => {
      expect(listeners.size).toBeGreaterThan(0);
      const parsed = parseConnectionStatus(next);
      for (const handler of listeners) handler(parsed);
    });
}

type User = ReturnType<typeof userEvent.setup>;
const word = (id: string) => screen.findByTestId(`word-${id}`);
const press = (user: User, name: string) => user.click(screen.getByRole('button', { name }));
const views = () => within(screen.getByRole('radiogroup', { name: 'Show now' }));
const go = (user: User, name: string) =>
  user.click(
    within(screen.getByRole('navigation', { name: 'Main navigation' })).getByRole('button', {
      name,
    }),
  );

beforeEach(async () => {
  localStorage.clear();
  history.replaceState({}, '', '/');
  await ipc.resetConfig();
});
afterEach(() => vi.restoreAllMocks());

describe('product acceptance through the app shell', () => {
  it('works with a smaller product, keeping what was saved for the first one', async () => {
    const publish = connect(connectionFixture());
    const testRotate = vi.spyOn(ipc, 'testRotate');
    const testAction = vi.spyOn(ipc, 'testAction');
    const setMode = vi.spyOn(ipc, 'setDisplayMode');
    const user = userEvent.setup();
    render(<App />);
    await user.click(await word('screen'));
    await user.click(views().getByRole('radio', { name: 'Clock' }));
    expect(setMode).toHaveBeenCalledWith('clock');
    await user.click(await word('press'));
    await user.click(screen.getByRole('radio', { name: 'Play' }));
    await waitFor(async () => expect(await word('press')).toHaveTextContent('Play'));
    await press(user, 'Try it');
    expect(testAction).toHaveBeenCalledWith({ kind: 'playPause' });
    const saved = await ipc.getConfig();

    publish(dial(['productIdentityV1', 'physicalInputV1']));
    expect(document.body).not.toHaveTextContent(/\bCapstan\b|SLM-CP/);
    expect(screen.getByRole('button', { name: 'Acceptance dial' })).toBeInTheDocument();
    expect(await word('press')).toHaveTextContent('Not on this device');
    expect(await word('rotate')).not.toHaveTextContent('Not on this device');
    await user.click(await word('rotate'));
    await press(user, 'Try it');
    await waitFor(() => expect(testRotate).toHaveBeenCalledWith({ kind: 'systemVolume' }));
    await user.click(await word('screen'));
    for (const view of views().getAllByRole('radio')) expect(view).toBeDisabled();
    await user.click(screen.getByTestId('status'));
    expect(screen.getByTestId('device-board')).toHaveTextContent('Test board');
    expect(await ipc.getConfig()).toEqual(saved);

    publish(
      connectionFixture([], { connection: 'disconnected', device: null, connectionGeneration: 3 }),
    );
    await user.click(await word('screen'));
    await user.selectOptions(screen.getByLabelText('When it starts, show'), 'clock');
    await waitFor(async () => expect((await ipc.getConfig()).display.defaultView).toBe('clock'));
    expect(setMode).toHaveBeenCalledTimes(1);

    publish(connectionFixture(undefined, { connectionGeneration: 4 }));
    expect(await word('press')).toHaveTextContent('Play');
    expect(await word('press')).not.toHaveTextContent('Not on this device');
    expect((await ipc.getConfig()).profiles).toEqual(saved.profiles);
  }, 15000);

  it('keeps features apart and never borrows another product’s picture', async () => {
    const mixed = dial([
      'productIdentityV1',
      'physicalInputV1',
      'contextButtonsV1',
      'deskStatusV1',
    ]);
    mixed.device!.presentation!.art = 'acceptance-missing-art';
    const publish = connect(connectionFixture());
    const art = vi.spyOn(ipc, 'getProductArt').mockResolvedValue(null);
    const setMode = vi.spyOn(ipc, 'setDisplayMode');
    const testAction = vi.spyOn(ipc, 'testAction');
    const play = vi.spyOn(ipc, 'playMascotAction');
    const user = userEvent.setup();
    render(<App />);
    await word('screen');
    publish(mixed);
    const figure = screen.getByRole('img', { name: 'Acceptance dial · SLM-T2' });
    await waitFor(() => expect(art).toHaveBeenCalledWith('acceptance-missing-art'));
    expect(within(figure).getByTestId('product-art-neutral')).toBeInTheDocument();
    await user.click(await word('screen'));
    await user.click(views().getByRole('radio', { name: 'Media' }));
    expect(setMode).toHaveBeenCalledWith('media');
    expect(await word('press')).toHaveTextContent('Not on this device');
    expect(await word('button1')).not.toHaveTextContent('Not on this device');
    await user.click(await word('button1'));
    await press(user, 'Try it');
    expect(testAction).toHaveBeenCalledWith({ kind: 'previousTrack' });

    await go(user, 'Settings');
    await user.click(screen.getByRole('switch', { name: 'Developer tools' }));
    await press(user, 'Social reactions');
    expect(screen.queryByRole('button', { name: 'Greet' })).not.toBeInTheDocument();
    publish(connectionFixture(undefined, { connectionGeneration: 3 }));
    await press(user, 'Greet');
    expect(play).toHaveBeenCalledWith('greet');
    publish({ ...mixed, connectionGeneration: 4 });
    expect(screen.queryByRole('button', { name: 'Greet' })).not.toBeInTheDocument();
  }, 15000);

  it('says what is wrong with a session it cannot use, and changes nothing', async () => {
    const publish = connect(connectionFixture());
    const saved = await ipc.getConfig();
    const writes = (
      ['setDisplayMode', 'setBinding', 'setDisplaySettings', 'setAsaSettings'] as const
    ).map((name) => vi.spyOn(ipc, name));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await word('screen'));
    const pending = connectionFixture(undefined, { connectionGeneration: 2 });
    pending.device!.identity = null;
    const unknown = connectionFixture(undefined, { connectionGeneration: 3 });
    unknown.device!.identity!.known = false;
    const { pending: reading, unknown: other } = strings.desk.notice;
    for (const [status, text] of [
      [pending, reading.title],
      [unknown, other.title],
      [dial(['productIdentityV1'], 4), /to use it here/],
    ] as const) {
      publish(status);
      expect(screen.getByText(text)).toBeInTheDocument();
      for (const view of views().getAllByRole('radio')) expect(view).toBeDisabled();
    }
    const legacy = connectionFixture([], { connectionGeneration: 5 });
    legacy.device!.identity!.source = 'legacy';
    legacy.device!.firmwareVersion = '0.0.1';
    publish(legacy);
    expect(screen.queryByText(/to use it here/)).not.toBeInTheDocument();
    await user.click(screen.getByTestId('status'));
    expect(screen.getByTestId('device-firmware')).toHaveTextContent('0.0.1');
    for (const write of writes) expect(write).not.toHaveBeenCalled();
    expect(await ipc.getConfig()).toEqual(saved);
  }, 15000);
});
