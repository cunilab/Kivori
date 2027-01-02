import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import type { ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TooltipProvider } from '@solmarin/ui/components/tooltip';
import {
  uiConnection,
  useConfig,
  useConnectionStatus,
  useDeskStatus,
  useUpdateAvailable,
} from '@/hooks/use-solmarin';
import {
  mockGetStartupSettings,
  mockGrantAccessibility,
  mockResetOnboarding,
} from '@/lib/ipc/mock';
import type { ConnectionStatusDto } from '@/lib/ipc/types';
import * as ipc from '@/lib/ipc';
import { strings } from '@/lib/i18n/strings';
import { App } from '../../../App';
import { useProduct } from '../../desk/use-product';
import { FirmwareRunProvider } from '@/test/firmware-run';
import { Onboarding } from '../Onboarding';
import { needsRecovery } from '../steps/PlugIn';

/** Drives the real hooks against the browser mock; `?mock=` picks the scenario. */
function Harness({ onComplete }: { onComplete: () => Promise<void> }): ReactElement {
  const connection = useConnectionStatus();
  const config = useConfig();
  const updateAvailable = useUpdateAvailable(connection);
  return (
    <TooltipProvider>
      <FirmwareRunProvider>
        <Onboarding
          connection={connection}
          config={config}
          desk={useDeskStatus()}
          product={useProduct(connection)}
          updateAvailable={updateAvailable}
          onComplete={onComplete}
        />
      </FirmwareRunProvider>
    </TooltipProvider>
  );
}

const scenario = (name: string): void => history.replaceState({}, '', `/?mock=${name}&onboarding`);
const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 1, name });
const focus = (): void => {
  act(() => {
    window.dispatchEvent(new Event('focus'));
  });
};
const next = (user: ReturnType<typeof userEvent.setup>, label = 'Continue'): Promise<void> =>
  user.click(screen.getByRole('button', { name: label }));

beforeEach(() => {
  localStorage.clear();
  mockResetOnboarding(false);
});
afterEach(() => history.replaceState({}, '', '/'));

const PLUG = 'Plug in your Solmarin';
const USE = 'What will you use it for?';
const YOURS = 'Make it yours';
const TRY = 'Now try it';
const LEAVE = 'Go on without it';

/** Walks to the last step without a device. */
async function toTheEnd(user: ReturnType<typeof userEvent.setup>): Promise<void> {
  await heading(PLUG);
  await next(user, LEAVE);
  await heading(USE);
  await next(user);
  await heading(YOURS);
  await next(user);
}

describe('onboarding steps follow real status', () => {
  it('stays on Plug in until Solmarin is connected, unless the step is left behind', async () => {
    scenario('disconnected');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await heading(PLUG);
    expect(screen.queryByRole('button', { name: 'Continue' })).not.toBeInTheDocument();
    expect(screen.getByText(/Some cables only charge/)).toBeInTheDocument();
    await next(user, LEAVE);
    await heading(USE);
    await next(user, 'Back');
    await heading(PLUG);
  });

  it('continues from Plug in once connected, and shows the update hint when advised', async () => {
    scenario('update');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await user.click(await screen.findByRole('button', { name: 'Continue' }));
    await next(user, 'Back');
    expect(await screen.findByTestId('onboarding-update-hint')).toBeInTheDocument();
    expect(screen.queryByText(/Some cables only charge/)).not.toBeInTheDocument();
  });

  it('leads an incompatible device to the BOOT-button recovery', async () => {
    scenario('incompatible');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await user.click(await screen.findByRole('button', { name: 'Restore with the BOOT button' }));
    expect(await screen.findByRole('alertdialog')).toHaveTextContent('Restore your Solmarin');
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(screen.queryByRole('button', { name: 'Continue' })).not.toBeInTheDocument();
  });

  it('treats an incompatible device, or many failed reconnects, as needing recovery', () => {
    const base: ConnectionStatusDto = {
      connection: 'connecting',
      desired: 'idle',
      reported: null,
      device: null,
      incompatibleReason: null,
      retryCount: 0,
      connectionGeneration: 0,
      capabilities: [],
      mascotInteraction: false,
      mascotAction: null,
      host: 'active',
    };
    expect(needsRecovery(null)).toBe(false);
    expect(needsRecovery(base)).toBe(false);
    expect(needsRecovery({ ...base, retryCount: 2 })).toBe(false);
    expect(needsRecovery({ ...base, retryCount: 3 })).toBe(true);
    expect(needsRecovery({ ...base, connection: 'incompatible' })).toBe(true);
    expect(uiConnection({ ...base, connection: 'connected' })).toBe('connected');
    expect(needsRecovery({ ...base, connection: 'connected', retryCount: 9 })).toBe(false);
  });

  it('ends on what to try with a connected device', async () => {
    scenario('connected');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await user.click(await screen.findByRole('button', { name: 'Continue' }));
    await next(user);
    await next(user);
    await heading(TRY);
    expect(screen.getByText('Step 4 of 4')).toBeInTheDocument();
    const tries = screen.getByRole('list', { name: TRY });
    expect(tries.querySelectorAll('li')).toHaveLength(3);
    expect(screen.queryByText(/Accessibility/)).not.toBeInTheDocument();
  });
});

describe('permissions', () => {
  it('on macOS asks once, waits for Accessibility, and continues by itself when it is granted', async () => {
    scenario('mac');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await screen.findByText('Step 1 of 5');
    await next(user, LEAVE);
    await heading('Let Solmarin press keys for you');
    expect(screen.getByText('Step 2 of 5')).toBeInTheDocument();
    expect(await screen.findByText('Accessibility access is not on yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Continue' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Allow' })).toBeInTheDocument();
    // Recorded as asked the moment it shows, so the desk never asks by itself again.
    await waitFor(async () => expect((await ipc.getOnboarding()).accessibilityAsked).toBe(true));

    mockGrantAccessibility();
    focus();
    expect(await screen.findByText('Accessibility access is on.')).toBeInTheDocument();
    await heading(USE);
  });

  it('is skipped entirely when Accessibility is already on', async () => {
    scenario('mac');
    mockGrantAccessibility();
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await heading(PLUG);
    await next(user, LEAVE);
    await heading(USE);
    expect(screen.getByText('Step 2 of 4')).toBeInTheDocument();
    expect((await ipc.getOnboarding()).accessibilityAsked).toBe(false);
  });

  it('can be left with Not now and is listed as still open at the end', async () => {
    scenario('mac');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await screen.findByText('Step 1 of 5');
    await next(user, LEAVE);
    await screen.findByText('Accessibility access is not on yet.');
    await next(user, 'Not now');
    await heading(USE);
    await next(user);
    await next(user);
    await heading('Almost done');
    expect(screen.getByTestId('onboarding-open-steps')).toHaveTextContent(/Allow Accessibility/);
  });
});

describe('finishing', () => {
  it('Finish applies the launch-at-login choice (on by default) and completes', async () => {
    scenario('connected');
    const onComplete = vi.fn(() => Promise.resolve());
    const user = userEvent.setup();
    render(<Harness onComplete={onComplete} />);
    await user.click(await screen.findByRole('button', { name: 'Continue' }));
    await next(user);
    await heading(YOURS);
    expect(await screen.findByRole('switch', { name: 'Start with Windows' })).toBeChecked();
    await next(user);
    await heading(TRY);
    expect(onComplete).not.toHaveBeenCalled();
    expect(mockGetStartupSettings().launchAtLogin).toBe(false);
    await next(user, 'Finish');
    await waitFor(() => expect(onComplete).toHaveBeenCalledTimes(1));
    expect(mockGetStartupSettings().launchAtLogin).toBe(true);
  });

  it('keeps launch at login off when the switch is turned off', async () => {
    scenario('disconnected');
    const onComplete = vi.fn(() => Promise.resolve());
    const user = userEvent.setup();
    render(<Harness onComplete={onComplete} />);
    await next(user, LEAVE);
    await next(user);
    await user.click(await screen.findByRole('switch', { name: 'Start with Windows' }));
    await next(user);
    await next(user, 'Finish');
    await waitFor(() => expect(onComplete).toHaveBeenCalledTimes(1));
    expect(mockGetStartupSettings().launchAtLogin).toBe(false);
  });

  it('saves the answer on Finish also when it changes nothing', async () => {
    scenario('disconnected');
    const save = vi.spyOn(ipc, 'setLaunchAtLogin');
    try {
      const user = userEvent.setup();
      render(<Harness onComplete={() => Promise.resolve()} />);
      await next(user, LEAVE);
      await next(user);
      // Already off: an old entry that could not be read counts as off too.
      expect(mockGetStartupSettings().launchAtLogin).toBe(false);
      await user.click(await screen.findByRole('switch', { name: 'Start with Windows' }));
      await next(user);
      await next(user, 'Finish');
      await waitFor(() => expect(save.mock.calls).toEqual([[false]]));
    } finally {
      save.mockRestore();
    }
  });

  it('lists a skipped step that is still open instead of claiming all is set', async () => {
    scenario('disconnected');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await toTheEnd(user);
    await heading('Almost done');
    expect(screen.getByTestId('onboarding-open-steps')).toHaveTextContent('Plug in your Solmarin');
    expect(screen.getByRole('button', { name: 'Finish' })).toBeEnabled();
  });

  it('stays on the last step with an error when setup cannot be saved', async () => {
    scenario('disconnected');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.reject(new Error('disk'))} />);
    await toTheEnd(user);
    await next(user, 'Finish');
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not finish setup');
    expect(screen.getByRole('button', { name: 'Finish' })).toBeEnabled();
  });

  it('saves the screen choice as soon as it is picked', async () => {
    scenario('disconnected');
    const user = userEvent.setup();
    render(<Harness onComplete={() => Promise.resolve()} />);
    await next(user, LEAVE);
    await next(user);
    const start = await screen.findByLabelText('When it starts, show');
    await user.selectOptions(start, 'clock');
    await waitFor(async () => expect((await ipc.getConfig()).display.defaultView).toBe('clock'));
    expect(start).toHaveValue('clock');
  });
});

describe('in the app', () => {
  const desk = () => screen.findByRole('navigation', { name: 'Main navigation' });

  it('reopens unfinished setup after a failed save, then completes on retry', async () => {
    scenario('disconnected');
    const save = vi.spyOn(ipc, 'completeOnboarding').mockImplementationOnce(async () => {
      throw new Error('simulated settings write failure');
    });
    try {
      const user = userEvent.setup();
      const first = render(<App />);
      await toTheEnd(user);
      await next(user, 'Finish');
      expect(await screen.findByRole('alert')).toHaveTextContent('Could not finish setup');
      expect((await ipc.getOnboarding()).completed).toBe(false);
      first.unmount();

      render(<App />);
      await toTheEnd(user);
      await next(user, 'Finish');
      await desk();
      expect((await ipc.getOnboarding()).completed).toBe(true);
      expect(save).toHaveBeenCalledTimes(2);
    } finally {
      save.mockRestore();
    }
  });

  it('reports a failed startup setting without pretending it was applied or blocking setup', async () => {
    scenario('disconnected');
    const startup = vi.spyOn(ipc, 'setLaunchAtLogin').mockImplementationOnce(async () => {
      throw new Error('simulated OS refusal');
    });
    try {
      const user = userEvent.setup();
      render(<App />);
      await toTheEnd(user);
      await next(user, 'Finish');
      await desk();
      expect(await screen.findByText(strings.onboarding.done.launchFailed)).toBeInTheDocument();
      expect(mockGetStartupSettings().launchAtLogin).toBe(false);
      expect(startup).toHaveBeenCalledWith(true);
    } finally {
      startup.mockRestore();
    }
  });

  it('shows once: Skip setup completes it and a relaunch goes straight to the desk', async () => {
    scenario('disconnected');
    const user = userEvent.setup();
    const first = render(<App />);
    await heading(PLUG);
    expect(screen.queryByRole('navigation', { name: 'Main navigation' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Skip setup' }));
    await desk();
    // Skipping applies nothing: launch at login was never touched.
    expect(mockGetStartupSettings().launchAtLogin).toBe(false);
    first.unmount();
    render(<App />);
    await desk();
    expect(screen.queryByText('Step 1 of 4')).not.toBeInTheDocument();
  });

  it('runs again from Settings', async () => {
    scenario('disconnected');
    mockResetOnboarding(true);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Settings' }));
    await user.click(await screen.findByRole('button', { name: 'Run setup again' }));
    await heading(PLUG);
  });
});

describe('accessibility', () => {
  it('has no axe violations on any step', async () => {
    scenario('mac');
    const user = userEvent.setup();
    const { container } = render(<Harness onComplete={() => Promise.resolve()} />);
    const clean = async (): Promise<void> => {
      const { violations } = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(violations).toEqual([]);
    };
    await screen.findByText('Step 1 of 5');
    await clean();
    await next(user, LEAVE);
    await screen.findByText('Accessibility access is not on yet.');
    await clean();
    await next(user, 'Not now');
    await heading(USE);
    await clean();
    await next(user);
    await heading(YOURS);
    await clean();
    await next(user);
    await heading('Almost done');
    await clean();
  });
});
