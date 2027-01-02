import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { toast } from 'sonner';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  getBobberSettings,
  retryAiHookTrust,
  getAiSnapshot,
  installAiHooks,
  previewAiHooks,
  refreshAiUsage,
  removeAiAccount,
  removeAiHooks,
  searchAiAccounts,
  updateAiAccount,
} from '../../../lib/ipc';
import type { AiSearchDto } from '../../../lib/ipc/types';
import {
  mockAiSnapshot,
  mockInstallAiHooks,
  mockPreviewAiHooks,
  mockResetAi,
} from '../../../lib/ipc/mock-ai';
import { BobberPage } from '../BobberPage';
import { account } from './fixtures';

vi.mock('../../../lib/ipc', async (original) => {
  const actual = await original<typeof import('../../../lib/ipc')>();
  return {
    ...actual,
    getBobberSettings: vi.fn(actual.getBobberSettings),
    retryAiHookTrust: vi.fn(actual.retryAiHookTrust),
    getAiSnapshot: vi.fn(actual.getAiSnapshot),
    installAiHooks: vi.fn(actual.installAiHooks),
    previewAiHooks: vi.fn(actual.previewAiHooks),
    refreshAiUsage: vi.fn(actual.refreshAiUsage),
    removeAiAccount: vi.fn(actual.removeAiAccount),
    removeAiHooks: vi.fn(actual.removeAiHooks),
    searchAiAccounts: vi.fn(actual.searchAiAccounts),
    updateAiAccount: vi.fn(actual.updateAiAccount),
  };
});

const open = (query = ''): ReturnType<typeof userEvent.setup> => {
  window.history.replaceState({}, '', `/${query}`);
  return userEvent.setup();
};
/** Opens the panel of one account, the way a person does. */
const card = async (title: string): Promise<HTMLElement> => {
  const row = await screen.findByTitle(title);
  if (!screen.queryByRole('region', { name: title })) {
    fireEvent.click(row);
    if (!screen.queryByRole('region', { name: title })) {
      fireEvent.click(screen.getByRole('button', { name: 'Edit account' }));
    }
  }
  return screen.getByRole('region', { name: title });
};
const alertsOf = async (title: string): Promise<HTMLElement> =>
  within(await card(title)).getByRole('switch', { name: `Alerts: ${title}` });
const violations = async (container: Element): Promise<unknown[]> =>
  (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations;

const byHand = async (user: ReturnType<typeof userEvent.setup>): Promise<void> =>
  user.click(await screen.findByRole('button', { name: 'Add an account' }));
const DONE: AiSearchDto = { state: 'done', unchecked: [], costly: [], full: false };

beforeEach(() => {
  mockResetAi();
  vi.mocked(searchAiAccounts).mockClear();
  vi.mocked(installAiHooks).mockClear();
});
afterEach(() => window.history.replaceState({}, '', '/'));

describe('AI accounts', () => {
  it('searches when first opened and says when it finds nothing', async () => {
    const user = open();
    const first = render(<BobberPage />);
    expect(
      await screen.findByText(
        /found no signed-in Claude Code, Codex, .*OpenCode or GitHub Copilot CLI/,
      ),
    ).toBeInTheDocument();
    expect(searchAiAccounts).toHaveBeenCalledExactlyOnceWith(false);
    expect(screen.queryByLabelText('Short name')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'What goes online' }));
    expect(screen.getByText(/may contact their own services/)).toBeInTheDocument();
    first.unmount();

    // Opening the page again starts nothing; only the button does.
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Look again' }));
    expect(searchAiAccounts).toHaveBeenCalledTimes(2);
    expect(searchAiAccounts).toHaveBeenLastCalledWith(true);
  });

  it('shows the found accounts and names a folder it could not check', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    expect(await card('Claude Code · Claude')).toBeVisible();
    expect(await card('Codex · Codex')).toBeVisible();
    const question = screen.getByTestId('ai-alerts-question');
    expect(question).toHaveTextContent('For Claude, Codex. Off until you say yes.');
    expect(within(question).getByRole('button', { name: 'Turn on alerts' })).toBeVisible();
    expect(installAiHooks).not.toHaveBeenCalled();
    // The question comes first; the folder is said once it was put away.
    await user.click(within(question).getByRole('button', { name: 'Later' }));
    await user.click(screen.getByRole('button', { name: '1 folder left out' }));
    expect(screen.getByText('C:\\ai\\claude-slow')).toBeVisible();
    expect(screen.getByText(/could not check these folders/)).toBeVisible();
  });

  it('shows unmetered OpenCode tokens and reviews its plugin alongside Antigravity hooks', async () => {
    const user = open('?ai=providers');
    render(<BobberPage />);
    const openCode = await card('OpenCode · OpenCode');
    expect(within(openCode).getByText('No limit')).toBeVisible();
    expect(within(openCode).getByText((29448).toLocaleString() + ' tokens today')).toBeVisible();
    expect(
      within(openCode).getByText('Cache: ' + (47872).toLocaleString() + ' read, 0 written'),
    ).toBeVisible();
    expect(within(openCode).queryByText(/%|Not read yet/)).not.toBeInTheDocument();
    const agy = await card('Antigravity CLI · Antigravity');
    expect(within(agy).getAllByText(/Gemini Models/)[0]).toHaveTextContent('5-hour');
    const question = screen.getByTestId('ai-alerts-question');
    await user.click(within(question).getByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Antigravity CLI gets a Solmarin entry');
    expect(dialog).toHaveTextContent('OpenCode gets a Solmarin plugin file');
    await user.click(within(dialog).getByText('Show details'));
    expect(within(dialog).getByText(/plugins\\solmarin\\index.js/)).toBeVisible();
  });

  it('names what a Copilot limit counts and removes only its own hooks file', async () => {
    const copilot = account('Copilot', [], {
      provider: 'copilot',
      hookFile: 'hooks\\solmarin.json',
      hooks: 'installed',
      alertsEnabled: true,
    });
    const resetsAt = Date.now() + 60 * 60_000;
    copilot.usage = {
      ...copilot.usage,
      readAt: Date.now(),
      copilotSignIn: 'ghCli',
      windows: [
        { kind: 'monthly', label: 'AI credits', usedPercent: 2, resetsAt, windowMinutes: null },
        { kind: 'monthly', label: 'Chat', usedPercent: 60, resetsAt, windowMinutes: null },
      ],
    };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [copilot],
      sessions: [],
      search: DONE,
    });
    const user = open();
    render(<BobberPage />);
    const tile = await card('GitHub Copilot CLI · Copilot');
    for (const [limit, left] of [
      ['AI credits · monthly', '98% left'],
      ['Chat · monthly', '40% left'],
    ] as const) {
      expect(within(tile).getByText(limit).closest('li')).toHaveTextContent(left);
    }
    expect(within(tile).getByText(/GitHub CLI.*sign-in on this computer/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'What goes online' }));
    expect(screen.getByText(/Copilot CLI sends nothing when you refuse a request/)).toBeVisible();
    expect(
      screen.getByText(/On Windows, Working and Needs you clear within about 15 seconds/),
    ).toBeVisible();
    expect(
      screen.getByText(
        /This does not cover a request from a sub-agent or agents left working in the background\./,
      ),
    ).toBeVisible();
    await card('GitHub Copilot CLI · Copilot');
    await user.click(await alertsOf('GitHub Copilot CLI · Copilot'));
    expect(await screen.findByRole('alertdialog')).toHaveTextContent(
      'Solmarin removes its own hooks file at hooks\\solmarin.json. Your other hook files stay.',
    );
  });

  it('does not name an external Copilot sign-in when the read has no source', async () => {
    const copilot = account('Copilot', [], { provider: 'copilot' });
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [copilot],
      sessions: [],
      search: DONE,
    });
    open();
    render(<BobberPage />);
    const tile = await card('GitHub Copilot CLI · Copilot');
    expect(
      within(tile).queryByText(/GitHub CLI.*sign-in on this computer/),
    ).not.toBeInTheDocument();
  });

  it('keeps tokens visible without calling unreadable OpenCode limits unlimited', async () => {
    const openCode = account('OpenCode', [], { provider: 'opencode' });
    openCode.usage = {
      ...openCode.usage,
      limitsUnavailable: true,
      tokensToday: { total: 27, cacheRead: 2, cacheWrite: 1 },
    };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [openCode],
      sessions: [],
      search: DONE,
    });
    open();
    render(<BobberPage />);
    const tile = await card('OpenCode · OpenCode');
    expect(within(tile).getByText('27 tokens today')).toBeVisible();
    expect(within(tile).getByText('Limits unavailable now.')).toBeVisible();
    expect(within(tile).queryByText('No limit')).not.toBeInTheDocument();
  });

  it('shows when OpenCode tokens were read even when the limits are fresh', async () => {
    const openCode = account('OpenCode', [], { provider: 'opencode' });
    openCode.usage = {
      ...openCode.usage,
      unlimited: true,
      readAt: Date.now(),
      tokensToday: { total: 27, cacheRead: 2, cacheWrite: 1 },
      tokensReadAt: Date.now() - 10 * 60_000,
    };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [openCode],
      sessions: [],
      search: DONE,
    });
    open();
    render(<BobberPage />);
    const tile = await card('OpenCode · OpenCode');
    expect(within(tile).getByText('27 tokens today')).toBeVisible();
    expect(within(tile).getByText(/Tokens read/)).toBeVisible();
  });

  it('says which folders it will not try again because of a possible charge', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [],
      sessions: [],
      search: { ...DONE, costly: ['C:\\ai\\claude-paid'] },
    });
    const user = open();
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'See the folders' }));
    expect(await screen.findByText('C:\\ai\\claude-paid')).toBeVisible();
    expect(screen.getByText(/will not try again by itself/)).toBeVisible();
    expect(screen.queryByText(/found no signed-in/)).not.toBeInTheDocument();
  });

  it('turns alerts on for every found account with one button, the lines behind details', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    let dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveAccessibleDescription(
      'Solmarin adds alerts to hear when work finishes or needs you. In Codex it also marks its own lines, and no others, as trusted.',
    );
    const lines = within(dialog).getByLabelText('Lines to be added: Claude Code · Claude');
    expect(lines).toHaveTextContent('solmarin-agent-hook claude f-claude');
    expect(lines).not.toBeVisible();
    expect(dialog).not.toHaveTextContent('/hooks');
    await user.click(within(dialog).getByText('Show details'));
    expect(lines).toBeVisible();
    expect(within(dialog).getByLabelText('Lines to be added: Codex · Codex')).toHaveTextContent(
      'solmarin-agent-hook codex f-codex',
    );
    expect(dialog).toHaveTextContent('.codex\\hooks.json.solmarin-backup');
    expect(dialog).toHaveTextContent('They cannot approve, deny or block anything');
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(installAiHooks).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Turn on alerts' }));
    dialog = await screen.findByRole('alertdialog');
    expect(await violations(dialog)).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    await waitFor(() => expect(screen.queryByTestId('ai-alerts-question')).not.toBeInTheDocument());
    for (const name of ['Claude Code · Claude', 'Codex · Codex']) {
      expect(await alertsOf(name)).toBeChecked();
      expect(await card(name)).toHaveTextContent('Alerts are on.');
      expect(await card(name)).not.toHaveTextContent('/hooks');
    }
  });

  it('shows the /hooks step only when Codex did not trust the lines', async () => {
    const user = open('?ai=found&codex=untrusted');
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    const codex = await card('Codex · Codex');
    await waitFor(() => expect(codex).toHaveTextContent('Codex has not confirmed'));
    expect(codex).toHaveTextContent('Open Codex, type /hooks and trust the Solmarin entries.');
    expect(within(codex).getByRole('button', { name: 'Check trust again' })).toBeVisible();
    expect(codex).not.toHaveTextContent('Alerts are on');
    expect(await card('Claude Code · Claude')).toHaveTextContent('Alerts are on.');
    expect(await card('Claude Code · Claude')).not.toHaveTextContent('/hooks');
  });

  it('says what is missing for each Codex account, and claims nothing it has not checked', async () => {
    const on = { provider: 'codex' as const, alertsEnabled: true, hooks: 'installed' as const };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [
        account('Trusted', [], { ...on, hookTrust: 'trusted' }),
        account('Version unknown', [], {
          ...on,
          hookTrust: 'trusted',
          questionVersionUnknown: true,
        }),
        account('Off', [], { ...on, hookTrust: 'off' }),
        account('Unknown', [], on),
        account('Heard', [], { ...on, lastEventAt: 1 }),
        account('Unread', [], { ...on, hookTrust: 'needed', usageEnabled: false }),
      ],
      sessions: [],
      search: DONE,
    });
    open();
    render(<BobberPage />);
    expect(await card('Codex · Trusted')).toHaveTextContent('Alerts are on.');
    const versionUnknown = await card('Codex · Version unknown');
    expect(versionUnknown).toHaveTextContent('Questions may not be shown.');
    expect(versionUnknown).not.toHaveTextContent('Alerts are on.');
    expect(await card('Codex · Off')).toHaveTextContent('switched off in Codex');
    expect(await card('Codex · Off')).not.toHaveTextContent('Alerts are on');
    expect(await card('Codex · Unknown')).toHaveTextContent('has not checked them with Codex');
    expect(await card('Codex · Unknown')).not.toHaveTextContent('Alerts are on');
    const heard = await card('Codex · Heard');
    expect(heard).not.toHaveTextContent('Alerts are on');
    expect(heard).toHaveTextContent('Last event');
    expect(await card('Codex · Unread')).not.toHaveTextContent('next usage reading');
  });

  it('opens the same short window to trust lines a Codex file already has', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [account('a3', [], { provider: 'codex', name: 'Here', hooks: 'installed' })],
      sessions: [],
      search: DONE,
    });
    const user = open('?ai=sample');
    render(<BobberPage />);
    await user.click(await alertsOf('Codex · Here'));
    const dialog = await screen.findByRole('alertdialog');
    expect(updateAiAccount).not.toHaveBeenCalled();
    expect(installAiHooks).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    expect(installAiHooks).toHaveBeenLastCalledWith('a3', 'mock');
  });

  it('shows the fresh preview when Codex was previously listed as installed', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [
        account('cached', [], { provider: 'codex', hooks: 'installed', asksAlerts: true }),
      ],
      sessions: [],
      search: DONE,
    });
    vi.mocked(previewAiHooks).mockResolvedValueOnce({
      accountId: 'cached',
      file: 'current-hooks.json',
      backup: 'original-hooks.json.solmarin-backup',
      lines: 'new Solmarin hook',
      fingerprint: 'preview',
    });
    const user = open();
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByText('Show details'));
    expect(dialog).toHaveTextContent('new Solmarin hook');
    expect(dialog).toHaveTextContent('original-hooks.json.solmarin-backup');
    expect(dialog).not.toHaveTextContent('the lines are already in');
  });

  it('names the file that failed and keeps the others on', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const actual = await vi.importActual<typeof import('../../../lib/ipc')>('../../../lib/ipc');
    vi.mocked(installAiHooks).mockImplementation((id, fingerprint) =>
      id === 'f-codex' ? Promise.reject('settingsChanged') : actual.installAiHooks(id, fingerprint),
    );
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'C:\\Users\\you\\.codex\\hooks.json: The settings file changed since you looked.',
    );
    expect(await alertsOf('Claude Code · Claude')).toBeChecked();
    expect(await alertsOf('Codex · Codex')).not.toBeChecked();
    // The question now covers only the account that is left.
    expect(screen.getByTestId('ai-alerts-question')).toHaveTextContent('For Codex.');
    vi.mocked(installAiHooks).mockImplementation(actual.installAiHooks);
  });

  it('keeps one alert refusal for an account that is tried from both routes', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    const codex = await card('Codex · Codex');
    const question = screen.getByTestId('ai-alerts-question');
    const fail = 'settingsSharedMatcher:D:\\settings\\hooks.json';
    const confirm = async (): Promise<void> => {
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    };
    const turnOn = within(question).getByRole('button', { name: 'Turn on alerts' });
    const alerts = within(codex).getByRole('switch', { name: 'Alerts: Codex · Codex' });
    // Leave Claude's preview ready so the batch can confirm its other account.
    await vi.mocked(previewAiHooks).withImplementation(
      async (id) => {
        if (id === 'f-codex') throw fail;
        return mockPreviewAiHooks(id);
      },
      async () => {
        await user.click(turnOn);
        await confirm();
      },
    );
    expect(await within(question).findByRole('alert')).toHaveTextContent('shares a group');

    vi.mocked(previewAiHooks).mockRejectedValueOnce(fail);
    await user.click(alerts);
    expect(await within(codex).findByRole('alert')).toHaveTextContent('shares a group');
    expect(screen.getAllByRole('alert')).toHaveLength(1);

    vi.mocked(installAiHooks).mockRejectedValueOnce(fail);
    await user.click(turnOn);
    expect(within(codex).queryByRole('alert', { hidden: true })).not.toBeInTheDocument();
    await confirm();
    expect(await within(question).findByRole('alert')).toHaveTextContent('shares a group');

    await user.click(alerts);
    await confirm();
    await waitFor(() => expect(alerts).toBeChecked());
    expect(question).not.toBeInTheDocument();
  });

  it('closes or removes only the batch refusal for the chosen account', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    const codex = await card('Codex · Codex');
    const question = screen.getByTestId('ai-alerts-question');
    vi.mocked(installAiHooks)
      .mockRejectedValueOnce('settingsUnreadable')
      .mockRejectedValueOnce('settingsUnreadable');
    await user.click(within(question).getByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    const closeClaude = await within(question).findByRole('button', {
      name: 'Close: Claude Code · Claude',
    });
    expect(question).toHaveTextContent('.claude\\settings.json');
    expect(question).toHaveTextContent('.codex\\hooks.json');
    await user.click(closeClaude);
    expect(question).not.toHaveTextContent('.claude\\settings.json');
    expect(question).toHaveTextContent('.codex\\hooks.json');

    await user.click(within(codex).getByRole('button', { name: 'Remove account' }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', {
        name: 'Remove account',
      }),
    );
    await waitFor(() => expect(codex).not.toBeInTheDocument());
    expect(question).not.toHaveTextContent('.codex\\hooks.json');
    expect(question).toHaveTextContent('For Claude.');
  });

  it('drops a batch refusal when an updated snapshot says the account has alerts on', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    const question = await screen.findByTestId('ai-alerts-question');
    vi.mocked(installAiHooks)
      .mockRejectedValueOnce('settingsUnreadable')
      .mockRejectedValueOnce('settingsChanged');
    await user.click(within(question).getByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    expect(await within(question).findByText(/changed since you looked/)).toBeVisible();
    await act(async () => {
      mockInstallAiHooks('f-codex', 'mock');
    });
    expect(question).not.toHaveTextContent('changed since you looked');
    expect(question).toHaveTextContent('could not be read');
  });

  it('shows a shared group before confirmation and still turns on the other account', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    const actual = await vi.importActual<typeof import('../../../lib/ipc')>('../../../lib/ipc');
    await vi.mocked(previewAiHooks).withImplementation(
      (id) =>
        id === 'f-codex'
          ? Promise.reject('settingsSharedMatcher:D:\\settings\\hooks.json')
          : actual.previewAiHooks(id),
      async () => {
        await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
        const dialog = await screen.findByRole('alertdialog');
        expect(dialog).toHaveTextContent(
          'Another hook shares a group with a Solmarin line in D:\\settings\\hooks.json',
        );
        expect(dialog).toHaveTextContent(
          'Move that hook to a new group at the end of the same event, keeping any matcher',
        );
        expect(dialog).toHaveTextContent(
          'Codex treats it as new, so it can turn back on if you switched it off. Check with /hooks.',
        );
        expect(dialog).not.toHaveTextContent('Turn alerts off and on again');
        await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
        await waitFor(() => expect(installAiHooks).toHaveBeenCalledTimes(1));
        expect(installAiHooks).not.toHaveBeenCalledWith('f-codex', expect.anything());
      },
    );
  });

  it('only turns on an account whose file already has the lines, with no Codex step', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [account('Claude', [], { asksAlerts: true, hooks: 'installed' })],
      sessions: [],
      search: DONE,
    });
    vi.mocked(previewAiHooks).mockResolvedValueOnce({
      accountId: 'Claude',
      file: 'settings.json',
      backup: null,
      lines: '',
      fingerprint: 'current',
    });
    vi.mocked(installAiHooks).mockResolvedValueOnce({
      accounts: [],
      sessions: [],
      search: DONE,
    });
    const user = open();
    render(<BobberPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Claude: the lines are already in settings.json.');
    expect(dialog).not.toHaveTextContent('Codex');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    expect(installAiHooks).toHaveBeenCalledExactlyOnceWith('Claude', 'current');
  });

  it('adds two accounts of one tool and refuses a second use of a folder', async () => {
    const user = open();
    render(<BobberPage />);
    await byHand(user);
    await user.type(screen.getByLabelText('Short name'), 'Work');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByTitle('Claude Code · Work')).toBeInTheDocument();
    expect(screen.queryByLabelText('Short name')).not.toBeInTheDocument();

    await byHand(user);
    await user.type(screen.getByLabelText('Short name'), 'Home');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('already uses that folder');

    await user.click(screen.getByRole('button', { name: 'Another folder' }));
    expect(screen.getByText(/Set CLAUDE_CONFIG_DIR to that folder/)).toBeInTheDocument();
    await user.type(screen.getByLabelText('Full path of the folder'), 'C:\\ai\\home');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByTitle('Claude Code · Home')).toBeInTheDocument();
  });

  it('keeps each account’s numbers in its own panel', async () => {
    open('?ai=sample');
    render(<BobberPage />);
    expect(await card('Claude Code · Work')).toHaveTextContent('weekly56% left');
    expect(await card('Claude Code · Home')).toHaveTextContent('weekly20% left');
    expect(await card('Codex · Side')).toHaveTextContent('weekly0% left');
  });

  it('shows an ended window as out of date, with no percentage', async () => {
    open('?ai=ended');
    render(<BobberPage />);
    const work = await card('Claude Code · Work');
    expect(work).toHaveTextContent('5-hourOut of date');
    expect(work).toHaveTextContent(/reset time \S+ has passed/);
    expect(work).toHaveTextContent('weekly56% left');
    expect(work).not.toHaveTextContent('71%');

    const personal = await card('Codex · Personal');
    expect(personal).toHaveTextContent('5-hourOut of date');
    expect(personal).toHaveTextContent('weeklyOut of date');
    expect(personal).not.toHaveTextContent('%');
  });

  it('shows the exact lines and backup before adding alerts, and adds only when accepted', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const side = await card('Codex · Side');
    const alerts = within(side).getByRole('switch', { name: 'Alerts: Codex · Side' });
    expect(alerts).not.toBeChecked();

    await user.click(alerts);
    let dialog = await screen.findByRole('alertdialog');
    expect(within(dialog).getByLabelText('Lines to be added')).toHaveTextContent(
      'solmarin-agent-hook codex a4',
    );
    expect(dialog).toHaveTextContent('C:\\ai\\codex-side\\hooks.json.solmarin-backup');
    expect(dialog).toHaveTextContent('marks its own lines');
    expect(within(dialog).getByLabelText('Lines to be added')).not.toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(alerts).not.toBeChecked();

    await user.click(alerts);
    dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    await waitFor(() => expect(alerts).toBeChecked());
    expect(side).toHaveTextContent('Alerts are on. No event received yet.');
  });

  it('turns alerts off by removing the lines, after asking', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const work = await card('Claude Code · Work');
    const alerts = within(work).getByRole('switch', { name: 'Alerts: Claude Code · Work' });
    await user.click(alerts);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('removes its own lines');
    await user.click(within(dialog).getByRole('button', { name: 'Turn off' }));
    await waitFor(() => expect(alerts).not.toBeChecked());
    expect(work).not.toHaveTextContent('Alert lines');
    expect(work).not.toHaveTextContent('Alerts are on');
  });

  it('says before turning Codex alerts off that Codex keeps its note of the trust', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const personal = await card('Codex · Personal');
    await user.click(within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' }));
    expect(await screen.findByRole('alertdialog')).toHaveTextContent('Codex keeps its note');
  });

  it.each(['Turn off', 'Remove account'])(
    'keeps alerts on and explains the blocked %s in its dialog',
    async (action) => {
      const error = 'settingsSharedPosition:D:\\settings\\hooks.json';
      if (action === 'Turn off') vi.mocked(removeAiHooks).mockRejectedValueOnce(error);
      else vi.mocked(removeAiAccount).mockRejectedValueOnce(error);
      const user = open('?ai=sample');
      render(<BobberPage />);
      const personal = await card('Codex · Personal');
      const alerts = within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' });
      const trigger =
        action === 'Turn off'
          ? alerts
          : within(personal).getByRole('button', { name: 'Remove account' });
      await user.click(trigger);
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: action }));
      const problem = await within(dialog).findByRole('alert');
      expect(problem).toHaveTextContent('D:\\settings\\hooks.json');
      expect(problem).toHaveTextContent(
        'Move that hook to a new group at the end of the same event, keeping any matcher',
      );
      expect(problem).toHaveTextContent(
        'Codex treats it as new, so it can turn back on if you switched it off. Check with /hooks.',
      );
      expect(problem).toHaveTextContent('The Alerts switch stays on.');
      expect(problem).not.toHaveTextContent('Turn alerts off and on again');
      if (action === 'Remove account') {
        expect(vi.mocked(removeAiAccount).mock.lastCall?.[1]).toBe(false);
      }
      await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      expect(alerts).toBeChecked();
    },
  );

  it.each(['Turn off', 'Remove account'])(
    'holds the %s dialog while it works, then closes it on an ordinary error',
    async (action) => {
      let fail: (code: string) => void = () => {};
      const pending = new Promise<never>((_, reject) => (fail = reject));
      vi.mocked(action === 'Turn off' ? removeAiHooks : removeAiAccount).mockReturnValueOnce(
        pending,
      );
      const said = vi.spyOn(toast, 'error');
      const user = open('?ai=sample');
      render(<BobberPage />);
      const personal = await card('Codex · Personal');
      const alerts = within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' });
      await user.click(
        action === 'Turn off'
          ? alerts
          : within(personal).getByRole('button', { name: 'Remove account' }),
      );
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: action }));
      expect(within(dialog).getByRole('button', { name: action })).toBeDisabled();
      expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeDisabled();
      await user.keyboard('{Escape}');
      expect(dialog).toBeInTheDocument();

      fail('settingsUnreadable');
      await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
      expect(said).toHaveBeenCalledExactlyOnceWith(
        'The settings file could not be read, so Solmarin left it alone.',
      );
      expect(alerts).toBeChecked();
      said.mockRestore();
    },
  );

  it('keeps everything else off while the account is busy', async () => {
    let finish = (): void => {};
    const pending = new Promise<void>((resolve) => (finish = resolve));
    vi.mocked(updateAiAccount).mockImplementationOnce(async () => {
      await pending;
      return mockAiSnapshot();
    });
    const user = open('?ai=sample');
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    const usage = within(home).getByRole('switch', { name: 'Read usage: Claude Code · Home' });
    const remove = within(home).getByRole('button', { name: 'Remove account' });
    await user.click(usage);
    expect(usage).toBeDisabled();
    expect(remove).toBeDisabled();
    await user.click(remove);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();

    finish();
    await waitFor(() => expect(remove).toBeEnabled());
    await user.click(remove);
    expect(await screen.findByRole('alertdialog')).toBeVisible();
  });

  it.each(['Add lines', 'Update lines'])(
    'blocks repeat %s while a preview is pending',
    async (label) => {
      const user = open('?ai=sample');
      mockAiSnapshot().accounts[2].hooks = label === 'Add lines' ? 'notInstalled' : 'outdated';
      const reply = mockPreviewAiHooks('a3');
      let finish = (): void => {};
      const pending = new Promise<void>((resolve) => (finish = resolve));
      vi.mocked(previewAiHooks)
        .mockClear()
        .mockImplementationOnce(async () => {
          await pending;
          return reply;
        });
      render(<BobberPage />);
      const personal = await card('Codex · Personal');
      const lines = within(personal).getByRole('button', { name: label });
      const alerts = within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' });
      const usage = within(personal).getByRole('switch', { name: 'Read usage: Codex · Personal' });
      const remove = within(personal).getByRole('button', { name: 'Remove account' });
      await user.click(lines);
      await user.click(lines);
      expect(previewAiHooks).toHaveBeenCalledExactlyOnceWith('a3');
      for (const button of [lines, remove]) expect(button).toBeDisabled();
      for (const toggle of [alerts, usage]) expect(toggle).toBeDisabled();
      expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();

      await act(async () => finish());
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
      expect(lines).toBeEnabled();
      expect(installAiHooks).not.toHaveBeenCalled();
    },
  );

  it('holds the card busy until its single confirmed install finishes', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[2].hooks = 'outdated';
    let finish = (): void => {};
    const pending = new Promise<void>((resolve) => (finish = resolve));
    vi.mocked(installAiHooks).mockImplementationOnce(async () => {
      await pending;
      return mockAiSnapshot();
    });
    render(<BobberPage />);
    const personal = await card('Codex · Personal');
    const lines = within(personal).getByRole('button', { name: 'Update lines' });
    const remove = within(personal).getByRole('button', { name: 'Remove account' });
    await user.click(lines);
    const dialog = await screen.findByRole('alertdialog');
    const confirm = within(dialog).getByRole('button', { name: 'Update lines' });
    act(() => {
      fireEvent.click(confirm);
      fireEvent.click(confirm);
    });
    await user.click(lines);
    expect(installAiHooks).toHaveBeenCalledExactlyOnceWith('a3', 'mock');
    expect(lines).toBeDisabled();
    expect(remove).toBeDisabled();
    // The dialog may still be closing.
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());

    await act(async () => finish());
    await waitFor(() => expect(remove).toBeEnabled());
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });

  it('keeps a refused Update lines in the panel until it is closed or tried again', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[2].hooks = 'outdated';
    render(<BobberPage />);
    const personal = await card('Codex · Personal');
    const update = within(personal).getByRole('button', { name: /^Update lines/ });
    // Also behind an open dialog, which hides the card from the accessibility tree.
    const refusal = (): HTMLElement | null =>
      within(personal).queryByRole('alert', { hidden: true });
    const confirm = async (): Promise<void> => {
      await user.click(update);
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: 'Update lines' }));
    };

    // Refused when Solmarin looks at the file.
    vi.mocked(previewAiHooks).mockRejectedValueOnce(
      'settingsSharedMatcher:D:\\settings\\hooks.json',
    );
    await user.click(update);
    const problem = await within(personal).findByRole('alert');
    expect(problem).toHaveTextContent('D:\\settings\\hooks.json');
    expect(problem).toHaveTextContent('The Alerts switch stays on.');
    await user.click(within(personal).getByRole('button', { name: 'Close: Codex · Personal' }));
    expect(refusal()).not.toBeInTheDocument();

    // Refused after the yes, and gone as soon as it is tried again.
    vi.mocked(installAiHooks).mockRejectedValueOnce('settingsChanged');
    await confirm();
    expect(await within(personal).findByRole('alert')).toHaveTextContent(
      'changed since you looked',
    );
    await user.click(update);
    expect(refusal()).not.toBeInTheDocument();
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Cancel' }),
    );

    // It goes too once alerts are off, where "stays on" would no longer be true.
    vi.mocked(installAiHooks).mockRejectedValueOnce(
      'settingsSharedPosition:D:\\settings\\hooks.json',
    );
    await confirm();
    expect(await within(personal).findByRole('alert')).toHaveTextContent('would move another hook');
    const alerts = within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' });
    await user.click(alerts);
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Turn off' }),
    );
    await waitFor(() => expect(alerts).not.toBeChecked());
    expect(refusal()).not.toBeInTheDocument();
  });

  it('keeps a refused Alerts switch in the panel until it is tried again', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const side = await card('Codex · Side');
    const alerts = within(side).getByRole('switch', { name: 'Alerts: Codex · Side' });

    vi.mocked(previewAiHooks).mockRejectedValueOnce('settingsUnreadable');
    await user.click(alerts);
    const problem = await within(side).findByRole('alert');
    expect(problem).toHaveTextContent('could not be read');
    expect(problem).not.toHaveTextContent('stays on');

    vi.mocked(installAiHooks).mockRejectedValueOnce('settingsLinkBroken');
    await user.click(alerts);
    expect(within(side).queryByRole('alert', { hidden: true })).not.toBeInTheDocument();
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', {
        name: 'Turn on alerts',
      }),
    );
    expect(await within(side).findByRole('alert')).toHaveTextContent(
      'link to a file that does not exist',
    );
    expect(alerts).not.toBeChecked();
  });

  it('does not bring an old refusal back after alerts went on and off elsewhere', async () => {
    const user = open('?ai=found');
    render(<BobberPage />);
    const codex = await card('Codex · Codex');
    const alerts = within(codex).getByRole('switch', { name: 'Alerts: Codex · Codex' });
    const confirm = async (button: string): Promise<void> => {
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: button }));
    };
    vi.mocked(previewAiHooks).mockRejectedValueOnce('settingsUnreadable');
    await user.click(alerts);
    await within(codex).findByRole('alert');

    // On from the question for all of them, then off again.
    await user.click(screen.getByRole('button', { name: 'Turn on alerts' }));
    await confirm('Turn on alerts');
    await waitFor(() => expect(alerts).toBeChecked());
    await user.click(alerts);
    await confirm('Turn off');
    await waitFor(() => expect(alerts).not.toBeChecked());
    expect(within(codex).queryByRole('alert', { hidden: true })).not.toBeInTheDocument();
  });

  it('keeps a refusal in the panel when the lines are already there', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [account('Claude', [], { hooks: 'installed' })],
      sessions: [],
      search: DONE,
    });
    vi.mocked(updateAiAccount).mockRejectedValueOnce('failed');
    const user = open();
    render(<BobberPage />);
    const claude = await card('Claude Code · Claude');
    await user.click(within(claude).getByRole('switch', { name: 'Alerts: Claude Code · Claude' }));
    expect(await within(claude).findByRole('alert')).toHaveTextContent(
      'That did not work. Try again.',
    );
  });

  it('keeps both paths on the page until the person closes a replacement warning', async () => {
    vi.mocked(removeAiHooks).mockRejectedValueOnce(
      'settingsNotRestored:C:\\ai\\work\\settings.json.solmarin-backup\nD:\\dotfiles\\settings.json',
    );
    const user = open('?ai=sample');
    const page = render(<BobberPage />);
    const work = await card('Claude Code · Work');
    await user.click(within(work).getByRole('switch', { name: 'Alerts: Claude Code · Work' }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Turn off' }),
    );
    const warning = await screen.findByRole('alert');
    expect(warning).toHaveTextContent('C:\\ai\\work\\settings.json.solmarin-backup');
    expect(warning).toHaveTextContent('D:\\dotfiles\\settings.json');
    expect(warning).toHaveTextContent('If the settings file is missing, put the copy there.');
    page.rerender(<BobberPage connected={false} />);
    expect(warning).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Close: Check your settings file' }));
    expect(warning).not.toBeInTheDocument();
  });

  it('checks Codex trust again when usage is off', async () => {
    const user = open('?ai=sample');
    const codex = mockAiSnapshot().accounts[2];
    codex.usageEnabled = false;
    codex.hookTrust = 'needed';
    render(<BobberPage />);
    const personal = await card('Codex · Personal');
    expect(personal).toHaveTextContent('Open Codex, type /hooks and trust the Solmarin entries.');
    await user.click(within(personal).getByRole('button', { name: 'Check trust again' }));
    expect(retryAiHookTrust).toHaveBeenCalledWith('a3');
    await waitFor(() => expect(personal).toHaveTextContent('Alerts are on.'));
    expect(personal).not.toHaveTextContent('/hooks');
  });

  it('reviews the question update once for eligible accounts and keeps offering failed files', async () => {
    const user = open('?ai=alert-update');
    const accounts = mockAiSnapshot().accounts;
    // An enabled Codex installation whose current version has no question hook.
    accounts[3].alertsEnabled = true;
    accounts[3].hooks = 'installed';
    accounts[3].hookTrust = 'trusted';
    vi.mocked(previewAiHooks).mockClear();
    render(<BobberPage />);
    const update = await screen.findByTestId('ai-alerts-update');
    expect(update).toHaveTextContent('asks a question or waits for plan approval');
    expect(screen.queryByRole('button', { name: 'Update lines' })).not.toBeInTheDocument();
    expect(installAiHooks).not.toHaveBeenCalled();

    await user.click(within(update).getByRole('button', { name: 'Show details' }));
    const details = await screen.findByRole('alertdialog');
    expect(details.querySelector('details')).toHaveAttribute('open');
    expect(details).toHaveTextContent('AskUserQuestion|ExitPlanMode');
    expect(details).toHaveTextContent('request_user_input');
    expect(details).toHaveTextContent(accounts[0].hookFile + '.solmarin-backup');
    expect(details).toHaveTextContent(accounts[2].hookFile + '.solmarin-backup');
    expect(details).not.toHaveTextContent(accounts[3].hookFile);
    expect(previewAiHooks).toHaveBeenCalledTimes(2);
    expect(installAiHooks).not.toHaveBeenCalled();
    await user.click(within(details).getByRole('button', { name: 'Cancel' }));

    const apply = async (): Promise<void> => {
      await user.click(within(update).getByRole('button', { name: 'Update alerts' }));
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: 'Update alerts' }));
    };
    vi.mocked(installAiHooks).mockRejectedValueOnce('settingsChanged');
    await apply();
    expect(await within(update).findByRole('alert')).toHaveTextContent(accounts[0].hookFile);
    await waitFor(() => expect(mockAiSnapshot().accounts[2].hookTrust).toBe('trusted'));
    expect(installAiHooks).toHaveBeenNthCalledWith(1, 'a1', 'mock', true);
    expect(installAiHooks).toHaveBeenNthCalledWith(2, 'a3', 'mock', true);
    expect(update).toBeVisible();

    await apply();
    await waitFor(() => expect(update).not.toBeInTheDocument());
    expect(installAiHooks).toHaveBeenCalledTimes(3);
    expect(installAiHooks).toHaveBeenLastCalledWith('a1', 'mock', true);
  });

  it('drops a refused alert update when the account no longer needs it', async () => {
    const user = open('?ai=alert-update');
    const accounts = mockAiSnapshot().accounts;
    const work = accounts[0];
    const personal = accounts[2];
    vi.mocked(installAiHooks)
      .mockRejectedValueOnce('settingsUnreadable')
      .mockRejectedValueOnce('settingsChanged');
    render(<BobberPage />);
    const update = await screen.findByTestId('ai-alerts-update');
    await user.click(within(update).getByRole('button', { name: 'Update alerts' }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Update alerts' }),
    );
    expect(await within(update).findByText(/could not be read/)).toBeVisible();
    expect(await within(update).findByText(/changed since you looked/)).toBeVisible();

    await act(async () => {
      mockInstallAiHooks(work.id, 'mock', true);
    });
    expect(update).not.toHaveTextContent('could not be read');
    expect(update).toHaveTextContent('changed since you looked');
    await act(async () => {
      mockInstallAiHooks(personal.id, 'mock', true);
    });
    expect(update).not.toBeInTheDocument();
  });

  it('clears an obsolete refusal while the alert update review is open', async () => {
    const user = open('?ai=alert-update');
    const work = mockAiSnapshot().accounts[0];
    vi.mocked(previewAiHooks).mockRejectedValueOnce('settingsUnreadable');
    render(<BobberPage />);
    const update = await screen.findByTestId('ai-alerts-update');
    await user.click(within(update).getByRole('button', { name: 'Show details' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('could not be read');
    await act(async () => {
      mockInstallAiHooks(work.id, 'mock', true);
    });
    expect(dialog).not.toHaveTextContent('could not be read');
    expect(dialog).toHaveTextContent('request_user_input');
  });

  it('keeps the displaced newer copy visible after other files update and after a retry', async () => {
    const user = open('?ai=alert-update');
    const work = mockAiSnapshot().accounts[0];
    const copy = work.hookFile + '.solmarin-backup';
    vi.mocked(installAiHooks).mockRejectedValueOnce(
      `settingsReplacedNewer:${copy}\n${work.hookFile}`,
    );
    render(<BobberPage />);
    const update = await screen.findByTestId('ai-alerts-update');
    const apply = async (): Promise<void> => {
      await user.click(within(update).getByRole('button', { name: 'Update alerts' }));
      await user.click(
        within(await screen.findByRole('alertdialog')).getByRole('button', {
          name: 'Update alerts',
        }),
      );
    };
    await apply();
    const warning = await screen.findByRole('alert');
    expect(warning).toHaveTextContent(`saved changes to ${work.hookFile}`);
    expect(warning).toHaveTextContent(copy);
    await waitFor(() => expect(mockAiSnapshot().accounts[2].questionUpdate).toBe(false));

    await apply();
    await waitFor(() => expect(update).not.toBeInTheDocument());
    expect(warning).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Close: Check your settings file' }));
    expect(warning).not.toBeInTheDocument();
  });

  it('says when the installed tool is too old for alerts, whether they are on or not', async () => {
    const old = { alertsNeedVersion: '2.1.78' };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [
        account('On', [], { ...old, alertsEnabled: true, hooks: 'installed' }),
        account('Off', [], old),
        account('New', []),
      ],
      sessions: [],
      search: DONE,
    });
    open();
    render(<BobberPage />);
    const note =
      'Alerts need Claude Code 2.1.78 or newer. The installed one is older, so a failed turn raises no alert.';
    for (const name of ['On', 'Off']) {
      expect(await card(`Claude Code · ${name}`)).toHaveTextContent(note);
    }
    expect(await card('Claude Code · On')).not.toHaveTextContent('Alerts are on');
    expect(await card('Claude Code · New')).not.toHaveTextContent('Alerts need');
  });

  it('turns usage reading off and on', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const work = await card('Claude Code · Work');
    await user.click(within(work).getByRole('switch', { name: 'Read usage: Claude Code · Work' }));
    expect(await within(work).findByText('Usage reading is off.')).toBeInTheDocument();
  });

  it('says what a reading can cost beside Read usage and before an account is added', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const note =
      /capped at 0\.01 USD.*normally stops\. It tries again later if the tool printed nothing, or the run began normally and never gave a result\./;
    expect(await card('Claude Code · Work')).toHaveTextContent(note);
    expect(await card('Codex · Side')).not.toHaveTextContent(note);
    await byHand(user);
    const form = screen.getByRole('button', { name: 'Add account' }).closest('form')!;
    expect(form).toHaveTextContent('Read usage starts on.');
    expect(form).toHaveTextContent(note);
    await user.click(within(form).getByRole('button', { name: 'Codex' }));
    expect(form).not.toHaveTextContent(note);
  });

  it('tests the link to Bobber without refreshing usage or changing agent activity', async () => {
    const user = open('?preview=usage-display&ai=sample');
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    const before = mockAiSnapshot();
    await user.click(within(home).getByRole('button', { name: 'Test alert: Claude Code · Home' }));
    expect(await within(home).findByText('Bobber received the test.')).toBeVisible();
    expect(home).toHaveTextContent(/Quiet mode hides and silences alerts/);
    expect(home).toHaveTextContent(/Hold Bobber to leave Quiet mode/);
    expect(within(home).queryByRole('img')).not.toBeInTheDocument();
    expect(mockAiSnapshot()).toEqual(before);
  });

  it.each([
    ['', 'Claude Code · Home', 'Bobber is not connected.'],
    ['?preview=usage-display', 'Codex · Side', 'Alerts are off for this account.'],
  ])('explains why the test could not run', async (preview, title, message) => {
    const user = open(preview ? `${preview}&ai=sample` : '?ai=sample');
    render(<BobberPage />);
    const row = await card(title);
    await user.click(within(row).getByRole('button', { name: `Test alert: ${title}` }));
    expect(await within(row).findByText(message)).toBeVisible();
  });

  it('offers the Quiet hold hint only when hold is set to Quiet mode', async () => {
    const user = open('?preview=usage-display&ai=sample');
    const settings = await getBobberSettings();
    vi.mocked(getBobberSettings).mockResolvedValueOnce({ ...settings, hold: 'lock' });
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('button', { name: 'Test alert: Claude Code · Home' }));
    expect(await within(home).findByText('Bobber received the test.')).toBeVisible();
    expect(home).toHaveTextContent(/Quiet mode hides and silences alerts/);
    expect(home).not.toHaveTextContent(/Hold Bobber/);
  });

  it('can test an alert when usage reading is off', async () => {
    const user = open('?preview=usage-display&ai=sample');
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('switch', { name: /^Read usage:/ }));
    const refresh = within(home).getByRole('button', { name: /^Read usage again:/ });
    await waitFor(() => expect(refresh).toBeDisabled());
    await user.click(within(home).getByRole('button', { name: /^Test alert:/ }));
    expect(await within(home).findByText('Bobber received the test.')).toBeVisible();
    expect(refreshAiUsage).not.toHaveBeenCalled();
  });

  it('reads one account now, and says why when that fails', async () => {
    const user = open('?ai=sample');
    const said = vi.spyOn(toast, 'error');
    render(<BobberPage />);
    await user.click(await screen.findByTitle('Claude Code · Home'));
    await user.click(screen.getByRole('button', { name: 'Read now' }));
    expect(refreshAiUsage).toHaveBeenLastCalledWith('a2');
    vi.mocked(refreshAiUsage).mockRejectedValueOnce('failed');
    await user.click(await screen.findByRole('button', { name: 'Read now' }));
    await waitFor(() => expect(said).toHaveBeenCalledWith('That did not work. Try again.'));
    said.mockRestore();
  });

  it('renames and removes an account', async () => {
    const user = open('?ai=sample');
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    const input = within(home).getByRole('textbox', { name: 'Short name' });
    await user.clear(input);
    await user.type(input, 'Lab{Enter}');
    const lab = await card('Claude Code · Lab');
    await user.click(within(lab).getByRole('button', { name: 'Remove account' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Remove account' }));
    await waitFor(() => expect(screen.queryByTitle('Claude Code · Lab')).not.toBeInTheDocument());
  });

  it('removes an account whose settings file cannot be read, after saying the lines stay', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[1].hooks = 'unreadable';
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('button', { name: 'Remove account' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent(
      'cannot read C:\\ai\\claude-home\\settings.json, so its alert lines stay there',
    );
    expect(dialog).not.toHaveTextContent('removes its own alert lines');
    await user.click(within(dialog).getByRole('button', { name: 'Remove account' }));
    await waitFor(() => expect(screen.queryByTitle('Claude Code · Home')).not.toBeInTheDocument());
  });

  it('offers new lines after the tool was upgraded', async () => {
    open('?ai=sample');
    mockAiSnapshot().accounts[1].hooks = 'outdated';
    render(<BobberPage />);
    const home = await card('Claude Code · Home');
    expect(home).toHaveTextContent('or your version of Claude Code');
    expect(within(home).getByRole('button', { name: /^Update lines/ })).toBeVisible();
  });

  it('updates lines with one click and the same short window', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[2].hooks = 'outdated';
    render(<BobberPage />);
    const personal = await card('Codex · Personal');
    await user.click(within(personal).getByRole('button', { name: /^Update lines/ }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Update the alert lines?' });
    expect(dialog).toHaveTextContent('marks its own lines');
    expect(within(dialog).getByLabelText('Lines to be added')).not.toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: 'Update lines' }));
    expect(installAiHooks).toHaveBeenLastCalledWith('a3', 'mock');
    await waitFor(() => expect(personal).toHaveTextContent('Alerts are on.'));
  });
});
