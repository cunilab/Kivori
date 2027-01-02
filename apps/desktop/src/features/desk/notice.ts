import type {
  AccessibilityState,
  ConfigDto,
  ConnectionStatusDto,
  DeskStatusDto,
  FirmwareOfferDto,
  FirmwareStatusDto,
  FlashFailure,
  SerialAccessDto,
  UpdateStatusDto,
} from '@/lib/ipc/types';
import type { GnomeFocusStatus } from '@/lib/ipc/gnome';
import type { UiConnection } from '@/hooks/use-solmarin';
import { sessionState } from '@/lib/device-support';
import { format, strings } from '@/lib/i18n/strings';
import { failureMessage, failureTitle } from '../device/firmware-copy';
import type { FirmwareAction, Subject } from '../device/firmware-run';
import { needsKeyEvents } from '../permissions/needs-key-events';
import type { KeyboardShortcuts } from '../permissions/use-keyboard-shortcuts';
import { isPaused } from './model';

const t = strings.desk.notice;

/** What a button of the message does. The page owns the doing; this file only says when. */
export type NoticeAct =
  | 'dismiss'
  | 'installApp'
  | 'laterApp'
  | 'seeUpdates'
  | 'updateFirmware'
  | 'laterFirmware'
  | 'restore'
  | 'retryFirmware'
  | 'allowUsb'
  | 'usbByHand'
  | 'retryDevices'
  | 'seeComputer'
  | 'seePermissions'
  | 'allowKeys';

export interface Notice {
  /** Changes when the news does; a dismissed one stays away until then. */
  id: string;
  tone: 'news' | 'warn' | 'bad';
  title: string;
  body: string;
  acts: { act: NoticeAct; label: string; main?: true }[];
  /** A running download: how far, `null` when the size is not known. */
  progress?: number | null;
  /** A running firmware update: which of the four phases it is in. */
  phase?: number;
}

export interface NoticeFacts {
  product: string;
  /** `false` for a product without a knob and keys. */
  controls?: boolean | undefined;
  ui: UiConnection;
  connection: ConnectionStatusDto | null;
  desk: DeskStatusDto | null;
  config: ConfigDto | null;
  firmware: FirmwareStatusDto | null;
  /** How an update this window watched ended, until that was dismissed. */
  firmwareEnded: 'succeeded' | 'failed' | null;
  offer: FirmwareOfferDto | null;
  updates: UpdateStatusDto | null;
  usb: SerialAccessDto | null;
  /** The password prompt is open, or the last try did not work. */
  usbFix: 'idle' | 'asking' | 'failed';
  accessibility: AccessibilityState | null;
  /** Solmarin may ask for key presses once by itself, even before a shortcut of the user's needs it. */
  firstAsk: boolean;
  gnome: GnomeFocusStatus | null;
  keyboard: KeyboardShortcuts;
  /** The version that ran before this one, when it is another. */
  updatedFrom: string | null;
  dismissed: ReadonlySet<string>;
  /** What the failure is about; missing when this window did not start it. */
  firmwareAction?: FirmwareAction | null;
  /** Why the start was refused, when it did not even begin. */
  firmwareError?: string | null;
  /** The product the failure is about; its name stays with the message. */
  firmwareAbout?: Subject | null;
  /** A known device of another model is connected now. */
  firmwareElsewhere?: boolean;
  firmwareReady?: boolean;
  /** The list of devices could not be loaded, several times in a row. */
  devicesFailed?: boolean;
  /** The setup is finished or was skipped, so it no longer waits for that list. */
  setupDone?: boolean;
}

const PHASES: readonly FirmwareStatusDto['phase'][] = ['preparing', 'flashing', 'reconnecting'];
/** After this many tries without an answer, the cable is the likelier reason. */
const STUCK_AFTER = 3;

/** Waiting for a device: these only inform, and are not true without the list of devices. */
const WAITING: readonly string[] = ['pending', 'connecting', 'reconnecting', 'looking'];

const megabytes = (bytes: number): string => `${(bytes / 1_000_000).toFixed(1)} MB`;

const later = (act: NoticeAct = 'dismiss', label: string = t.later) => ({ act, label });
const ok = { act: 'dismiss' as const, label: t.ok, main: true as const };
const main = (act: NoticeAct, label: string) => ({ act, label, main: true as const });

/** Failures the BOOT button is the way out of, and those trying again can fix. */
const RESTORES: readonly FlashFailure[] = [
  'noDownloadMode',
  'writeFailed',
  'cancelled',
  'reconnectTimedOut',
  'writeInterrupted',
  'recoveryChanged',
  'usbSocketUnavailable',
  'bootDriveUnconfirmed',
  'unknown',
];
const RETRIES: readonly FlashFailure[] = ['portBusy', 'writeFailed', 'timeout'];

function firmwareFailed(facts: NoticeFacts): Notice {
  const { firmware, firmwareAction: action = null, firmwareError = null } = facts;
  const product = facts.firmwareAbout?.name ?? facts.product;
  const failure = firmwareError === null ? (firmware?.failure ?? 'unknown') : 'unknown';
  const f = t.firmwareFailed;
  const acts: Notice['acts'] = [];
  const why = firmwareError ?? failureMessage(failure, firmware?.wrongProduct ?? null);
  // What was tried is not for the device that is here now: nothing starts from this message.
  if (facts.firmwareElsewhere) acts.push(main('seeUpdates', t.unknown.action));
  else if (failure === 'chooseProduct') acts.push(main('restore', f.pick));
  else if (action === 'restore' || (action && firmwareError !== null)) {
    acts.push(main('retryFirmware', f.retry));
  } else {
    if (RETRIES.includes(failure)) {
      // Nobody knows what an unfamiliar failure was about, so there is nothing to repeat.
      acts.push(action ? main('retryFirmware', f.retry) : main('seeUpdates', t.unknown.action));
    }
    if (RESTORES.includes(failure)) {
      acts.push(acts.length ? later('restore', f.restore) : main('restore', f.restore));
    }
  }
  acts.push(acts.length ? later('dismiss', t.ok) : ok);
  return {
    id: `firmware-failed:${failure}`,
    tone: 'bad',
    title: failureTitle(failure, product),
    body: facts.firmwareElsewhere ? `${format(f.about, { product })} ${why}` : why,
    acts,
  };
}

/** What stops the device from working here, or is on its way to being solved by itself. */
function connectionNotice(facts: NoticeFacts): Notice | null {
  const { ui, connection, offer, product, firmware, usb } = facts;
  if (usb?.denied) {
    if (facts.usbFix === 'asking') {
      const { waiting: title, waitingBody: body } = t.usb;
      return { id: 'usb-asking', tone: 'news', title, body, acts: [] };
    }
    const failed = facts.usbFix === 'failed';
    return {
      id: 'usb',
      tone: failed ? 'bad' : 'warn',
      title: failed ? t.usb.failed : format(t.usb.title, { product }),
      body: t.usb.body,
      acts: usb.canFix
        ? [main('allowUsb', t.usb.action), later('usbByHand', t.usb.byHand)]
        : [main('usbByHand', t.usb.byHand)],
    };
  }
  const session = sessionState(connection);
  const ahead = offer?.kind === 'updateApp' || firmware?.advice === 'deviceNewer';
  if (ui === 'incompatible' || session === 'attention') {
    if (facts.firmwareReady === false) return null;
    if (ahead) {
      return {
        id: 'ahead',
        tone: 'warn',
        title: format(t.ahead.title, { product }),
        body: t.ahead.body,
        acts: [main('seeUpdates', t.ahead.action)],
      };
    }
    const reason =
      offer?.kind === 'required' && offer.reason
        ? strings.updates.firmwareOffer.required[offer.reason]
        : (connection?.incompatibleReason ??
          (ui === 'incompatible' ? t.incompatible : t.attention.body));
    return {
      id: 'required',
      tone: 'warn',
      title: format(t.required.title, { product }),
      body: `${reason} ${strings.updates.firmwareOffer.duration}`,
      acts: [
        main('updateFirmware', t.required.action),
        later('restore', t.firmwareFailed.restore),
        later('dismiss', t.required.later),
      ],
    };
  }
  if (session === 'unknown') {
    const { title, body, action } = t.unknown;
    return { id: 'unknown', tone: 'warn', title, body, acts: [main('seeUpdates', action)] };
  }
  if (session === 'pending') return { id: 'pending', tone: 'news', ...t.pending, acts: [] };
  if (ui === 'connecting') return { id: 'connecting', tone: 'news', ...t.connecting, acts: [] };
  if (ui === 'reconnecting' && (connection?.retryCount ?? 0) < STUCK_AFTER) {
    const title = format(t.reconnecting.title, { product });
    return { id: 'reconnecting', tone: 'news', title, body: t.reconnecting.body, acts: [] };
  }
  if (ui === 'reconnecting') {
    const { title, body } = t.stuck;
    return {
      id: 'stuck',
      tone: 'news',
      title,
      body,
      acts: [later('restore', t.firmwareFailed.restore)],
    };
  }
  if (ui === 'disconnected') {
    const title = format(t.looking.title, { product });
    return { id: 'looking', tone: 'news', title, body: t.looking.body, acts: [] };
  }
  return null;
}

function appNotice({ updates, offer, product }: NoticeFacts): Notice | null {
  const release = updates?.update;
  if (!updates || !release) return null;
  const { version } = release;
  const a = t.app;
  if (updates.state === 'downloading') {
    const { downloaded = 0, total = null } = updates.progress ?? {};
    return {
      id: 'app-downloading',
      tone: 'news',
      title: format(a.downloading, { version }),
      body: total
        ? format(a.downloadingOf, {
            done: megabytes(downloaded),
            total: megabytes(total),
            product,
          })
        : '',
      progress: total ? downloaded / total : null,
      acts: [],
    };
  }
  if (updates.state === 'readyToRestart') {
    const title = format(a.restarting, { version });
    return { id: 'app-restarting', tone: 'news', title, body: a.restartingBody, acts: [] };
  }
  if (updates.state === 'failed') {
    return {
      id: `app-failed:${version}`,
      tone: 'bad',
      title: a.failed,
      body: format(a.failedBody, { version: updates.currentVersion }),
      acts: [main('installApp', t.firmwareFailed.retry), later('laterApp')],
    };
  }
  const both = offer?.kind === 'deferredForAppUpdate';
  return {
    id: `app:${version}`,
    tone: 'news',
    title: both ? a.both : format(a.ready, { version }),
    body: both
      ? format(a.bothBody, { product })
      : format(a.readyBody, { version: updates.currentVersion }),
    acts: [main('installApp', a.install), later('seeUpdates', a.whatsNew), later('laterApp')],
  };
}

function permissionNotice(facts: NoticeFacts): Notice | null {
  const { gnome, keyboard, accessibility, config } = facts;
  const needsKeys = needsKeyEvents(config);
  if (accessibility === 'missing' && (needsKeys || facts.firstAsk)) {
    const { title, body, action, later: notNow } = t.keys;
    return {
      id: 'keys',
      tone: 'warn',
      title,
      body,
      acts: [main('allowKeys', action), later('dismiss', notNow)],
    };
  }
  if (gnome && !['notApplicable', 'working', 'unsupported'].includes(gnome)) {
    const g = strings.gnomeFocus;
    const title =
      gnome === 'updateAvailable'
        ? g.updateTitle
        : gnome === 'needsLogout' || gnome === 'cliMissing'
          ? g.logoutTitle
          : g.title;
    return {
      id: `gnome:${gnome}`,
      tone: 'warn',
      title,
      body: g[gnome as Exclude<GnomeFocusStatus, 'notApplicable' | 'working'>],
      acts: [main('seePermissions', t.apps.action), later('dismiss', t.keys.later)],
    };
  }
  if (needsKeys && !['notApplicable', 'enabled'].includes(keyboard)) {
    return {
      id: 'portal',
      tone: 'warn',
      ...t.portal,
      acts: [main('seePermissions', t.apps.action), later('dismiss', t.keys.later)],
    };
  }
  return null;
}

/** Said once, after an app update. */
function* appUpdatedNotice(facts: NoticeFacts): Generator<Notice> {
  if (!facts.updatedFrom || !facts.updates) return;
  yield {
    id: 'app-updated',
    tone: 'news',
    title: format(t.app.updated, { version: facts.updates.currentVersion }),
    body: t.app.updatedBody,
    acts: [ok],
  };
}

/** The candidates, the most pressing first. */
function* candidates(facts: NoticeFacts): Generator<Notice | null> {
  const { product, firmware, config, desk, offer, ui } = facts;
  const phase = firmware ? PHASES.indexOf(firmware.phase) : -1;
  if (phase >= 0) {
    const title = format(t.updating.title, { product });
    yield { id: 'updating', tone: 'news', title, body: t.updating.body, phase, acts: [] };
  }
  if (facts.firmwareEnded === 'failed') yield firmwareFailed(facts);
  const link = connectionNotice(facts);
  if (link && !WAITING.includes(link.id)) yield link;
  // With the setup behind and a device that works, the list is not worth hiding other news for.
  if (facts.devicesFailed && !(facts.setupDone && sessionState(facts.connection) === 'ready')) {
    const { title, body } = t.devices;
    const acts = [main('retryDevices', t.firmwareFailed.retry)];
    yield { id: 'devices', tone: 'warn', title, body, acts };
  }
  yield link;
  if (config?.notice) {
    const text = strings.controls.notice[config.notice];
    yield {
      id: `settings:${config.notice}`,
      tone: config.notice === 'migrated' ? 'news' : 'warn',
      ...text,
      acts:
        config.notice === 'recoveredNewerVersion'
          ? [main('seeUpdates', t.unknown.action), later('dismiss', t.ok)]
          : [ok],
    };
  }
  if (facts.firmwareEnded === 'succeeded') {
    const version = facts.connection?.device?.firmwareVersion;
    yield {
      id: 'updated',
      tone: 'news',
      title: format(t.updated.title, { product: facts.firmwareAbout?.name ?? product }),
      body: version ? format(t.updated.body, { version }) : t.updatedPlain,
      acts: [ok],
    };
  }
  yield appNotice(facts);
  if (offer?.kind === 'offerOptional') {
    yield {
      id: `firmware:${offer.key ?? offer.to ?? ''}`,
      tone: 'news',
      title: format(t.optional.title, { product }),
      body: format(t.optional.body, { from: offer.from ?? '', to: offer.to ?? '' }),
      acts: [main('updateFirmware', t.optional.action), later('laterFirmware')],
    };
  }
  if (ui === 'connected' && (offer?.kind === 'updateApp' || firmware?.advice === 'deviceNewer')) {
    yield {
      id: 'ahead',
      tone: 'news',
      title: format(t.ahead.title, { product }),
      body: t.ahead.body,
      acts: [main('seeUpdates', t.ahead.action), later()],
    };
  }
  // The rest is about the knob, its keys and its profiles.
  if (facts.controls === false) {
    yield* appUpdatedNotice(facts);
    return;
  }
  yield permissionNotice(facts);
  // Someone is being heard who pressed mute: only then is a microphone worth a message.
  const open = desk?.mic.devices.find(({ state }) => state === 'cannotMuteLive');
  if (open && desk?.lastAction?.action === 'micMute') {
    yield {
      id: `mic:${open.name}`,
      tone: 'bad',
      title: t.mic.title,
      body: format(t.mic.body, { name: open.name }),
      acts: [main('seeComputer', t.mic.action), later('dismiss', t.ok)],
    };
  }
  if (ui === 'connected' && isPaused(config, desk)) {
    yield {
      id: 'paused',
      tone: 'news',
      title: t.paused.title,
      body: t.paused.body,
      acts: [],
    };
  }
  yield* appUpdatedNotice(facts);
}

/**
 * The one message on the desk: the most pressing thing there is to say, with its next step.
 * Everything else waits behind it, so two problems never compete for attention.
 */
export function deskNotice(
  facts: NoticeFacts,
  matches: (notice: Notice) => boolean = () => true,
): Notice | null {
  for (const notice of candidates(facts)) {
    if (notice && !facts.dismissed.has(notice.id) && matches(notice)) return notice;
  }
  return null;
}
