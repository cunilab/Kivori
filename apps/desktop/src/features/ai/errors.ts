import { format, strings } from '@/lib/i18n/strings';
import { AI_NAME_MAX } from '@/lib/ipc/types';

const messages: Record<string, string> = strings.ai.errors;

const answer = (error: unknown): string =>
  typeof error === 'string' ? error : error instanceof Error ? error.message : '';

/** The settings file could not be put back, so the person has something to do. */
export function needsRecovery(error: unknown): boolean {
  return answer(error).startsWith('settingsNotRestored:');
}

/** The native side answers with a short code; anything else reads as a plain failure. */
export function errorText(error: unknown): string {
  // Only `settingsNotRestored` has more after its code: the path of the copy, and on the next line
  // the settings file.
  const text = answer(error);
  const at = text.indexOf(':');
  const code = at < 0 ? text : text.slice(0, at);
  const known = Object.hasOwn(messages, code) ? messages[code] : undefined;
  return format(known ?? strings.ai.errors.failed, {
    max: AI_NAME_MAX,
    backup: at < 0 ? '' : text.slice(at + 1).split('\n')[0],
  });
}

/** The settings file that could not be put back: the real one, behind any link. */
export function lostFile(error: unknown): string {
  return answer(error).split('\n')[1] ?? '';
}
