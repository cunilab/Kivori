import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { ANSWER_MS, PAUSES_MS, useDeviceCatalog } from '../use-device-catalog';

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

it('waits longer after every failure, and speaks up after the third', async () => {
  const ask = vi.spyOn(ipc, 'getDeviceCatalog').mockRejectedValue(new Error('no'));
  const { result } = renderHook(() => useDeviceCatalog(null));
  await pass(0);
  for (const [index, pause] of [...PAUSES_MS, PAUSES_MS.at(-1)!].entries()) {
    expect(ask).toHaveBeenCalledTimes(index + 1);
    expect(result.current.failed).toBe(index >= 2);
    await pass(pause - 1);
    expect(ask).toHaveBeenCalledTimes(index + 1);
    await pass(1);
  }
});

it('takes an answer that comes after it asked again', async () => {
  const late = { remembered: null, announced: [] };
  let answer!: (list: typeof late) => void;
  vi.spyOn(ipc, 'getDeviceCatalog')
    .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)))
    .mockImplementation(() => new Promise(() => {}));
  const { result } = renderHook(() => useDeviceCatalog(null));
  await pass(ANSWER_MS + PAUSES_MS[0]);
  expect(ipc.getDeviceCatalog).toHaveBeenCalledTimes(2);
  await act(async () => answer(late));
  expect(result.current.list).toBe(late);
});

it('settles "Try again" however it goes', async () => {
  const ask = vi.spyOn(ipc, 'getDeviceCatalog').mockImplementation(() => new Promise(() => {}));
  const { result } = renderHook(() => useDeviceCatalog(null));
  const settled = vi.fn();
  act(() => void result.current.retry().then(settled));
  await pass(ANSWER_MS);
  expect(settled).toHaveBeenCalledTimes(1);
  ask.mockResolvedValue({ remembered: null, announced: [] });
  act(() => void result.current.retry().then(settled));
  await pass(0);
  expect(settled).toHaveBeenCalledTimes(2);
  expect(result.current.failed).toBe(false);
});
