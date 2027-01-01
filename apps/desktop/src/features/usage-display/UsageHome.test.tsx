import { render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { connectionFixture } from '@/test/connection';
import { UsageHome } from './UsageHome';

it.each([
  [0, 'Sea with ring'],
  [1, 'Sea with labels'],
] as const)('names the reported sea face %s', async (face, label) => {
  const request = vi.spyOn(ipc, 'getUsageScreen').mockResolvedValue({
    layer: 0,
    face,
    taps: 0,
    pixels: null,
  });
  try {
    render(
      <UsageHome
        productName="Test device"
        connection={connectionFixture(['usageScreenV1'])}
        actions={[]}
        onNavigate={vi.fn()}
      />,
    );
    expect(await screen.findByText(label)).toBeVisible();
  } finally {
    request.mockRestore();
  }
});

it('explains an older connection without trying a screen request', () => {
  const screenRequest = vi.spyOn(ipc, 'getUsageScreen');
  const connection = connectionFixture(['buoyDisplaysV1']);
  try {
    render(
      <UsageHome
        productName="Test device"
        connection={connection}
        actions={[]}
        onNavigate={vi.fn()}
      />,
    );
    expect(screen.getByText('This firmware does not report the screen.')).toBeVisible();
    expect(screenRequest).not.toHaveBeenCalled();
  } finally {
    screenRequest.mockRestore();
  }
});
