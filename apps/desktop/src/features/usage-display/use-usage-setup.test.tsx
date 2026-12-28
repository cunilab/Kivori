import { act, renderHook } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { useUsageSetup } from './use-usage-setup';

afterEach(() => localStorage.clear());

it('starts on the first live recognition and remembers a separate setup for each model', () => {
  const { result, rerender } = renderHook(
    ({ model, connected }) => useUsageSetup(model, connected),
    { initialProps: { model: 'test-first', connected: false } },
  );
  expect(result.current.open).toBe(false);
  rerender({ model: 'test-first', connected: true });
  expect(result.current.open).toBe(true);
  rerender({ model: 'test-first', connected: false });
  expect(result.current.open).toBe(true);
  act(() => result.current.finish());
  rerender({ model: 'test-first', connected: true });
  expect(result.current.open).toBe(false);
  rerender({ model: 'test-second', connected: true });
  expect(result.current.open).toBe(true);
  act(() => result.current.finish());
  rerender({ model: 'test-first', connected: true });
  expect(result.current.open).toBe(false);
  act(() => result.current.reopen());
  expect(result.current.open).toBe(true);
});
