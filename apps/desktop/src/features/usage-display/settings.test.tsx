import { act, render, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { BOBBER_DISPLAYS, type BobberSettingsDto } from '@/lib/ipc/types';
import { DisplaysPanel } from './DisplaysPanel';
import { TouchPanel } from './TouchPanel';
import { useUsageDisplaySettings } from './settings';

const saved: BobberSettingsDto = {
  order: [...BOBBER_DISPLAYS],
  enabled: [true, true, true, true, true, true],
  usageFace: 'livingSeaB',
  clockFace: 'digital',
  hold: 'quiet',
  byItself: true,
  welcome: true,
  clockFormat: 'system',
  brightness: 2,
  volume: 40,
};

afterEach(() => vi.restoreAllMocks());

it.each(['Displays', 'Touch'] as const)('retries a failed settings read from %s', async (page) => {
  const read = vi
    .spyOn(ipc, 'getBobberSettings')
    .mockRejectedValueOnce(new Error('Settings are temporarily unavailable.'))
    .mockResolvedValueOnce(saved);
  function Panel() {
    const preferences = useUsageDisplaySettings(true);
    return page === 'Displays' ? (
      <DisplaysPanel preferences={preferences} connected={false} onClose={() => {}} />
    ) : (
      <TouchPanel preferences={preferences} onClose={() => {}} />
    );
  }
  const user = userEvent.setup();
  render(<Panel />);
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Settings are temporarily unavailable.',
  );
  await user.click(screen.getByRole('button', { name: 'Try again' }));
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  const control =
    page === 'Displays'
      ? screen.getByRole('switch', { name: 'AI usage' })
      : screen.getByRole('radio', { name: 'Quiet mode' });
  expect(control).toBeEnabled();
  expect(control).toBeChecked();
  expect(read).toHaveBeenCalledTimes(2);
});

it('reverts a rejected change and saves the next change against the saved settings', async () => {
  vi.spyOn(ipc, 'getBobberSettings').mockResolvedValue(saved);
  let reject!: (reason: string) => void;
  const write = vi
    .spyOn(ipc, 'setBobberSettings')
    .mockImplementationOnce(
      () =>
        new Promise((_, fail) => {
          reject = fail;
        }),
    )
    .mockImplementation(async (settings) => settings);
  const { result } = renderHook(() => useUsageDisplaySettings(true));
  await waitFor(() => expect(result.current.settings).toEqual(saved));
  act(() => {
    result.current.change((settings) => ({ ...settings, brightness: 3 }));
    result.current.change((settings) => ({ ...settings, welcome: false }));
  });
  expect(result.current.settings).toMatchObject({ brightness: 3, welcome: false });
  expect(write).toHaveBeenCalledTimes(1);
  await act(async () => reject('Settings could not be saved.'));
  expect(write).toHaveBeenLastCalledWith({ ...saved, welcome: false });
  expect(result.current.settings).toMatchObject({ brightness: 2, welcome: false });
  expect(result.current.error).toBe('Settings could not be saved.');
});
