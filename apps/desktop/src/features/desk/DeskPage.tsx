import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { TextAct } from '@/components/solmarin/parts';
import { SeaDesk, type SeaHandle } from '@/components/solmarin/SeaDesk';
import { ProductArt } from '@/components/solmarin/product-art';
import { LiveDevice, type LiveDeviceHandle } from '@/components/live-device/LiveDevice';
import type { LiveEvents, LiveLayout, LiveState, Say } from '@/components/live-device/engine';
import type { GestureId, PartId } from '@/components/live-device/parts';
import type { DeviceControl } from '@/components/solmarin/device-visual';
import { uiConnection } from '@/hooks/use-solmarin';
import { useMedia } from '@/hooks/use-media';
import { onKnobTurn, pinProfile, type Unlisten } from '@/lib/ipc';
import { PROFILE_LIMITS } from '@/lib/ipc/types';
import type {
  ActionCatalogEntryDto,
  AppInfoDto,
  ConfigDto,
  ConnectionStatusDto,
  DeskStatusDto,
  ProfileConfigDto,
  ProfileId,
  StartupPlatform,
} from '@/lib/ipc/types';
import { useTheme } from '@/lib/theme';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { friendlyAppName, groupApps } from '../controls/app-names';
import { AddAppPanel, giveApp } from './AddAppPanel';
import { ComputerPanel } from './ComputerPanel';
import { ControlPanel } from './ControlPanel';
import { DevicePanel } from './DevicePanel';
import { NoteBar } from './NoteBar';
import { PermissionPanel, UpdatesPanel } from './OtherPanels';
import { ProfileList } from './ProfileList';
import { ProfilePanel } from './ProfilePanel';
import { ScreenPanel } from './ScreenPanel';
import { Words } from './Words';
import { listNames, screenFacts, screenPower } from './model';
import { chosenOf, type DeskPanel } from './panel';
import { deskShot } from './shots';
import { useBindingEditor } from './use-binding-editor';
import type { Notices } from './use-notices';
import type { Product } from './use-product';
import { useVolume } from './use-volume';

const t = strings.desk;
const HISTORY = 60;
const ALL_CONTROLS: DeviceControl[] = ['knob', 'button1', 'button2', 'button3'];

type Hint = readonly [lead: string, rest: string];

const hintOf = (text: readonly string[], values: Record<string, string | number> = {}): Hint => [
  format(text[0] ?? '', values),
  format(text[1] ?? '', values),
];

/** The last minute of a number that is reported about once a second. */
function useHistory(desk: DeskStatusDto | null): readonly number[] {
  const [values, setValues] = useState<readonly number[]>([]);
  useEffect(() => {
    const now = desk?.cpuPercent;
    if (typeof now === 'number') setValues((before) => [...before, now].slice(-HISTORY));
  }, [desk]);
  return values;
}

/** Which profile the page is about, and the line that says how it relates to the one in use. */
function ProfileHead({
  profile,
  config,
  desk,
  platform,
  onShow,
  onGive,
  onEdit,
  onPin,
}: {
  profile: ProfileConfigDto;
  config: ConfigDto;
  desk: DeskStatusDto | null;
  platform: StartupPlatform | null;
  onShow: (id: ProfileId) => void;
  onGive: () => void;
  onEdit: () => void;
  onPin: (id: ProfileId | null) => void;
}): ReactElement {
  const p = t.profiles;
  const inUse = config.profiles.find(({ id }) => id === desk?.profileId) ?? null;
  const locked = desk?.pinned === true && inUse?.id === profile.id;
  const front = desk?.recentApp ?? null;
  const owned = !!front && config.profiles.some(({ apps }) => apps.includes(front.id));
  const apps = groupApps(profile.apps, platform).map(({ name }) => name);
  const frontName = front ? front.name || friendlyAppName(front.id) : '';

  const go = (to: ProfileConfigDto): ReactElement => (
    <TextAct onClick={() => onShow(to.id)}>{to.name}</TextAct>
  );
  return (
    <div className="desk-head" data-page="desk">
      <div>
        <h1 className="big-title" tabIndex={-1} data-page-title>
          {profile.name}
        </h1>
        <select
          aria-label={p.select}
          value={profile.id}
          onChange={(event) => onShow(event.target.value as ProfileId)}
        >
          {config.profiles.map(({ id, name }) => (
            <option key={id} value={id}>
              {id === inUse?.id ? format(p.inUseOption, { name }) : name}
            </option>
          ))}
        </select>
        <p>
          {profile.id === 'general' ? p.everyApp : apps.length > 0 ? listNames(apps) : p.manual}
        </p>
        <p className="desk-head__use" data-testid="in-use">
          {locked ? (
            p.lockedHere
          ) : desk?.pinned && inUse ? (
            <>
              {p.lockedElsewhere} {go(inUse)}.
            </>
          ) : front && !owned && profile.id === 'general' ? (
            <TextAct onClick={onGive}>{format(p.giveOwn, { app: frontName })}</TextAct>
          ) : front && inUse && inUse.id !== profile.id ? (
            <>
              {format(p.appUses, { app: frontName })} {go(inUse)}.
            </>
          ) : null}
        </p>
      </div>
      <div className="desk-head__acts">
        {locked ? (
          <TextAct onClick={() => onPin(null)}>{p.unlock}</TextAct>
        ) : (
          <TextAct
            title={format(p.lockTitle, { name: profile.name })}
            onClick={() => onPin(profile.id)}
          >
            {p.lock}
          </TextAct>
        )}
        <TextAct onClick={onEdit}>{p.edit}</TextAct>
      </div>
    </div>
  );
}

/**
 * The product's page: the device as it is now, what each of its controls does in the shown
 * profile, and one panel for whatever is being changed. Looking at a profile never puts it in use.
 */
export function DeskPage({
  product,
  connection,
  desk,
  config,
  appInfo,
  catalog,
  platform,
  notices,
  panel,
  onPanel,
  chosen,
  onChosen,
  onNewMacro,
  onRestore,
  statusText,
}: {
  product: Product;
  connection: ConnectionStatusDto | null;
  desk: DeskStatusDto | null;
  config: ConfigDto | null;
  appInfo: AppInfoDto | null;
  catalog: ActionCatalogEntryDto[] | null;
  platform: StartupPlatform | null;
  notices: Notices;
  panel: DeskPanel | null;
  onPanel: (panel: DeskPanel | null) => void;
  /** The profile the user picked to look at; `null` follows the one in use. */
  chosen: ProfileId | null;
  onChosen: (id: ProfileId | null) => void;
  onNewMacro: () => void;
  onRestore: () => void;
  statusText: string;
}): ReactElement {
  const figure = useRef<LiveDeviceHandle>(null);
  const sea = useRef<SeaHandle>(null);
  const [layout, setLayout] = useState<LiveLayout | null>(null);
  const [lit, setLit] = useState<PartId | null>(null);
  const [said, setSaid] = useState<Hint | null>(null);
  // What just happened to a profile, shown once in its own panel.
  const [note, setNote] = useState<{ profile: ProfileId; text: string } | null>(null);
  const narrow = useMedia('(width < 640px)');
  const compactPanel = useMedia('(width < 900px)');
  const compactNotice = useMedia('(width <= 980px)');
  const notice = notices.notice;
  const message = notice !== null;
  const small = narrow || (compactPanel && panel !== null) || (compactNotice && message);
  // The real knob moves the water too, not only the knob in the picture.
  useEffect(() => {
    let stop: Unlisten | null = null;
    let gone = false;
    onKnobTurn((direction) => sea.current?.wave(direction)).then(
      (unlisten) => (gone ? unlisten() : (stop = unlisten)),
      () => {},
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, []);
  const { resolved } = useTheme();
  const history = useHistory(desk);
  const volume = useVolume(desk);

  const ui = uiConnection(connection);
  const power = screenPower(connection, ui, notices.firmware.running);
  const on = power === 'on';
  const profiles = useMemo(() => config?.profiles ?? [], [config]);
  const has = (id: ProfileId | null | undefined): id is ProfileId =>
    !!id && profiles.some((profile) => profile.id === id);
  // A profile that was deleted (or not loaded yet) falls back to the one in use, then General.
  const shown = has(chosen) ? chosen : has(desk?.profileId) ? desk.profileId : 'general';
  const profile = profiles.find(({ id }) => id === shown) ?? null;
  const editor = useBindingEditor(config, profile, figure);
  const what = chosenOf(panel);

  const facts = useMemo(
    () => screenFacts(profile, desk, power, history, volume.percent),
    [profile, desk, power, history, volume.percent],
  );
  const onKnob = useMemo(
    () => profiles.filter(({ inPinCycle }) => inPinCycle).slice(0, PROFILE_LIMITS.pinned),
    [profiles],
  );
  // Hold and turn picks a profile only where that is what this profile does with it.
  const picks = on && profile?.heldRotate.spec.kind === 'profilePicker';
  const pinnedAt = desk?.pinned ? onKnob.findIndex(({ id }) => id === desk.profileId) + 1 : 0;
  const state = useMemo<LiveState>(
    () => ({
      facts,
      shot: deskShot(what, { message, small }),
      chosen: what,
      brightness: config?.display.brightness ?? 5,
      dark: resolved === 'dark',
      profiles: picks ? [t.profiles.auto, ...onKnob.map(({ name }) => name)] : [],
      profileAt: pinnedAt,
      knobHolds: profile?.hold.action != null,
    }),
    [
      facts,
      what,
      message,
      small,
      config?.display.brightness,
      resolved,
      picks,
      onKnob,
      pinnedAt,
      profile,
    ],
  );

  // The device came to life while the page was watching: it lands on the desk.
  const wasOn = useRef<boolean | null>(null);
  useEffect(() => {
    if (wasOn.current === false && on) figure.current?.arrive();
    wasOn.current = on;
  }, [on]);
  // Another app came to the front: show what the controls do there now.
  const inUse = desk?.profileId;
  const usedBefore = useRef(inUse);
  useEffect(() => {
    if (usedBefore.current && inUse && usedBefore.current !== inUse) onChosen(null);
    usedBefore.current = inUse;
  }, [inUse, onChosen]);
  const shownBefore = useRef(shown);
  useEffect(() => {
    if (shownBefore.current !== shown) figure.current?.ripple();
    shownBefore.current = shown;
  }, [shown]);

  const show = (id: ProfileId): void => {
    setSaid(null);
    onChosen(id);
    if (panel?.kind === 'add' || panel?.kind === 'addTo') onPanel(null);
  };
  const pin = (id: ProfileId | null): void => {
    pinProfile(id).then(
      () => {
        const name = profiles.find((other) => other.id === id)?.name;
        setSaid(name ? hintOf(t.hint.locked, { name }) : hintOf(t.hint.auto));
      },
      (error: unknown) => setSaid([strings.controls.profileList.failed, errorText(error)]),
    );
  };
  const choose = (next: GestureId | 'screen'): void => {
    if (next === what) return;
    editor.clear();
    onPanel(next === 'screen' ? { kind: 'screen' } : { kind: 'control', gesture: next });
  };

  const turn = (detents: number): 'end' | null => {
    if (!profile) return null;
    if (!on) {
      setSaid(hintOf(t.hint.offline));
      return null;
    }
    const { spec, deviceLabel } = profile.rotate;
    if (spec.kind === 'shortcuts') {
      const keys = detents > 0 ? spec.cw : spec.ccw;
      setSaid(hintOf(t.hint.shortcut, { label: spec.label, keys }));
      return null;
    }
    const now = volume.turn(spec, detents);
    if (!now) {
      setSaid([deviceLabel, '']);
      return null;
    }
    figure.current?.show('volume');
    const text = !now.end ? t.hint.volume : detents > 0 ? t.hint.volumeTop : t.hint.volumeBottom;
    setSaid(hintOf(text, { name: deviceLabel, value: now.percent }));
    return now.end ? 'end' : null;
  };
  const say = (line: Say): void => {
    const h = t.hint;
    if (line.kind === 'holding') setSaid(picks ? hintOf(h.holding) : [h.holding[0]!, '']);
    else if (line.kind === 'picking') setSaid(hintOf(h.picking, { name: line.name }));
    else if (line.kind === 'cancelled') setSaid(hintOf(h.cancelled));
    else setSaid(hintOf(line.knob ? h.restart : h.heldTooLong));
  };
  const place = useCallback((next: LiveLayout) => {
    setLayout((now) => (JSON.stringify(now) === JSON.stringify(next) ? now : next));
  }, []);
  const events: LiveEvents = {
    onChoose: choose,
    onTurn: turn,
    onKnobTurn: (detents) => sea.current?.wave(detents),
    onPickProfile: (index) => {
      const picked = index > 0 ? onKnob[index - 1] : null;
      if (picked) onChosen(picked.id);
      pin(picked?.id ?? null);
    },
    onHover: setLit,
    onSay: say,
    onAway: () => panel && onPanel(null),
    onLayout: place,
  };

  const give = (): void => {
    const app = desk?.recentApp;
    if (!app || !config) return;
    giveApp(config, null, app).then(
      (given) => {
        setNote({ profile: given.profile, text: given.note });
        onChosen(given.profile);
        onPanel({ kind: 'profile' });
      },
      (error: unknown) => setSaid([strings.controls.profileList.failed, errorText(error)]),
    );
  };

  const viewName =
    on && desk
      ? strings.display.modes[desk.mode].name
      : power === 'dark'
        ? null
        : strings.desk.parts.screenOther[power === 'on' ? 'starting' : power];
  const hint: Hint =
    (volume.failed ? hintOf(t.hint.turnFailed) : said) ??
    (product.layout === null && ui === 'connected'
      ? [t.figure.neutral, '']
      : hintOf(on || ui === 'loading' ? t.hint.idle : t.hint.offline));

  const words =
    profile && config ? (
      <Words
        profile={profile}
        config={config}
        connection={connection}
        view={viewName}
        chosen={what}
        lit={lit}
        waiting={notices.accessibility.state === 'missing'}
        layout={small || product.layout === null ? null : layout}
        onChoose={choose}
        onHover={(part) => {
          setLit(part);
          figure.current?.glow(part);
        }}
      />
    ) : null;

  const close = (): void => {
    editor.clear();
    setNote(null);
    onPanel(null);
  };
  const openPanel = ((): ReactElement | null => {
    if (!panel) return null;
    switch (panel.kind) {
      case 'control':
        return profile && config ? (
          <ControlPanel
            gesture={panel.gesture}
            profile={profile}
            config={config}
            catalog={catalog}
            platform={platform}
            connection={connection}
            product={product.name}
            accessibility={notices.accessibility.state}
            editor={editor}
            figure={figure}
            onGesture={(gesture) => onPanel({ kind: 'control', gesture })}
            onNewMacro={onNewMacro}
            onAllowKeys={() => onPanel({ kind: 'permission' })}
            onClose={close}
          />
        ) : null;
      case 'screen':
        return (
          <ScreenPanel
            config={config}
            desk={desk}
            connection={connection}
            facts={facts}
            onClose={close}
          />
        );
      case 'device':
        return (
          <DevicePanel
            connection={connection}
            appInfo={appInfo}
            product={product}
            offer={notices.offer}
            status={statusText}
            onUpdates={() => onPanel({ kind: 'updates' })}
            onRestore={onRestore}
            onClose={close}
          />
        );
      case 'updates':
        return <UpdatesPanel connection={connection} onClose={close} />;
      case 'computer':
        return (
          <ComputerPanel
            desk={desk}
            product={product.name}
            volume={volume.percent}
            onTurn={(detents) => void volume.turn({ kind: 'systemVolume' }, detents)}
            onClose={close}
          />
        );
      case 'permission':
        return <PermissionPanel onClose={close} />;
      case 'profile':
        return profile && config ? (
          <ProfilePanel
            config={config}
            profile={profile}
            platform={platform}
            note={note?.profile === profile.id ? note.text : null}
            onAddApp={() => onPanel({ kind: 'addTo' })}
            onClose={close}
          />
        ) : null;
      case 'add':
      case 'addTo':
        return config ? (
          <AddAppPanel
            key={panel.kind}
            config={config}
            into={panel.kind === 'addTo' ? profile : null}
            onGiven={(id, text) => {
              setNote({ profile: id, text });
              onChosen(id);
              onPanel({ kind: 'profile' });
            }}
            onClose={close}
          />
        ) : null;
    }
  })();

  const sound =
    desk?.muted === true
      ? t.computer.soundMuted
      : volume.percent === null
        ? t.computer.soundUnknown
        : `${volume.percent}%`;
  const mics = desk?.mic.live
    ? t.computer.micLive
    : t.computer.micState[desk?.mic.muted ?? 'unknown'];

  return (
    <div className="app-body" data-page="desk" data-panel={openPanel !== null}>
      <ProfileList
        profiles={profiles}
        desk={desk}
        shown={shown}
        onShow={show}
        onAdd={() => onPanel({ kind: 'add' })}
      />
      <main className="desk" data-compact={small}>
        {profile && config ? (
          <ProfileHead
            profile={profile}
            config={config}
            desk={desk}
            platform={platform}
            onShow={show}
            onGive={give}
            onEdit={() => {
              setNote(null);
              onPanel({ kind: 'profile' });
            }}
            onPin={pin}
          />
        ) : (
          <div className="desk-head">
            <p role="status">{strings.controls.loading}</p>
          </div>
        )}
        {product.layout === 'rotary-three-button' ? (
          <LiveDevice
            ref={figure}
            label={format(t.figure.label, { product: product.name })}
            state={state}
            events={events}
            availableControls={ALL_CONTROLS}
          >
            {words}
          </LiveDevice>
        ) : (
          <div className="live-device" data-flat="true">
            <div className="live-device__flat">
              <ProductArt connection={connection} showCaption={false} />
            </div>
            {words}
          </div>
        )}
        {/* After the figure and its words, so that the water can be placed against them. */}
        <SeaDesk ref={sea} />
        {notice ? (
          <NoteBar notice={notice} busy={notices.busy} onAct={notices.act} />
        ) : (
          <p className="hint" role="status">
            <b>{hint[0]}</b> {hint[1]}
          </p>
        )}
        {!notice || notice.id === 'paused' ? (
          <button
            type="button"
            className="quiet"
            aria-expanded={panel?.kind === 'computer'}
            aria-label={format(t.computer.open, { sound, mics })}
            onClick={() => onPanel(panel?.kind === 'computer' ? null : { kind: 'computer' })}
          >
            {t.computer.sound} <b>{sound}</b> {t.computer.mics} <b>{mics}</b>
          </button>
        ) : null}
      </main>
      {openPanel}
    </div>
  );
}
