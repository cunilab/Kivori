import type { ReactElement, ReactNode } from 'react';
import { Button } from '@kivori/ui/components/button';
import { format, strings } from '@/lib/i18n/strings';
import type { AiHookPreviewDto } from '@/lib/ipc/types';
import { errorText, lostFile, needsRecovery } from './errors';

const t = strings.ai;

export function HookRecovery({ problem }: { problem: string | null }): ReactElement | null {
  if (!needsRecovery(problem)) return null;
  return (
    <div role="alert" className="space-y-1 text-sm wrap-anywhere text-destructive">
      <p className="font-medium">{t.recovery.title}</p>
      <p>
        {errorText(problem)}. {format(t.recovery.what, { file: lostFile(problem) })}
      </p>
    </div>
  );
}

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
    <div className="flex items-start justify-between gap-2">
      <p role="alert" className="text-sm wrap-anywhere text-destructive">
        {message}
      </p>
      <Button
        size="sm"
        variant="ghost"
        aria-label={`${t.recovery.close}: ${title}`}
        onClick={onClose}
      >
        {t.recovery.close}
      </Button>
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
