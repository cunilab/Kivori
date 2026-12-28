import { render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import { connectionFixture } from '@/test/connection';
import { UsageHome } from './UsageHome';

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
