import type { ReactElement } from 'react';
import type { ConnectionStatusDto } from '@/lib/ipc/types';
import { strings } from '@/lib/i18n/strings';
import { controlSupported, sessionState } from '@/lib/device-support';
import { StepFrame } from './frame';

const t = strings.onboarding.tour;
const done = strings.onboarding.done;

/**
 * The last step: what to try, by hand or on the figure. It lists only controls this device has,
 * and says what was left open instead of claiming that all is set.
 */
export function TryIt({
  connection,
  open,
  error,
}: {
  connection: ConnectionStatusDto | null;
  open: readonly ('plug' | 'permissions')[];
  error: string | null;
}): ReactElement {
  const tries = (['rotate', 'press', 'heldRotate'] as const).filter((control) =>
    control === 'heldRotate'
      ? controlSupported(connection, 'rotate')
      : controlSupported(connection, control),
  );
  const complete = open.length === 0;
  return (
    <StepFrame title={complete ? t.title : done.openTitle} body={complete ? t.body : done.openBody}>
      {open.length > 0 ? (
        <ul className="tips" data-testid="onboarding-open-steps">
          {open.map((id) => (
            <li key={id}>{done.open[id]}</li>
          ))}
        </ul>
      ) : tries.length > 0 ? (
        <ul className="tries" aria-label={t.title}>
          {tries.map((control) => (
            <li key={control}>
              <b>{t.steps[control].name}</b>
              {t.steps[control].hint}
            </li>
          ))}
        </ul>
      ) : (
        <p>{sessionState(connection) === 'ready' ? t.noControls : t.needDevice}</p>
      )}
      {error ? (
        <p role="alert" className="bad">
          {error}
        </p>
      ) : null}
    </StepFrame>
  );
}
