import { useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { Button } from '@kivori/ui/components/button';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@kivori/ui/components/card';
import { Input } from '@kivori/ui/components/input';
import { Label } from '@kivori/ui/components/label';
import { RadioGroup, RadioGroupItem } from '@kivori/ui/components/radio-group';
import { strings } from '@/lib/i18n/strings';
import { addAiAccount } from '@/lib/ipc';
import { AI_NAME_MAX, AI_PROVIDERS, type AiProvider } from '@/lib/ipc/types';
import { signInHelp } from './AccountCard';
import { errorText } from './errors';

const t = strings.ai.add;

export function AddAccount(): ReactElement {
  const [provider, setProvider] = useState<AiProvider>('claude');
  const [name, setName] = useState('');
  const [ownFolder, setOwnFolder] = useState(false);
  const [path, setPath] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const customFolder = provider !== 'antigravity' && ownFolder;

  const submit = (event: FormEvent): void => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    addAiAccount({ provider, name, folder: customFolder ? path.trim() : null })
      .then(() => {
        setName('');
        setPath('');
        setOwnFolder(false);
      })
      .catch((error: unknown) => setProblem(errorText(error)))
      .finally(() => setBusy(false));
  };

  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle>{t.title}</CardTitle>
        <CardDescription>{t.signIn}</CardDescription>
      </CardHeader>
      <CardContent>
        <form className="flex flex-col gap-4" onSubmit={submit}>
          <fieldset className="space-y-2">
            <legend id="ai-add-tool" className="text-sm font-medium">
              {t.tool}
            </legend>
            <RadioGroup
              aria-labelledby="ai-add-tool"
              value={provider}
              onValueChange={(value) => setProvider(value as AiProvider)}
              className="flex flex-wrap gap-4"
            >
              {AI_PROVIDERS.map((value) => (
                <label key={value} className="flex items-center gap-2 text-sm">
                  <RadioGroupItem value={value} />
                  {strings.ai.tool[value]}
                </label>
              ))}
            </RadioGroup>
          </fieldset>

          <div className="space-y-1.5">
            <Label htmlFor="ai-add-name">{t.name}</Label>
            <Input
              id="ai-add-name"
              value={name}
              maxLength={AI_NAME_MAX}
              placeholder={t.namePlaceholder}
              required
              onChange={(event) => setName(event.target.value)}
              className="max-w-60"
            />
          </div>

          {provider === 'antigravity' ? null : (
            <fieldset className="space-y-2">
              <legend id="ai-add-folder" className="text-sm font-medium">
                {t.folder}
              </legend>
              <RadioGroup
                aria-labelledby="ai-add-folder"
                value={ownFolder ? 'other' : 'default'}
                onValueChange={(value) => setOwnFolder(value === 'other')}
                className="flex flex-wrap gap-4"
              >
                <label className="flex items-center gap-2 text-sm">
                  <RadioGroupItem value="default" />
                  {t.folderDefault}
                </label>
                <label className="flex items-center gap-2 text-sm">
                  <RadioGroupItem value="other" />
                  {t.folderOther}
                </label>
              </RadioGroup>
              {ownFolder ? (
                <Input
                  aria-label={t.folderPath}
                  value={path}
                  required
                  spellCheck={false}
                  placeholder={t.folderPath}
                  onChange={(event) => setPath(event.target.value)}
                />
              ) : null}
              <p className="text-sm text-muted-foreground">
                {signInHelp({ provider, folder: ownFolder ? path : null })}
              </p>
            </fieldset>
          )}
          {provider === 'antigravity' ? (
            <p className="text-sm text-muted-foreground">
              {signInHelp({ provider, folder: null })}
            </p>
          ) : null}

          {problem ? (
            <p role="alert" className="text-sm text-destructive">
              {problem}
            </p>
          ) : null}
          <p className="text-sm text-muted-foreground">
            {t.usageOn} {provider === 'claude' ? strings.ai.usage.cost : null}
          </p>
          <Button type="submit" disabled={busy} className="self-start">
            {strings.ai.actions.add}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}
