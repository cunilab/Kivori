import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { BUOY_DISPLAYS, type BuoySettingsDto } from '@/lib/ipc/types';
import { useUsageDisplaySettings } from './settings';

const saved: BuoySettingsDto = {
  order: [...BUOY_DISPLAYS],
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

it('reverts a rejected change and saves the next change against the saved settings', async () => {
  vi.spyOn(ipc, 'getBuoySettings').mockResolvedValue(saved);
  let reject!: (reason: string) => void;
  const write = vi
    .spyOn(ipc, 'setBuoySettings')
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
