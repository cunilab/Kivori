import { describe, expect, it } from 'vitest';
import { connectionFixture } from '@/test/connection';
import { FLASH_FAILURES } from '@/lib/ipc/types';
import type { FirmwareOfferDto, FirmwareStatusDto, UpdateStatusDto } from '@/lib/ipc/types';
import { mockDeskStatus, mockGetConfig } from '@/lib/ipc/mock';
import { deskNotice, type NoticeFacts } from '../notice';

const firmware: FirmwareStatusDto = {
  available: true,
  phase: 'idle',
  message: 'Ready.',
  imageSize: 1,
  bundledVersion: '0.2.0',
  failure: null,
  advice: 'unknown',
  wrongProduct: null,
  restoreChoices: [],
};
const updates: UpdateStatusDto = {
  state: 'idle',
  currentVersion: '0.3.0',
  lastChecked: null,
  autoCheck: true,
  reason: null,
  update: null,
  progress: null,
};
const available: UpdateStatusDto = {
  ...updates,
  state: 'available',
  update: { version: '0.4.0', notes: '', date: null },
};
const offer = (kind: FirmwareOfferDto['kind']): FirmwareOfferDto => ({
  kind,
  key: 'k',
  from: '0.1.0',
  to: '0.2.0',
  product: null,
  reason: null,
});
const quiet: NoticeFacts = {
  product: 'Capstan',
  ui: 'connected',
  connection: connectionFixture(),
  desk: mockDeskStatus(),
  config: mockGetConfig(),
  firmware,
  firmwareEnded: null,
  offer: null,
  updates,
  usb: null,
  usbFix: 'idle',
  accessibility: 'notApplicable',
  firstAsk: false,
  gnome: 'notApplicable',
  keyboard: 'notApplicable',
  updatedFrom: null,
  dismissed: new Set(),
};
const say = (facts: Partial<NoticeFacts>) => deskNotice({ ...quiet, ...facts });
const offline = { ui: 'disconnected', connection: null } as const;

describe('the one message on the desk', () => {
  it('says nothing while everything works', () => {
    expect(say({})).toBeNull();
  });

  it('puts what stops the device before what can wait', () => {
    const waiting = { updates: available, offer: offer('offerOptional') };
    expect(say(waiting)?.id).toBe('app:0.4.0');
    expect(say({ ...waiting, updates })?.id).toBe('firmware:k');
    expect(say({ ...waiting, ...offline })?.id).toBe('looking');
    expect(say({ ...waiting, ...offline, usb: { denied: true, canFix: true } as never })?.id).toBe(
      'usb',
    );
    expect(say({ ...waiting, firmwareEnded: 'failed' })?.id).toBe('firmware-failed:unknown');
    expect(say({ ...waiting, firmware: { ...firmware, phase: 'flashing' } })?.id).toBe('updating');
  });

  it('shows the next one once a message is put away', () => {
    const waiting = { updates: available, offer: offer('offerOptional') };
    expect(say({ ...waiting, dismissed: new Set(['app:0.4.0']) })?.id).toBe('firmware:k');
    expect(say({ ...waiting, dismissed: new Set(['app:0.4.0', 'firmware:k']) })).toBeNull();
  });

  it('names one main step at most', () => {
    const all = [
      say({ updates: available }),
      say({ offer: offer('offerOptional') }),
      say({ ui: 'incompatible', offer: offer('required') }),
      ...FLASH_FAILURES.map((failure) =>
        say({ firmwareEnded: 'failed', firmware: { ...firmware, phase: 'failed', failure } }),
      ),
    ];
    for (const notice of all) {
      expect(notice).not.toBeNull();
      expect(notice!.acts.filter(({ main }) => main)).toHaveLength(1);
    }
  });

  it('explains each failed update and never shows the native message', () => {
    for (const failure of FLASH_FAILURES) {
      const notice = say({
        firmwareEnded: 'failed',
        firmware: { ...firmware, phase: 'failed', failure, message: 'ESP_ERR 0x107' },
      });
      expect(notice?.tone).toBe('bad');
      expect(`${notice?.title} ${notice?.body}`).not.toMatch(/ESP_ERR|\{\w+\}/);
    }
  });

  it('offers Restore only where the BOOT button helps', () => {
    const acts = (
      failure: FirmwareStatusDto['failure'],
      firmwareAction: NoticeFacts['firmwareAction'] = 'update',
    ) =>
      say({
        firmwareEnded: 'failed',
        firmwareAction,
        firmware: { ...firmware, phase: 'failed', failure },
      })!.acts.map(({ act }) => act);
    expect(acts('noDownloadMode')).toContain('restore');
    expect(acts('portBusy')).toEqual(['retryFirmware', 'dismiss']);
    expect(acts('imageUnavailable')).toEqual(['dismiss']);
    expect(acts('wrongProduct')).toEqual(['dismiss']);
    // A restore that failed is tried again as a restore, and nothing else is offered beside it.
    for (const failure of FLASH_FAILURES.filter((one) => one !== 'chooseProduct')) {
      expect(acts(failure, 'restore')).toEqual(['retryFirmware', 'dismiss']);
    }
    // This window did not start it, so it does not guess what to repeat.
    expect(acts('portBusy', null)).toEqual(['seeUpdates', 'dismiss']);
  });

  it('goes from reconnecting to a hint about the cable after three tries', () => {
    const connection = connectionFixture([], { connection: 'connecting', retryCount: 2 });
    expect(say({ ui: 'reconnecting', connection })?.id).toBe('reconnecting');
    expect(say({ ui: 'reconnecting', connection: { ...connection, retryCount: 3 } })?.id).toBe(
      'stuck',
    );
  });

  it('asks a device newer than the app for an app update, never a reflash', () => {
    const incompatible = {
      ui: 'incompatible',
      connection: connectionFixture([], { connection: 'incompatible' }),
    } as const;
    const newer = say({ ...incompatible, offer: offer('updateApp') });
    expect(newer?.id).toBe('ahead');
    expect(newer?.acts.map(({ act }) => act)).toEqual(['seeUpdates']);
    expect(say(incompatible)?.id).toBe('required');
  });

  it('asks for key presses once by itself, else only when an action needs them', () => {
    const missing = { accessibility: 'missing' } as const;
    const config = mockGetConfig();
    // Without any shortcut there is nothing that needs the permission.
    const plain = {
      ...config,
      macros: [],
      profiles: config.profiles.filter(({ id }) => id === 'general'),
    };
    expect(say({ ...missing, config: plain })).toBeNull();
    expect(say({ ...missing, config: plain, firstAsk: true })?.id).toBe('keys');
    expect(say({ ...missing, config: plain, firstAsk: true, ...offline })?.id).toBe('looking');
    expect(say({ accessibility: 'granted', firstAsk: true })).toBeNull();
  });

  it('shows a download with its size, and without one when it is not known', () => {
    const downloading: UpdateStatusDto = {
      ...available,
      state: 'downloading',
      progress: { downloaded: 1_500_000, total: 3_000_000 },
    };
    expect(say({ updates: downloading })).toMatchObject({ progress: 0.5 });
    expect(say({ updates: downloading })?.body).toContain('1.5 MB');
    expect(say({ updates: { ...downloading, progress: null } })).toMatchObject({ progress: null });
  });

  it('says that settings were recovered, and what that means', () => {
    const config = { ...mockGetConfig(), notice: 'recoveredCorrupt' as const };
    const notice = say({ config });
    expect(notice?.id).toBe('settings:recoveredCorrupt');
    expect(notice?.acts.map(({ act }) => act)).toEqual(['dismiss']);
    const newer = say({ config: { ...config, notice: 'recoveredNewerVersion' } });
    expect(newer?.acts[0]?.act).toBe('seeUpdates');
  });

  it('does not claim a backup when making it failed, and calls a migration news', () => {
    const config = mockGetConfig();
    const failed = say({ config: { ...config, notice: 'backupFailed' } });
    expect(failed?.title).toBe('Your original settings need a backup');
    expect(failed?.body).toContain('They have not been replaced');
    expect(failed?.body).not.toContain('kept a backup');
    const moved = say({ config: { ...config, notice: 'migrated' } });
    expect(moved?.tone).toBe('news');
    expect(moved?.body).toContain('Nothing was lost');
  });

  it('warns about a live microphone only after a mute was asked for', () => {
    const desk = mockDeskStatus();
    const live = {
      ...desk,
      mic: { ...desk.mic, devices: [{ name: 'Desk mic', state: 'cannotMuteLive' as const }] },
    } as typeof desk;
    expect(say({ desk: { ...live, lastAction: null } })).toBeNull();
    const muted = {
      ...live,
      lastAction: { ...desk.lastAction!, action: 'micMute' },
    } as typeof desk;
    expect(say({ desk: muted })?.body).toContain('Desk mic');
  });
});
