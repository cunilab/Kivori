import { beforeEach, describe, expect, it } from 'vitest';

import { mockAiSnapshot, mockPreviewAiHooks, mockResetAi } from '../mock-ai';
import { parseAiHookPreview, parseAiSnapshot } from '../validate';

beforeEach(() => {
  mockResetAi();
  window.history.replaceState({}, '', '/?ai=sample');
});

describe('AI payloads from the native side', () => {
  it('passes a whole snapshot and a hook preview through unchanged', () => {
    const snapshot = mockAiSnapshot();
    expect(parseAiSnapshot(JSON.parse(JSON.stringify(snapshot)))).toEqual(snapshot);
    const preview = mockPreviewAiHooks('a1');
    expect(parseAiHookPreview(JSON.parse(JSON.stringify(preview)))).toEqual(preview);
  });

  it('drops fields the webview has no use for, so a prompt could never reach it', () => {
    const snapshot = JSON.parse(JSON.stringify(mockAiSnapshot()));
    snapshot.sessions[0].prompt = 'secret';
    snapshot.accounts[0].token = 'secret';
    expect(JSON.stringify(parseAiSnapshot(snapshot))).not.toContain('secret');
  });

  it.each([
    ['provider', 'accounts', 'provider', 'gemini'],
    ['hook state', 'accounts', 'hooks', 'approved'],
    ['session state', 'sessions', 'state', 'thinking'],
    ['time', 'sessions', 'since', 'today'],
  ])('rejects an unknown %s', (_name, list, field, value) => {
    const snapshot = JSON.parse(JSON.stringify(mockAiSnapshot()));
    snapshot[list][0][field] = value;
    expect(() => parseAiSnapshot(snapshot)).toThrow(/Kivori:/);
  });
});
