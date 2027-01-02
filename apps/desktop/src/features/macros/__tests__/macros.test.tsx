import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { useRef, type ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return { ...real, testAction: vi.fn(real.testAction), saveMacro: vi.fn(real.saveMacro) };
});
import * as ipc from '@/lib/ipc';
import { useActionCatalog, usePlatform } from '@/hooks/use-computer';
import { useConfig } from '@/hooks/use-solmarin';
import { strings } from '@/lib/i18n/strings';
import { MACRO_LIMITS } from '@/lib/ipc/types';
import { MacrosPage, type Draft } from '../MacrosPage';

type User = ReturnType<typeof userEvent.setup>;
function Harness({
  startNew = false,
  kept,
}: {
  startNew?: boolean;
  /** What the window keeps while the page is closed. */
  kept?: { current: Draft | null };
}): ReactElement {
  const own = useRef<Draft | null>(null);
  return (
    <MacrosPage
      config={useConfig()}
      catalog={useActionCatalog()}
      platform={usePlatform()}
      startNew={startNew}
      unfinished={kept ?? own}
    />
  );
}
const press = (user: User, name: string | RegExp) =>
  user.click(screen.getByRole('button', { name }));
const steps = () => within(screen.getByRole('list', { name: 'Steps' })).getAllByRole('listitem');
const name = () => screen.getByRole('textbox', { name: 'Name' });
const macros = async () => (await ipc.getConfig()).macros;

async function openNew(user: User): Promise<void> {
  render(<Harness />);
  await waitFor(() => expect(screen.getByRole('button', { name: 'New macro' })).toBeEnabled());
  await press(user, 'New macro');
}
async function add(user: User, step: string): Promise<void> {
  await press(user, 'Add step');
  await waitFor(() => expect(screen.getByRole('button', { name: step })).toBeEnabled());
  await press(user, step);
}

beforeEach(async () => {
  history.replaceState({}, '', '/?mock=connected');
  await ipc.resetConfig();
  vi.clearAllMocks();
});
afterEach(() => {
  vi.useRealTimers();
  history.replaceState({}, '', '/');
});

describe('macros', { timeout: 15_000 }, () => {
  it('says what a macro is and what to start from', async () => {
    const { container } = render(<Harness />);
    expect(await screen.findByRole('heading', { level: 1, name: 'Macros' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Start from' })).toBeInTheDocument();
    const { violations } = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(violations).toEqual([]);
  });

  it('saves by itself once there is something to run, and only then', async () => {
    const user = userEvent.setup();
    await openNew(user);
    await user.clear(name());
    await user.type(name(), 'Quiet{Enter}');
    expect(ipc.saveMacro).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Try it' })).toBeDisabled();
    await add(user, 'Mic');
    await waitFor(async () => expect(await macros()).toHaveLength(1));
    expect((await macros())[0]).toMatchObject({
      id: 'quiet',
      name: 'Quiet',
      steps: [{ kind: 'action', action: { kind: 'micMute' } }],
    });
    await add(user, 'Mute');
    await waitFor(async () => expect((await macros())[0]?.steps).toHaveLength(2));
    // The same macro, not a second one beside it.
    expect(await macros()).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Quiet' })).toHaveAttribute('aria-current', 'true');
  });

  it('is still there when it was begun and not saved', async () => {
    const user = userEvent.setup();
    const kept = { current: null as Draft | null };
    const visit = (startNew = false) => {
      const page = render(<Harness kept={kept} startNew={startNew} />);
      return async () => page.unmount();
    };
    let leave = visit();
    await waitFor(() => expect(screen.getByRole('button', { name: 'New macro' })).toBeEnabled());
    await press(user, 'New macro');
    await user.clear(name());
    await user.type(name(), 'Quiet');
    await leave();

    // Only a name, and so not saved. It is there again, also for a control asking for a new one.
    for (const startNew of [false, true]) {
      leave = visit(startNew);
      expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Quiet');
      await leave();
    }

    // Saved once it can run: nothing is left over, and the page opens as it always does.
    leave = visit();
    await screen.findByRole('textbox', { name: 'Name' });
    await add(user, 'Mic');
    await waitFor(() => expect(kept.current).toBeNull());
    await leave();
    leave = visit();
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Quiet');

    // A change to a saved one that is not saved yet stays too, until another one is picked.
    await user.clear(name());
    await leave();
    leave = visit();
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('');
    await press(user, 'Quiet');
    expect(name()).toHaveValue('Quiet');
    await leave();
    visit();
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Quiet');
  });

  it.each([
    ['Shortcut', 'textbox', 'Shortcut', 'Ctrl+C'],
    ['Open app', 'textbox', strings.controls.picker.target, 'notes.exe'],
    ['Mute app', 'combobox', strings.controls.picker.app, 'music'],
    [strings.controls.picker.delay, 'spinbutton', strings.controls.picker.delayMs, '750'],
  ] as const)(
    'keeps the open %s step with its text while the page is closed',
    async (step, role, label, text) => {
      const user = userEvent.setup();
      const kept = { current: null as Draft | null };
      const page = render(<Harness kept={kept} />);
      await waitFor(() => expect(screen.getByRole('button', { name: 'New macro' })).toBeEnabled());
      await press(user, 'New macro');
      await add(user, step);
      const field = screen.getByRole(role, { name: label });
      await user.clear(field);
      await user.type(field, text);
      page.unmount();

      render(<Harness kept={kept} />);
      const again = await screen.findByRole(role, { name: label });
      expect(again).toHaveDisplayValue(text);
    },
  );

  it('keeps an open step of a saved macro until the step is closed', async () => {
    const user = userEvent.setup();
    const kept = { current: null as Draft | null };
    let finish = (): void => {};
    let page = render(<Harness kept={kept} />);
    const again = (): void => {
      page.unmount();
      page = render(<Harness kept={kept} />);
    };
    const keys = () => screen.findByRole('textbox', { name: 'Shortcut' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'New macro' })).toBeEnabled());
    await press(user, 'New macro');
    const save = vi.mocked(ipc.saveMacro).getMockImplementation()!;
    vi.mocked(ipc.saveMacro).mockImplementationOnce(
      (macro) => new Promise((resolve) => (finish = () => resolve(save(macro)))),
    );
    await add(user, 'Mic');
    // The save of the step before arrives while the next one is being typed.
    await add(user, 'Shortcut');
    await user.type(await keys(), 'Ctrl+C');
    await act(async () => finish());
    again();
    expect(await keys()).toHaveValue('Ctrl+C');
    await press(user, 'Cancel');
    expect(kept.current).toBeNull();

    // With nothing open there is nothing to bring back.
    again();
    await screen.findByRole('textbox', { name: 'Name' });
    expect(screen.queryByRole('textbox', { name: 'Shortcut' })).not.toBeInTheDocument();

    // A name changed beside an open step keeps both.
    await add(user, 'Shortcut');
    await user.type(await keys(), 'Ctrl+V');
    await user.type(name(), ' two');
    again();
    expect(await keys()).toHaveValue('Ctrl+V');
    expect(name()).toHaveDisplayValue(/ two$/);
  });

  it('moves and removes steps', async () => {
    const user = userEvent.setup();
    await openNew(user);
    await add(user, 'Mic');
    await add(user, 'Next');
    expect(screen.getByRole('button', { name: 'Move step 1 earlier' })).toBeDisabled();
    await press(user, 'Move step 2 earlier');
    expect(steps()[0]).toHaveTextContent('Next track');
    await press(user, 'Remove step 1');
    await waitFor(async () => expect((await macros())[0]?.steps).toHaveLength(1));
    expect(steps()[0]).toHaveTextContent('Mic mute');
  });

  it('moves a step by keyboard and keeps focus on that step at either edge', async () => {
    const user = userEvent.setup();
    await openNew(user);
    await add(user, 'Mic');
    await add(user, 'Next');
    const moved = steps()[1];
    screen.getByRole('button', { name: 'Move step 2 earlier' }).focus();
    await user.keyboard('{Enter}');
    expect(steps()[0]).toBe(moved);
    expect(screen.getByRole('button', { name: 'Move step 1 later' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(steps()[1]).toBe(moved);
    expect(screen.getByRole('button', { name: 'Move step 2 earlier' })).toHaveFocus();
  });

  it('takes a shortcut and a wait, and changes them in place', async () => {
    const user = userEvent.setup();
    await openNew(user);
    await add(user, 'Shortcut');
    await user.type(screen.getByRole('textbox', { name: 'Shortcut' }), 'Ctrl+C');
    await press(user, 'Add');
    await waitFor(() => expect(steps()[0]).toHaveTextContent('Ctrl+C'));
    await press(user, 'Edit step 1');
    const field = screen.getByRole('textbox', { name: 'Shortcut' });
    expect(field).toHaveValue('Ctrl+C');
    await user.clear(field);
    await user.type(field, 'Ctrl+V');
    await press(user, 'Save');
    await waitFor(async () =>
      expect((await macros())[0]?.steps).toEqual([
        { kind: 'action', action: { kind: 'shortcut', keys: 'Ctrl+V' } },
      ]),
    );
  });

  it('starts from a template and saves only what the user changes', async () => {
    const user = userEvent.setup();
    render(<Harness />);
    const template = await screen.findByRole('button', { name: 'Quiet mode' });
    await waitFor(() => expect(template).toBeEnabled());
    await user.click(template);
    expect(name()).toHaveValue('Quiet mode');
    expect(steps().length).toBeGreaterThan(2);
    expect(ipc.saveMacro).not.toHaveBeenCalled();
    await user.type(name(), '!{Enter}');
    await waitFor(async () => expect((await macros())[0]?.name).toBe('Quiet mode!'));
  });

  it('stops at eight steps and never offers a macro as a step', async () => {
    const user = userEvent.setup();
    await ipc.saveMacro({
      id: 'long',
      name: 'Long',
      steps: Array.from({ length: MACRO_LIMITS.steps }, () => ({
        kind: 'action' as const,
        action: { kind: 'playPause' as const },
      })),
    });
    render(<Harness />);
    await waitFor(() => expect(steps()).toHaveLength(MACRO_LIMITS.steps));
    expect(screen.queryByRole('button', { name: 'Add step' })).not.toBeInTheDocument();
    await press(user, 'Remove step 1');
    await press(user, 'Add step');
    const palette = screen.getByRole('group', { name: 'Add step' });
    expect(within(palette).queryByRole('button', { name: /macro/i })).not.toBeInTheDocument();
  });

  it('cannot be deleted while a control uses it, and asks first otherwise', async () => {
    const user = userEvent.setup();
    const macro = {
      id: 'm',
      name: 'Standup',
      steps: [{ kind: 'action' as const, action: { kind: 'micMute' as const } }],
    };
    await ipc.saveMacro(macro);
    await ipc.setBinding('general', 'button1Press', {
      action: { kind: 'macro', id: 'm' },
      label: null,
    });
    render(<Harness />);
    expect(await screen.findByRole('button', { name: 'Delete' })).toBeDisabled();
    expect(screen.getByText(/General/)).toBeInTheDocument();
    await act(async () => void (await ipc.setBinding('general', 'button1Press', null)));
    await press(user, 'Delete');
    await press(user, 'Keep it');
    expect(await macros()).toHaveLength(1);
    await press(user, 'Delete');
    await press(user, /Standup.*\?/);
    await waitFor(async () => expect(await macros()).toHaveLength(0));
    expect(await screen.findByRole('heading', { level: 1, name: 'Macros' })).toBeInTheDocument();
  });

  it('tries it once, after a countdown when it presses keys', async () => {
    const user = userEvent.setup();
    await ipc.saveMacro({
      id: 'copy',
      name: 'Copy',
      steps: [{ kind: 'action', action: { kind: 'shortcut', keys: 'Ctrl+C' } }],
    });
    render(<Harness />);
    const button = await screen.findByRole('button', { name: 'Try it' });
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    await user.click(button);
    expect(screen.getByText('Runs in 3.')).toBeInTheDocument();
    expect(ipc.testAction).not.toHaveBeenCalled();
    await act(async () => void vi.advanceTimersByTime(3000));
    expect(ipc.testAction).toHaveBeenCalledWith({ kind: 'macro', id: 'copy' });
  });

  it('opens on a new one when a control asked for it', async () => {
    render(<Harness startNew />);
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('New macro');
  });

  it('says so when a macro cannot be saved', async () => {
    const user = userEvent.setup();
    await openNew(user);
    vi.mocked(ipc.saveMacro).mockImplementationOnce(async () => {
      throw new Error('The settings file is read-only.');
    });
    await add(user, 'Mute');
    expect(await screen.findByRole('alert')).toHaveTextContent('read-only');
  });
});
