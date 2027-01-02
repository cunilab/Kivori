import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { getAiSnapshot, getConfig, onAiSnapshot, onConfigChanged } from '../lib/ipc';
import type { AiSnapshotDto, ConfigDto } from '../lib/ipc/types';
import { useAiSnapshot, useConfig } from './use-solmarin';

vi.mock('../lib/ipc', async (original) => ({
  ...(await original<typeof import('../lib/ipc')>()),
  getAiSnapshot: vi.fn(),
  getConfig: vi.fn(),
  onAiSnapshot: vi.fn(),
  onConfigChanged: vi.fn(),
}));

const snapshot = (id: string): AiSnapshotDto => ({
  accounts: [],
  sessions: [{ id, accountId: 'a', state: 'working', since: 0, startedAt: null }],
  search: { state: 'done', unchecked: [], costly: [], full: false },
});
const config = (revision: number): ConfigDto => ({ revision }) as ConfigDto;

/** A native value with a listener that takes a while to be in place. */
function native<T>(first: T) {
  let value = first;
  let handler: ((next: T) => void) | null = null;
  let listening: () => void = () => {};
  return {
    read: () => Promise.resolve(value),
    subscribe: (next: (value: T) => void) =>
      new Promise<() => void>((resolve) => {
        listening = () => {
          handler = next;
          resolve(() => {});
        };
      }),
    listening: () => act(async () => listening()),
    change: (next: T) => {
      value = next;
      act(() => handler?.(next));
    },
  };
}

beforeEach(() => vi.resetAllMocks());

describe('a native value', () => {
  it('keeps a change that happens while the listener is being put in place', async () => {
    const ai = native(snapshot('before'));
    vi.mocked(getAiSnapshot).mockImplementation(ai.read);
    vi.mocked(onAiSnapshot).mockImplementation(ai.subscribe);
    const settings = native(config(1));
    vi.mocked(getConfig).mockImplementation(settings.read);
    vi.mocked(onConfigChanged).mockImplementation(settings.subscribe);
    const { result } = renderHook(() => ({ ai: useAiSnapshot(), settings: useConfig() }));

    // Nobody hears these.
    ai.change(snapshot('after'));
    settings.change(config(2));
    await ai.listening();
    await settings.listening();

    expect(result.current.ai).toEqual(snapshot('after'));
    expect(result.current.settings).toEqual(config(2));
  });

  it('is not put back by a first snapshot that arrives after a change', async () => {
    let answer: (first: AiSnapshotDto) => void = () => {};
    const ai = native(snapshot('unused'));
    vi.mocked(getAiSnapshot).mockReturnValue(new Promise((resolve) => (answer = resolve)));
    vi.mocked(onAiSnapshot).mockImplementation(ai.subscribe);
    const { result } = renderHook(() => useAiSnapshot());
    await ai.listening();

    ai.change(snapshot('new'));
    await act(async () => answer(snapshot('old')));

    expect(result.current).toEqual(snapshot('new'));
  });
});
