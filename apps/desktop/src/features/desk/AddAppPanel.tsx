import { useEffect, useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { AppIcon } from '@/components/solmarin/app-icon';
import { Act, Field, Panel } from '@/components/solmarin/parts';
import { addCustomProfile, assignApp, listRunningApps } from '@/lib/ipc';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import type { AppRefDto, ConfigDto, ProfileConfigDto, ProfileId } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { friendlyAppName } from '../controls/app-names';

const t = strings.desk.add;
const old = strings.controls.profileList;

/**
 * Gives an app to a profile. Resolves with the profile that has it now and a line that says what
 * happened, including where the app came from.
 */
export async function giveApp(
  config: ConfigDto,
  into: ProfileConfigDto | null,
  app: AppRefDto,
): Promise<{ profile: ProfileId; note: string }> {
  const id = app.id.toLowerCase();
  const from = config.profiles.find(({ apps }) => apps.includes(id));
  const saved = into ? await assignApp(into.id, app.id) : await addCustomProfile(app.id, app.name);
  // A new profile is the last one in the list.
  const target = into ?? saved.profiles.at(-1);
  if (!target) throw new Error(old.failed);
  const name = app.name || friendlyAppName(app.id);
  const note =
    from && from.id !== target.id
      ? format(old.moved, { app: name, from: from.name, profile: target.name })
      : format(into ? old.added : old.created, { app: name, profile: target.name });
  return { profile: target.id, note };
}

/** Picks a running app, or takes a typed name, for a new profile or an existing one. */
export function AddAppPanel({
  config,
  into,
  onGiven,
  onClose,
}: {
  config: ConfigDto;
  /** The profile that gets the app; `null` makes a new one. */
  into: ProfileConfigDto | null;
  onGiven: (profile: ProfileId, note: string) => void;
  onClose: () => void;
}): ReactElement {
  const [apps, setApps] = useState<AppRefDto[] | null>(null);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    listRunningApps()
      .then((found) => active && setApps(found))
      .catch(() => active && setApps([]));
    return () => {
      active = false;
    };
  }, []);

  const custom = config.profiles.filter((profile) => profile.custom).length;
  const full = into === null && custom >= PROFILE_LIMITS.customProfiles;
  const give = (app: AppRefDto): void => {
    setBusy(true);
    setError(null);
    giveApp(config, into, app).then(
      ({ profile, note }) => onGiven(profile, note),
      (why: unknown) => {
        setBusy(false);
        setError(`${old.failed}: ${errorText(why)}`);
      },
    );
  };
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    const id = typed.trim().toLowerCase();
    if (id && !busy && !full) give({ id, name: '' });
  };

  return (
    <Panel
      title={t.title}
      sub={into ? format(t.bodyInto, { profile: into.name }) : t.bodyNew}
      onClose={onClose}
    >
      {full ? <p role="note">{old.limitReached}</p> : null}
      <h3>{t.running}</h3>
      {apps === null ? (
        <p className="small" role="status">
          {t.looking}
        </p>
      ) : apps.length === 0 ? (
        <p className="small">{t.none}</p>
      ) : (
        <ul className="apps" aria-label={t.running}>
          {apps.map((app) => {
            const owner = config.profiles.find((profile) => profile.apps.includes(app.id));
            return (
              <li key={app.id}>
                <button
                  type="button"
                  disabled={busy || full || (into !== null && owner?.id === into.id)}
                  onClick={() => give(app)}
                >
                  <AppIcon id={app.id} />
                  {app.name}
                  {owner ? <small>{format(old.inProfile, { profile: owner.name })}</small> : null}
                </button>
              </li>
            );
          })}
        </ul>
      )}
      <form onSubmit={submit} className="field">
        <Field id="app-by-name" label={t.typed} hint={old.byNameHint}>
          <div className="field__pair">
            <input
              id="app-by-name"
              value={typed}
              maxLength={128}
              autoComplete="off"
              aria-describedby="app-by-name-hint"
              onChange={(event) => setTyped(event.target.value)}
            />
            <Act type="submit" disabled={!typed.trim() || busy || full}>
              {t.add}
            </Act>
          </div>
        </Field>
      </form>
      {error ? (
        <p role="alert" className="bad field">
          {error}
        </p>
      ) : null}
      <p className="small field">
        {t.moves}{' '}
        {into ? null : format(t.count, { count: custom, max: PROFILE_LIMITS.customProfiles })}
      </p>
    </Panel>
  );
}
