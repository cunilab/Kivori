import { render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { mockGetBuoySettings } from '@/lib/ipc/mock';
import { TouchPage } from './TouchPage';

it('explains unavailable hold choices and leaves Quiet mode available', async () => {
  const lock = vi.spyOn(ipc, 'getComputerLockSupport').mockResolvedValue('unsupported');
  const catalog = vi.spyOn(ipc, 'listActionCatalog').mockResolvedValue([
    {
      id: 'micMute',
      slot: 'discrete',
      scope: 'system',
      verification: 'confirmed',
      params: 'none',
      availability: 'unavailable',
      reason: 'No microphone found.',
      runsWhenProtected: true,
    },
  ]);
  try {
    render(
      <TouchPage
        preferences={{
          settings: mockGetBuoySettings(),
          error: null,
          change: vi.fn(),
          retrying: false,
          retryLoad: vi.fn(),
        }}
      />,
    );
    expect(await screen.findByText('No microphone found.')).toBeVisible();
    expect(screen.getByText('Lock is not available on this computer.')).toBeVisible();
    expect(screen.getByRole('radio', { name: 'Quiet mode' })).toBeEnabled();
    expect(screen.getByRole('radio', { name: 'Lock computer' })).toBeDisabled();
  } finally {
    lock.mockRestore();
    catalog.mockRestore();
  }
});
