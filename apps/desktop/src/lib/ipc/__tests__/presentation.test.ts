import { expect, it } from 'vitest';
import { connectionFixture } from '@/test/connection';
import { parseConnectionStatus } from '../validate';

const withPresentation = (presentation: unknown): unknown => {
  const connection = connectionFixture();
  return { ...connection, device: { ...connection.device, presentation } };
};

it('fills in what a product presentation leaves out and drops what it does not know', () => {
  const parsed = parseConnectionStatus(
    withPresentation({ displayName: 'Test dial', model: 'SLM-T2', image: 'unbundled.png' }),
  );
  expect(parsed.device?.presentation).toEqual({
    displayName: 'Test dial',
    model: 'SLM-T2',
    art: null,
    controlLayout: null,
  });
});

it.each([
  { displayName: 7, model: 'SLM-T2', art: null },
  { displayName: 'Dial', model: null },
  { displayName: 'Dial', model: 'X'.repeat(97) },
  { displayName: 'Dial', model: 'SLM-T2', art: '../art.png' },
  { displayName: 'Dial', model: 'SLM-T2', art: 4 },
  { displayName: 'Dial', model: 'SLM-T2', art: 'a'.repeat(97) },
  { displayName: 'Dial', model: 'SLM-T2', controlLayout: 'unknown-layout' },
])('refuses a malformed product presentation (%#)', (presentation) => {
  expect(() => parseConnectionStatus(withPresentation(presentation))).toThrow();
});
