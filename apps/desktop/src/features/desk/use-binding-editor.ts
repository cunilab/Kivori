import { useCallback, useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import type { LiveDeviceHandle } from '@/components/live-device/LiveDevice';
import type { GestureId } from '@/components/live-device/parts';
import type { ActionSpec, ConfigDto, ProfileConfigDto, RotateSpec } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { anySlotMutesMic } from '../controls/mic-warning';
import { anyProfileKeepsPicker } from '../controls/picker-warning';
import { bindingName, bindingOf, saveBinding, sendsKeys } from './model';
import { useTry, type Saying } from './use-try';

const t = strings.desk.control;

interface Change {
  gesture: GestureId;
  before: { spec: ActionSpec | RotateSpec | null; label: string | null } | null;
}

export interface BindingEditor {
  /** What to say about `gesture` of the profile being shown, if anything. */
  saying: (gesture: GestureId) => Saying | null;
  /** Saves at once; `null` puts the built-in action back. */
  save: (gesture: GestureId, next: Change['before']) => Promise<boolean>;
  undo: () => void;
  /** Runs what the gesture does once. A shortcut waits a moment first. */
  start: (gesture: GestureId) => void;
  cancel: () => void;
  countdown: number | null;
  trying: boolean;
  clear: () => void;
}

/**
 * Changing and trying what a gesture does. The figure shows each step: a saved change goes down on
 * its control, a try makes the gesture, and its result shows on the screen.
 */
export function useBindingEditor(
  config: ConfigDto | null,
  profile: ProfileConfigDto | null,
  figure: RefObject<LiveDeviceHandle | null>,
): BindingEditor {
  const [said, setSaid] = useState<{ gesture: GestureId; saying: Saying } | null>(null);
  const change = useRef<Change | null>(null);
  const { start, cancel: stop, countdown, running } = useTry();
  // A save that ends after the user moved on belongs to nothing on the page.
  const visit = useRef(0);
  const profileId = profile?.id;

  const cancel = useCallback(() => {
    stop();
    figure.current?.stopPerforming();
  }, [figure, stop]);
  const clear = useCallback(() => {
    visit.current += 1;
    cancel();
    change.current = null;
    setSaid(null);
  }, [cancel]);
  useEffect(() => clear, [clear, profileId]);

  const say = (gesture: GestureId, saying: Saying): void => setSaid({ gesture, saying });

  const store = async (
    gesture: GestureId,
    next: Change['before'],
    undoing: boolean,
  ): Promise<boolean> => {
    if (!profile || !config) return false;
    cancel();
    const mine = ++visit.current;
    const was = bindingOf(profile, gesture);
    try {
      const saved = await saveBinding(profile.id, gesture, next);
      if (mine !== visit.current) return true;
      const after = saved.profiles.find(({ id }) => id === profile.id);
      const now = after ? bindingOf(after, gesture) : null;
      const lost =
        anySlotMutesMic(config.profiles) && !anySlotMutesMic(saved.profiles)
          ? t.noMic
          : anyProfileKeepsPicker(config.profiles) && !anyProfileKeepsPicker(saved.profiles)
            ? t.noPicker
            : '';
      change.current = undoing
        ? null
        : { gesture, before: was.overridden ? { spec: was.spec, label: was.label } : null };
      const lead = undoing
        ? t.undone
        : now?.spec
          ? format(t.saved, { action: bindingName(now, saved.macros) })
          : t.cleared;
      say(gesture, { tone: 'plain', lead, rest: lost, undo: !undoing });
      figure.current?.tap(gesture);
      return true;
    } catch (error) {
      if (mine === visit.current) {
        const rest = errorText(error) || t.saveFailedBody;
        say(gesture, { tone: 'bad', lead: t.saveFailed, rest });
      }
      return false;
    }
  };

  return {
    saying: (gesture) => (said?.gesture === gesture ? said.saying : null),
    save: (gesture, next) => store(gesture, next, false),
    undo: () => {
      const last = change.current;
      if (last) void store(last.gesture, last.before, true);
    },
    start: (gesture) => {
      if (!profile || !config) return;
      const { spec } = bindingOf(profile, gesture);
      if (!spec || spec.kind === 'profilePicker') return;
      setSaid(null);
      start(spec, {
        sendsKeys: sendsKeys(spec, config.macros),
        // The figure makes the gesture while the action runs. The action never waits for a picture:
        // once a shortcut's own app is in front, this window may not be drawing at all.
        onRun: () => figure.current?.perform(gesture, () => {}),
        onDone: (saying, mark) => {
          say(gesture, saying);
          if (mark) figure.current?.result(mark);
        },
      });
    },
    cancel,
    countdown,
    trying: running,
    clear,
  };
}
