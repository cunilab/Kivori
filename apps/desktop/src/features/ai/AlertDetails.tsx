import type { ReactElement, ReactNode } from 'react';
import { TextAct } from '@/components/kivori/parts';
import { format, strings } from '@/lib/i18n/strings';
import type { AiHookPreviewDto } from '@/lib/ipc/types';

const t = strings.ai;

export function AlertRefusal({
  title,
  message,
  onClose,
}: {
  title: string;
  message: string;
  onClose: () => void;
}): ReactElement {
  return (
    <div className="refusal">
      <p role="alert">{message}</p>
      <TextAct aria-label={`${t.recovery.close}: ${title}`} onClick={onClose}>
        {t.recovery.close}
      </TextAct>
    </div>
  );
}

/** The exact files, copies and lines, for whoever wants them. Closed until asked for. */
export function AlertDetails({ children }: { children: ReactNode }): ReactElement {
  return (
    <details className="text-sm">
      <summary className="cursor-pointer font-medium">{t.turnOn.details}</summary>
      <div className="mt-2 space-y-3">
        {children}
        <p className="text-muted-foreground">{t.lines.what}</p>
      </div>
    </details>
  );
}

/** What is written to one settings file. */
export function AlertLines({
  preview,
  label,
}: {
  preview: AiHookPreviewDto;
  label: string;
}): ReactElement {
  if (!preview.lines) {
    return (
      <p className="wrap-anywhere text-muted-foreground">
        {format(t.lines.present, { file: preview.file })}
      </p>
    );
  }
  return (
    <>
      <p className="wrap-anywhere text-muted-foreground">
        {format(t.lines.body, { file: preview.file })}{' '}
        {preview.backup ? format(t.lines.backup, { backup: preview.backup }) : t.lines.newFile}
      </p>
      <pre
        tabIndex={0}
        aria-label={label}
        className="max-h-40 overflow-auto rounded-md bg-muted p-3 text-xs wrap-anywhere whitespace-pre-wrap"
      >
        {preview.lines}
      </pre>
    </>
  );
}
