import type { ReactElement } from 'react';
import { Act, Line } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import { StaleNote, useAccessibilityActions } from './AccessibilityActions';
import { useAccessibility } from './use-accessibility';

const t = strings.accessibility;

/**
 * Settings: whether macOS lets Solmarin press keys, always visible on macOS. Not allowed shows the
 * ask (and, when macOS still reads off after the user came back, the reset). Nothing on other
 * systems, where there is no such permission.
 */
export function AccessibilityStatus(): ReactElement | null {
  const accessibility = useAccessibility(true);
  const actions = useAccessibilityActions(accessibility);
  const { state } = accessibility;
  if (state !== 'granted' && state !== 'missing') return null;
  const allowed = state === 'granted';
  return (
    <div data-testid="accessibility-status" data-state={state}>
      <Line
        title={t.settings.title}
        hint={<span role="status">{allowed ? t.settings.allowed : t.settings.notAllowed}</span>}
      >
        {allowed ? null : (
          <Act main disabled={actions.busy} onClick={actions.allowAndOpen}>
            {t.allow}
          </Act>
        )}
      </Line>
      {!allowed && accessibility.stale ? <StaleNote actions={actions} /> : null}
    </div>
  );
}
