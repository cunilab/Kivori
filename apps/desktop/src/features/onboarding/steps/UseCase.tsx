import { useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { setProfilePinCycle } from '@/lib/ipc';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import type { BuiltinProfileId, ConfigDto } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { listNames } from '../../desk/model';
import { StepFrame } from './frame';

const t = strings.onboarding.usecase;

/** Work groups and the built-in profiles each one puts on the device. */
export const USE_CASES: readonly {
  key: keyof typeof t.cases;
  name: string;
  profiles: readonly BuiltinProfileId[];
}[] = [
  {
    key: 'video',
    name: t.cases.video,
    profiles: ['capcut', 'premiere', 'aftereffects'],
  },
  {
    key: 'design',
    name: t.cases.design,
    profiles: ['photoshop', 'blender'],
  },
  {
    key: 'coding',
    name: t.cases.coding,
    profiles: ['code', 'claudecode', 'codex', 'opencode'],
  },
  {
    key: 'everyday',
    name: t.cases.everyday,
    profiles: ['browser', 'media', 'zoom', 'teams'],
  },
];

function isOn(config: ConfigDto, id: string): boolean {
  return config.profiles.some((profile) => profile.id === id && profile.inPinCycle);
}

/**
 * Chooses which built-in profiles start on the device. An answer is on only when every one of its
 * profiles is; the saved config is the only selection state.
 */
export function UseCase({ config }: { config: ConfigDto | null }): ReactElement {
  const running = useRef(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const toggle = async (useCase: (typeof USE_CASES)[number]): Promise<void> => {
    if (!config || running.current) return;
    setProblem(null);
    const selected = useCase.profiles.every((id) => isOn(config, id));
    const ids = selected
      ? [...useCase.profiles]
      : useCase.profiles.filter((id) => !isOn(config, id));
    const pinned = config.profiles.filter((profile) => profile.inPinCycle).length;
    if (!selected && pinned + ids.length > PROFILE_LIMITS.pinned) {
      setProblem(format(t.limit, { max: PROFILE_LIMITS.pinned }));
      return;
    }
    running.current = true;
    setBusy(true);
    try {
      for (const id of ids) await setProfilePinCycle(id, !selected);
    } catch {
      setProblem(t.failed);
    } finally {
      running.current = false;
      setBusy(false);
    }
  };

  const onDevice = config?.profiles.filter((profile) => profile.inPinCycle) ?? [];

  return (
    <StepFrame title={t.title} body={t.body}>
      <div className="answers">
        {USE_CASES.map((useCase) => {
          const selected = config !== null && useCase.profiles.every((id) => isOn(config, id));
          const names = (config?.profiles ?? [])
            .filter(({ id }) => (useCase.profiles as readonly string[]).includes(id))
            .map(({ name }) => name);
          return (
            <button
              key={useCase.key}
              type="button"
              role="checkbox"
              data-testid={`usecase-${useCase.key}`}
              aria-checked={selected}
              disabled={config === null || busy}
              onClick={() => void toggle(useCase)}
            >
              <b>{useCase.name}</b>
              <small>{listNames(names, 5)}</small>
            </button>
          );
        })}
      </div>
      <p className="small field" role="status">
        {problem ??
          (onDevice.length === 0
            ? t.none
            : format(t.onDevice, { names: onDevice.map((profile) => profile.name).join(', ') }))}
      </p>
    </StepFrame>
  );
}
