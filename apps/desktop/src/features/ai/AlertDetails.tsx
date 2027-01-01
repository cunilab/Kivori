import type { ReactElement, ReactNode } from 'react';
import { Button } from '@kivori/ui/components/button';
import { format, strings } from '@/lib/i18n/strings';
import type { AiHookPreviewDto, AiProvider } from '@/lib/ipc/types';

const t = strings.ai;

/** What kind of thing Kivori's alerts are for a tool: its own file, or lines among others. */
export function alertFile(provider: AiProvider): 'plugin' | 'ownFile' | 'lines' {
  if (provider === 'opencode') return 'plugin';
  return provider === 'copilot' ? 'ownFile' : 'lines';
}

export function alertSetup(provider: AiProvider): string {
  return provider === 'claude' ? t.turnOn.safe : t.turnOn[provider];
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
        aria-label={`${t.actions.close}: ${title}`}
        onClick={onClose}
      >
        {t.actions.close}
      </Button>
    </div>
  );
}

/** The exact files, copies and lines, for whoever wants them. Closed until asked for. */
export function AlertDetails({
  children,
  open,
}: {
  children: ReactNode;
  open?: boolean | undefined;
}): ReactElement {
  return (
    <details className="text-sm" open={open}>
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
  provider,
}: {
  preview: AiHookPreviewDto;
  label: string;
  provider: AiProvider;
}): ReactElement {
  const kind = alertFile(provider);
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
        {format(t.lines[kind === 'lines' ? 'body' : kind], { file: preview.file })}{' '}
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
