import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { CarryOverDto } from '../../../lib/ipc/types';

const bridge = vi.hoisted(() => ({
  get: vi.fn(),
  dismiss: vi.fn(),
  forget: vi.fn(),
  keep: vi.fn(),
  choose: vi.fn(),
}));
vi.mock('../../../lib/ipc', () => ({
  getCarryOver: bridge.get,
  dismissCarryOver: bridge.dismiss,
  forgetEarlierSettings: bridge.forget,
  keepCurrentSettings: bridge.keep,
  chooseSettings: bridge.choose,
}));

import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from '@solmarin/ui/components/alert-dialog';
import { CarryOverDialog } from '../CarryOverDialog';

const nothing: CarryOverDto = {
  oldName: 'Before',
  settings: null,
  keptFolder: 'C:/data/before',
  missingCopies: [],
  missingSettings: [],
  oldAppInstalled: false,
};

beforeEach(() => {
  bridge.get.mockReset().mockResolvedValue(nothing);
  bridge.dismiss.mockReset().mockResolvedValue(undefined);
  bridge.forget.mockReset().mockResolvedValue(nothing);
  bridge.keep.mockReset().mockResolvedValue(nothing);
  bridge.choose.mockReset().mockResolvedValue(undefined);
});

const gone = () => waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));

describe('what a person from the earlier app is told', () => {
  it('says nothing when there is nothing to tell, or the question fails', async () => {
    render(<CarryOverDialog />);
    await waitFor(() => expect(bridge.get).toHaveBeenCalled());
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();

    bridge.get.mockRejectedValue(new Error('no bridge'));
    render(<CarryOverDialog />);
    await waitFor(() => expect(bridge.get).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });

  it('says that settings did not come over yet, until it is closed', async () => {
    bridge.get.mockResolvedValue({ ...nothing, settings: 'pending' });
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Some Before settings did not come over yet');
    expect(dialog).toHaveTextContent('could not copy them and tries again the next time it starts');
    expect(dialog).toHaveTextContent('Solmarin asks you which to use');
    expect(dialog).not.toHaveTextContent('Applications');
    await userEvent.click(screen.getByRole('button', { name: 'OK' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(bridge.dismiss).toHaveBeenCalledOnce();
  });

  it('asks to remove the earlier app where it is still installed', async () => {
    bridge.get.mockResolvedValue({ ...nothing, oldAppInstalled: true });
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Before is still installed');
    expect(dialog).toHaveTextContent('move it to the Bin');
    expect(dialog).not.toHaveTextContent('did not come over');
    expect(screen.queryByRole('button', { name: 'Don’t try again' })).not.toBeInTheDocument();
  });

  it('warns when not even the mark for another try could be written', async () => {
    bridge.get.mockResolvedValue({ ...nothing, settings: 'unmarked' });
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('before you change anything');
    expect(dialog).not.toHaveTextContent('tries again the next time');
  });

  it('can be told to stop trying, and restarts only after the note is saved', async () => {
    bridge.get.mockResolvedValue({ ...nothing, settings: 'switching' });
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Your Before settings are not in use yet');
    expect(dialog).toHaveTextContent('keeps a copy in C:/data/before');
    await press('Don’t try again');
    await gone();
    expect(bridge.forget).toHaveBeenCalledOnce();
    expect(bridge.dismiss).not.toHaveBeenCalled();
  });

  it('keeps the card open when the keep-own note cannot be written', async () => {
    bridge.get.mockResolvedValue({ ...nothing, settings: 'switching' });
    bridge.forget.mockRejectedValue(new Error('disk full'));
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('Don’t try again');
    await waitFor(() => expect(screen.getByRole('alertdialog')).toBeInTheDocument());
    expect(
      await screen.findByText('Solmarin could not save that. The card stays open.'),
    ).toBeInTheDocument();
    expect(bridge.dismiss).not.toHaveBeenCalled();
  });
});

describe('a copy of the settings that is missing', () => {
  const missing: CarryOverDto = {
    ...nothing,
    settings: 'switching',
    missingCopies: ['config.json'],
  };

  it('names the file and the folder, stays open while it is missing, and ends once it is back', async () => {
    bridge.get.mockResolvedValue(missing);
    bridge.forget.mockResolvedValueOnce(missing);
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('needs config.json, and that is not in C:/data/before');
    expect(dialog).not.toHaveTextContent('found no settings');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(
      within(dialog)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual(['Keep my current settings', 'Look again', 'OK']);

    await press('Look again');
    expect(await screen.findByRole('alert')).toHaveTextContent('Not found: config.json.');
    expect(screen.getByRole('alertdialog')).toBe(dialog);

    await press('Look again');
    await gone();
    expect(bridge.forget).toHaveBeenCalledTimes(2);
    expect(bridge.keep).not.toHaveBeenCalled();
    expect(bridge.dismiss).not.toHaveBeenCalled();
  });

  it('can be closed for now, which decides nothing', async () => {
    bridge.get.mockResolvedValue(missing);
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('OK');
    await gone();
    expect(bridge.dismiss).toHaveBeenCalledOnce();
    expect(bridge.forget).not.toHaveBeenCalled();
    expect(bridge.keep).not.toHaveBeenCalled();
  });

  it('can be told to keep the current settings, and says what that means', async () => {
    bridge.get.mockResolvedValue(missing);
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('goes on with the ones it uses now');
    expect(dialog).toHaveTextContent('can’t bring the old ones back afterwards');
    await press('Keep my current settings');
    await gone();
    expect(bridge.keep).toHaveBeenCalledOnce();
    expect(bridge.forget).not.toHaveBeenCalled();
    expect(bridge.dismiss).not.toHaveBeenCalled();
  });

  it('stays open and says so when keeping them cannot be saved', async () => {
    bridge.get.mockResolvedValue(missing);
    bridge.keep.mockRejectedValue('not saved');
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    await press('Keep my current settings');
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Solmarin could not save that. The card stays open.',
    );
    expect(screen.getByRole('alertdialog')).toBe(dialog);
  });

  it('is followed by the word about the earlier app once it is ended', async () => {
    bridge.get.mockResolvedValue({ ...missing, oldAppInstalled: true });
    bridge.keep.mockResolvedValue({ ...nothing, oldAppInstalled: true });
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('Keep my current settings');
    expect(await screen.findByText('Before is still installed')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Look again' })).not.toBeInTheDocument();
    await press('OK');
    await gone();
  });

  it('says so when the copy disappears while the card is open', async () => {
    bridge.get.mockResolvedValue({ ...missing, missingCopies: [] });
    bridge.forget.mockResolvedValue(missing);
    render(<CarryOverDialog />);
    expect(await screen.findByRole('alertdialog')).toHaveTextContent('not in use yet');
    expect(screen.queryByRole('button', { name: 'Keep my current settings' })).toBeNull();
    await press('Don’t try again');
    expect(await screen.findByRole('alert')).toHaveTextContent('Not found: config.json.');
    expect(screen.getByRole('alertdialog')).toHaveTextContent('that is not in C:/data/before');
  });

  it('says that the settings in use are gone too', async () => {
    bridge.get.mockResolvedValue({ ...missing, missingSettings: ['C:/data/config.json'] });
    render(<CarryOverDialog />);
    expect(await screen.findByRole('alertdialog')).toHaveTextContent(
      'found no settings at C:/data/config.json and started without them',
    );
  });
});

describe('the question which settings to use', () => {
  const ask: CarryOverDto = { ...nothing, settings: 'ask' };

  it('says that nothing is thrown away, and where the copy goes', async () => {
    bridge.get.mockResolvedValue(ask);
    render(<CarryOverDialog />);
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Which settings should Solmarin use?');
    expect(dialog).toHaveTextContent('Nothing is thrown away');
    expect(dialog).toHaveTextContent('keeps a copy of the current ones in C:/data/before');
    expect(bridge.choose).not.toHaveBeenCalled();
  });

  it.each([
    ['Keep the current ones', false],
    ['Ask me later', null],
  ])('sends "%s" and closes', async (button, answer) => {
    bridge.get.mockResolvedValue(ask);
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press(button);
    await gone();
    expect(bridge.choose.mock.calls).toEqual([[answer]]);
    expect(bridge.dismiss).not.toHaveBeenCalled();
  });

  it('takes closing the card for no answer', async () => {
    bridge.get.mockResolvedValue(ask);
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await userEvent.keyboard('{Escape}');
    await gone();
    expect(bridge.choose.mock.calls).toEqual([[null]]);
  });

  it('chooses the earlier settings and says that the app restarts', async () => {
    bridge.get.mockResolvedValue(ask);
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('Use Before settings');
    expect(await screen.findByText('Restarting Solmarin…')).toBeInTheDocument();
    expect(bridge.choose.mock.calls).toEqual([[true]]);
  });

  it('stays open when the answer could not be saved', async () => {
    bridge.get.mockResolvedValue(ask);
    bridge.choose.mockRejectedValue('not saved');
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('Keep the current ones');
    await waitFor(() => expect(bridge.choose).toHaveBeenCalled());
    expect(screen.getByRole('alertdialog')).toHaveTextContent('Which settings');
    expect(screen.getByRole('button', { name: 'Keep the current ones' })).toBeEnabled();
  });

  it('is followed by the word about the earlier app', async () => {
    bridge.get.mockResolvedValue({ ...ask, oldAppInstalled: true });
    render(<CarryOverDialog />);
    await screen.findByRole('alertdialog');
    await press('Keep the current ones');
    expect(await screen.findByText('Before is still installed')).toBeInTheDocument();
    await press('OK');
    await gone();
  });
});

/** A card that waits its turn. The app has none now: it asks for permissions in a message. */
function NextCard() {
  const [open, setOpen] = useState(true);
  return (
    <AlertDialog open={open}>
      <AlertDialogContent data-testid="next-card">
        <AlertDialogTitle>Next</AlertDialogTitle>
        <AlertDialogDescription>Another thing to say.</AlertDialogDescription>
        <button type="button" onClick={() => setOpen(false)}>
          Not now
        </button>
      </AlertDialogContent>
    </AlertDialog>
  );
}

describe('where a second card is due', () => {
  const both = (
    <CarryOverDialog>
      <NextCard />
    </CarryOverDialog>
  );
  const open = () => screen.queryAllByRole('alertdialog', { hidden: true });

  it.each(['pending', 'ask', null] as const)(
    'shows them one after the other, each reachable (%s)',
    async (settings) => {
      bridge.get.mockResolvedValue({ ...nothing, settings, oldAppInstalled: true });
      render(both);
      for (;;) {
        // Found only when it is not hidden from the keyboard and screen readers.
        const card = await screen.findByRole('alertdialog');
        expect(open()).toHaveLength(1);
        const last = card.dataset.testid === 'next-card';
        const button = within(card).getByRole('button', {
          name: /^(OK|Not now|Ask me later)$/,
        });
        await userEvent.click(button);
        if (last) break;
        await waitFor(() => expect(card).not.toBeInTheDocument());
      }
      await gone();
      expect(bridge.dismiss).toHaveBeenCalledOnce();
    },
  );

  it('shows the waiting card when there is nothing else to tell', async () => {
    render(both);
    expect(await screen.findByRole('alertdialog')).toHaveAttribute('data-testid', 'next-card');
  });
});
