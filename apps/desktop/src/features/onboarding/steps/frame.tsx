import { useEffect, useRef } from 'react';
import type { ReactElement, ReactNode } from 'react';

/** One step's heading and body. The heading takes focus when the step appears. */
export function StepFrame({
  title,
  body,
  children,
}: {
  title: string;
  body?: string | undefined;
  children?: ReactNode;
}): ReactElement {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);
  return (
    <>
      <h1 ref={heading} tabIndex={-1}>
        {title}
      </h1>
      {body ? <p>{body}</p> : null}
      <div className="setup__middle">{children}</div>
    </>
  );
}
