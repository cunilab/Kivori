// AI accounts for the browser preview — DEV builds only, reached through `./mock`.
// `?ai=sample` starts with accounts at 56, 20, 5 and 0 percent left, `?ai=ended` with the same
// accounts where some windows have already ended. `?ai=found` makes the first search find two
// accounts and fail to check one folder; without any of these it finds nothing.

import type {
  AiAccountChange,
  AiAccountDto,
  AiHookPreviewDto,
  AiNewAccount,
  AiProvider,
  AiSearchDto,
  AiSnapshotDto,
  AiTestAlertResult,
  AiUsageDto,
} from './types';
import { AI_NAME_MAX } from './types';
import { usageSimulationEnabled } from '../usage-simulation';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

const HOOK_FILES: Record<AiProvider, [string, string]> = {
  claude: ['.claude', 'settings.json'],
  codex: ['.codex', 'hooks.json'],
  antigravity: ['.gemini', 'config\\hooks.json'],
  opencode: ['.config\\opencode', 'plugins\\solmarin\\index.js'],
  copilot: ['.copilot', 'hooks\\solmarin.json'],
};

function hookFile(provider: AiProvider, folder: string | null): string {
  const [home, file] = HOOK_FILES[provider];
  return `${folder ?? `C:\\Users\\you\\${home}`}\\${file}`;
}

/** The coming Monday 10:15: the weekly reset the example device pictures show. */
function weeklyReset(now: number): number {
  const at = new Date(now);
  at.setDate(at.getDate() + ((8 - at.getDay()) % 7 || 7));
  at.setHours(10, 15, 0, 0);
  return at.getTime();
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
        resetsAt: weeklyReset(now),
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
    hookTrust: null,
    alertsNeedVersion: null,
    hookFile: hookFile(provider, folder),
    questionUpdate: false,
    questionVersionUnknown: false,
    lastEventAt: null,
    asksAlerts: false,
  };
}

const SEARCHED: AiSearchDto = { state: 'done', unchecked: [], costly: [], full: false };

function allProviders(now: number, limitsUnavailable = false): AiSnapshotDto {
  const snapshot = sample(now);
  const agy = usage(now, 72, 40);
  return {
    search: SEARCHED,
    accounts: [
      snapshot.accounts[0]!,
      snapshot.accounts[2]!,
      {
        ...account('agy', 'antigravity', 'Antigravity', null, {
          ...agy,
          windows: agy.windows.map((window) => ({ ...window, label: 'Gemini Models' })),
        }),
        asksAlerts: true,
      },
      {
        ...account('oc', 'opencode', 'OpenCode', null, {
          ...UNREAD,
          readAt: now,
          tokensToday: { total: 29448, cacheRead: 47872, cacheWrite: 0 },
          tokensReadAt: now,
          unlimited: !limitsUnavailable,
          limitsUnavailable,
        }),
        asksAlerts: true,
      },
      {
        ...account('cp', 'copilot', 'Work', 'C:\\ai\\copilot-work', {
          ...usage(now, 72, 40),
          copilotSignIn: 'ghCli',
        }),
        asksAlerts: true,
      },
    ],
    sessions: [
      {
        id: 'agy-session',
        accountId: 'agy',
        state: 'needsYou',
        since: now - 2 * MINUTE,
        startedAt: now - 5 * MINUTE,
      },
      {
        id: 'oc-session',
        accountId: 'oc',
        state: 'working',
        since: now - MINUTE,
        startedAt: now - MINUTE,
      },
    ],
  };
}

function sample(now: number): AiSnapshotDto {
  const alerts = (value: AiAccountDto): AiAccountDto => ({
    ...value,
    alertsEnabled: true,
    hooks: 'installed',
    hookTrust: value.provider === 'codex' ? 'trusted' : null,
    lastEventAt: now - 2 * MINUTE,
  });
  return {
    search: SEARCHED,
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

/** Two previously enabled accounts on a version that supports the question hook. */
function alertUpdate(now: number): AiSnapshotDto {
  const snapshot = sample(now);
  return {
    ...snapshot,
    accounts: snapshot.accounts.map((value) =>
      value.id === 'a1' || value.id === 'a3'
        ? { ...value, hooks: 'outdated', questionUpdate: true }
        : value,
    ),
  };
}

let state: AiSnapshotDto | null = null;
let nextId = 1;
const listeners = new Set<(snapshot: AiSnapshotDto) => void>();

function requested(): string | null {
  const scenario =
    typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('ai');
  return scenario ?? (usageSimulationEnabled() ? 'found' : null);
}

function current(): AiSnapshotDto {
  if (!state) {
    const wanted = requested();
    state =
      wanted === 'sample'
        ? sample(Date.now())
        : wanted === 'ended'
          ? endedSample(Date.now())
          : wanted === 'alert-update'
            ? alertUpdate(Date.now())
            : wanted === 'providers' || wanted === 'providers-unavailable'
              ? allProviders(Date.now(), wanted === 'providers-unavailable')
              : { accounts: [], sessions: [], search: { ...SEARCHED, state: 'never' } };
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

export function mockSearchAiAccounts(again: boolean): AiSnapshotDto {
  const snapshot = current();
  if (!again && snapshot.search.state !== 'never') return snapshot;
  if (requested() !== 'found') return publish({ ...snapshot, search: SEARCHED });
  const found = (['claude', 'codex'] as const)
    .filter((provider) => !snapshot.accounts.some((value) => value.provider === provider))
    .map((provider) => ({
      ...account(
        `f-${provider}`,
        provider,
        provider === 'claude' ? 'Claude' : 'Codex',
        null,
        usage(Date.now(), 12, 38),
      ),
      asksAlerts: true,
    }));
  return publish({
    ...snapshot,
    accounts: [...snapshot.accounts, ...found],
    search: { ...SEARCHED, unchecked: ['C:\\ai\\claude-slow'] },
  });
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
    questionUpdate: change.alertsEnabled && value.questionUpdate,
    asksAlerts: value.asksAlerts && !change.alertsEnabled,
  }));
}

export function mockRemoveAiAccount(id: string, keepLines: boolean): AiSnapshotDto {
  const { alertsEnabled, hooks } = find(id);
  if (alertsEnabled && hooks === 'unreadable' && !keepLines) throw new Error('settingsUnreadable');
  const snapshot = current();
  return publish({
    ...snapshot,
    accounts: snapshot.accounts.filter((value) => value.id !== id),
    sessions: snapshot.sessions.filter((value) => value.accountId !== id),
  });
}

export function mockTestAiAlert(id: string, connected: boolean): AiTestAlertResult {
  if (!connected) return 'disconnected';
  return current().accounts.some((account) => account.id === id && account.alertsEnabled)
    ? 'received'
    : 'alertsOff';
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
  if (value.hooks === 'installed') {
    return { accountId: id, file: value.hookFile, backup: null, lines: '', fingerprint: 'mock' };
  }
  if (value.provider === 'opencode') {
    return {
      accountId: id,
      file: value.hookFile,
      backup: null,
      lines:
        '// Managed by Solmarin. Agent alerts only.\nexport default { id: "solmarin", setup(ctx) { /* listens for agent events */ } };',
      fingerprint: 'mock',
    };
  }
  if (value.provider === 'antigravity') {
    const command =
      'if exist "solmarin-desktop.exe" (start "" /b /wait "solmarin-desktop.exe" solmarin-agent-hook antigravity agy "endpoint.json" >nul 2>nul & echo {} & exit /b 0) else (echo {} & exit /b 0)';
    const handler = { type: 'command', command, timeout: 1 };
    const question = { matcher: 'ask_question', hooks: [handler] };
    return {
      accountId: id,
      file: value.hookFile,
      backup: value.hookFile + '.solmarin-backup',
      lines: JSON.stringify(
        {
          solmarin: {
            PreInvocation: [handler],
            Stop: [handler],
            PreToolUse: [question],
            PostToolUse: [question],
          },
        },
        null,
        2,
      ),
      fingerprint: 'mock',
    };
  }
  const script = `if (Test-Path -LiteralPath 'C:\\Program Files\\Solmarin\\solmarin-desktop.exe' -PathType Leaf) { & 'C:\\Program Files\\Solmarin\\solmarin-desktop.exe' solmarin-agent-hook ${value.provider} ${value.id} | Out-Null }; exit 0`;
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
  const hooks = value.questionUpdate
    ? {
        PreToolUse: [
          {
            matcher:
              value.provider === 'codex' ? '^request_user_input$' : 'AskUserQuestion|ExitPlanMode',
            hooks: [handler],
          },
        ],
        Stop: [{ hooks: [handler] }],
      }
    : { Stop: [{ hooks: [handler] }] };
  return {
    accountId: id,
    file: value.hookFile,
    backup: `${value.hookFile}.solmarin-backup`,
    lines: JSON.stringify({ hooks }, null, 2),
    fingerprint: 'mock',
  };
}

export function mockInstallAiHooks(
  id: string,
  fingerprint: string,
  updating = false,
): AiSnapshotDto {
  const value = find(id);
  if (updating && !value.alertsEnabled) throw new Error('alertsDisabled');
  if (fingerprint !== 'mock') throw new Error('settingsChanged');
  if (updating && new URLSearchParams(location.search).get('alert-error') === id) {
    throw new Error(`settingsReplacedNewer:${value.hookFile}.solmarin-backup\n${value.hookFile}`);
  }
  // `?codex=untrusted` plays a Codex that would not trust the lines.
  const refused = new URLSearchParams(window.location.search).get('codex') === 'untrusted';
  return replace(id, (value) => ({
    ...value,
    hooks: 'installed',
    questionUpdate: false,
    hookTrust: value.provider !== 'codex' ? null : refused ? 'needed' : 'trusted',
    alertsEnabled: true,
    asksAlerts: false,
  }));
}

export function mockRemoveAiHooks(id: string): AiSnapshotDto {
  return replace(id, (value) => ({
    ...value,
    hooks: 'notInstalled',
    hookTrust: null,
    questionUpdate: false,
    alertsEnabled: false,
  }));
}

export function mockRetryAiHookTrust(id: string): AiSnapshotDto {
  const account = find(id);
  if (!account.alertsEnabled) throw new Error('alertsDisabled');
  return account.provider === 'codex'
    ? replace(id, (value) => ({ ...value, hookTrust: 'trusted' }))
    : current();
}
