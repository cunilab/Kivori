import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DeskStatusDto } from '@/lib/ipc/types';

const bridge = vi.hoisted(() => ({ turn: vi.fn() }));
vi.mock('@/lib/ipc', () => ({ turnVolume: bridge.turn }));
import { useVolume } from '../use-volume';

const system = { kind: 'systemVolume' } as const;
const at = (volumePercent: number | null) => ({ volumePercent }) as DeskStatusDto;
const done = { result: 'stateConfirmed', permissionRequired: false };

beforeEach(() => {
  bridge.turn.mockReset().mockResolvedValue(done);
});

describe('turning the volume on screen', () => {
  it('moves at once and settles on what the computer reports', async () => {
    const { result, rerender } = renderHook(({ desk }) => useVolume(desk), {
      initialProps: { desk: at(40) },
    });
    let turned: ReturnType<typeof result.current.turn> = null;
    act(() => {
      turned = result.current.turn(system, 3);
    });
    expect(turned).toEqual({ percent: 46, end: false });
    expect(result.current.percent).toBe(46);
    rerender({ desk: at(45) });
    await waitFor(() => expect(result.current.percent).toBe(45), { timeout: 2000 });
  });

  it('adds up a fast spin and never sends two calls at once', async () => {
    let finish!: (value: typeof done) => void;
    bridge.turn.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
    const { result } = renderHook(() => useVolume(at(10)));
    act(() => {
      result.current.turn(system, 1);
      for (let i = 0; i < 30; i += 1) result.current.turn(system, 1);
    });
    expect(bridge.turn).toHaveBeenCalledTimes(1);
    await act(async () => finish(done));
    await waitFor(() => expect(bridge.turn).toHaveBeenCalledTimes(3));
    // The native side takes 25 at most; nothing is lost.
    expect(bridge.turn.mock.calls.map(([, detents]) => detents)).toEqual([1, 25, 5]);
  });

  it('says when the end of the range stopped it', () => {
    const { result } = renderHook(() => useVolume(at(100)));
    act(() => {
      expect(result.current.turn(system, 2)).toEqual({ percent: 100, end: true });
    });
  });

  it('shows no number for another app’s volume, or when it is not known', () => {
    const { result } = renderHook(() => useVolume(at(null)));
    act(() => {
      expect(result.current.turn({ kind: 'appVolume', app: 'spotify.exe' }, 1)).toBeNull();
      expect(result.current.turn(system, 1)).toBeNull();
    });
    expect(result.current.percent).toBeNull();
  });

  it('reports a refusal and goes back to the computer’s number', async () => {
    bridge.turn.mockImplementation(async () => {
      throw new Error('no device');
    });
    const { result } = renderHook(() => useVolume(at(40)));
    await act(async () => {
      result.current.turn(system, 1);
    });
    await waitFor(() => expect(result.current.failed).toBe(true));
    await waitFor(() => expect(result.current.percent).toBe(40), { timeout: 2000 });
  });
});
