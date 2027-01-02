import { useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { Act, Choices, Field, Panel } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import { addAiAccount } from '@/lib/ipc';
import { AI_NAME_MAX, AI_PROVIDERS, type AiProvider } from '@/lib/ipc/types';
import { signInHelp } from './AccountPanel';
import { errorText } from './errors';

const t = strings.ai.add;

/** An account the search did not find: its tool, a name and its folder. */
export function AddAccount({
  onAdded,
  onClose,
}: {
  onAdded: () => void;
  onClose: () => void;
}): ReactElement {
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
      .then(onAdded)
      .catch((error: unknown) => setProblem(errorText(error)))
      .finally(() => setBusy(false));
  };

  return (
    <Panel title={t.title} sub={t.signIn} onClose={onClose}>
      <form onSubmit={submit}>
        <div className="field">
          <span>{t.tool}</span>
          <Choices
            label={t.tool}
            options={AI_PROVIDERS.map((value) => [value, strings.ai.tool[value]] as const)}
            value={provider}
            onChange={setProvider}
          />
        </div>
        <Field id="ai-add-name" label={t.name}>
          <input
            id="ai-add-name"
            value={name}
            maxLength={AI_NAME_MAX}
            placeholder={t.namePlaceholder}
            required
            autoComplete="off"
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
        {provider === 'antigravity' ? null : (
          <div className="field">
            <span>{t.folder}</span>
            <Choices
              label={t.folder}
              options={[
                ['default', t.folderDefault],
                ['other', t.folderOther],
              ]}
              value={ownFolder ? 'other' : 'default'}
              onChange={(value) => setOwnFolder(value === 'other')}
            />
          </div>
        )}
        {customFolder ? (
          <Field id="ai-add-path" label={t.folderPath}>
            <input
              id="ai-add-path"
              value={path}
              required
              spellCheck={false}
              autoComplete="off"
              onChange={(event) => setPath(event.target.value)}
            />
          </Field>
        ) : null}
        <p className="small field">
          {signInHelp({ provider, folder: customFolder ? path : null })}
        </p>
        <p className="small field">
          {t.usageOn} {provider === 'claude' ? strings.ai.usage.cost : null}
        </p>
        {problem ? (
          <p role="alert" className="bad field">
            {problem}
          </p>
        ) : null}
        <div className="acts field">
          <Act type="submit" main disabled={busy}>
            {strings.ai.actions.add}
          </Act>
        </div>
      </form>
    </Panel>
  );
}
