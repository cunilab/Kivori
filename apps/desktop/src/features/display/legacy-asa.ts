import { setAsaSettings } from '@/lib/ipc';
import type { ConfigDto, Intensity } from '@/lib/ipc/types';

// Before the config file existed Asa settings lived in the webview's localStorage.
const PERSONALITY_KEY = 'solmarin.mascot.personality';
const SELF_PLAY_KEY = 'solmarin.mascot.selfPlay';
const LEGACY_INTENSITY: Record<string, Intensity> = {
  calm: 'low',
  cozy: 'normal',
  playful: 'high',
};

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function remove(...keys: string[]): void {
  try {
    for (const key of keys) localStorage.removeItem(key);
  } catch {
    // Storage may be blocked; the settings then simply stay where they were.
  }
}

/**
 * Moves the old localStorage asa settings into the config once. They are copied only when the
 * config loaded cleanly (`notice === null`); the keys go away after a successful save, or at once
 * when the config was recovered or migrated (the old values must not override that outcome). A
 * failed save keeps the keys so the next launch tries again.
 */
export function migrateLegacyAsa(config: ConfigDto): void {
  const personality = read(PERSONALITY_KEY);
  const selfPlay = read(SELF_PLAY_KEY);
  if (personality === null && selfPlay === null) return;
  if (config.notice !== null) {
    remove(PERSONALITY_KEY, SELF_PLAY_KEY);
    return;
  }
  const reactions = selfPlay !== 'false';
  const intensity = (personality && LEGACY_INTENSITY[personality]) || 'normal';
  if (reactions === config.asa.reactions && intensity === config.asa.intensity) {
    remove(PERSONALITY_KEY, SELF_PLAY_KEY);
    return;
  }
  void setAsaSettings(reactions, intensity)
    .then(() => remove(PERSONALITY_KEY, SELF_PLAY_KEY))
    .catch(() => {});
}
