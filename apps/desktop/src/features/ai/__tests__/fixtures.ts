import type {
  AiAccountDto,
  AiSessionDto,
  AiSessionState,
  AiWindowDto,
  AiWindowKind,
} from '../../../lib/ipc/types';

export const NOW = new Date(2026, 11, 23, 12, 0, 0).getTime();
export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;

export function window_(
  kind: AiWindowKind,
  usedPercent: number,
  resetsAt: number | null = NOW + 2 * HOUR,
  windowMinutes: number | null = kind === 'fiveHour' ? 300 : 10_080,
): AiWindowDto {
  return { kind, label: kind === 'scoped' ? 'Opus' : null, usedPercent, resetsAt, windowMinutes };
}

export function account(
  id: string,
  windows: AiWindowDto[],
  change: Partial<AiAccountDto> = {},
): AiAccountDto {
  return {
    id,
    provider: 'claude',
    name: id,
    folder: null,
    usageEnabled: true,
    alertsEnabled: false,
    usage: { windows, readAt: NOW, problem: null, stale: false, reading: false },
    hooks: 'notInstalled',
    hookTrust: null,
    alertsNeedVersion: null,
    hookFile: 'settings.json',
    questionUpdate: false,
    questionVersionUnknown: false,
    lastEventAt: null,
    asksAlerts: false,
    ...change,
  };
}

export function session(
  id: string,
  accountId: string,
  state: AiSessionState,
  since = NOW - MINUTE,
  startedAt: number | null = NOW - 13 * MINUTE,
): AiSessionDto {
  return { id, accountId, state, since, startedAt };
}
