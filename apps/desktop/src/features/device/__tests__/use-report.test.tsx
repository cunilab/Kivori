import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { connectionFixture } from '../../../test/connection';
import type {
  DiagnosticsDto,
  ConnectionStatusDto,
  DeviceInternalsDto,
} from '../../../lib/ipc/types';
import { mockGetDeviceInternals } from '../../../lib/ipc/mock';
import { setDevMode } from '../../../lib/dev-mode';

const bridge = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock('../../../lib/ipc', () => ({ getDiagnostics: bridge.get }));

import { useReport } from '../use-report';
import { setLatestInternals } from '../internals-latest';

const disconnected: DiagnosticsDto = {
  versions: {
    app: '0.1.0',
    firmware: null,
    protocol: '0.1',
    negotiatedMinor: null,
    capabilities: [],
    deviceHash: null,
    identity: null,
  },
  connection: {
    generation: 0,
    state: 'disconnected',
    connectedForSecs: null,
    reconnects: 0,
    retryCount: 0,
    lastPongAgeMs: null,
    rttMs: null,
  },
  health: {
    deviceUptimeMs: null,
    freeBytes: null,
    malformedFrames: 0,
    sequenceGaps: 0,
    deviceErrors: 0,
  },
  host: {
    systemVolume: 'available',
    appVolume: 'unsupported',
    media: 'observable',
    focus: 'detecting',
    inputPermission: 'unknown',
  },
  config: { status: 'ok', schemaVersion: 1, customBindings: 0, macros: 0 },
};

const connected: DiagnosticsDto = {
  ...disconnected,
  versions: {
    ...disconnected.versions,
    firmware: '0.1.0',
    negotiatedMinor: 1,
    capabilities: ['mascotInteraction', 'deskStatusV1'],
    deviceHash: '3fa9c1d2',
    identity: {
      product: 'Solmarin Capstan',
      board: 'C3 SuperMini',
      hwRev: null,
      source: 'legacy',
      known: true,
    },
  },
  connection: {
    ...disconnected.connection,
    generation: 1,
    state: 'connected',
    rttMs: 6,
    lastPongAgeMs: 400,
  },
  health: { ...disconnected.health, freeBytes: 2048, deviceUptimeMs: 65_000 },
};

let connection: ConnectionStatusDto;
/** What every "Copy a report" button does. */
function Copy({ connection: current }: { connection: ConnectionStatusDto }): ReactElement {
  const { state, copy } = useReport(current);
  return (
    <button type="button" onClick={() => void copy()}>
      {state}
    </button>
  );
}
const view = (): ReturnType<typeof render> => render(<Copy connection={connection} />);
const press = (user: ReturnType<typeof userEvent.setup>): Promise<void> =>
  user.click(screen.getByRole('button'));

beforeEach(() => {
  connection = connectionFixture([], { connection: 'disconnected', connectionGeneration: 0 });
  setDevMode(false);
  setLatestInternals(null);
  bridge.get.mockReset().mockResolvedValue(disconnected);
});

describe('the support report', () => {
  it('copies diagnostics without the internal session counter', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    const writeText = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    // userEvent installs its own clipboard stub; replace it after setup.
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    connection = connectionFixture();
    view();
    await press(user);
    await screen.findByText('copied');
    const copied = JSON.parse(writeText.mock.calls[0][0] as string) as unknown;
    const exportedConnection = {
      state: 'connected',
      connectedForSecs: null,
      reconnects: 0,
      retryCount: 0,
      lastPongAgeMs: 400,
      rttMs: 6,
    };
    expect(copied).toEqual({ ...connected, connection: exportedConnection });
    expect(connected.connection.generation).toBe(1);
    expect(Object.keys(copied as object)).toEqual([
      'versions',
      'connection',
      'health',
      'host',
      'config',
    ]);
    expect(JSON.stringify(copied)).not.toMatch(
      /"(port|path|deviceId|generation|connectionGeneration)"/i,
    );
  });

  it('refreshes basic diagnostics on copy and reports clipboard failures', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    const user = userEvent.setup();
    const writeText = vi.fn().mockRejectedValue(new Error('Clipboard denied'));
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    view();
    await press(user);
    await screen.findByText('failed');
    expect(bridge.get).toHaveBeenCalledTimes(1);
  });

  it('refuses a copy if the native base has advanced to another session', async () => {
    bridge.get.mockResolvedValue({
      ...connected,
      connection: { ...connected.connection, generation: 2 },
    });
    connection = connectionFixture();
    const user = userEvent.setup();
    const writeText = vi.fn();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    view();
    await press(user);
    await screen.findByText('failed');
    expect(writeText).not.toHaveBeenCalled();
  });

  it('rejects a copy reply arriving after the page changes sessions', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    const user = userEvent.setup();
    const writeText = vi.fn();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const page = view();
    let resolveCopy!: (value: DiagnosticsDto) => void;
    bridge.get.mockReturnValueOnce(
      new Promise<DiagnosticsDto>((resolve) => {
        resolveCopy = resolve;
      }),
    );
    await press(user);
    connection = connectionFixture(undefined, { connectionGeneration: 2 });
    page.rerender(<Copy connection={connection} />);
    await act(async () => {
      resolveCopy(connected);
    });
    expect(writeText).not.toHaveBeenCalled();
  });

  it('copies only fresh measurements from the base generation, without polling internals', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    const originalUrl = location.href;
    history.replaceState(null, '', '?mock=connected');
    const measurement = mockGetDeviceInternals();
    history.replaceState(null, '', originalUrl);
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    act(() => setDevMode(true));
    try {
      view();
      for (const [generation, age, status] of [
        [1, 0, 'fresh'],
        [2, 0, 'unavailable'],
        [1, 6000, 'stale'],
      ] as const) {
        setLatestInternals({
          ...measurement,
          connectionGeneration: generation,
          snapshotAgeMs: age,
        });
        await press(user);
        const bundle = JSON.parse(writeText.mock.lastCall![0] as string);
        expect(bundle.internals.status).toBe(status);
        expect(JSON.stringify(bundle)).not.toMatch(/"(generation|connectionGeneration)"/);
        expect(measurement.connectionGeneration).toBe(1);
        expect(bundle.internals.data?.snapshot ?? null).toEqual(
          status === 'fresh' ? measurement.snapshot : null,
        );
      }
      // The mocked IPC module exposes only getDiagnostics: requesting internals would fail.
      expect(writeText).toHaveBeenCalledTimes(3);
    } finally {
      setDevMode(false);
      setLatestInternals(null);
    }
  });

  it('adds the device internals to the copy only with developer mode on', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    const internals: DeviceInternalsDto = {
      connected: true,
      supported: true,
      connectionGeneration: 1,
      snapshotAgeMs: null,
      snapshot: null,
    };
    setLatestInternals(internals);
    const writeText = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    try {
      view();
      await press(user);
      await screen.findByText('copied');
      expect(Object.keys(JSON.parse(writeText.mock.calls[0][0] as string) as object)).not.toContain(
        'internals',
      );

      act(() => setDevMode(true));
      writeText.mockClear();
      await press(user);
      await waitFor(() => expect(writeText).toHaveBeenCalled());
      const copied = JSON.parse(writeText.mock.calls[0][0] as string) as Record<string, unknown>;
      expect(copied.internals).toEqual({ status: 'unavailable', ageMs: null, data: null });
      expect(Object.keys(copied).slice(0, 5)).toEqual([
        'versions',
        'connection',
        'health',
        'host',
        'config',
      ]);
    } finally {
      setDevMode(false);
      setLatestInternals(null);
    }
  });
});
