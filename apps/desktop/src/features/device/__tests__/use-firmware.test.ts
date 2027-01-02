import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import type { FirmwareStatusDto } from '@/lib/ipc/types';
import { useFirmware } from '../use-firmware';

afterEach(() => vi.restoreAllMocks());

/** The status, answered by hand: one answer for every time it was asked. */
async function byHand() {
  const idle = await ipc.getFirmwareStatus();
  const asked: ((answer: FirmwareStatusDto) => void)[] = [];
  vi.spyOn(ipc, 'getFirmwareStatus').mockImplementation(
    () => new Promise((resolve) => void asked.push(resolve)),
  );
  const answer = (index: number, next: Partial<FirmwareStatusDto>) =>
    act(async () => asked[index]!({ ...idle, ...next }));
  return { answer };
}

describe('the firmware work of the window', () => {
  it('ignores a status that was asked for before the start it arrives after', async () => {
    const status = await byHand();
    vi.spyOn(ipc, 'restoreFirmware').mockImplementation(() => new Promise(() => {}));
    const { result } = renderHook(() => useFirmware(null));
    act(() => void result.current.start('restore'));

    // The run before this one ended badly; this one has not answered yet.
    await status.answer(0, { phase: 'failed', failure: 'timeout' });
    expect(result.current.outcome).toBeNull();
    expect(result.current.status).toBeNull();
  });

  it('remembers the product that a restore named, not the one on the window', async () => {
    const status = await byHand();
    const restore = vi.spyOn(ipc, 'restoreFirmware').mockRejectedValue(new Error('Not now.'));
    const bobber = { name: 'Bobber', model: 'SLM-BR', device: 'known' as const };
    const capstan = { name: 'Capstan', model: 'SLM-CP', device: 'known' as const };
    const { result, rerender } = renderHook((line) => useFirmware(null, false, line), {
      initialProps: bobber as typeof bobber | typeof capstan,
    });
    await status.answer(0, {
      restoreChoices: [
        {
          questionId: 7,
          id: 'capstan',
          board: 'c3',
          name: 'Solmarin Capstan',
          boardName: 'C3 SuperMini',
          model: 'SLM-CP',
          art: null,
          recognitionHint: null,
        },
      ],
    });
    await act(async () => void (await result.current.start('restore', 'capstan', 'c3', 7)));
    await waitFor(() => expect(result.current.outcome).toBe('failed'));
    expect(result.current.about).toEqual({ name: 'Capstan', model: 'SLM-CP' });
    expect(result.current.elsewhere).toBe(true);
    await act(async () => expect(await result.current.retry()).toBe(false));
    expect(restore).toHaveBeenCalledTimes(1);

    rerender(capstan);
    expect(result.current.elsewhere).toBe(false);
    await act(async () => void (await result.current.retry()));
    expect(restore).toHaveBeenCalledTimes(2);
    expect(result.current.about).toEqual({ name: 'Capstan', model: 'SLM-CP' });
  });

  it('counts a nameless device as another only after a known one', async () => {
    await byHand();
    vi.spyOn(ipc, 'flashFirmware').mockRejectedValue(new Error('Not now.'));
    const line = (device: 'unsure' | 'known' | 'different') => ({
      name: 'Capstan',
      model: 'SLM-CP',
      device,
    });
    const { result, rerender } = renderHook((now) => useFirmware(null, false, now), {
      initialProps: line('unsure'),
    });

    await act(async () => void (await result.current.start('update')));
    rerender(line('different'));
    expect(result.current.elsewhere).toBe(false);

    rerender(line('known'));
    await act(async () => void (await result.current.start('update')));
    // What was known at the start still counts after trying again with nothing connected.
    rerender(line('unsure'));
    await act(async () => void (await result.current.retry()));
    rerender(line('different'));
    expect(result.current.elsewhere).toBe(true);
  });

  it('says nothing of a success that is only read once another product is on', async () => {
    const idle = await ipc.getFirmwareStatus();
    let phase: FirmwareStatusDto['phase'] = 'idle';
    let finish = (): void => {};
    vi.spyOn(ipc, 'getFirmwareStatus').mockImplementation(async () => ({ ...idle, phase }));
    vi.spyOn(ipc, 'restoreFirmware').mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = () => {
            phase = 'succeeded';
            resolve();
          };
        }),
    );
    const capstan = { name: 'Capstan', model: 'SLM-CP', device: 'known' as const };
    const bobber = { name: 'Bobber', model: 'SLM-BR', device: 'known' as const };
    const { result, rerender } = renderHook((now) => useFirmware(null, false, now), {
      initialProps: capstan as typeof capstan | typeof bobber,
    });

    act(() => void result.current.start('restore'));
    rerender(bobber);
    await act(async () => finish());
    await waitFor(() => expect(result.current.status?.phase).toBe('succeeded'));
    expect(result.current.outcome).toBeNull();
  });

  it('takes the first known device for a success that had no certain product', async () => {
    const idle = await ipc.getFirmwareStatus();
    let phase: FirmwareStatusDto['phase'] = 'idle';
    vi.spyOn(ipc, 'getFirmwareStatus').mockImplementation(async () => ({ ...idle, phase }));
    vi.spyOn(ipc, 'restoreFirmware').mockImplementation(async () => {
      phase = 'succeeded';
    });
    const line = (name: string, model: string | null, device: 'unsure' | 'known') => ({
      name,
      model,
      device,
    });
    const nothing = line('Solmarin', null, 'unsure');
    const capstan = line('Capstan', 'SLM-CP', 'known');
    const bobber = line('Bobber', 'SLM-BR', 'known');
    const { result, rerender } = renderHook((now) => useFirmware(null, false, now), {
      initialProps: nothing,
    });

    await act(async () => void (await result.current.start('restore')));
    await waitFor(() => expect(result.current.outcome).toBe('succeeded'));
    expect(result.current.about).toBeNull();
    rerender(capstan);
    expect(result.current.about).toEqual({ name: 'Capstan', model: 'SLM-CP' });
    expect(result.current.outcome).toBe('succeeded');
    rerender(bobber);
    expect(result.current.outcome).toBeNull();
  });
});
