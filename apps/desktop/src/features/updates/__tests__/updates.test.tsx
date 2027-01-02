import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { UpdateStatusDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';

const bridge = vi.hoisted(() => ({
  get: vi.fn(),
  on: vi.fn(),
  check: vi.fn(),
  install: vi.fn(),
  skip: vi.fn(),
  auto: vi.fn(),
}));
vi.mock('@/lib/ipc', () => ({
  getUpdateStatus: bridge.get,
  onUpdateStatus: bridge.on,
  checkForUpdates: bridge.check,
  installUpdate: bridge.install,
  skipUpdateVersion: bridge.skip,
  setAutoUpdateCheck: bridge.auto,
}));
import { AppUpdates } from '../AppUpdates';

const idle: UpdateStatusDto = {
  state: 'idle',
  reason: null,
  currentVersion: '0.1.0',
  lastChecked: null,
  autoCheck: true,
  update: null,
  progress: null,
};
const release = { version: '0.2.0', notes: '* Smoother knob', date: '2026-10-12T00:00:00Z' };
const available: UpdateStatusDto = { ...idle, state: 'available', update: release };
let emit: (status: UpdateStatusDto) => void = () => {};

beforeEach(() => {
  bridge.get.mockReset().mockResolvedValue(idle);
  bridge.on.mockReset().mockImplementation((handler: typeof emit) => {
    emit = handler;
    return Promise.resolve(() => {});
  });
  for (const command of [bridge.check, bridge.install, bridge.skip, bridge.auto]) {
    command.mockReset().mockResolvedValue(idle);
  }
});

describe('app updates', () => {
  it('shows the version, the last check, the automatic switch and Check now', async () => {
    const user = userEvent.setup();
    render(<AppUpdates />);
    expect(await screen.findByTestId('app-version')).toHaveTextContent('0.1.0');
    expect(screen.getByRole('status')).toHaveTextContent('Not checked yet.');
    const toggle = screen.getByRole('switch', { name: 'Check for updates automatically' });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(bridge.auto).toHaveBeenCalledWith(false);
    await user.click(screen.getByRole('button', { name: 'Check now' }));
    expect(bridge.check).toHaveBeenCalledTimes(1);
    act(() => emit({ ...idle, lastChecked: '2026-10-12T08:30:00Z' }));
    expect(screen.getByRole('status')).toHaveTextContent(/^Up to date\. Checked .*2026/);
  });

  it('says nothing about a failed check and keeps Check now usable', async () => {
    bridge.check.mockImplementation(async () => {
      throw new Error('offline');
    });
    const user = userEvent.setup();
    render(<AppUpdates />);
    await user.click(await screen.findByRole('button', { name: 'Check now' }));
    expect(screen.queryByRole('alert')).toBeNull();
    act(() => emit({ ...idle, state: 'checking' }));
    expect(screen.getByRole('button', { name: 'Check now' })).toBeDisabled();
    act(() => emit(idle));
    expect(screen.getByRole('button', { name: 'Check now' })).toBeEnabled();
  });

  it('tells the builds that cannot update apart, with nothing to press', async () => {
    const cases: [Partial<UpdateStatusDto>, string][] = [
      [{ state: 'disabled', reason: 'devBuild' }, strings.updates.disabled.devBuild],
      [{ state: 'disabled', reason: 'noKey' }, strings.updates.disabled.noKey],
      [{ state: 'unsupported' }, strings.updates.unsupported],
    ];
    for (const [overrides, text] of cases) {
      bridge.get.mockResolvedValue({ ...idle, ...overrides });
      const { unmount } = render(<AppUpdates />);
      expect(await screen.findByText(text)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Check now' })).toBeDisabled();
      expect(screen.getByRole('switch')).toBeDisabled();
      unmount();
    }
  });

  it('shows what is new as plain text, and installs or skips only when asked', async () => {
    const user = userEvent.setup();
    bridge.get.mockResolvedValue({
      ...available,
      update: { ...release, notes: '### Fixes\n\n* <img src=x onerror=alert(1)>\n* Wakes faster' },
    });
    render(<AppUpdates />);
    expect(await screen.findByText('Version 0.2.0 is ready')).toBeInTheDocument();
    // The day, never a made-up time.
    expect(screen.getByRole('heading', { name: /^New in 0\.2\.0, / })).not.toHaveTextContent(':');
    const notes = screen.getByTestId('release-notes');
    expect(notes.textContent).toBe('Fixes\n• <img src=x onerror=alert(1)>\n• Wakes faster');
    expect(notes.querySelector('img')).toBeNull();
    expect(bridge.install).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Skip this version' }));
    expect(bridge.skip).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Install' }));
    expect(bridge.install).toHaveBeenCalledTimes(1);
  });

  it('shows how far a download is, or only that it runs when the size is not known', async () => {
    bridge.get.mockResolvedValue({
      ...available,
      state: 'downloading',
      progress: { downloaded: 10, total: null },
    });
    render(<AppUpdates />);
    expect(await screen.findByRole('progressbar')).not.toHaveAttribute('aria-valuenow');
    expect(screen.queryByRole('button', { name: 'Install' })).toBeNull();
    act(() =>
      emit({
        ...available,
        state: 'downloading',
        progress: { downloaded: 2_500_000, total: 10_000_000 },
      }),
    );
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '25');
    act(() => emit({ ...available, state: 'readyToRestart' }));
    expect(screen.getByText(/Solmarin restarts as soon as the device is free/)).toBeInTheDocument();
  });

  it('says plainly when the install failed and lets the user try again', async () => {
    const user = userEvent.setup();
    bridge.get.mockResolvedValue({ ...available, state: 'failed' });
    render(<AppUpdates />);
    expect(await screen.findByRole('status')).toHaveTextContent('Nothing was changed');
    bridge.install.mockImplementationOnce(async () => {
      throw new Error('refused');
    });
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });
});
