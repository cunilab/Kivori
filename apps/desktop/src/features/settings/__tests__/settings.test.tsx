import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TooltipProvider } from '@solmarin/ui/components/tooltip';
import { connectionFixture } from '@/test/connection';
import type { AppInfoDto } from '@/lib/ipc/types';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return { ...real, resetConfig: vi.fn(real.resetConfig) };
});
import * as ipc from '@/lib/ipc';
import { setBobberPage } from '../../ai/bobber-page';
import { SettingsPage } from '../SettingsPage';

const appInfo: AppInfoDto = {
  appVersion: '1.2.3',
  supportedMajors: [0],
  protocolVersion: { major: 0, minor: 1 },
  deviceStudioEnabled: false,
};
const view = (onRunSetupAgain = vi.fn(), onOpenBobber = vi.fn()) => (
  <TooltipProvider>
    <SettingsPage
      connection={connectionFixture()}
      appInfo={appInfo}
      onOpenBobber={onOpenBobber}
      onRunSetupAgain={onRunSetupAgain}
    />
  </TooltipProvider>
);

beforeEach(() => {
  localStorage.clear();
  document.documentElement.classList.remove('dark');
  vi.clearAllMocks();
});

describe('SettingsPage', () => {
  it('has everything on one page, without the developer tools', async () => {
    render(view());
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
      'Solmarin on this computer',
      'Updates',
      'Bobber',
      'Help',
    ]);
    expect(await screen.findByRole('switch', { name: 'Start with Windows' })).toBeInTheDocument();
    expect(await screen.findByTestId('app-version')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Developer tools' })).not.toBeChecked();
    expect(screen.queryByRole('button', { name: 'Activity' })).not.toBeInTheDocument();
  });

  it('switches between light, dark and the system’s look', async () => {
    const user = userEvent.setup();
    render(view());
    const choice = (name: string) => screen.getByRole('button', { name });
    expect(choice('Match system')).toHaveAttribute('aria-pressed', 'true');
    await user.click(choice('Dark'));
    expect(document.documentElement).toHaveClass('dark');
    expect(localStorage.getItem('solmarin.theme')).toBe('dark');
    await user.click(choice('Light'));
    expect(document.documentElement).not.toHaveClass('dark');
    await user.click(choice('Match system'));
    expect(localStorage.getItem('solmarin.theme')).toBeNull();
  });

  it('opens the Bobber page, and offers to hide it only while it is shown', async () => {
    const user = userEvent.setup();
    const open = vi.fn(() => setBobberPage(true));
    render(view(undefined, open));
    expect(screen.queryByRole('button', { name: 'Hide the Bobber page' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Open Bobber' }));
    expect(open).toHaveBeenCalledOnce();
    await user.click(screen.getByRole('button', { name: 'Hide the Bobber page' }));
    expect(localStorage.getItem('solmarin.bobberPage')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Hide the Bobber page' })).not.toBeInTheDocument();
  });

  it('runs setup again', async () => {
    const again = vi.fn();
    render(view(again));
    await userEvent.click(screen.getByRole('button', { name: 'Run setup again' }));
    expect(again).toHaveBeenCalledTimes(1);
  });

  it('asks before it resets everything', async () => {
    const user = userEvent.setup();
    render(view());
    await user.click(screen.getByRole('button', { name: 'Reset everything' }));
    expect(screen.getByRole('group', { name: 'Reset everything?' })).toBeInTheDocument();
    // The safe answer has the focus.
    expect(screen.getByRole('button', { name: 'Keep them' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'Keep them' }));
    expect(ipc.resetConfig).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Reset everything' }));
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(ipc.resetConfig).toHaveBeenCalledTimes(1);
    expect(await screen.findByText('Everything is back to how it started.')).toBeInTheDocument();
  });

  it('says so when the reset did not work', async () => {
    const user = userEvent.setup();
    vi.mocked(ipc.resetConfig).mockImplementationOnce(async () => {
      throw new Error('disk full');
    });
    render(view());
    await user.click(screen.getByRole('button', { name: 'Reset everything' }));
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('disk full'));
  });

  it('has no axe violations', async () => {
    const { container } = render(view());
    await screen.findByRole('switch', { name: 'Start with Windows' });
    const results = await axe.run(container, { rules: { 'color-contrast': { enabled: false } } });
    expect(results.violations).toEqual([]);
  });
});
