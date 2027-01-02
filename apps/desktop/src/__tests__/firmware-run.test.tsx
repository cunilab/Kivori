import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import * as ipc from '../lib/ipc';
import { mockResetAi } from '../lib/ipc/mock-ai';
import { mockResetOnboarding } from '../lib/ipc/mock';
import {
  FLASH_FAILURES,
  type ConnectionStatusDto,
  type FirmwareStatusDto,
  type FlashFailure,
} from '../lib/ipc/types';
import { connectionFixture } from '../test/connection';
import { bobber, bobberIsSetUp, connect, nav } from '../test/window';

const TRY_AGAIN = { name: 'Try again' };

beforeEach(() => {
  history.replaceState({}, '', '/?mock=connected');
  localStorage.clear();
  mockResetAi();
  mockResetOnboarding(true, true);
});
afterEach(() => vi.restoreAllMocks());

/** The window with a Capstan, and the native side in the test's hands. */
async function openWindow() {
  const publish = connect(connectionFixture());
  const idle = { ...(await ipc.getFirmwareStatus()), advice: 'updateAvailable' as const };
  const status = vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(idle);
  const report = (next: Partial<FirmwareStatusDto>) =>
    status.mockResolvedValue({ ...idle, ...next });
  const fails = (failure: FlashFailure) => async () => {
    report({ phase: 'failed', failure });
  };
  const restore = vi.spyOn(ipc, 'restoreFirmware').mockImplementation(fails('portBusy'));
  const flash = vi.spyOn(ipc, 'flashFirmware').mockImplementation(fails('portBusy'));
  const user = userEvent.setup();
  render(<App />);
  const openDevice = async () => {
    await user.click(await screen.findByTestId('status'));
    return within(await screen.findByRole('region', { name: 'Solmarin Capstan' }));
  };
  const askRestore = async () => {
    const device = screen.queryByRole('region', { name: 'Solmarin Capstan' });
    const panel = device ? within(device) : await openDevice();
    await user.click(panel.getByRole('button', { name: 'Restore with BOOT' }));
  };
  const restoreNow = async () => {
    await askRestore();
    await user.click(await screen.findByRole('button', { name: 'Restore now' }));
  };
  return { publish, user, report, fails, restore, flash, askRestore, restoreNow };
}

/** Lets the test open Updates as the tray does. */
function tray(): () => Promise<ReturnType<typeof within>> {
  let show = (): void => {};
  vi.spyOn(ipc, 'onUpdateDialogRequested').mockImplementation(async (handler) => {
    show = handler;
    return () => {};
  });
  return async () => {
    act(() => show());
    return within(await screen.findByRole('region', { name: 'Updates' }));
  };
}

describe('"Try again" after a failure', () => {
  it.each([...FLASH_FAILURES.filter((failure) => failure !== 'chooseProduct'), 'refused'] as const)(
    'still restores after a second restore was cancelled (%s)',
    async (failure) => {
      const window = await openWindow();
      if (failure === 'refused') window.restore.mockRejectedValue(new Error('Not now.'));
      else window.restore.mockImplementation(window.fails(failure));
      await window.restoreNow();
      await screen.findByRole('button', TRY_AGAIN);

      await window.askRestore();
      await window.user.click(await screen.findByRole('button', { name: 'Cancel' }));
      await window.user.click(screen.getByRole('button', TRY_AGAIN));
      expect(window.restore).toHaveBeenCalledTimes(2);
      expect(window.flash).not.toHaveBeenCalled();
    },
  );

  it('still updates after a restore was only looked at', async () => {
    const showUpdates = tray();
    const window = await openWindow();
    const updates = await showUpdates();
    await window.user.click(await updates.findByRole('button', { name: 'Update' }));
    await window.user.click(await updates.findByRole('button', { name: 'Update now' }));
    await updates.findByText(/Something else is using/);
    await window.user.click(updates.getByRole('button', { name: 'Close' }));

    await window.askRestore();
    await window.user.click(await screen.findByRole('button', { name: 'Cancel' }));
    await window.user.click(screen.getByRole('button', TRY_AGAIN));
    expect(window.flash).toHaveBeenCalledTimes(2);
    expect(window.restore).not.toHaveBeenCalled();
  });

  it('is about the newer of two restores, and is over once that one worked', async () => {
    const window = await openWindow();
    window.restore.mockImplementationOnce(window.fails('timeout'));
    await window.restoreNow();
    await screen.findByText('The update took too long and stopped');
    await window.restoreNow();
    await screen.findByText('Something else is using your Capstan');
    expect(screen.getAllByRole('button', TRY_AGAIN)).toHaveLength(1);

    window.restore.mockImplementation(async () => {
      window.report({ phase: 'succeeded' });
    });
    await window.user.click(screen.getByRole('button', TRY_AGAIN));
    expect(await screen.findByText('Your Capstan is up to date')).toBeVisible();
    expect(screen.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
    expect(window.restore).toHaveBeenCalledTimes(3);
    expect(window.flash).not.toHaveBeenCalled();
  });

  it('goes with the newer action when an update follows a failed restore', async () => {
    const showUpdates = tray();
    const window = await openWindow();
    await window.restoreNow();
    await screen.findByRole('button', TRY_AGAIN);
    const updates = await showUpdates();
    await window.user.click(await updates.findByRole('button', { name: 'Update' }));
    await window.user.click(await updates.findByRole('button', { name: 'Update now' }));
    await waitFor(() => expect(window.flash).toHaveBeenCalledTimes(1));
    await window.user.click(updates.getByRole('button', { name: 'Close' }));
    await window.user.click(await screen.findByRole('button', TRY_AGAIN));
    expect(window.flash).toHaveBeenCalledTimes(2);
    expect(window.restore).toHaveBeenCalledTimes(1);
  });

  it('forgets a restore that worked, so a later failure is not taken for it', async () => {
    const showUpdates = tray();
    const window = await openWindow();
    window.restore.mockImplementation(async () => {
      window.report({ phase: 'succeeded', message: 'Firmware update verified.' });
    });
    await window.restoreNow();
    await screen.findByText('Your Capstan is up to date');
    const updates = await showUpdates();
    window.report({ phase: 'failed', failure: 'portBusy' });
    await updates.findByText(/Something else is using/, {}, { timeout: 2500 });
    expect(updates.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
    await window.user.click(updates.getByRole('button', { name: 'Close' }));
    await screen.findByText('Something else is using your Capstan');
    expect(screen.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
  });
});

describe('a failure, and then another product', () => {
  it.each(['update', 'restore'] as const)(
    'keeps its name and offers Updates instead of repeating the %s',
    async (action) => {
      bobberIsSetUp();
      const showUpdates = tray();
      const window = await openWindow();
      const tried = action === 'restore' ? window.restore : window.flash;
      if (action === 'restore') await window.restoreNow();
      else {
        const updates = await showUpdates();
        await window.user.click(await updates.findByRole('button', { name: 'Update' }));
        await window.user.click(await updates.findByRole('button', { name: 'Update now' }));
        await updates.findByText(/Something else is using/);
        await window.user.click(updates.getByRole('button', { name: 'Close' }));
      }
      await screen.findByText('Something else is using your Capstan');

      window.publish({ ...bobber(), connectionGeneration: 2 });
      expect(await screen.findByText('Something else is using your Capstan')).toBeVisible();
      expect(screen.getByText(/^This was about your Capstan\./)).toBeVisible();
      expect(screen.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
      await window.user.click(screen.getByRole('button', { name: 'See updates' }));
      const updates = within(await screen.findByRole('region', { name: 'Updates' }));
      expect(updates.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
      expect(tried).toHaveBeenCalledTimes(1);
      await window.user.click(updates.getByRole('button', { name: 'Close' }));

      // Nothing connected, and then the same model again: as before.
      window.publish(connectionFixture([], { connection: 'disconnected', device: null }));
      expect(await screen.findByRole('button', TRY_AGAIN)).toBeVisible();
      window.publish({ ...connectionFixture(), connectionGeneration: 3 });
      await window.user.click(await screen.findByRole('button', TRY_AGAIN));
      expect(tried).toHaveBeenCalledTimes(2);
      expect(action === 'restore' ? window.flash : window.restore).not.toHaveBeenCalled();
    },
  );
});

/** A device that does not say which product it is. */
function nameless(how: 'incompatible' | 'unknown'): ConnectionStatusDto {
  if (how === 'incompatible') {
    return connectionFixture([], {
      connection: 'incompatible',
      device: null,
      connectionGeneration: 2,
    });
  }
  const status = connectionFixture([], { connectionGeneration: 2 });
  status.device!.presentation = null;
  status.device!.identity!.known = false;
  return status;
}

describe('a failure, and then a device that is not the one it was about', () => {
  it.each(['portBusy', 'writeInterrupted', 'refused'] as const)(
    'says nothing about it in Updates until the first one is back (%s)',
    async (how) => {
      bobberIsSetUp();
      const showUpdates = tray();
      const window = await openWindow();
      if (how === 'refused') window.restore.mockRejectedValue(new Error('Not now.'));
      else window.restore.mockImplementation(window.fails(how));
      const reason = /Something else is using|half written|Not now\./;
      await window.restoreNow();
      await screen.findByRole('button', TRY_AGAIN);

      window.publish({ ...bobber(), connectionGeneration: 2 });
      const updates = await showUpdates();
      expect(await updates.findByText('Firmware ready to flash.')).toBeVisible();
      expect(updates.queryByText(reason)).not.toBeInTheDocument();
      expect(updates.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
      expect(updates.queryByRole('button', { name: 'Restore with BOOT' })).not.toBeInTheDocument();

      window.publish({ ...connectionFixture(), connectionGeneration: 3 });
      const back = within(await screen.findByRole('region', { name: 'Updates' }));
      expect((await back.findAllByText(reason))[0]).toBeVisible();
    },
  );

  it.each([
    ['update', 'incompatible'],
    ['restore', 'incompatible'],
    ['update', 'unknown'],
    ['restore', 'unknown'],
  ] as const)('offers Updates instead of repeating the %s on an %s one', async (action, how) => {
    const showUpdates = tray();
    const window = await openWindow();
    if (action === 'restore') await window.restoreNow();
    else {
      const updates = await showUpdates();
      await window.user.click(await updates.findByRole('button', { name: 'Update' }));
      await window.user.click(await updates.findByRole('button', { name: 'Update now' }));
      await updates.findByText(/Something else is using/);
      await window.user.click(updates.getByRole('button', { name: 'Close' }));
    }
    await screen.findByRole('button', TRY_AGAIN);

    window.publish(nameless(how));
    expect(await screen.findByRole('button', { name: 'See updates' })).toBeVisible();
    expect(screen.getByText(/^This was about your Capstan\./)).toBeVisible();
    expect(screen.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
  });
});

describe('a success, and then another product', () => {
  it('drops the success message and shows the other device’s waiting update', async () => {
    bobberIsSetUp();
    const showUpdates = tray();
    const window = await openWindow();
    window.restore.mockImplementation(async () => {
      window.report({
        phase: 'succeeded',
        advice: 'upToDate',
        message: 'Firmware update verified.',
      });
    });
    await window.restoreNow();
    await screen.findByText('Your Capstan is up to date');
    const capstanUpdates = await showUpdates();
    expect(capstanUpdates.getByText('Firmware update verified.')).toBeVisible();
    expect(capstanUpdates.getByRole('list', { name: 'Firmware' })).toBeVisible();
    await window.user.click(capstanUpdates.getByRole('button', { name: 'Close' }));

    window.report({
      phase: 'succeeded',
      advice: 'updateAvailable',
      message: 'Firmware update verified.',
    });
    window.publish({ ...bobber(), connectionGeneration: 2 });
    const done = /Your \w+ is up to date/;
    await waitFor(() => expect(screen.queryByText(done)).not.toBeInTheDocument());
    const bobberUpdates = await showUpdates();
    expect(await bobberUpdates.findByText(/^Update available\./)).toBeVisible();
    expect(bobberUpdates.getByRole('button', { name: 'Update' })).toBeEnabled();
    expect(bobberUpdates.queryByText('Firmware update verified.')).not.toBeInTheDocument();
    expect(bobberUpdates.queryByRole('list', { name: 'Firmware' })).not.toBeInTheDocument();
    await window.user.click(bobberUpdates.getByRole('button', { name: 'Close' }));

    window.publish({ ...connectionFixture(), connectionGeneration: 3 });
    await screen.findByTestId('status');
    expect(screen.queryByText(done)).not.toBeInTheDocument();
  });
});

describe('a failure the person closed', () => {
  it('leaves Updates quiet about firmware that this copy does not have', async () => {
    const showUpdates = tray();
    const window = await openWindow();
    window.restore.mockImplementation(window.fails('imageUnavailable'));
    await window.restoreNow();
    const title = await screen.findByText('This copy of Solmarin has no firmware to install');
    const note = title.closest('.note') as HTMLElement;
    await window.user.click(within(note).getByRole('button', { name: 'OK' }));

    const updates = await showUpdates();
    expect(updates.getByRole('heading', { name: 'Firmware' })).toBeVisible();
    expect(updates.queryByText('Firmware ready to flash.')).not.toBeInTheDocument();
    expect(updates.queryByText(/no firmware to install/)).not.toBeInTheDocument();
  });

  it.each(['failed', 'refused'] as const)(
    'stays closed in Updates and the top row, and a new one shows again (%s)',
    async (how) => {
      const showUpdates = tray();
      const window = await openWindow();
      if (how === 'refused') window.restore.mockRejectedValue(new Error('Not now.'));
      await window.restoreNow();
      const note = (await screen.findByRole('button', TRY_AGAIN)).closest('.note') as HTMLElement;
      await window.user.click(within(note).getByRole('button', { name: 'OK' }));

      const updates = await showUpdates();
      // Read again by the open panel, which is what brought it back.
      const reads = vi.mocked(ipc.getFirmwareStatus).mock.calls.length;
      await waitFor(
        () => expect(vi.mocked(ipc.getFirmwareStatus).mock.calls.length).toBeGreaterThan(reads + 1),
        { timeout: 2500 },
      );
      expect(updates.getByText('Firmware ready to flash.')).toBeVisible();
      expect(updates.queryByRole('button', TRY_AGAIN)).not.toBeInTheDocument();
      expect(updates.queryByText(/Something else is using|Not now\./)).not.toBeInTheDocument();
      await window.user.click(nav().getByRole('button', { name: 'Macros' }));
      expect(screen.queryByRole('button', { name: 'Update ready' })).not.toBeInTheDocument();

      await window.restoreNow();
      expect(await screen.findByRole('button', TRY_AGAIN)).toBeVisible();
    },
  );
});

/** A Bobber with an update on offer. */
function offerBobber(): void {
  bobberIsSetUp();
  connect(bobber());
  vi.spyOn(ipc, 'getFirmwareOffer').mockResolvedValue({
    kind: 'offerOptional',
    product: 'Solmarin Bobber',
    from: '0.1.0',
    to: '0.2.0',
    reason: null,
    key: 'bobber',
  });
}

it.each(['preview', 'sample'])('labels the %s while the update question is up', async (kind) => {
  history.replaceState({}, '', '/?mock=connected&ai=sample');
  offerBobber();
  const user = userEvent.setup();
  render(<App />);
  const question = await screen.findByRole('button', { name: 'Update now' });
  await user.click((await screen.findAllByRole('button', { name: /^Level/ }))[0]!);
  if (kind === 'sample') {
    await user.click(screen.getByTitle('Claude Code · Work'));
    await user.click(screen.getByRole('button', { name: 'Edit account' }));
    await user.click(screen.getByRole('button', { name: 'Show a sample alert' }));
  }
  expect(question).toBeVisible();
  expect(screen.getByText(new RegExp(`A ${kind}\\.`))).toBeVisible();
});

it('shows one Bobber update through its setup, and its result there', async () => {
  history.replaceState({}, '', '/?mock=update');
  offerBobber();
  const idle = await ipc.getFirmwareStatus();
  const status = vi.spyOn(ipc, 'getFirmwareStatus').mockResolvedValue(idle);
  const start = vi.spyOn(ipc, 'acceptFirmwareOffer').mockImplementation(async () => {
    status.mockResolvedValue({ ...idle, phase: 'flashing' });
  });
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Update now' }));
  expect(await screen.findByText('Copying')).toHaveAttribute('aria-current', 'step');
  await user.click(nav().getByRole('button', { name: 'Settings' }));
  await user.click(screen.getByRole('button', { name: /setup again|Run setup/i }));
  const setup = within(await screen.findByRole('main', { name: 'Set up Solmarin' }));
  expect(setup.getByText('Copying')).toHaveAttribute('aria-current', 'step');
  status.mockResolvedValue({ ...idle, phase: 'succeeded' });
  expect(await setup.findByText('Your Bobber is up to date', {}, { timeout: 2500 })).toBeVisible();
  expect(start).toHaveBeenCalledTimes(1);
});
