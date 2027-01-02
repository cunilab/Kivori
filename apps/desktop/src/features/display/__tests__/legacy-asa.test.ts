import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConfigDto } from '../../../lib/ipc/types';

const h = vi.hoisted(() => ({
  setAsa: vi.fn<(...args: unknown[]) => Promise<void>>(() => Promise.resolve()),
}));
vi.mock('../../../lib/ipc', () => ({ setAsaSettings: h.setAsa }));

import { migrateLegacyAsa } from '../legacy-asa';

const config: ConfigDto = {
  version: 1,
  revision: 0,
  notice: null,
  profiles: [],
  macros: [],
  display: { defaultView: 'asa', secondaryView: 'system', brightness: 5 },
  asa: { reactions: true, intensity: 'normal' },
};
const KEYS = ['solmarin.mascot.personality', 'solmarin.mascot.selfPlay'];
const left = (): (string | null)[] => KEYS.map((key) => localStorage.getItem(key));

beforeEach(() => {
  h.setAsa.mockClear().mockResolvedValue(undefined);
  localStorage.clear();
});

describe('migrateLegacyAsa', () => {
  it('does nothing without legacy keys', () => {
    migrateLegacyAsa(config);
    expect(h.setAsa).not.toHaveBeenCalled();
  });

  it('saves the old settings once and removes the keys', async () => {
    localStorage.setItem(KEYS[0]!, 'playful');
    localStorage.setItem(KEYS[1]!, 'false');
    migrateLegacyAsa(config);
    expect(h.setAsa).toHaveBeenCalledWith(false, 'high');
    await vi.waitFor(() => expect(left()).toEqual([null, null]));
    migrateLegacyAsa(config);
    expect(h.setAsa).toHaveBeenCalledTimes(1);
  });

  it('maps calm and cozy and defaults self-play to on', () => {
    localStorage.setItem(KEYS[0]!, 'calm');
    migrateLegacyAsa(config);
    expect(h.setAsa).toHaveBeenCalledWith(true, 'low');
  });

  it('keeps the keys when the save fails, so the next launch retries', async () => {
    h.setAsa.mockRejectedValueOnce(new Error('disk full'));
    localStorage.setItem(KEYS[0]!, 'calm');
    migrateLegacyAsa(config);
    await vi.waitFor(() => expect(h.setAsa).toHaveBeenCalled());
    await Promise.resolve();
    expect(left()).toEqual(['calm', null]);
  });

  it('drops the keys without saving when they already match', () => {
    localStorage.setItem(KEYS[0]!, 'cozy');
    migrateLegacyAsa(config);
    expect(h.setAsa).not.toHaveBeenCalled();
    expect(left()).toEqual([null, null]);
  });

  it('never overrides recovered, migrated or unpreserved settings', () => {
    for (const notice of [
      'recoveredCorrupt',
      'recoveredNewerVersion',
      'migrated',
      'backupFailed',
    ] as const) {
      localStorage.setItem(KEYS[0]!, 'playful');
      migrateLegacyAsa({ ...config, notice });
      expect(left()).toEqual([null, null]);
    }
    expect(h.setAsa).not.toHaveBeenCalled();
  });
});
