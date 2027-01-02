import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { mockGetBobberSettings } from '@/lib/ipc/mock';
import {
  BOBBER_CLOCK_FACES,
  BOBBER_DISPLAYS,
  BOBBER_USAGE_FACES,
  type BobberSettingsDto,
} from '@/lib/ipc/types';
import { DisplaysPanel, FirstDisplayChoice } from './DisplaysPanel';
import { useUsageDisplaySettings } from './settings';

it.each(['Displays', 'setup'] as const)(
  'chooses a face by picture or keyboard in %s',
  async (page) => {
    const initial = {
      ...mockGetBobberSettings(),
      usageFace: 'livingSeaB',
      clockFace: 'digital',
    } satisfies BobberSettingsDto;
    const read = vi.spyOn(ipc, 'getBobberSettings').mockResolvedValue(initial);
    const write = vi
      .spyOn(ipc, 'setBobberSettings')
      .mockImplementation(async (settings) => settings);
    function Panel() {
      const preferences = useUsageDisplaySettings(true);
      return page === 'Displays' ? (
        <DisplaysPanel preferences={preferences} connected onClose={vi.fn()} />
      ) : (
        <FirstDisplayChoice preferences={preferences} />
      );
    }
    try {
      const user = userEvent.setup();
      render(<Panel />);
      const usage = within(await screen.findByRole('radiogroup', { name: 'AI usage face' }));
      const clock = within(screen.getByRole('radiogroup', { name: 'Clock face' }));
      expect(usage.getAllByRole('radio')).toHaveLength(BOBBER_USAGE_FACES.length);
      expect(clock.getAllByRole('radio')).toHaveLength(BOBBER_CLOCK_FACES.length);
      const rings = usage.getByRole('radio', { name: 'Rings' });
      const picture = rings.closest('label')?.querySelector('img');
      expect(picture).toBeVisible();
      await user.click(picture!);
      expect(rings).toBeChecked();
      const digital = clock.getByRole('radio', { name: 'Digital' });
      digital.focus();
      await user.keyboard('{ArrowRight}');
      const hands = clock.getByRole('radio', { name: 'Hands' });
      expect(hands).toHaveFocus();
      expect(hands).toBeChecked();
      await waitFor(() =>
        expect(write).toHaveBeenLastCalledWith({
          ...initial,
          usageFace: 'rings',
          clockFace: 'hands',
        }),
      );
    } finally {
      read.mockRestore();
      write.mockRestore();
    }
  },
);

it('keeps the last display on and keeps keyboard focus on a moved row', async () => {
  const initial: BobberSettingsDto = {
    order: [...BOBBER_DISPLAYS],
    enabled: [false, true, false, false, false, false],
    usageFace: 'livingSeaB',
    clockFace: 'digital',
    hold: 'quiet',
    byItself: true,
    welcome: true,
    clockFormat: 'system',
    brightness: 2,
    volume: 40,
  };
  const read = vi.spyOn(ipc, 'getBobberSettings').mockResolvedValue(initial);
  const write = vi.spyOn(ipc, 'setBobberSettings').mockImplementation(async (settings) => settings);
  function Panel() {
    const settings = useUsageDisplaySettings(true);
    return <DisplaysPanel preferences={settings} connected={false} onClose={vi.fn()} />;
  }
  try {
    const user = userEvent.setup();
    render(<Panel />);
    const clock = await screen.findByRole('switch', { name: 'Clock' });
    expect(clock).toBeDisabled();
    const move = screen.getByRole('button', { name: 'Move Clock up' });
    move.focus();
    await user.keyboard('{Enter}');
    expect(move).toHaveFocus();
    expect(screen.getByRole('status')).toHaveTextContent('Clock moved to position 1 of 6.');
    await waitFor(() =>
      expect(write).toHaveBeenCalledWith({
        ...initial,
        order: ['clock', 'usage', 'agents', 'focus', 'music', 'load'],
      }),
    );
  } finally {
    read.mockRestore();
    write.mockRestore();
  }
});
