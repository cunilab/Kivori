import { describe, expect, it } from 'vitest';
import { connectionFixture } from '@/test/connection';
import { mockGetConfig, mockListActionCatalog, mockDeskStatus } from '@/lib/ipc/mock';
import type { ProfileConfigDto } from '@/lib/ipc/types';
import { capsFor, isChosen } from '../caps';
import { dropTarget } from '../ControlPanel';
import {
  bindingDetail,
  bindingName,
  bindingOf,
  isPaused,
  listNames,
  screenFacts,
  screenPower,
  sendsKeys,
  shortName,
  siblings,
} from '../model';

const config = mockGetConfig();
const profile = (id: string): ProfileConfigDto => config.profiles.find((p) => p.id === id)!;
const caps = (gesture: Parameters<typeof capsFor>[0], id = 'general') =>
  capsFor(gesture, profile(id), [], mockListActionCatalog(), 'windows');

describe('what a gesture does', () => {
  it('names every binding without leaving a template open', () => {
    for (const each of config.profiles) {
      for (const gesture of ['rotate', 'press', 'hold', 'heldRotate', 'button2Hold'] as const) {
        expect(bindingName(bindingOf(each, gesture), config.macros)).not.toMatch(/^$|\{/);
      }
    }
  });

  it('puts the keys behind a label, and only then', () => {
    const spec = { kind: 'shortcut', keys: 'Ctrl+R' } as const;
    expect(bindingDetail({ spec, label: 'Reload' })).toBe('Ctrl+R');
    expect(bindingDetail({ spec, label: null })).toBeNull();
    expect(bindingName({ spec, label: null }, [])).toBe('Ctrl+R');
  });

  it('knows which actions press keys, inside a macro too', () => {
    const macro = {
      id: 'm',
      name: 'M',
      steps: [
        { kind: 'delay', ms: 100 },
        { kind: 'action', action: { kind: 'shortcut', keys: 'Ctrl+C' } },
      ],
    } as const;
    expect(sendsKeys({ kind: 'macro', id: 'm' }, [macro as never])).toBe(true);
    expect(sendsKeys({ kind: 'macro', id: 'gone' }, [macro as never])).toBe(false);
    expect(sendsKeys({ kind: 'playPause' }, [])).toBe(false);
    expect(sendsKeys({ kind: 'shortcuts', cw: 'A', ccw: 'B', label: 'x' }, [])).toBe(true);
  });

  it('groups the gestures of one control', () => {
    expect(siblings('button1Hold')).toEqual(['button1', 'button1Hold']);
    expect(siblings('heldRotate')).toHaveLength(5);
  });
});

describe('caps', () => {
  it('gives turning round caps and only rotations', () => {
    const { round, any, own, rest } = caps('rotate');
    expect(round).toBe(true);
    expect([...own, ...rest]).toEqual([]);
    expect(any.map(({ id }) => id)).not.toContain('playPause');
    expect(any.map(({ id }) => id)).not.toContain('profilePicker');
    expect(caps('heldRotate').any[0]?.id).toBe('profilePicker');
  });

  it('starts a profile with its own shortcuts and keeps the list short', () => {
    const { own, any, rest } = caps('button1', 'browser');
    expect(own.length).toBeGreaterThan(0);
    expect(own.length).toBeLessThanOrEqual(4);
    expect(own.length + any.length).toBeLessThanOrEqual(12);
    expect(rest.map(({ id }) => id)).toContain('new-macro');
  });

  it('offers no shortcut twice', () => {
    const { own, any, rest } = caps('button1', 'code');
    const ids = [...own, ...any, ...rest].map(({ id }) => id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('marks the cap of what is set now', () => {
    const { any } = caps('button2');
    const lit = any.filter((cap) => isChosen(cap, { kind: 'playPause' }));
    expect(lit.map(({ id }) => id)).toEqual(['playPause']);
    expect(any.some((cap) => isChosen(cap, null))).toBe(false);
  });

  it('says why an action cannot be used here', () => {
    const catalog = mockListActionCatalog().map((entry) =>
      entry.id === 'micMute'
        ? { ...entry, availability: 'unsupported' as const, reason: 'Not here.' }
        : entry,
    );
    const { any } = capsFor('button1', profile('general'), [], catalog, 'linux');
    expect(any.find(({ id }) => id === 'micMute')?.blocked).toBe('Not here.');
    expect(any.find(({ id }) => id === 'playPause')?.blocked).toBeUndefined();
  });
});

describe('dropping a cap', () => {
  it('lands on the same way of using the control under it', () => {
    expect(dropTarget('button3', 'button1')).toBe('button3');
    expect(dropTarget('button3', 'button1Hold')).toBe('button3Hold');
    expect(dropTarget('knob', 'doublePress')).toBe('doublePress');
    expect(dropTarget('knob', 'button1')).toBe('press');
    expect(dropTarget('screen', 'button1')).toBeNull();
    expect(dropTarget(null, 'button1')).toBeNull();
  });
});

describe('the figure’s screen', () => {
  it('is dark, offline or on as the connection is', () => {
    const connected = connectionFixture();
    expect(screenPower(null, 'disconnected', false)).toBe('dark');
    expect(screenPower(connected, 'reconnecting', false)).toBe('offline');
    expect(screenPower(connected, 'connected', false)).toBe('on');
    expect(screenPower(connected, 'connected', true)).toBe('updating');
    const pending = connectionFixture();
    pending.device!.identity = null;
    expect(screenPower(pending, 'connected', false)).toBe('starting');
  });

  it('keeps what is unknown unknown', () => {
    const facts = screenFacts(null, null, 'on', [], null);
    expect(facts).toMatchObject({ volume: null, cpu: null, ram: null, title: null });
    expect(Object.values(facts.keys)).toEqual([null, null, null]);
  });

  it('shows the volume being turned to before the computer reports it', () => {
    const desk = { ...mockDeskStatus(), volumePercent: 40 };
    expect(screenFacts(profile('general'), desk, 'on', [], 50).volume).toBe(50);
    expect(screenFacts(profile('general'), desk, 'on', [], null).volume).toBe(40);
  });
});

it('shortens names the way people say them', () => {
  expect(shortName('Solmarin Capstan')).toBe('Capstan');
  expect(shortName('Test dial')).toBe('Test dial');
  expect(listNames(['Chrome'])).toBe('Chrome');
  expect(listNames(['Chrome', 'Edge'])).toBe('Chrome and Edge');
  expect(listNames(['A', 'B', 'C', 'D', 'E', 'F'])).toMatch(/^A, B, C .*3/);
});

it('says controls are paused only when the device shows them blank', () => {
  const desk = mockDeskStatus();
  const shown = config.profiles
    .find(({ id }) => id === desk.profileId)!
    .buttons.map(({ press }) => press.deviceLabel);
  expect(isPaused(config, { ...desk, buttonLabels: shown as never })).toBe(false);
  expect(isPaused(config, { ...desk, buttonLabels: ['', '', ''] as never })).toBe(true);
});
