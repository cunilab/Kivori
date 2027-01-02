import { act, renderHook } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { connectionFixture } from '@/test/connection';
import { useUsageScreen } from './use-usage-screen';

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const connection = connectionFixture(['usageScreenV1']);

it('keeps requesting animated frames while visible and stops while hidden', async () => {
  vi.useFakeTimers();
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const read = vi.spyOn(ipc, 'getUsageScreen').mockResolvedValue({
    taps: 1,
    face: 0,
    layer: 0,
    animated: true,
    revision: 2,
    pixels: new Uint8ClampedArray(4),
  });
  const view = renderHook(() => useUsageScreen(connection, true));
  await act(() => vi.advanceTimersByTimeAsync(110));
  expect(read).toHaveBeenCalledTimes(4);
  expect(read).toHaveBeenLastCalledWith(connection.connectionGeneration, true, 2);
  hidden.mockReturnValue(true);
  act(() => document.dispatchEvent(new Event('visibilitychange')));
  await act(() => vi.advanceTimersByTimeAsync(150));
  expect(read).toHaveBeenCalledTimes(4);
  hidden.mockReturnValue(false);
  act(() => document.dispatchEvent(new Event('visibilitychange')));
  expect(read).toHaveBeenCalledTimes(5);
  view.unmount();
});

it('shows a still picture with reduced motion and replaces it only when the screen changes', async () => {
  vi.useFakeTimers();
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  const first = new Uint8ClampedArray([1, 1, 1, 1]);
  const second = new Uint8ClampedArray([2, 2, 2, 2]);
  const header = { taps: 1, face: 0, layer: 0, animated: false };
  const read = vi
    .spyOn(ipc, 'getUsageScreen')
    .mockResolvedValueOnce({ ...header, revision: 5, pixels: first })
    .mockResolvedValueOnce({ ...header, revision: 5, pixels: null })
    .mockResolvedValueOnce({ ...header, revision: 9, pixels: second })
    .mockResolvedValue({ ...header, revision: 9, pixels: null });
  const view = renderHook(() => useUsageScreen(connection, true));
  await act(() => vi.advanceTimersByTimeAsync(1));
  expect(view.result.current?.picture?.read()).toBe(first);
  await act(() => vi.advanceTimersByTimeAsync(65));
  expect(view.result.current?.picture?.read()).toBe(first);
  await act(() => vi.advanceTimersByTimeAsync(65));
  expect(view.result.current?.picture?.read()).toBe(second);
  await act(() => vi.advanceTimersByTimeAsync(65));
  expect(view.result.current?.picture?.read()).toBe(second);
  expect(read.mock.calls.map((call) => call.slice(1))).toEqual([
    [true, undefined, true],
    [true, 5, true],
    [true, 5, true],
    [true, 9, true],
  ]);
  view.unmount();
});

it('drops the picture when the screen changed and no new one came', async () => {
  vi.useFakeTimers();
  const header = { taps: 1, face: 0, layer: 0, animated: false };
  const pixels = new Uint8ClampedArray(4);
  const read = vi
    .spyOn(ipc, 'getUsageScreen')
    .mockResolvedValueOnce({ ...header, revision: 5, pixels })
    // The window was minimized: the screen changed, and no pixels came with it.
    .mockResolvedValueOnce({ ...header, revision: 6, pixels: null })
    .mockResolvedValue({ ...header, revision: 6, pixels });
  const view = renderHook(() => useUsageScreen(connection, true));
  await act(() => vi.advanceTimersByTimeAsync(66));
  expect(view.result.current?.picture).toBeNull();
  await act(() => vi.advanceTimersByTimeAsync(65));
  expect(read).toHaveBeenLastCalledWith(connection.connectionGeneration, true);
  expect(view.result.current?.picture?.read()).toBe(pixels);
  view.unmount();
});

it('tells what paints the picture about every new one', async () => {
  vi.useFakeTimers();
  let revision = 0;
  vi.spyOn(ipc, 'getUsageScreen').mockImplementation(async () => ({
    taps: 1,
    face: 0,
    layer: 0,
    animated: true,
    revision: (revision += 1),
    pixels: new Uint8ClampedArray([revision, 0, 0, 255]),
  }));
  const view = renderHook(() => useUsageScreen(connection, true));
  await act(() => vi.advanceTimersByTimeAsync(1));
  const picture = view.result.current!.picture!;
  const painted: number[] = [];
  const stop = picture.subscribe(() => painted.push(picture.read()![0]!));
  await act(() => vi.advanceTimersByTimeAsync(70));
  expect(painted).toEqual([2, 3]);
  // The picture is the same thing to paint from: only its pixels moved on.
  expect(view.result.current!.picture).toBe(picture);
  stop();
  await act(() => vi.advanceTimersByTimeAsync(70));
  expect(painted).toEqual([2, 3]);
  view.unmount();
});
