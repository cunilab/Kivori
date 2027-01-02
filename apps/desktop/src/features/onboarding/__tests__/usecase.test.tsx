import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Toaster } from '@solmarin/ui/components/sonner';
import { TooltipProvider } from '@solmarin/ui/components/tooltip';
import { useConfig, useConnectionStatus, useUpdateAvailable } from '@/hooks/use-solmarin';
import * as ipc from '@/lib/ipc';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { useProduct } from '../../desk/use-product';
import { listNames } from '../../desk/model';
import { FirmwareRunProvider } from '@/test/firmware-run';
import { Onboarding } from '../Onboarding';
import { USE_CASES } from '../steps/UseCase';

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
          desk={null}
          product={useProduct(connection)}
          updateAvailable={updateAvailable}
          onComplete={onComplete}
        />
      </FirmwareRunProvider>
      <Toaster />
    </TooltipProvider>
  );
}

const useCase = (key: (typeof USE_CASES)[number]['key']): (typeof USE_CASES)[number] =>
  USE_CASES.find((item) => item.key === key)!;

/** Connected setup, stopped on the use-case step . */
async function openUseCase(user: ReturnType<typeof userEvent.setup>): Promise<void> {
  history.replaceState({}, '', '/?mock=connected&onboarding');
  render(<Harness onComplete={() => Promise.resolve()} />);
  await user.click(await screen.findByRole('button', { name: 'Continue' }));
  expect(
    await screen.findByRole('heading', { level: 1, name: 'What will you use it for?' }),
  ).toBeInTheDocument();
  await waitFor(() => expect(screen.getByTestId('usecase-everyday')).toBeEnabled());
}

beforeEach(async () => {
  localStorage.clear();
  await ipc.resetConfig();
});
afterEach(() => {
  history.replaceState({}, '', '/');
  vi.restoreAllMocks();
});

describe('use-case step', () => {
  it('comes after plugging in and before the rest', async () => {
    const user = userEvent.setup();
    await openUseCase(user);
    expect(screen.getByText('Step 2 of 4')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Go on without it' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Continue' })).toBeEnabled();

    const config = await ipc.getConfig();
    for (const item of USE_CASES) {
      const card = screen.getByTestId(`usecase-${item.key}`);
      expect(card).toHaveTextContent(item.name);
      const listed = config.profiles
        .filter(({ id }) => (item.profiles as readonly string[]).includes(id))
        .map(({ name }) => name);
      expect(card).toHaveTextContent(listNames(listed, 5));
    }
    const names = config.profiles
      .filter((profile) => profile.inPinCycle)
      .map((profile) => profile.name)
      .join(', ');
    expect(
      screen.getByText(format(strings.onboarding.usecase.onDevice, { names })),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Make it yours' }),
    ).toBeInTheDocument();
    expect(screen.getByText('Step 3 of 4')).toBeInTheDocument();
  });

  it('turns on only the profiles in the card that are not on the device yet', async () => {
    const user = userEvent.setup();
    const coding = useCase('coding');
    const before = await ipc.getConfig();
    const already = coding.profiles.filter((id) =>
      before.profiles.some((profile) => profile.id === id && profile.inPinCycle),
    );
    const missing = coding.profiles.filter((id) => !already.includes(id));
    expect(already.length).toBeGreaterThan(0);
    expect(missing.length).toBeGreaterThan(0);

    await openUseCase(user);
    const pin = vi.spyOn(ipc, 'setProfilePinCycle');
    await user.click(screen.getByTestId('usecase-coding'));
    await waitFor(() => expect(pin).toHaveBeenCalledTimes(missing.length));
    expect(pin.mock.calls.map((call) => call[0])).toEqual([...missing]);
    expect(pin.mock.calls.every((call) => call[1] === true)).toBe(true);
    await waitFor(() =>
      expect(screen.getByTestId('usecase-coding')).toHaveAttribute('aria-checked', 'true'),
    );
  });

  it('shows a card pressed when every profile is on, and turns them off', async () => {
    const user = userEvent.setup();
    const everyday = useCase('everyday');
    const before = await ipc.getConfig();
    expect(
      everyday.profiles.every((id) =>
        before.profiles.some((profile) => profile.id === id && profile.inPinCycle),
      ),
    ).toBe(true);

    await openUseCase(user);
    const card = screen.getByTestId('usecase-everyday');
    expect(card).toHaveAttribute('aria-checked', 'true');
    const pin = vi.spyOn(ipc, 'setProfilePinCycle');
    await user.click(card);
    await waitFor(() => expect(pin).toHaveBeenCalledTimes(everyday.profiles.length));
    expect(pin.mock.calls).toEqual(everyday.profiles.map((id) => [id, false]));
    await waitFor(() => expect(card).toHaveAttribute('aria-checked', 'false'));
  });

  it('does nothing and explains the limit when the device cannot hold the card', async () => {
    const video = useCase('video');
    const videoIds = new Set<string>(video.profiles);
    let config = await ipc.getConfig();
    const adding = video.profiles.filter(
      (id) => !config.profiles.some((profile) => profile.id === id && profile.inPinCycle),
    ).length;
    for (const profile of config.profiles) {
      const pinned = config.profiles.filter((item) => item.inPinCycle).length;
      if (pinned + adding > PROFILE_LIMITS.pinned) break;
      if (profile.inPinCycle || videoIds.has(profile.id)) continue;
      config = await ipc.setProfilePinCycle(profile.id, true);
    }
    const pinned = config.profiles.filter((profile) => profile.inPinCycle).length;
    expect(pinned + adding).toBeGreaterThan(PROFILE_LIMITS.pinned);

    const user = userEvent.setup();
    await openUseCase(user);
    const pin = vi.spyOn(ipc, 'setProfilePinCycle');
    const card = screen.getByTestId('usecase-video');
    expect(card).toHaveAttribute('aria-checked', 'false');
    await user.click(card);
    expect(pin).not.toHaveBeenCalled();
    expect(card).toHaveAttribute('aria-checked', 'false');
    expect(
      await screen.findByText(
        format(strings.onboarding.usecase.limit, { max: PROFILE_LIMITS.pinned }),
      ),
    ).toBeInTheDocument();
  });
});

describe('asa personality', () => {
  it('saves how lively it is as soon as that is chosen', async () => {
    const user = userEvent.setup();
    await openUseCase(user);
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Make it yours' }),
    ).toBeInTheDocument();
    const choice = (name: string) => screen.getByRole('button', { name });
    expect(choice('Cozy')).toHaveAttribute('aria-pressed', 'true');

    const save = vi.spyOn(ipc, 'setAsaSettings');
    await user.click(choice('Playful'));
    await waitFor(() => expect(choice('Playful')).toHaveAttribute('aria-pressed', 'true'));
    expect(save).toHaveBeenCalledWith(true, 'high');
  });
});
