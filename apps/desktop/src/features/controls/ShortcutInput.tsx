import { useRef, useState } from 'react';
import type { KeyboardEvent, ReactElement } from 'react';
import { format, strings } from '@/lib/i18n/strings';

const p = strings.controls.picker;

const namedKeys: Record<string, string> = {
  ' ': 'Space',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Enter: 'Enter',
  Tab: 'Tab',
  Escape: 'Escape',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
};
const shiftedKeys: Record<string, [string, string]> = {
  '!': ['Digit1', '1'],
  '@': ['Digit2', '2'],
  '#': ['Digit3', '3'],
  $: ['Digit4', '4'],
  '%': ['Digit5', '5'],
  '^': ['Digit6', '6'],
  '&': ['Digit7', '7'],
  '*': ['Digit8', '8'],
  '(': ['Digit9', '9'],
  ')': ['Digit0', '0'],
  '{': ['BracketLeft', '['],
  '}': ['BracketRight', ']'],
  '~': ['Backquote', '`'],
};

/** A shortcut as text, or as the keys pressed after "Record". */
export function ShortcutInput({
  id,
  label,
  value,
  placeholder,
  onChange,
}: {
  id: string;
  /** The field's name, to tell two recorders on one form apart. */
  label: string;
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
}): ReactElement {
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  function capture(event: KeyboardEvent<HTMLInputElement>): void {
    if (!recording) return;
    event.preventDefault();
    event.stopPropagation();
    if (['Control', 'Shift', 'Alt', 'Meta'].includes(event.key)) return;
    if (
      event.key === 'Escape' &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.shiftKey &&
      !event.metaKey
    ) {
      setRecording(false);
      setError(false);
      button.current?.focus();
      return;
    }
    const functionKey = /^F(\d{1,2})$/.exec(event.key);
    const maxFunction = /Windows/i.test(navigator.userAgent) ? 24 : 20;
    const shifted = shiftedKeys[event.key];
    const key =
      namedKeys[event.key] ??
      (/^[a-z0-9]$/i.test(event.key) || ['`', '[', ']'].includes(event.key)
        ? event.key.toUpperCase()
        : null) ??
      (event.shiftKey && shifted?.[0] === event.code ? shifted[1] : null) ??
      (functionKey && Number(functionKey[1]) >= 1 && Number(functionKey[1]) <= maxFunction
        ? event.key
        : null);
    if (!key || event.getModifierState('AltGraph')) {
      setError(true);
      return;
    }
    onChange(
      [
        event.ctrlKey && 'Ctrl',
        event.altKey && 'Alt',
        event.shiftKey && 'Shift',
        event.metaKey && 'Meta',
        key,
      ]
        .filter(Boolean)
        .join('+'),
    );
    setError(false);
    setRecording(false);
    button.current?.focus();
  }

  return (
    <>
      <div className="field__pair">
        <input
          ref={input}
          id={id}
          value={value}
          placeholder={placeholder}
          autoComplete="off"
          readOnly={recording}
          aria-describedby={recording || error ? `${id}-recording` : undefined}
          onChange={(event) => onChange(event.target.value)}
          onKeyDown={capture}
          onBlur={(event) => {
            if (event.relatedTarget !== button.current) setRecording(false);
          }}
        />
        <button
          ref={button}
          type="button"
          className="act"
          aria-label={format(p.recordFor, {
            action: recording ? p.cancelRecording : p.recordKeys,
            field: label,
          })}
          onClick={() => {
            setError(false);
            if (recording) setRecording(false);
            else {
              setRecording(true);
              input.current?.focus();
            }
          }}
        >
          {recording ? p.cancel : p.record}
        </button>
      </div>
      {recording || error ? (
        <small id={`${id}-recording`} role="status">
          {error ? p.recordUnsupported : p.recordHint}
        </small>
      ) : null}
    </>
  );
}
