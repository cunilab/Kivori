import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { BUOY_DISPLAYS, type BuoySettingsDto } from '@/lib/ipc/types';
import { DisplaysPage } from './DisplaysPage';
import { useUsageDisplaySettings } from './settings';

it('keeps the last display on and keeps keyboard focus on a moved row', async () => {
  const initial: BuoySettingsDto = {
    order: [...BUOY_DISPLAYS],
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
  const read = vi.spyOn(ipc, 'getBuoySettings').mockResolvedValue(initial);
  const write = vi.spyOn(ipc, 'setBuoySettings').mockImplementation(async (settings) => settings);
  function Panel() {
    const settings = useUsageDisplaySettings(true);
    return <DisplaysPage preferences={settings} connected={false} />;
  }
  try {
    const user = userEvent.setup();
    render(<Panel />);
    const clock = await screen.findByRole('switch', { name: 'Clock' });
    expect(clock).toHaveAttribute('aria-disabled', 'true');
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
