import type { ReactElement } from 'react';
import { Act } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import { StaleNote, useAccessibilityActions } from '../../permissions/AccessibilityActions';
import type { AccessibilityControl } from '../../permissions/use-accessibility';
import { StepFrame } from './frame';

const t = strings.onboarding.permissions;

/**
 * macOS only, and only while it is off: the one time Solmarin asks by itself during setup. Allow
 * shows the macOS prompt once and opens the Accessibility list; the step turns green and moves on
 * by itself once macOS says it is on. "Not now" (the footer's skip) never blocks setup.
 */
export function Permissions({
  accessibility,
}: {
  accessibility: AccessibilityControl;
}): ReactElement {
  const actions = useAccessibilityActions(accessibility);
  const { state } = accessibility;
  return (
    <StepFrame title={t.title} body={t.body}>
      {state !== null ? (
        <p role="status" aria-live="polite" data-state={state} className="setup__status">
          <span
            className="dot"
            data-tone={state === 'granted' ? undefined : 'wait'}
            aria-hidden="true"
          />
          {state === 'granted' ? t.granted : t.missing}
        </p>
      ) : null}
      <ol className="steps">
        {t.steps.map((step) => (
          <li key={step}>{step}</li>
        ))}
      </ol>
      {state === 'missing' ? (
        <>
          <Act main disabled={actions.busy} onClick={actions.allowAndOpen}>
            {t.allow}
          </Act>
          {accessibility.stale ? <StaleNote actions={actions} /> : null}
          <p className="small field">{t.skipNote}</p>
        </>
      ) : null}
    </StepFrame>
  );
}
