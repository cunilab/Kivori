import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  getAiSnapshot,
  installAiHooks,
  previewAiHooks,
  removeAiAccount,
  removeAiHooks,
  searchAiAccounts,
  updateAiAccount,
} from '../../../lib/ipc';
import type { AiSearchDto } from '../../../lib/ipc/types';
import { mockAiSnapshot, mockResetAi } from '../../../lib/ipc/mock-ai';
import { AiPage } from '../AiPage';
import { account } from './fixtures';

vi.mock('../../../lib/ipc', async (original) => {
  const actual = await original<typeof import('../../../lib/ipc')>();
  return {
    ...actual,
    getAiSnapshot: vi.fn(actual.getAiSnapshot),
    installAiHooks: vi.fn(actual.installAiHooks),
    previewAiHooks: vi.fn(actual.previewAiHooks),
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
const card = async (title: string): Promise<HTMLElement> => {
  const heading = await screen.findByText(title);
  return heading.closest<HTMLElement>('[data-testid^="ai-account-"]')!;
};
const violations = async (container: Element): Promise<unknown[]> =>
  (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations;

const byHand = async (user: ReturnType<typeof userEvent.setup>): Promise<void> =>
  user.click(await screen.findByRole('button', { name: 'Add by hand' }));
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
    const first = render(<AiPage />);
    expect(await screen.findByText(/found no signed-in Claude Code or Codex/)).toBeInTheDocument();
    expect(screen.getByText(/contacts its own company’s service/)).toBeInTheDocument();
    expect(searchAiAccounts).toHaveBeenCalledExactlyOnceWith(false);
    expect(screen.queryByLabelText('Short name')).not.toBeInTheDocument();
    first.unmount();

    // Opening the page again starts nothing; only the button does.
    render(<AiPage />);
    await user.click(await screen.findByRole('button', { name: 'Look again' }));
    expect(searchAiAccounts).toHaveBeenCalledTimes(2);
    expect(searchAiAccounts).toHaveBeenLastCalledWith(true);
  });

  it('shows the found accounts and names a folder it could not check', async () => {
    open('?ai=found');
    render(<AiPage />);
    expect(await card('Claude Code · Claude')).toBeVisible();
    expect(await card('Codex · Codex')).toBeVisible();
    expect(screen.getByText('C:\\ai\\claude-slow')).toBeVisible();
    expect(screen.getByText(/could not check these folders/)).toBeVisible();
    const question = screen.getByTestId('ai-alerts-question');
    expect(question).toHaveTextContent('For Claude, Codex. Off until you say yes.');
    expect(within(question).getByRole('button', { name: 'Turn on alerts' })).toBeVisible();
    expect(installAiHooks).not.toHaveBeenCalled();
  });

  it('says which folders it will not try again because of a possible charge', async () => {
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [],
      sessions: [],
      search: { ...DONE, costly: ['C:\\ai\\claude-paid'] },
    });
    open();
    render(<AiPage />);
    expect(await screen.findByText('C:\\ai\\claude-paid')).toBeVisible();
    expect(screen.getByText(/will not try again by itself/)).toBeVisible();
    expect(screen.queryByText(/found no signed-in/)).not.toBeInTheDocument();
  });

  it('turns alerts on for every found account with one button, the lines behind details', async () => {
    const user = open('?ai=found');
    render(<AiPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    let dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveAccessibleDescription(
      'Kivori uses a few lines in your settings to hear when work finishes or needs you. In Codex it also marks its own lines, and no others, as trusted.',
    );
    const lines = within(dialog).getByLabelText('Lines to be added: Claude Code · Claude');
    expect(lines).toHaveTextContent('kivori-agent-hook claude f-claude');
    expect(lines).not.toBeVisible();
    expect(dialog).not.toHaveTextContent('/hooks');
    await user.click(within(dialog).getByText('Show details'));
    expect(lines).toBeVisible();
    expect(within(dialog).getByLabelText('Lines to be added: Codex · Codex')).toHaveTextContent(
      'kivori-agent-hook codex f-codex',
    );
    expect(dialog).toHaveTextContent('.codex\\hooks.json.kivori-backup');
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
      expect(screen.getByRole('switch', { name: `Alerts: ${name}` })).toBeChecked();
      expect(await card(name)).toHaveTextContent('Alerts are on.');
      expect(await card(name)).not.toHaveTextContent('/hooks');
    }
  });

  it('shows the /hooks step only when Codex did not trust the lines', async () => {
    const user = open('?ai=found&codex=untrusted');
    render(<AiPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    const codex = await card('Codex · Codex');
    await waitFor(() => expect(codex).toHaveTextContent('Codex has not trusted'));
    expect(codex).toHaveTextContent('Open Codex, type /hooks and trust the Kivori entries.');
    expect(codex).toHaveTextContent('checks again with the next usage reading');
    expect(codex).not.toHaveTextContent('Alerts are on');
    expect(await card('Claude Code · Claude')).toHaveTextContent('Alerts are on.');
    expect(await card('Claude Code · Claude')).not.toHaveTextContent('/hooks');
  });

  it('says what is missing for each Codex account, and claims nothing it has not checked', async () => {
    const on = { provider: 'codex' as const, alertsEnabled: true, hooks: 'installed' as const };
    vi.mocked(getAiSnapshot).mockResolvedValueOnce({
      accounts: [
        account('Trusted', [], { ...on, hookTrust: 'trusted' }),
        account('Off', [], { ...on, hookTrust: 'off' }),
        account('Unknown', [], on),
        account('Heard', [], { ...on, lastEventAt: 1 }),
        account('Unread', [], { ...on, hookTrust: 'needed', usageEnabled: false }),
      ],
      sessions: [],
      search: DONE,
    });
    open();
    render(<AiPage />);
    expect(await card('Codex · Trusted')).toHaveTextContent('Alerts are on.');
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
    render(<AiPage />);
    await user.click(await screen.findByRole('switch', { name: 'Alerts: Codex · Here' }));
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
      backup: 'original-hooks.json.kivori-backup',
      lines: 'new Kivori hook',
      fingerprint: 'preview',
    });
    const user = open();
    render(<AiPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByText('Show details'));
    expect(dialog).toHaveTextContent('new Kivori hook');
    expect(dialog).toHaveTextContent('original-hooks.json.kivori-backup');
    expect(dialog).not.toHaveTextContent('the lines are already in');
  });

  it('names the file that failed and keeps the others on', async () => {
    const user = open('?ai=found');
    render(<AiPage />);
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
    expect(screen.getByRole('switch', { name: 'Alerts: Claude Code · Claude' })).toBeChecked();
    expect(screen.getByRole('switch', { name: 'Alerts: Codex · Codex' })).not.toBeChecked();
    // The question now covers only the account that is left.
    expect(screen.getByTestId('ai-alerts-question')).toHaveTextContent('For Codex.');
    vi.mocked(installAiHooks).mockImplementation(actual.installAiHooks);
  });

  it('shows a shared group before confirmation and still turns on the other account', async () => {
    const user = open('?ai=found');
    render(<AiPage />);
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
          'Another hook shares a group with a Kivori line in D:\\settings\\hooks.json',
        );
        expect(dialog).toHaveTextContent('Move the other hook to its own group');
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
    render(<AiPage />);
    await user.click(await screen.findByRole('button', { name: 'Turn on alerts' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Claude: the lines are already in settings.json.');
    expect(dialog).not.toHaveTextContent('Codex');
    await user.click(within(dialog).getByRole('button', { name: 'Turn on alerts' }));
    expect(installAiHooks).toHaveBeenCalledExactlyOnceWith('Claude', 'current');
  });

  it('adds two accounts of one tool and refuses a second use of a folder', async () => {
    const user = open();
    render(<AiPage />);
    await byHand(user);
    await user.type(screen.getByLabelText('Short name'), 'Work');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByText('Claude Code · Work')).toBeInTheDocument();

    await user.type(screen.getByLabelText('Short name'), 'Home');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('already uses that folder');

    await user.click(screen.getByRole('radio', { name: 'Another folder' }));
    expect(screen.getByText(/Set CLAUDE_CONFIG_DIR to that folder/)).toBeInTheDocument();
    await user.type(screen.getByLabelText('Full path of the folder'), 'C:\\ai\\home');
    await user.click(screen.getByRole('button', { name: 'Add account' }));
    expect(await screen.findByText('Claude Code · Home')).toBeInTheDocument();
  });

  it('keeps each account’s numbers on its own card', async () => {
    open('?ai=sample');
    render(<AiPage />);
    expect(within(await card('Claude Code · Work')).getByText('weekly: 56% left')).toBeVisible();
    expect(within(await card('Claude Code · Home')).getByText('weekly: 20% left')).toBeVisible();
    expect(within(await card('Codex · Side')).getByText('weekly: 0% left')).toBeVisible();
  });

  it('shows an ended window as out of date, with no percentage', async () => {
    open('?ai=ended');
    render(<AiPage />);
    const work = await card('Claude Code · Work');
    expect(within(work).getByText('5-hour: out of date')).toBeVisible();
    expect(work).toHaveTextContent(/reset time \S+ has passed/);
    expect(within(work).getByText('weekly: 56% left')).toBeVisible();
    expect(work).not.toHaveTextContent('5-hour: 71% left');

    const personal = await card('Codex · Personal');
    expect(within(personal).getByText('5-hour: out of date')).toBeVisible();
    expect(within(personal).getByText('weekly: out of date')).toBeVisible();
    expect(personal).not.toHaveTextContent('%');
  });

  it('shows the exact lines and backup before adding alerts, and adds only when accepted', async () => {
    const user = open('?ai=sample');
    render(<AiPage />);
    const side = await card('Codex · Side');
    const alerts = within(side).getByRole('switch', { name: 'Alerts: Codex · Side' });
    expect(alerts).not.toBeChecked();

    await user.click(alerts);
    let dialog = await screen.findByRole('alertdialog');
    expect(within(dialog).getByLabelText('Lines to be added')).toHaveTextContent(
      'kivori-agent-hook codex a4',
    );
    expect(dialog).toHaveTextContent('C:\\ai\\codex-side\\hooks.json.kivori-backup');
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
    render(<AiPage />);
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
    render(<AiPage />);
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
      render(<AiPage />);
      const personal = await card('Codex · Personal');
      const alerts = within(personal).getByRole('switch', { name: 'Alerts: Codex · Personal' });
      const trigger =
        action === 'Turn off'
          ? alerts
          : within(personal).getByRole('button', { name: 'Remove: Codex · Personal' });
      await user.click(trigger);
      const dialog = await screen.findByRole('alertdialog');
      await user.click(within(dialog).getByRole('button', { name: action }));
      const problem = await within(dialog).findByRole('alert');
      expect(problem).toHaveTextContent('D:\\settings\\hooks.json');
      expect(problem).toHaveTextContent('Move the other hook to its own group');
      expect(problem).toHaveTextContent('Alerts are still on.');
      expect(problem).not.toHaveTextContent('Turn alerts off and on again');
      if (action === 'Remove account') {
        expect(vi.mocked(removeAiAccount).mock.lastCall?.[1]).toBe(false);
      }
      await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      expect(alerts).toBeChecked();
    },
  );

  it('keeps the path of the copy on screen when the settings file could not be put back', async () => {
    vi.mocked(removeAiHooks).mockRejectedValueOnce(
      'settingsNotRestored:C:\\ai\\work\\settings.json.kivori-backup\nD:\\dotfiles\\settings.json',
    );
    const user = open('?ai=sample');
    render(<AiPage />);
    const work = await card('Claude Code · Work');
    await user.click(within(work).getByRole('switch', { name: 'Alerts: Claude Code · Work' }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Turn off' }),
    );
    const dialog = await screen.findByRole('alertdialog', { name: 'Check your settings file' });
    expect(dialog).toHaveTextContent(
      'from before are in C:\\ai\\work\\settings.json.kivori-backup. The settings file is D:\\dotfiles\\settings.json. ',
    );
    expect(dialog).toHaveTextContent('If it is missing, put the copy there');
    expect(dialog).toHaveTextContent('do not copy over it: keep both files and combine them');
    await user.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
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
    render(<AiPage />);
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
    render(<AiPage />);
    const work = await card('Claude Code · Work');
    await user.click(within(work).getByRole('switch', { name: 'Read usage: Claude Code · Work' }));
    expect(await within(work).findByText('Usage reading is off.')).toBeInTheDocument();
  });

  it('says what a reading can cost beside Read usage and before an account is added', async () => {
    const user = open('?ai=sample');
    render(<AiPage />);
    const note =
      /capped at 0\.01 USD.*normally stops\. It tries again later if the tool printed nothing, or the run began normally and never gave a result\./;
    expect(await card('Claude Code · Work')).toHaveTextContent(note);
    expect(await card('Codex · Side')).not.toHaveTextContent(note);
    await byHand(user);
    const form = screen.getByRole('button', { name: 'Add account' }).closest('form')!;
    expect(form).toHaveTextContent('Read usage starts on.');
    expect(form).toHaveTextContent(note);
    await user.click(within(form).getByRole('radio', { name: 'Codex' }));
    expect(form).not.toHaveTextContent(note);
  });

  it('tests an account by showing its level and a sample alert', async () => {
    const user = open('?ai=sample');
    render(<AiPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('button', { name: 'Test: Claude Code · Home' }));
    const result = await within(home).findByTestId('test-result');
    const [level, alert] = within(result).getAllByRole('img');
    expect(level).toHaveAttribute('data-tone', 'amber');
    expect(alert).toHaveAccessibleName(/^Needs you: Claude, Home, needs you/);
    expect(result).toHaveTextContent('Sample alert');
  });

  it('renames and removes an account', async () => {
    const user = open('?ai=sample');
    render(<AiPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('button', { name: 'Rename: Claude Code · Home' }));
    const input = within(home).getByRole('textbox', { name: 'Short name' });
    await user.clear(input);
    await user.type(input, 'Lab{Enter}');
    const lab = await card('Claude Code · Lab');
    await user.click(within(lab).getByRole('button', { name: 'Remove: Claude Code · Lab' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Remove account' }));
    await waitFor(() => expect(screen.queryByText('Claude Code · Lab')).not.toBeInTheDocument());
  });

  it('removes an account whose settings file cannot be read, after saying the lines stay', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[1].hooks = 'unreadable';
    render(<AiPage />);
    const home = await card('Claude Code · Home');
    await user.click(within(home).getByRole('button', { name: 'Remove: Claude Code · Home' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent(
      'cannot read C:\\ai\\claude-home\\settings.json, so its alert lines stay there',
    );
    expect(dialog).not.toHaveTextContent('removes its own alert lines');
    await user.click(within(dialog).getByRole('button', { name: 'Remove account' }));
    await waitFor(() => expect(screen.queryByText('Claude Code · Home')).not.toBeInTheDocument());
  });

  it('offers new lines after the tool was upgraded', async () => {
    open('?ai=sample');
    mockAiSnapshot().accounts[1].hooks = 'outdated';
    render(<AiPage />);
    const home = await card('Claude Code · Home');
    expect(home).toHaveTextContent('or your version of Claude Code');
    expect(within(home).getByRole('button', { name: /^Update lines/ })).toBeVisible();
  });

  it('updates lines with one click and the same short window', async () => {
    const user = open('?ai=sample');
    mockAiSnapshot().accounts[2].hooks = 'outdated';
    render(<AiPage />);
    const personal = await card('Codex · Personal');
    await user.click(within(personal).getByRole('button', { name: /^Update lines/ }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Update the alert lines?' });
    expect(dialog).toHaveTextContent('marks its own lines');
    expect(within(dialog).getByLabelText('Lines to be added')).not.toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: 'Update lines' }));
    expect(installAiHooks).toHaveBeenLastCalledWith('a3', 'mock');
    await waitFor(() => expect(personal).toHaveTextContent('Alerts are on.'));
  });

  it('previews every screen', async () => {
    const user = open('?ai=sample');
    render(<AiPage />);
    await user.click(await screen.findByRole('tab', { name: 'Buoy preview' }));
    const group = screen.getByRole('group', { name: 'Screen' });
    for (const name of [
      'Buddy level',
      'Detail',
      'All accounts',
      'Agents',
      'Needs you',
      'Finished',
      'Stopped',
      'Use next',
    ]) {
      await user.click(within(group).getByRole('button', { name }));
      expect(screen.getByRole('img').getAttribute('aria-label')).toMatch(new RegExp(`^${name}: `));
    }
    await user.click(within(group).getByRole('button', { name: 'Buddy level' }));
    expect(screen.getByRole('img')).toHaveAttribute('data-face', 'tired');
    await user.click(screen.getByRole('button', { name: 'Codex · Personal' }));
    expect(screen.getByRole('img')).toHaveAttribute('data-face', 'alarmed');
  });

  it('has no axe violations on either tab', async () => {
    const user = open('?ai=sample');
    const { container } = render(<AiPage />);
    await screen.findByText('Claude Code · Work');
    expect(await violations(container)).toEqual([]);
    await user.click(screen.getByRole('tab', { name: 'Buoy preview' }));
    expect(await violations(container)).toEqual([]);
  });
});
