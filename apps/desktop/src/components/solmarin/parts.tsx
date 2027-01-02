import type { ButtonHTMLAttributes, ReactElement, ReactNode } from 'react';
import { createContext, useContext, useEffect, useLayoutEffect, useRef } from 'react';
import { X } from 'lucide-react';
import { strings } from '@/lib/i18n/strings';
import { ICON_PATHS, FILLED, type IconName } from '../live-device/icons';

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement>;

/** A button. `main` is the one step the place is about; `danger` takes something away. */
export function Act({
  main,
  danger,
  type = 'button',
  ...rest
}: ButtonProps & { main?: boolean | undefined; danger?: boolean | undefined }): ReactElement {
  return (
    <button
      type={type}
      className="act"
      data-main={main || undefined}
      data-danger={danger || undefined}
      {...rest}
    />
  );
}

/** A button that reads as part of the text. */
export function TextAct({ type = 'button', ...rest }: ButtonProps): ReactElement {
  return <button type={type} className="text-act" {...rest} />;
}

export function Toggle({
  checked,
  onChange,
  ...rest
}: Omit<ButtonProps, 'onChange'> & {
  checked: boolean;
  onChange: (on: boolean) => void;
}): ReactElement {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      className="toggle"
      onClick={() => onChange(!checked)}
      {...rest}
    />
  );
}

/** A few words to choose one of. */
export function Choices<T extends string>({
  label,
  options,
  value,
  onChange,
  disabled,
}: {
  label: string;
  options: readonly (readonly [T, string])[];
  value: T | null;
  onChange: (value: T) => void;
  disabled?: boolean | undefined;
}): ReactElement {
  return (
    <div className="choices" role="group" aria-label={label}>
      {options.map(([id, name]) => (
        <button
          key={id}
          type="button"
          aria-pressed={id === value}
          disabled={disabled}
          onClick={() => onChange(id)}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

/** One label over one field, with a line under it that turns into the reason when it is wrong. */
export function Field({
  id,
  label,
  hint,
  bad,
  children,
}: {
  id: string;
  label: string;
  hint?: ReactNode;
  bad?: boolean | undefined;
  children: ReactNode;
}): ReactElement {
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {children}
      {hint ? (
        <small id={`${id}-hint`} data-bad={bad || undefined}>
          {hint}
        </small>
      ) : null}
    </div>
  );
}

/** A setting: its name, what it means, and the control at the end. */
export function Line({
  title,
  hint,
  id,
  children,
}: {
  title: ReactNode;
  hint?: ReactNode;
  /** Ties the name to the control with this id, and the hint as `<id>-hint`. */
  id?: string | undefined;
  children?: ReactNode;
}): ReactElement {
  return (
    <div className="line">
      <div>
        {id ? <label htmlFor={id}>{title}</label> : <b>{title}</b>}
        {hint ? (
          <span className="small" id={id ? `${id}-hint` : undefined}>
            {hint}
          </span>
        ) : null}
      </div>
      {children}
    </div>
  );
}

export function hasOpenDialog(): boolean {
  return document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
}

/**
 * The open panel was not just opened but came along to the page of another product, so it takes
 * the focus only when nothing has it any more.
 */
export const CarriedPanelContext = createContext(false);

/** The panel beside the desk. It is about one thing, says which, and closes. */
export function Panel({
  title,
  sub,
  onClose,
  foot,
  children,
}: {
  title: string;
  sub?: ReactNode;
  onClose: () => void;
  foot?: ReactNode;
  children: ReactNode;
}): ReactElement {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null | undefined>(undefined);
  const carried = useRef(useContext(CarriedPanelContext));
  useLayoutEffect(() => {
    const active = document.activeElement;
    if (opener.current === undefined) {
      opener.current = active instanceof HTMLElement && active !== document.body ? active : null;
    }
    if (carried.current && active && active !== document.body) return;
    if (!hasOpenDialog()) headingRef.current?.focus({ preventScroll: true });
  }, []);
  useEffect(() => {
    return () => {
      if (hasOpenDialog()) return;
      // Something else has the focus (another panel, the page on top), so none was lost here.
      if (document.activeElement && document.activeElement !== document.body) return;
      const target = opener.current?.isConnected
        ? opener.current
        : document.querySelector<HTMLElement>('[data-page-title]');
      target?.focus({ preventScroll: true });
    };
  }, []);
  return (
    <section className="panel" aria-label={title}>
      <header>
        <div>
          <h2 ref={headingRef} tabIndex={-1} data-panel-title>
            {title}
          </h2>
          {sub ? <p className="small">{sub}</p> : null}
        </div>
        <button
          type="button"
          className="icon-act"
          aria-label={strings.desk.panel.close}
          onClick={onClose}
        >
          <X aria-hidden="true" />
        </button>
      </header>
      <div className="panel__in">{children}</div>
      {foot ? <div className="panel__foot">{foot}</div> : null}
    </section>
  );
}

/** The picture on a cap, the same one the device's screen draws. */
export function CapIcon({ name }: { name: IconName }): ReactElement {
  return (
    <svg viewBox="0 0 24 24" className="cap-icon" aria-hidden="true">
      <path
        d={ICON_PATHS[name]}
        fill={FILLED.has(name) ? 'currentColor' : 'none'}
        stroke="currentColor"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** How full something is; an unknown share is an empty track, never a zero. */
export function Bar({ share, label }: { share: number | null; label: string }): ReactElement {
  return (
    <span
      className="bar"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={share === null ? undefined : Math.round(share * 100)}
    >
      <i style={{ width: `${(share ?? 0) * 100}%` }} />
    </span>
  );
}
