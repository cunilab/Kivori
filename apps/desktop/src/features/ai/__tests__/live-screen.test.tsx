import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Profiler } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { mockResetAi } from '@/lib/ipc/mock-ai';
import { PREVIEW_DIM } from '@/lib/ipc/types';
import { connectionFixture } from '@/test/connection';
import { BobberPage } from '../BobberPage';

const pixels = new Uint8ClampedArray(PREVIEW_DIM * PREVIEW_DIM * 4);

beforeEach(() => {
  history.replaceState({}, '', '/?ai=sample');
  mockResetAi();
});
afterEach(() => {
  history.replaceState({}, '', '/');
  vi.restoreAllMocks();
});

it.each([
  [0, 'Sea with ring'],
  [1, 'Sea with labels'],
] as const)('shows the frame the device reports and names face %s', async (face, label) => {
  vi.spyOn(ipc, 'getUsageScreen').mockResolvedValue({ layer: 0, face, taps: 0, pixels });
  render(<BobberPage connection={connectionFixture(['bobberLinkV1', 'usageScreenV1'])} />);
  expect(await screen.findByRole('img', { name: `Device screen: ${label}` })).toBeInTheDocument();
  expect(screen.getByTestId('device-line')).toHaveTextContent(`On your device now. ${label}`);
});

it('goes to a preview from a word and back to the live screen', async () => {
  vi.spyOn(ipc, 'getUsageScreen').mockResolvedValue({ layer: 0, face: 0, taps: 0, pixels });
  const user = userEvent.setup();
  render(<BobberPage connection={connectionFixture(['bobberLinkV1', 'usageScreenV1'])} />);
  await screen.findByRole('img', { name: 'Device screen: Sea with ring' });
  await user.click(await screen.findByTestId('word-agents'));
  expect(screen.queryByRole('img', { name: /^Device screen/ })).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Show the live screen' }));
  expect(screen.getByRole('img', { name: 'Device screen: Sea with ring' })).toBeInTheDocument();
});

it('explains an older connection without trying a screen request', async () => {
  const request = vi.spyOn(ipc, 'getUsageScreen');
  render(<BobberPage connection={connectionFixture(['bobberLinkV1', 'bobberDisplaysV1'])} />);
  expect(await screen.findByText('This firmware does not report the screen.')).toBeVisible();
  expect(request).not.toHaveBeenCalled();
});

it('can go back to the live screen after a reconnect during a preview', async () => {
  // Pixels come only when they are asked for, as from the app.
  const read = vi
    .spyOn(ipc, 'getUsageScreen')
    .mockImplementation(async (_generation, includePixels) => ({
      layer: 0,
      face: 0,
      taps: 0,
      pixels: includePixels ? pixels : null,
    }));
  const user = userEvent.setup();
  const first = connectionFixture(['bobberLinkV1', 'usageScreenV1']);
  const view = render(<BobberPage connection={first} />);
  await screen.findByRole('img', { name: 'Device screen: Sea with ring' });
  await user.click(await screen.findByTestId('word-agents'));
  const again = { ...first, connectionGeneration: (first.connectionGeneration ?? 0) + 1 };
  view.rerender(<BobberPage connection={again} />);
  await vi.waitFor(() => expect(read).toHaveBeenLastCalledWith(again.connectionGeneration, false));
  const back = await screen.findByRole('button', { name: 'Show the live screen' });
  expect(screen.queryByText('The device screen is unavailable right now.')).not.toBeInTheDocument();
  await user.click(back);
  expect(
    await screen.findByRole('img', { name: 'Device screen: Sea with ring' }),
  ).toBeInTheDocument();
});

it('draws a moving picture without rendering the page again', async () => {
  let frames = 0;
  vi.spyOn(ipc, 'getUsageScreen').mockImplementation(async () => {
    frames += 1;
    return {
      layer: 0,
      face: 0,
      taps: 0,
      animated: true,
      revision: frames,
      pixels: pixels.slice(),
    };
  });
  let renders = 0;
  render(
    <Profiler id="page" onRender={() => (renders += 1)}>
      <BobberPage connection={connectionFixture(['bobberLinkV1', 'usageScreenV1'])} />
    </Profiler>,
  );
  await screen.findByRole('img', { name: 'Device screen: Sea with ring' });
  // In short steps: one long `act` would put every update of its time into a single render.
  const wait = async (steps: number): Promise<void> => {
    for (let step = 0; step < steps; step += 1) {
      await act(() => new Promise((done) => setTimeout(done, 40)));
    }
  };
  // Everything else on the page has come in by now.
  await wait(8);
  const [framesBefore, rendersBefore] = [frames, renders];
  await wait(12);
  expect(frames - framesBefore).toBeGreaterThan(8);
  expect(renders - rendersBefore).toBeLessThan(3);
});
