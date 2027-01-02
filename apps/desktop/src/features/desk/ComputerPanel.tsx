import { useState } from 'react';
import type { ReactElement } from 'react';
import { Act, Bar, CapIcon, Panel } from '@/components/solmarin/parts';
import type { IconName } from '@/components/live-device/icons';
import { Known } from '@/components/solmarin/known';
import { testAction } from '@/lib/ipc';
import type { ActionSpec, DeskStatusDto, MicDeviceState } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { errorText } from '@/lib/utils';
import { AccessibilityHelp } from '../permissions/AccessibilityHelp';

const t = strings.desk.computer;
const h = strings.home;

const MIC_TONE: Record<MicDeviceState, string | undefined> = {
  live: undefined,
  muted: 'off',
  unknown: 'off',
  cannotMuteIdle: 'off',
  cannotMuteLive: 'bad',
  cannotMuteUnknown: 'wait',
};

function IconAct({
  label,
  icon,
  onClick,
}: {
  label: string;
  icon: IconName;
  onClick: () => void;
}): ReactElement {
  return (
    <button type="button" className="icon-act" aria-label={label} title={label} onClick={onClick}>
      <CapIcon name={icon} />
    </button>
  );
}

/** What the device reads and controls on this computer, with the same actions its keys have. */
export function ComputerPanel({
  desk,
  product,
  volume,
  onTurn,
  onClose,
}: {
  desk: DeskStatusDto | null;
  product: string;
  /** The volume to show: what it is turning to, else what the computer reports. */
  volume: number | null;
  /** Moves the volume by this many steps of the knob. */
  onTurn: (detents: number) => void;
  onClose: () => void;
}): ReactElement {
  const [failed, setFailed] = useState<string | null>(null);
  const run = (action: ActionSpec): void => {
    setFailed(null);
    testAction(action).then(
      ({ result }) => result === 'error' && setFailed(strings.resultHelp.error),
      (error: unknown) => setFailed(errorText(error)),
    );
  };
  const load = (label: string, value: number | null, why: string, high: boolean): ReactElement => (
    <div className="level">
      <span>{label}</span>
      <Bar label={label} share={value === null ? null : value / 100} />
      <b className={high ? 'num bad' : 'num'}>
        <Known value={value} why={why}>
          {(known) => `${known}%`}
        </Known>
      </b>
    </div>
  );
  const last = desk?.lastAction ?? null;
  const allMuted = desk?.mic.muted === 'yes';

  return (
    <Panel title={t.title} sub={format(t.body, { product })} onClose={onClose}>
      <h3>{t.sound}</h3>
      <div className="level">
        <input
          type="range"
          min={0}
          max={100}
          step={2}
          aria-label={t.volume}
          value={volume ?? 0}
          disabled={volume === null}
          onChange={(event) => {
            const steps = Math.round((Number(event.target.value) - (volume ?? 0)) / 2);
            if (steps !== 0) onTurn(steps);
          }}
        />
        <b className="num" data-testid="desk-volume">
          <Known value={volume} why={strings.why.volume}>
            {(known) => `${known}%`}
          </Known>
        </b>
        <IconAct
          label={desk?.muted ? t.unmute : t.mute}
          icon={desk?.muted ? 'mute' : 'volume'}
          onClick={() => run({ kind: 'systemMute' })}
        />
      </div>
      <p className="small" data-testid="desk-muted">
        <Known value={desk?.muted} why={strings.why.muted}>
          {(muted) => (muted ? h.muted : h.notMuted)}
        </Known>
      </p>

      <h3>{t.microphones}</h3>
      {desk && desk.mic.devices.length > 0 ? (
        <ul data-testid="mic-devices">
          {desk.mic.devices.map((device, index) => (
            <li key={`${device.name}-${index}`} className="line">
              <div>
                <b>{device.name}</b>
              </div>
              <span className="status">
                <span className="dot" data-tone={MIC_TONE[device.state]} aria-hidden="true" />
                {h.micDeviceStates[device.state]}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p>{desk?.mic.muted === 'unknown' ? strings.why.mic : h.micNone}</p>
      )}
      {desk?.mic.live ? <p className="small">{h.micLiveHint}</p> : null}
      <div className="acts field">
        <Act
          disabled={!desk || desk.mic.devices.length === 0}
          onClick={() => run({ kind: 'micMute' })}
        >
          {allMuted ? t.unmuteAll : t.muteAll}
        </Act>
      </div>

      <h3>{t.playing}</h3>
      <div className="line">
        <div>
          <b data-testid="desk-title">
            <Known value={desk?.mediaTitle} why={strings.why.mediaText}>
              {(title) => title || h.noTitle}
            </Known>
          </b>
          <span className="small" data-testid="desk-media">
            {desk?.mediaArtist ? `${desk.mediaArtist}, ` : null}
            <Known value={desk?.media} why={strings.why.media}>
              {(media) => h.mediaStates[media]}
            </Known>
          </span>
        </div>
        <span className="acts" style={{ gap: 0, flexWrap: 'nowrap' }}>
          <IconAct
            label={strings.controls.picker.entries.previousTrack}
            icon="previous"
            onClick={() => run({ kind: 'previousTrack' })}
          />
          <IconAct
            label={strings.controls.picker.entries.playPause}
            icon="play"
            onClick={() => run({ kind: 'playPause' })}
          />
          <IconAct
            label={strings.controls.picker.entries.nextTrack}
            icon="next"
            onClick={() => run({ kind: 'nextTrack' })}
          />
        </span>
      </div>

      <h3>{t.load}</h3>
      {load(h.cpu, desk?.cpuPercent ?? null, strings.why.cpu, desk?.highLoad === true)}
      {load(h.ram, desk?.ramPercent ?? null, strings.why.ram, false)}

      <h3>{t.lastAction}</h3>
      <div data-testid="last-action">
        {last ? (
          <>
            <p>
              <b>{strings.actions[last.action]}</b>
            </p>
            <p
              className={last.result === 'error' ? 'small bad' : 'small'}
              data-result={last.result}
            >
              {strings.resultHelp[last.result]}
            </p>
            {last.permissionRequired ? (
              <AccessibilityHelp title={h.permissionTitle} body={h.permission} />
            ) : null}
          </>
        ) : (
          <p>{h.noLastAction}</p>
        )}
      </div>
      {failed ? (
        <p role="alert" className="bad field">
          {t.actionFailed} {failed}
        </p>
      ) : null}
    </Panel>
  );
}
