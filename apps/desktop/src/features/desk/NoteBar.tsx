import type { ReactElement } from 'react';
import { Act, Bar } from '@/components/kivori/parts';
import { strings } from '@/lib/i18n/strings';
import type { Notice, NoticeAct } from './notice';

const t = strings.desk.notice;

/** The one message on the desk, with its next step. */
export function NoteBar({
  notice,
  busy,
  onAct,
}: {
  notice: Notice;
  busy: boolean;
  onAct: (act: NoticeAct, notice: Notice) => void;
}): ReactElement {
  return (
    <div
      className="note"
      data-testid="note"
      data-note={notice.id}
      role={notice.tone === 'bad' ? 'alert' : 'status'}
    >
      <div>
        <b>{notice.title}</b>
        {notice.body}
        {notice.progress !== undefined ? (
          <Bar label={notice.title} share={notice.progress} />
        ) : null}
        {notice.phase !== undefined ? (
          <ol className="phases">
            {t.phases.map((name, index) => (
              <li
                key={name}
                data-on={index <= (notice.phase ?? 0)}
                aria-current={index === notice.phase ? 'step' : undefined}
              >
                {name}
              </li>
            ))}
          </ol>
        ) : null}
      </div>
      {notice.acts.length > 0 ? (
        <div className="note__acts">
          {notice.acts.map(({ act, label, main }) => (
            <Act key={act} main={main} disabled={busy} onClick={() => onAct(act, notice)}>
              {label}
            </Act>
          ))}
        </div>
      ) : null}
    </div>
  );
}
