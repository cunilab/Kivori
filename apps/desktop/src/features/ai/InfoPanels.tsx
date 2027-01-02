import type { ReactElement } from 'react';
import { Act, Panel, TextAct } from '@/components/solmarin/parts';
import { strings } from '@/lib/i18n/strings';
import type { AiSearchDto } from '@/lib/ipc/types';

const t = strings.ai;

/** What goes online, and what Solmarin cannot tell. */
export function HowPanel({ onClose }: { onClose: () => void }): ReactElement {
  const { title, ...limits } = t.limits;
  return (
    <Panel title={t.online.title} onClose={onClose}>
      <p className="field">{t.online.body}</p>
      <h3>{title}</h3>
      <ul className="plain-list">
        {Object.values(limits).map((limit) => (
          <li key={limit}>{limit}</li>
        ))}
      </ul>
    </Panel>
  );
}

/** Folders a search found but did not add, by the reason. */
export function FoldersPanel({
  search,
  onAgain,
  onAdd,
  onClose,
}: {
  search: AiSearchDto;
  onAgain: () => void;
  onAdd: () => void;
  onClose: () => void;
}): ReactElement {
  const groups = [
    { folders: search.unchecked, why: t.search.unchecked },
    { folders: search.costly, why: t.search.costly },
  ].filter(({ folders }) => folders.length > 0);
  return (
    <Panel
      title={t.page.foldersTitle}
      onClose={onClose}
      foot={
        <>
          <Act main disabled={search.state === 'running'} onClick={onAgain}>
            {t.search.again}
          </Act>
          <TextAct onClick={onAdd}>{t.search.byHand}</TextAct>
        </>
      }
    >
      {groups.map(({ folders, why }) => (
        <section key={why}>
          <h3>{why}</h3>
          <ul className="paths">
            {folders.map((folder) => (
              <li key={folder}>{folder}</li>
            ))}
          </ul>
        </section>
      ))}
    </Panel>
  );
}
