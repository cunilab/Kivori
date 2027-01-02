import { useEffect, useState } from 'react';
import type { FormEvent, ReactElement } from 'react';
import { AppIcon } from '@/components/solmarin/app-icon';
import { Act, Field, Line, Panel, TextAct, Toggle } from '@/components/solmarin/parts';
import {
  assignApp,
  deleteProfile,
  renameProfile,
  resetProfile,
  setProfilePinCycle,
} from '@/lib/ipc';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import type { ConfigDto, ProfileConfigDto, StartupPlatform } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { groupApps, type AppGroup } from '../controls/app-names';

const t = strings.desk.profile;
const old = strings.controls.profileList;

/** Profiles for an agent in a terminal: no app in front can select them. */
const AGENTS = ['claudecode', 'codex', 'opencode'];

function nameProblem(name: string): string | null {
  const length = [...name.trim()].length;
  if (length === 0) return old.nameEmpty;
  return length > PROFILE_LIMITS.nameMax ? old.nameTooLong : null;
}

/** A profile's name, its place on the knob, its apps, and starting it over. */
export function ProfilePanel({
  config,
  profile,
  platform,
  note,
  onAddApp,
  onClose,
}: {
  config: ConfigDto;
  profile: ProfileConfigDto;
  platform: StartupPlatform | null;
  /** What just happened to this profile, from the panel that led here. */
  note: string | null;
  onAddApp: () => void;
  onClose: () => void;
}): ReactElement {
  const [name, setName] = useState(profile.name);
  const [ask, setAsk] = useState<'reset' | 'delete' | null>(null);
  const [say, setSay] = useState<{ bad: boolean; text: string } | null>(null);
  useEffect(() => {
    setAsk(null);
    setSay(null);
  }, [profile.id]);
  useEffect(() => setName(profile.name), [profile.id, profile.name]);

  const attempt = (work: Promise<unknown>, done?: string): void => {
    setSay(null);
    work.then(
      () => done && setSay({ bad: false, text: done }),
      (error: unknown) => setSay({ bad: true, text: `${old.failed}: ${errorText(error)}` }),
    );
  };
  const rename = (event: FormEvent): void => {
    event.preventDefault();
    if (!nameProblem(name) && name.trim() !== profile.name) {
      attempt(renameProfile(profile.id, name.trim()));
    }
  };
  /** Moves every stored id of a merged app, so no alias is left behind. */
  const removeApp = async (group: AppGroup): Promise<void> => {
    for (const id of group.ids) await assignApp('general', id);
  };

  const onKnob = config.profiles.filter(({ inPinCycle }) => inPinCycle);
  // The device holds the first few; the settings can carry more, and keep them.
  const over = onKnob.slice(PROFILE_LIMITS.pinned);
  const problem = nameProblem(name);
  const apps = groupApps(profile.apps, platform);
  const message = say ?? (note ? { bad: false, text: note } : null);

  return (
    <Panel
      title={t.title}
      sub={profile.name}
      onClose={onClose}
      foot={
        message ? (
          <p className={message.bad ? 'panel__say bad' : 'panel__say'} role="status">
            {message.text}
          </p>
        ) : null
      }
    >
      {profile.custom ? (
        <form onSubmit={rename}>
          <Field id="profile-name" label={t.name} hint={problem ?? old.nameHint} bad={!!problem}>
            <div className="field__pair">
              <input
                id="profile-name"
                value={name}
                autoComplete="off"
                aria-invalid={!!problem}
                aria-describedby="profile-name-hint"
                onChange={(event) => setName(event.target.value)}
              />
              <Act type="submit" disabled={!!problem || name.trim() === profile.name}>
                {t.saveName}
              </Act>
            </div>
          </Field>
        </form>
      ) : null}

      <Line
        id="on-device"
        title={t.onDevice}
        hint={format(t.onDeviceHint, {
          count: Math.min(onKnob.length, PROFILE_LIMITS.pinned),
          max: PROFILE_LIMITS.pinned,
        })}
      >
        <Toggle
          id="on-device"
          aria-describedby="on-device-hint"
          checked={profile.inPinCycle}
          onChange={(on) => {
            if (on && onKnob.length >= PROFILE_LIMITS.pinned) {
              setSay({ bad: true, text: format(t.full, { max: PROFILE_LIMITS.pinned }) });
              return;
            }
            attempt(setProfilePinCycle(profile.id, on));
          }}
        />
      </Line>
      {over.length > 0 ? (
        <p className="small bad" role="status" data-testid="pinned-overflow">
          {format(t.overflow, {
            max: PROFILE_LIMITS.pinned,
            names: over.map((other) => other.name).join(', '),
          })}
        </p>
      ) : onKnob.length < 2 ? (
        <p className="small">{t.onlyOne}</p>
      ) : null}

      <h3>{t.apps}</h3>
      {profile.id === 'general' ? (
        <p>{old.generalApps}</p>
      ) : (
        <>
          {AGENTS.includes(profile.id) ? <p className="small">{t.agent}</p> : null}
          {apps.length === 0 ? (
            <p className="small">{t.noAppsOption}</p>
          ) : (
            <ul aria-label={old.appsLabel}>
              {apps.map((group) => (
                <li key={group.primary} className="line" data-testid={`app-${group.primary}`}>
                  <div className="acts" style={{ gap: 9 }}>
                    <AppIcon id={group.primary} />
                    {group.name}
                  </div>
                  <TextAct
                    aria-label={format(t.removeApp, { app: group.name })}
                    onClick={() =>
                      attempt(removeApp(group), format(t.usesGeneral, { app: group.name }))
                    }
                  >
                    {t.remove}
                  </TextAct>
                </li>
              ))}
            </ul>
          )}
          <div className="acts field">
            <Act onClick={onAddApp}>{strings.desk.add.title}</Act>
          </div>
        </>
      )}

      <h3>{t.startOver}</h3>
      {ask ? (
        <div role="group" aria-label={ask === 'delete' ? t.delete : t.reset}>
          <p>
            {ask === 'delete'
              ? format(t.deleteAsk, { profile: profile.name })
              : profile.custom
                ? t.resetAskCustom
                : t.resetAsk}
          </p>
          <div className="acts field">
            <Act
              danger
              onClick={() => {
                setAsk(null);
                if (ask === 'reset') attempt(resetProfile(profile.id), t.done);
                else {
                  attempt(deleteProfile(profile.id).then(onClose));
                }
              }}
            >
              {ask === 'delete' ? old.confirmDelete : strings.controls.confirmReset}
            </Act>
            <Act onClick={() => setAsk(null)}>{t.keep}</Act>
          </div>
        </div>
      ) : (
        <div className="acts">
          <Act onClick={() => setAsk('reset')}>{t.reset}</Act>
          {profile.custom ? (
            <Act danger onClick={() => setAsk('delete')}>
              {t.delete}
            </Act>
          ) : null}
        </div>
      )}
    </Panel>
  );
}
