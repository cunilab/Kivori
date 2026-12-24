// AI accounts for the browser preview — DEV builds only, reached through `./mock`.
// `?ai=sample` starts with accounts at 56, 20, 5 and 0 percent left, `?ai=ended` with the same
// accounts where some windows have already ended; without either there are none.

import type {
  AiAccountChange,
  AiAccountDto,
  AiHookPreviewDto,
  AiNewAccount,
  AiProvider,
  AiSnapshotDto,
  AiUsageDto,
} from './types';
import { AI_NAME_MAX } from './types';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

const HOOK_FILES: Record<AiProvider, [string, string]> = {
  claude: ['.claude', 'settings.json'],
  codex: ['.codex', 'hooks.json'],
};

function hookFile(provider: AiProvider, folder: string | null): string {
  const [home, file] = HOOK_FILES[provider];
  return `${folder ?? `C:\\Users\\you\\${home}`}\\${file}`;
}

function usage(now: number, fiveHour: number, weekly: number): AiUsageDto {
  return {
    windows: [
      {
        kind: 'fiveHour',
        label: null,
        usedPercent: fiveHour,
        resetsAt: now + 2 * HOUR,
        windowMinutes: 300,
      },
      {
        kind: 'weekly',
        label: null,
        usedPercent: weekly,
        resetsAt: now + 3 * 24 * HOUR,
        windowMinutes: 10_080,
      },
    ],
    readAt: now,
    problem: null,
    stale: false,
    reading: false,
  };
}

const UNREAD: AiUsageDto = {
  windows: [],
  readAt: null,
  problem: null,
  stale: false,
  reading: false,
};

function account(
  id: string,
  provider: AiProvider,
  name: string,
  folder: string | null,
  read: AiUsageDto,
): AiAccountDto {
  return {
    id,
    provider,
    name,
    folder,
    usageEnabled: true,
    alertsEnabled: false,
    usage: read,
    hooks: 'notInstalled',
    alertsNeedVersion: null,
    hookFile: hookFile(provider, folder),
    lastEventAt: null,
  };
}

function sample(now: number): AiSnapshotDto {
  const alerts = (value: AiAccountDto): AiAccountDto => ({
    ...value,
    alertsEnabled: true,
    hooks: 'installed',
    lastEventAt: now - 2 * MINUTE,
  });
  return {
    accounts: [
      alerts(account('a1', 'claude', 'Work', null, usage(now, 29, 44))),
      alerts(account('a2', 'claude', 'Home', 'C:\\ai\\claude-home', usage(now, 35, 80))),
      alerts(account('a3', 'codex', 'Personal', null, usage(now, 10, 95))),
      account('a4', 'codex', 'Side', 'C:\\ai\\codex-side', usage(now, 40, 100)),
    ],
    sessions: [
      {
        id: 's1',
        accountId: 'a1',
        state: 'needsYou',
        since: now - 3 * MINUTE,
        startedAt: now - 9 * MINUTE,
      },
      {
        id: 's2',
        accountId: 'a3',
        state: 'working',
        since: now - 8 * MINUTE,
        startedAt: now - 8 * MINUTE,
      },
      {
        id: 's3',
        accountId: 'a2',
        state: 'finished',
        since: now - MINUTE,
        startedAt: now - 13 * MINUTE,
      },
      {
        id: 's4',
        accountId: 'a4',
        state: 'failed',
        since: now - MINUTE,
        startedAt: now - 2 * MINUTE,
      },
    ],
  };
}

/** The sample, with windows a tool still reports after they ended: one on `a1`, all of `a3`'s. */
function endedSample(now: number): AiSnapshotDto {
  const snapshot = sample(now);
  return {
    ...snapshot,
    accounts: snapshot.accounts.map((value) => ({
      ...value,
      usage: {
        ...value.usage,
        windows: value.usage.windows.map((window) =>
          value.id === 'a3' || (value.id === 'a1' && window.kind === 'fiveHour')
            ? { ...window, resetsAt: now - 4 * HOUR }
            : window,
        ),
      },
    })),
  };
}

let state: AiSnapshotDto | null = null;
let nextId = 1;
const listeners = new Set<(snapshot: AiSnapshotDto) => void>();

function current(): AiSnapshotDto {
  if (!state) {
    const wanted =
      typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('ai');
    state =
      wanted === 'sample'
        ? sample(Date.now())
        : wanted === 'ended'
          ? endedSample(Date.now())
          : { accounts: [], sessions: [] };
  }
  return state;
}

function publish(next: AiSnapshotDto): AiSnapshotDto {
  state = next;
  for (const listener of listeners) listener(next);
  return next;
}

function find(id: string): AiAccountDto {
  const found = current().accounts.find((value) => value.id === id);
  if (!found) throw new Error('unknownAccount');
  return found;
}

function replace(id: string, change: (value: AiAccountDto) => AiAccountDto): AiSnapshotDto {
  find(id);
  const snapshot = current();
  return publish({
    ...snapshot,
    accounts: snapshot.accounts.map((value) => (value.id === id ? change(value) : value)),
  });
}

function checkName(name: string): string {
  const trimmed = name.trim();
  if (!trimmed || [...trimmed].length > AI_NAME_MAX) throw new Error('invalidName');
  return trimmed;
}

/** For tests: start again from the URL. */
export function mockResetAi(): void {
  state = null;
  nextId = 1;
  listeners.clear();
}

export function mockAiSnapshot(): AiSnapshotDto {
  return current();
}

export function mockOnAiSnapshot(handler: (snapshot: AiSnapshotDto) => void): () => void {
  listeners.add(handler);
  return () => {
    listeners.delete(handler);
  };
}

export function mockAddAiAccount(input: AiNewAccount): AiSnapshotDto {
  const name = checkName(input.name);
  const folder = input.folder?.trim() || null;
  const snapshot = current();
  if (
    snapshot.accounts.some((value) => value.provider === input.provider && value.folder === folder)
  ) {
    throw new Error('folderUsed');
  }
  const added = account(`m${nextId++}`, input.provider, name, folder, UNREAD);
  return publish({ ...snapshot, accounts: [...snapshot.accounts, added] });
}

export function mockUpdateAiAccount(change: AiAccountChange): AiSnapshotDto {
  const name = checkName(change.name);
  return replace(change.id, (value) => ({
    ...value,
    name,
    usageEnabled: change.usageEnabled,
    alertsEnabled: change.alertsEnabled,
  }));
}

export function mockRemoveAiAccount(id: string, keepLines: boolean): AiSnapshotDto {
  const { alertsEnabled, hooks } = find(id);
  if (alertsEnabled && hooks === 'unreadable' && !keepLines) throw new Error('settingsUnreadable');
  const snapshot = current();
  return publish({
    accounts: snapshot.accounts.filter((value) => value.id !== id),
    sessions: snapshot.sessions.filter((value) => value.accountId !== id),
  });
}

export function mockRefreshAiUsage(id: string): AiSnapshotDto {
  return replace(id, (value) => ({
    ...value,
    usage: value.usage.windows.length
      ? { ...value.usage, readAt: Date.now(), problem: null, stale: false }
      : usage(Date.now(), 12, 38),
  }));
}

export function mockPreviewAiHooks(id: string): AiHookPreviewDto {
  const value = find(id);
  const script = `if (Test-Path -LiteralPath 'C:\\Program Files\\Kivori\\kivori-desktop.exe' -PathType Leaf) { & 'C:\\Program Files\\Kivori\\kivori-desktop.exe' kivori-agent-hook ${value.provider} ${value.id} | Out-Null }; exit 0`;
  const handler =
    value.provider === 'claude'
      ? {
          type: 'command',
          command: 'powershell.exe',
          args: ['-NoProfile', '-NonInteractive', '-Command', script],
          async: true,
          timeout: 10,
        }
      : { type: 'command', command: script, async: true, timeout: 10 };
  return {
    accountId: id,
    file: value.hookFile,
    backup: `${value.hookFile}.kivori-backup`,
    lines: JSON.stringify({ hooks: { Stop: [{ hooks: [handler] }] } }, null, 2),
    fingerprint: 'mock',
  };
}

export function mockInstallAiHooks(id: string, fingerprint: string): AiSnapshotDto {
  if (fingerprint !== 'mock') throw new Error('settingsChanged');
  return replace(id, (value) => ({ ...value, hooks: 'installed', alertsEnabled: true }));
}

export function mockRemoveAiHooks(id: string): AiSnapshotDto {
  return replace(id, (value) => ({ ...value, hooks: 'notInstalled', alertsEnabled: false }));
}
