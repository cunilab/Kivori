import { render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { connectionFixture } from '@/test/connection';
import { DevicePanel } from '../DevicePanel';
import type { Product } from '../use-product';

function open(layout: Product['layout'], name: string): void {
  render(
    <DevicePanel
      connection={connectionFixture([])}
      appInfo={null}
      product={{
        name,
        model: name,
        layout,
        art: null,
        features: [],
        announced: [],
        device: 'known',
        controlSetup: false,
        identifying: false,
        catalog: { list: null, failed: false, retry: vi.fn() },
      }}
      offer={null}
      status="Connected"
      onUpdates={vi.fn()}
      onRestore={vi.fn()}
      onClose={vi.fn()}
    />,
  );
}

it('tells a Bobber owner to reconnect its cable to restart the device', () => {
  open(null, 'Bobber');
  expect(screen.getByText('Unplug the device and plug it in again to restart it.')).toBeVisible();
  expect(screen.queryByText(/hold the knob/i)).not.toBeInTheDocument();
});

it('describes the knob restart on a known Capstan', () => {
  open('rotary-three-button', 'Capstan');
  expect(screen.getByText(/hold the knob for about 10 seconds/i)).toBeVisible();
});
