import { useState } from 'react';
import type { ReactElement } from 'react';
import { ChevronDown, Lock } from 'lucide-react';
import type { DeskStatusDto, ProfileConfigDto, ProfileId } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';

const t = strings.desk.profiles;

/** The profiles on the left: those on the knob first, the rest behind a count. */
export function ProfileList({
  profiles,
  desk,
  shown,
  onShow,
  onAdd,
}: {
  profiles: readonly ProfileConfigDto[];
  desk: DeskStatusDto | null;
  shown: ProfileId;
  onShow: (id: ProfileId) => void;
  onAdd: () => void;
}): ReactElement {
  const [open, setOpen] = useState(false);
  const inUse = (profile: ProfileConfigDto): boolean => desk?.profileId === profile.id;
  const front = profiles.filter(
    (profile) => profile.inPinCycle || profile.custom || profile.id === 'general' || inUse(profile),
  );
  const rest = profiles.filter((profile) => !front.includes(profile));
  const expanded = open || rest.some(({ id }) => id === shown);

  const item = (profile: ProfileConfigDto): ReactElement => (
    <li key={profile.id}>
      <button
        type="button"
        data-testid={`profile-${profile.id}`}
        aria-current={profile.id === shown}
        onClick={() => onShow(profile.id)}
      >
        <span>{profile.name}</span>
        {inUse(profile) ? (
          <>
            {desk?.pinned ? <Lock aria-hidden="true" /> : null}
            <span className="dot" aria-hidden="true" title={t.inUse} />
            <span className="sr-only">
              {desk?.pinned ? `${t.locked}, ` : ''}
              {t.inUse}
            </span>
          </>
        ) : null}
      </button>
    </li>
  );

  return (
    <nav className="names" data-page="desk" aria-label={t.label}>
      <ul>
        {front.map(item)}
        {rest.length > 0 ? (
          <li>
            <button
              type="button"
              className="names__more"
              aria-expanded={expanded}
              onClick={() => setOpen(!expanded)}
            >
              <span>{format(t.more, { count: rest.length })}</span>
              <ChevronDown aria-hidden="true" />
            </button>
          </li>
        ) : null}
        {expanded ? rest.map(item) : null}
        <li>
          <button type="button" className="names__more" onClick={onAdd}>
            <span>{t.add}</span>
          </button>
        </li>
      </ul>
    </nav>
  );
}
