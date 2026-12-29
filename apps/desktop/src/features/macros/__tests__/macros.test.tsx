import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import type { ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return { ...real, testAction: vi.fn(real.testAction), saveMacro: vi.fn(real.saveMacro) };
});
import * as ipc from '@/lib/ipc';
import { useActionCatalog, usePlatform } from '@/hooks/use-computer';
import { useConfig } from '@/hooks/use-kivori';
import { MACRO_LIMITS } from '@/lib/ipc/types';
import { MacrosPage } from '../MacrosPage';

type User = ReturnType<typeof userEvent.setup>;
function Harness({ startNew = false }: { startNew?: boolean }): ReactElement {
  return (
    <MacrosPage
      config={useConfig()}
      catalog={useActionCatalog()}
      platform={usePlatform()}
      startNew={startNew}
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
