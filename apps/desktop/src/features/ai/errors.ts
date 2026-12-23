import { format, strings } from '@/lib/i18n/strings';
import { AI_NAME_MAX } from '@/lib/ipc/types';

const messages: Record<string, string> = strings.ai.errors;

/** The native side answers with a short code; anything else reads as a plain failure. */
export function errorText(error: unknown): string {
  const code = typeof error === 'string' ? error : error instanceof Error ? error.message : '';
  const known = Object.hasOwn(messages, code) ? messages[code] : undefined;
  return format(known ?? strings.ai.errors.failed, { max: AI_NAME_MAX });
}
