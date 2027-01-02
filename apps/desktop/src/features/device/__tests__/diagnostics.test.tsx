import { render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TooltipProvider } from '@solmarin/ui/components/tooltip';
import { connectionFixture } from '../../../test/connection';
import type { DiagnosticsDto, AppInfoDto, ConnectionStatusDto } from '../../../lib/ipc/types';

const bridge = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock('../../../lib/ipc', () => ({ getDiagnostics: bridge.get }));

import { Diagnostics } from '../Diagnostics';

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

const appInfo: AppInfoDto = {
  appVersion: '0.1.0',
  supportedMajors: [0],
  protocolVersion: { major: 0, minor: 1 },
  deviceStudioEnabled: false,
};
let connection: ConnectionStatusDto;
const view = (): ReturnType<typeof render> =>
  render(
    <TooltipProvider>
      <Diagnostics connection={connection} appInfo={appInfo} />
    </TooltipProvider>,
  );

beforeEach(() => {
  connection = connectionFixture([], { connection: 'disconnected', connectionGeneration: 0 });
  bridge.get.mockReset().mockResolvedValue(disconnected);
});

describe('Diagnostics card', () => {
  it('collapses the device-only rows into one muted line while no device is connected', async () => {
    view();
    await screen.findByText('0.1.0');
    expect(screen.getAllByText('Connect your Solmarin to see device details.')).toHaveLength(1);
    expect(screen.queryAllByLabelText(/^Unknown\. /)).toHaveLength(0);
    for (const hidden of ['Product', 'Board', 'Firmware', 'Last reply', 'Free memory']) {
      expect(screen.queryByText(hidden)).not.toBeInTheDocument();
    }
    // Known rows stay.
    for (const known of ['App', 'Protocol version', 'State', 'Reconnects', 'Retry count']) {
      expect(screen.getByText(known)).toBeInTheDocument();
    }
    expect(screen.queryByText('0 ms')).not.toBeInTheDocument();
  });

  it('shows unknown values as placeholders, never zero or a guess, while connected', async () => {
    bridge.get.mockResolvedValue({
      ...disconnected,
      connection: { ...disconnected.connection, generation: 1, state: 'connected' },
    });
    connection = connectionFixture();
    view();
    await screen.findByText('0.1.0');
    expect(screen.queryByText('Connect your Solmarin to see device details.')).toBeNull();
    // product, board, revision, identity source, firmware, negotiated minor, hash, connected for,
    // last reply, rtt, uptime, memory
    expect(screen.getAllByLabelText(/^Unknown\. /)).toHaveLength(12);
    expect(screen.queryByText('0 ms')).not.toBeInTheDocument();
  });

  it('shows known values once the device reports them', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    connection = connectionFixture();
    view();
    await screen.findByText('3fa9c1d2');
    expect(screen.getByText('mascotInteraction, deskStatusV1')).toBeInTheDocument();
    expect(screen.getByText('6 ms')).toBeInTheDocument();
    expect(screen.getByText('2.0 KiB')).toBeInTheDocument();
  });

  it('shows the product, board and identity source, and a revision that is unknown until provisioned', async () => {
    bridge.get.mockResolvedValue(connected);
    connection = connectionFixture();
    connection = connectionFixture();
    view();
    await screen.findByText('3fa9c1d2');
    expect(screen.getByTestId('diag-product')).toHaveTextContent('Solmarin Capstan');
    expect(screen.getByTestId('diag-board')).toHaveTextContent('C3 SuperMini');
    expect(screen.getByTestId('diag-identity-source')).toHaveTextContent('Not reported');
    expect(screen.getByTestId('diag-hw-rev')).toHaveTextContent('Unknown');
    expect(screen.getByLabelText(/provisioned with a hardware revision/)).toBeInTheDocument();
  });

  it('shows a provisioned unit by its revision and chip source', async () => {
    bridge.get.mockResolvedValue({
      ...connected,
      versions: {
        ...connected.versions,
        identity: { ...connected.versions.identity!, hwRev: 2, source: 'chip' },
      },
    });
    connection = connectionFixture();
    view();
    await screen.findByText('3fa9c1d2');
    expect(screen.getByTestId('diag-hw-rev')).toHaveTextContent('2');
    expect(screen.getByTestId('diag-identity-source')).toHaveTextContent('Chip');
  });

  it('polls again every second while mounted', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { unmount } = view();
      await waitFor(() => expect(bridge.get).toHaveBeenCalledTimes(1));
      await vi.advanceTimersByTimeAsync(1100);
      await waitFor(() => expect(bridge.get.mock.calls.length).toBeGreaterThanOrEqual(2));
      unmount();
      const calls = bridge.get.mock.calls.length;
      await vi.advanceTimersByTimeAsync(3000);
      expect(bridge.get).toHaveBeenCalledTimes(calls);
    } finally {
      vi.useRealTimers();
    }
  });
});
