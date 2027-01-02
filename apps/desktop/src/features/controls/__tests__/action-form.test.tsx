import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { getGnomeShortcutPolicy } from '@/lib/ipc/gnome';
import { strings } from '@/lib/i18n/strings';
import type { ActionSpec, RotateSpec } from '@/lib/ipc/types';
import { ActionForm, type FormKind } from '../ActionForm';

vi.mock('@/lib/ipc/gnome', () => ({ getGnomeShortcutPolicy: vi.fn() }));
const denied = 'This shortcut isn’t allowed. Try a different shortcut, such as Ctrl+Shift+T.';
beforeEach(() => {
  vi.mocked(getGnomeShortcutPolicy).mockReset();
  vi.mocked(getGnomeShortcutPolicy).mockImplementation(async (keys) =>
    ['Alt+F2', 'Ctrl+Shift+V'].includes(keys) ? denied : null,
  );
});

function form(kind: FormKind, spec: ActionSpec | RotateSpec | null, label: string | null = null) {
  const save = vi.fn().mockResolvedValue(undefined);
  render(<ActionForm kind={kind} spec={spec} label={label} onSave={save} />);
  return save;
}
const saveButton = () => screen.getByRole('button', { name: 'Save' });

describe('shortcuts this desktop does not allow', () => {
  it('shows the native reason and prevents saving a blocked chord', async () => {
    const save = form('shortcut', { kind: 'shortcut', keys: 'Alt+F2' });
    expect(await screen.findByRole('alert')).toHaveTextContent(denied);
    expect(saveButton()).toBeDisabled();
    fireEvent.submit(screen.getByRole('form'));
    expect(save).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText('Shortcut'), { target: { value: 'Ctrl+Tab' } });
    await waitFor(() => expect(saveButton()).toBeEnabled());
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('checks both directions of the knob', async () => {
    form(
      'shortcuts',
      { kind: 'shortcuts', cw: 'Ctrl+Tab', ccw: 'Ctrl+Shift+V', label: 'Tabs' },
      'Tabs',
    );
    expect(await screen.findByRole('alert')).toHaveTextContent(denied);
    expect(saveButton()).toBeDisabled();
    expect(getGnomeShortcutPolicy).toHaveBeenCalledWith('Ctrl+Tab');
    expect(getGnomeShortcutPolicy).toHaveBeenCalledWith('Ctrl+Shift+V');
  });

  it('cannot be saved while the check fails', async () => {
    vi.mocked(getGnomeShortcutPolicy).mockImplementation(async () => {
      throw new Error('disconnected');
    });
    form('shortcut', { kind: 'shortcut', keys: 'Ctrl+A' });
    expect(await screen.findByRole('alert')).toHaveTextContent(
      strings.controls.picker.shortcutPolicyUnavailable,
    );
    expect(saveButton()).toBeDisabled();
  });
});

describe('what the form saves', () => {
  it('asks for both directions and a name before two shortcuts can be saved', async () => {
    const user = userEvent.setup();
    const save = form('shortcuts', null);
    expect(saveButton()).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Turning right'), { target: { value: 'Ctrl+Tab' } });
    fireEvent.change(screen.getByLabelText('Turning left'), {
      target: { value: 'Ctrl+Shift+Tab' },
    });
    expect(saveButton()).toBeDisabled();
    await user.type(screen.getByLabelText('Name on the screen'), ' Tabs ');
    await user.click(saveButton());
    expect(save).toHaveBeenCalledWith(
      { kind: 'shortcuts', cw: 'Ctrl+Tab', ccw: 'Ctrl+Shift+Tab', label: 'Tabs' },
      'Tabs',
    );
  });

  it('refuses a name the device cannot draw and warns about one that will fade', async () => {
    const user = userEvent.setup();
    const save = form('launch', null);
    await user.type(screen.getByLabelText('Application'), 'Notes');
    const name = screen.getByLabelText('Name on the screen');
    await user.type(name, 'A name that is long');
    expect(screen.getByText(strings.controls.picker.labelFade)).toBeInTheDocument();
    expect(saveButton()).toBeEnabled();
    fireEvent.change(name, { target: { value: '🎧' } });
    expect(name).toHaveAccessibleDescription(strings.controls.picker.labelCharset);
    expect(saveButton()).toBeDisabled();
    await user.clear(name);
    await user.click(saveButton());
    expect(save).toHaveBeenCalledWith({ kind: 'launch', target: 'Notes' }, null);
  });
});
