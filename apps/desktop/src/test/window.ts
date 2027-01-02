import { act, screen, within, type BoundFunctions, type queries } from '@testing-library/react';
import { vi } from 'vitest';
import * as ipc from '@/lib/ipc';
import type { ConnectionStatusDto } from '@/lib/ipc/types';
import { connectionFixture } from './connection';

export const nav = (): BoundFunctions<typeof queries> =>
  within(screen.getByRole('navigation', { name: 'Main navigation' }));

/** The names of the pages in the top row. */
export const pageNames = (): (string | null)[] =>
  nav()
    .getAllByRole('button')
    .map((button) => button.textContent);

/** Feeds the window connection events by hand. */
export function connect(first: ConnectionStatusDto): (next: ConnectionStatusDto) => void {
  const listeners = new Set<(status: ConnectionStatusDto) => void>();
  vi.spyOn(ipc, 'getConnectionStatus').mockResolvedValue(first);
  vi.spyOn(ipc, 'onConnectionStatus').mockImplementation(async (handler) => {
    listeners.add(handler);
    return () => listeners.delete(handler);
  });
  return (next) => act(() => listeners.forEach((handler) => handler(next)));
}

/** A connected Bobber, as the catalog describes it. */
export function bobber(): ConnectionStatusDto {
  const status = connectionFixture(['bobberLinkV1', 'bobberDisplaysV1']);
  status.device!.presentation = {
    displayName: 'Solmarin Bobber',
    model: 'SLM-BR',
    art: null,
    controlLayout: null,
    desktopFeatures: ['usage-displays', 'ai-accounts', 'touch'],
  };
  return status;
}

/** Bobber's own setup was finished earlier. */
export const bobberIsSetUp = (): void =>
  localStorage.setItem('solmarin.device-setup.SLM-BR', 'true');
