import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import type { ReactElement } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { connectionFixture } from '@/test/connection';
import type { CapabilityName, ConnectionStatusDto } from '@/lib/ipc/types';
import { mockGetConfig } from '@/lib/ipc/mock';
import { useProduct } from '../../desk/use-product';
import { FirmwareRunProvider } from '@/test/firmware-run';
import { Onboarding } from '../Onboarding';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/lib/ipc')>();
  return {
    ...real,
    setDisplaySettings: vi.fn(real.setDisplaySettings),
    setAsaSettings: vi.fn(real.setAsaSettings),
  };
});
import * as ipc from '@/lib/ipc';

function Setup({ connection }: { connection: ConnectionStatusDto | null }): ReactElement {
  return (
    <FirmwareRunProvider>
      <Onboarding
        connection={connection}
        config={mockGetConfig()}
        desk={null}
        product={useProduct(connection)}
        updateAvailable
        onComplete={() => Promise.resolve()}
      />
    </FirmwareRunProvider>
  );
}
const setup = (connection: ConnectionStatusDto | null) => <Setup connection={connection} />;
const next = async (user: ReturnType<typeof userEvent.setup>, name = 'Continue') => {
  await user.click(screen.getByRole('button', { name }));
};

beforeEach(async () => {
  localStorage.clear();
  history.replaceState({}, '', '/');
  await ipc.resetConfig();
  vi.clearAllMocks();
});

const LEAVE = 'Go on without it';
const dial = (capabilities: CapabilityName[]): ConnectionStatusDto => {
  const status = connectionFixture(capabilities, { connectionGeneration: 2 });
  status.device!.identity!.product = 'Test dial';
  status.device!.presentation = {
    displayName: 'Test dial',
    model: 'SLM-T2',
    art: null,
    controlLayout: null,
  };
  return status;
};

describe('capability-aware setup', () => {
  it('waits on Plug in for a session it can use, and accepts the original firmware', () => {
    const pending = connectionFixture();
    pending.device!.identity = null;
    const page = render(setup(pending));
    const waits = (text: RegExp): void => {
      expect(screen.getByText(text)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Continue' })).not.toBeInTheDocument();
      expect(screen.getByRole('button', { name: LEAVE })).toBeEnabled();
      expect(screen.queryByTestId('onboarding-update-hint')).not.toBeInTheDocument();
    };
    waits(/Reading your Solmarin’s identity/);
    const unknown = connectionFixture();
    unknown.device!.identity!.known = false;
    page.rerender(setup(unknown));
    waits(/not supported by this app/);
    page.rerender(setup(connectionFixture(['productIdentityV1'])));
    waits(/firmware needs attention/);
    const legacy = connectionFixture([]);
    legacy.device!.identity!.source = 'legacy';
    page.rerender(setup(legacy));
    expect(screen.getByRole('button', { name: 'Continue' })).toBeEnabled();
    page.rerender(setup({ ...legacy, connection: 'disconnected' }));
    expect(screen.getByRole('button', { name: LEAVE })).toBeEnabled();
  });

  it('suggests trying only the controls this device has, and shows that device', async () => {
    const user = userEvent.setup();
    const page = render(setup(connectionFixture()));
    await next(user);
    await next(user);
    await next(user);
    const tries = () => screen.queryAllByRole('listitem').map((item) => item.textContent);
    expect(tries()).toHaveLength(3);
    page.rerender(setup(dial(['productIdentityV1', 'physicalInputV1'])));
    expect(tries().join()).toMatch(/Turn the knob/);
    expect(tries().join()).not.toMatch(/Press the knob/);
    expect(screen.getByRole('img', { name: 'Test dial · SLM-T2' })).toBeInTheDocument();
    page.rerender(setup(connectionFixture(['deskStatusV1'])));
    expect(screen.getByText(/no controls to try/)).toBeInTheDocument();
    expect(
      (await axe.run(page.container, { rules: { 'color-contrast': { enabled: false } } }))
        .violations,
    ).toEqual([]);
  });

  it('marks settings this device cannot use yet, writes nothing by itself, and keeps them open', async () => {
    const user = userEvent.setup();
    const before = await ipc.getConfig();
    const page = render(setup(connectionFixture()));
    await next(user);
    await next(user);
    expect(screen.getByRole('heading', { level: 1, name: 'Make it yours' })).toBeInTheDocument();
    expect(screen.queryByText('Saved only')).not.toBeInTheDocument();
    page.rerender(setup(dial(['physicalInputV1'])));
    expect(screen.getAllByText('Saved only').length).toBeGreaterThan(0);
    page.rerender(setup(null));
    expect(ipc.setDisplaySettings).not.toHaveBeenCalled();
    expect(ipc.setAsaSettings).not.toHaveBeenCalled();
    expect(await ipc.getConfig()).toEqual(before);

    await user.selectOptions(screen.getByLabelText('When it starts, show'), 'clock');
    await user.click(screen.getByRole('button', { name: 'Playful' }));
    expect(ipc.setDisplaySettings).toHaveBeenCalledTimes(1);
    expect(ipc.setAsaSettings).toHaveBeenCalledTimes(1);
    expect((await ipc.getConfig()).profiles).toEqual(before.profiles);
  });
});
