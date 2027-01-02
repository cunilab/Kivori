// Runtime validation for native payloads that carry closed vocabularies. TypeScript types vanish at
// runtime, so tokens are checked here: an unknown token is rejected, never passed through to the UI.

import {
  ACTION_SPEC_KINDS,
  AI_HOOK_STATES,
  AI_HOOK_TRUST,
  AI_SEARCH_STATES,
  AI_PROVIDERS,
  AI_SESSION_STATES,
  AI_TEST_ALERT_RESULTS,
  AI_USAGE_PROBLEMS,
  AI_WINDOW_KINDS,
  BRIGHTNESS_STEPS,
  BOBBER_CLOCK_FACES,
  BOBBER_CLOCK_FORMATS,
  BOBBER_DISPLAYS,
  BOBBER_HOLD_ACTIONS,
  BOBBER_USAGE_FACES,
  CAPABILITY_NAMES,
  CONTROL_LAYOUTS,
  DESKTOP_FEATURES,
  CHIP_MODELS,
  RESET_REASONS,
  HOST_AVAILABILITIES,
  HOST_FOCUS,
  HOST_INPUT_PERMISSIONS,
  HOST_MEDIA,
  HOST_PRESENCES,
  IDENTITY_SOURCES,
  STEP_SPEC_KINDS,
  ACTIVITY_EVENT_TYPES,
  CATALOG_AVAILABILITIES,
  CATALOG_PARAMS,
  CATALOG_SCOPES,
  CATALOG_SLOTS,
  CATALOG_VERIFICATIONS,
  CONFIG_NOTICES,
  DESK_ACTIONS,
  MIC_DEVICE_STATES,
  MIC_MUTED_STATES,
  DESK_RESULTS,
  DISPLAY_MODES,
  FIRMWARE_PHASES,
  FLASH_FAILURES,
  UPDATE_ADVICE,
  ACCESSIBILITY_STATES,
  STARTUP_PLATFORMS,
  UPDATE_DISABLED_REASONS,
  UPDATE_STATES,
  FIRMWARE_OFFER_KINDS,
  FIRMWARE_REQUIRED_REASONS,
  INTENSITIES,
  MASCOT_ACTIONS,
  MEDIA_STATUSES,
  CUSTOM_PROFILE_ID,
  PROFILE_IDS,
  ROTATE_SPEC_KINDS,
} from './types';
import type {
  AiAccountDto,
  AiSearchDto,
  AiHookPreviewDto,
  AiSessionDto,
  AiSnapshotDto,
  AiTestAlertResult,
  AiUsageDto,
  AiWindowDto,
  MicDto,
  ActionCatalogEntryDto,
  ConnectionStatusDto,
  DeviceIdentityDto,
  DeviceCatalogDto,
  DesktopFeature,
  ProductPresentationDto,
  ActionSpec,
  ActivityEventDto,
  ButtonDto,
  BobberSettingsDto,
  ConfigDto,
  DeviceInternalsDto,
  DiagnosticsDto,
  FirmwareStatusDto,
  AccessibilityState,
  CarryOverDto,
  OnboardingDto,
  SerialAccessDto,
  StartupSettingsDto,
  UpdateStatusDto,
  FirmwareOfferDto,
  MacroSpec,
  StepSpec,
  DeskActionDto,
  DeskStatusDto,
  AppRefDto,
  ProfileConfigDto,
  ProfileId,
  RotateSpec,
  SlotDto,
} from './types';

function oneOf<T extends string>(name: string, allowed: readonly T[], value: unknown): T {
  if (typeof value === 'string' && (allowed as readonly string[]).includes(value))
    return value as T;
  throw new Error(`Solmarin: unexpected ${name} token.`);
}

function brightness(value: unknown): number {
  if (
    typeof value === 'number' &&
    Number.isInteger(value) &&
    value >= 1 &&
    value <= BRIGHTNESS_STEPS
  ) {
    return value;
  }
  throw new Error('Solmarin: invalid brightness.');
}

function percentOrNull(name: string, value: unknown): number | null {
  if (value === null) return null;
  if (typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 100) {
    return value;
  }
  throw new Error(`Solmarin: invalid ${name}.`);
}

function bool(name: string, value: unknown): boolean {
  if (typeof value === 'boolean') return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

function boolOrNull(name: string, value: unknown): boolean | null {
  if (value === null || typeof value === 'boolean') return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

export function parseBobberSettings(input: unknown): BobberSettingsDto {
  if (!input || typeof input !== 'object') throw new Error('Solmarin: invalid Bobber settings.');
  const raw = input as Record<string, unknown>;
  const { order, enabled } = raw;
  if (
    !Array.isArray(order) ||
    order.length !== BOBBER_DISPLAYS.length ||
    !Array.isArray(enabled) ||
    enabled.length !== BOBBER_DISPLAYS.length
  )
    throw new Error('Solmarin: invalid Bobber display list.');
  const displays = order.map((value) => oneOf('Bobber display', BOBBER_DISPLAYS, value));
  const visible = enabled.map((value) => bool('Bobber display enabled', value));
  if (new Set(displays).size !== BOBBER_DISPLAYS.length || !visible.includes(true)) {
    throw new Error('Solmarin: invalid Bobber display list.');
  }
  const volume = percentOrNull('Bobber volume', raw.volume);
  if (volume === null) throw new Error('Solmarin: invalid Bobber volume.');
  return {
    order: displays as BobberSettingsDto['order'],
    enabled: visible as BobberSettingsDto['enabled'],
    usageFace: oneOf('Bobber usage face', BOBBER_USAGE_FACES, raw.usageFace),
    clockFace: oneOf('Bobber clock face', BOBBER_CLOCK_FACES, raw.clockFace),
    hold: oneOf('Bobber hold action', BOBBER_HOLD_ACTIONS, raw.hold),
    byItself: bool('Bobber automatic display selection', raw.byItself),
    welcome: bool('Bobber welcome', raw.welcome),
    clockFormat: oneOf('Bobber clock format', BOBBER_CLOCK_FORMATS, raw.clockFormat),
    brightness: brightness(raw.brightness),
    volume,
  };
}

// Free text from the OS media session (any player can set it). Clamped rather than rejected, so one
// overlong title cannot blank the whole desk view; a non-string is still a contract violation.
export const MAX_MEDIA_TEXT = 200;

function textOrNull(name: string, value: unknown): string | null {
  if (value === null) return null;
  if (typeof value === 'string') return [...value].slice(0, MAX_MEDIA_TEXT).join('');
  throw new Error(`Solmarin: invalid ${name}.`);
}

function buttonActions(name: string, value: unknown): DeskStatusDto['buttonActions'] {
  if (!Array.isArray(value) || value.length !== 3) throw new Error(`Solmarin: invalid ${name}.`);
  const one = (v: unknown) => (v === null ? null : oneOf('desk action', DESK_ACTIONS, v));
  return [one(value[0]), one(value[1]), one(value[2])];
}

function actionOrNull(value: unknown): DeskStatusDto['holdAction'] {
  return value === null ? null : oneOf('desk action', DESK_ACTIONS, value);
}

// Labels Desktop derives from its own profiles; clamped like media text, never trusted to be short.
function label(name: string, value: unknown): string {
  const text = textOrNull(name, value);
  if (text === null) throw new Error(`Solmarin: invalid ${name}.`);
  return text;
}

function buttonLabels(value: unknown): DeskStatusDto['buttonLabels'] {
  if (!Array.isArray(value) || value.length !== 3)
    throw new Error('Solmarin: invalid buttonLabels.');
  return [
    label('buttonLabels', value[0]),
    label('buttonLabels', value[1]),
    label('buttonLabels', value[2]),
  ];
}

const CONNECTION_STATES = [
  'connecting',
  'connected',
  'incompatible',
  'disconnected',
  'error',
] as const;

function count(name: string, value: unknown): number {
  if (typeof value === 'number' && Number.isInteger(value) && value >= 0) return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

function countOrNull(name: string, value: unknown): number | null {
  return value === null ? null : count(name, value);
}

/**
 * Validate the connection's closed tokens before they authorize live controls.
 */
export function parseConnectionStatus(raw: unknown): ConnectionStatusDto {
  const r = record('connection status', raw);
  const status = r as unknown as ConnectionStatusDto;
  const capabilities = r.capabilities === undefined ? [] : r.capabilities;
  if (!Array.isArray(capabilities)) throw new Error('Solmarin: invalid capabilities.');
  return {
    ...status,
    device: status.device
      ? {
          ...status.device,
          identity: parseIdentity(record('device', status.device).identity),
          presentation: parsePresentation(record('device', status.device).presentation),
        }
      : status.device,
    capabilities: capabilities.map((name) => oneOf('capability', CAPABILITY_NAMES, name)),
    host: oneOf('host presence', HOST_PRESENCES, r.host),
  };
}

/** Strictly validate catalog metadata when present; it never authorizes capabilities or identity. */
function parsePresentation(raw: unknown): ProductPresentationDto | null {
  if (raw === null || raw === undefined) return null;
  const r = record('product presentation', raw);
  const art = r.art === undefined || r.art === null ? null : text('product art key', r.art, 96);
  if (art !== null && !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(art)) {
    throw new Error('Solmarin: invalid product art key.');
  }
  return {
    art,
    controlLayout:
      r.controlLayout == null ? null : oneOf('control layout', CONTROL_LAYOUTS, r.controlLayout),
    displayName: text('product display name', r.displayName, 96),
    model: text('product model', r.model, 96),
    ...(r.desktopFeatures === undefined
      ? {}
      : {
          desktopFeatures: productFeatures(r.desktopFeatures),
        }),
    ...(r.recognitionHint === undefined
      ? {}
      : {
          recognitionHint:
            r.recognitionHint === null
              ? null
              : text('product recognition hint', r.recognitionHint, 96),
        }),
  };
}

function productFeatures(raw: unknown): DesktopFeature[] {
  if (!Array.isArray(raw) || new Set(raw).size !== raw.length) {
    throw new Error('Solmarin: invalid desktop features.');
  }
  return raw.map((feature) => oneOf('desktop feature', DESKTOP_FEATURES, feature));
}

export function parseDeviceCatalog(raw: unknown): DeviceCatalogDto {
  const r = record('device catalog', raw);
  if (!Array.isArray(r.announced)) throw new Error('Solmarin: invalid device catalog.');
  const announced = r.announced.map((entry) => {
    const product = parsePresentation(entry);
    if (!product) throw new Error('Solmarin: invalid announced product.');
    return product;
  });
  return { remembered: parsePresentation(r.remembered), announced };
}

/** A device identity, or `null` while the device has not reported one. An unknown source is rejected. */
function parseIdentity(raw: unknown): DeviceIdentityDto | null {
  if (raw === null || raw === undefined) return null;
  const r = record('device identity', raw);
  return {
    product: text('product name', r.product, 96),
    board: text('board name', r.board, 96),
    hwRev: countOrNull('hardware revision', r.hwRev ?? null),
    source: oneOf('identity source', IDENTITY_SOURCES, r.source),
    known: r.known === true,
  };
}

/** Validates a `StartupSettingsDto`: an unknown platform token is rejected. */
export function parseStartupSettings(raw: unknown): StartupSettingsDto {
  const r = record('startup settings', raw);
  if (typeof r.launchAtLogin !== 'boolean') throw new Error('Solmarin: invalid launchAtLogin.');
  return {
    launchAtLogin: r.launchAtLogin,
    platform: oneOf('startup platform', STARTUP_PLATFORMS, r.platform),
  };
}

/** The longest manual command accepted (the rule is a few hundred bytes). */
const MAX_MANUAL_COMMAND = 2048;

/** Validates a `SerialAccessDto`; the manual command is only meaningful while access is denied. */
export function parseSerialAccess(raw: unknown): SerialAccessDto {
  const r = record('serial access', raw);
  if (typeof r.denied !== 'boolean') throw new Error('Solmarin: invalid denied.');
  if (typeof r.canFix !== 'boolean') throw new Error('Solmarin: invalid canFix.');
  const manual = r.manualCommand ?? null;
  if (manual !== null && (typeof manual !== 'string' || manual.length > MAX_MANUAL_COMMAND)) {
    throw new Error('Solmarin: invalid manualCommand.');
  }
  return { denied: r.denied, canFix: r.canFix, manualCommand: r.denied ? manual : null };
}

/** Release notes longer than this are cut (the native side already bounds them). */
const MAX_UPDATE_NOTES = 16 * 1024;

/**
 * Validates an `UpdateStatusDto`. Unknown tokens are rejected; the notes stay plain text, and a
 * release is required exactly in the states that are about one.
 */
export function parseUpdateStatus(raw: unknown): UpdateStatusDto {
  const r = record('update status', raw);
  const state = oneOf('update state', UPDATE_STATES, r.state);
  const release = r.update === null || r.update === undefined ? null : record('update', r.update);
  const needsRelease = ['available', 'downloading', 'readyToRestart', 'failed'].includes(state);
  if (needsRelease !== (release !== null)) throw new Error('Solmarin: invalid update.');
  const progress =
    r.progress === null || r.progress === undefined ? null : record('progress', r.progress);
  return {
    state,
    reason:
      state === 'disabled'
        ? oneOf('update disabled reason', UPDATE_DISABLED_REASONS, r.reason)
        : null,
    currentVersion: text('current version', r.currentVersion, 64),
    lastChecked: r.lastChecked === null ? null : text('last checked', r.lastChecked, 40),
    autoCheck: bool('autoCheck', r.autoCheck),
    update: release
      ? {
          version: text('update version', release.version, 64),
          notes: [...text('release notes', release.notes, MAX_UPDATE_NOTES * 4)]
            .slice(0, MAX_UPDATE_NOTES)
            .join(''),
          date: release.date === null ? null : text('release date', release.date, 40),
        }
      : null,
    progress:
      state === 'downloading' && progress
        ? {
            downloaded: count('downloaded', progress.downloaded),
            total: countOrNull('total', progress.total ?? null),
          }
        : null,
  };
}

/**
 * Validates a `FirmwareOfferDto`. Unknown kinds or reasons are rejected, and a question
 * must carry its key. Recovery without a handshake has no target version.
 */
export function parseFirmwareOffer(raw: unknown): FirmwareOfferDto {
  const r = record('firmware offer', raw);
  const kind = oneOf('firmware offer kind', FIRMWARE_OFFER_KINDS, r.kind);
  const asks = kind === 'offerOptional' || kind === 'required';
  const reason =
    kind === 'required'
      ? oneOf('firmware required reason', FIRMWARE_REQUIRED_REASONS, r.reason)
      : null;
  return {
    kind,
    product: asks ? textOrNull('offer product', r.product ?? null) : null,
    from: kind === 'offerOptional' ? text('offer from', r.from, 64) : null,
    to:
      reason === 'protocolTooOld' && r.to === null
        ? null
        : asks
          ? text('offer to', r.to, 64)
          : null,
    reason,
    key: asks ? text('offer key', r.key, 256) : null,
  };
}

const isTextList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((entry) => typeof entry === 'string');

/** Validates a `CarryOverDto`. */
export function parseCarryOver(raw: unknown): CarryOverDto {
  const r = record('carry-over', raw);
  if (
    typeof r.oldName !== 'string' ||
    !(
      r.settings === null ||
      r.settings === 'pending' ||
      r.settings === 'unmarked' ||
      r.settings === 'ask' ||
      r.settings === 'switching'
    ) ||
    typeof r.keptFolder !== 'string' ||
    !isTextList(r.missingCopies) ||
    !isTextList(r.missingSettings) ||
    typeof r.oldAppInstalled !== 'boolean'
  ) {
    throw new Error('Solmarin: invalid carry-over state.');
  }
  return {
    oldName: r.oldName,
    settings: r.settings,
    keptFolder: r.keptFolder,
    missingCopies: r.missingCopies,
    missingSettings: r.missingSettings,
    oldAppInstalled: r.oldAppInstalled,
  };
}

/** Validates an `OnboardingDto`. */
export function parseOnboarding(raw: unknown): OnboardingDto {
  const r = record('onboarding', raw);
  if (typeof r.completed !== 'boolean' || typeof r.accessibilityAsked !== 'boolean') {
    throw new Error('Solmarin: invalid onboarding state.');
  }
  return { completed: r.completed, accessibilityAsked: r.accessibilityAsked };
}

/** Validates an Accessibility token: an unknown one is rejected, never shown as a state. */
export function parseAccessibility(raw: unknown): AccessibilityState {
  return oneOf('accessibility', ACCESSIBILITY_STATES, raw);
}

/** Validates a `FirmwareStatusDto`: unknown phase, failure or advice tokens are rejected. */
export function parseFirmwareStatus(raw: unknown): FirmwareStatusDto {
  const r = record('firmware status', raw);
  const seen = new Set<string>();
  if (r.restoreChoices !== undefined && !Array.isArray(r.restoreChoices))
    throw new Error('Invalid recovery choices');
  return {
    available: r.available === true,
    phase: oneOf('firmware phase', FIRMWARE_PHASES, r.phase),
    message: text('firmware message', r.message),
    imageSize: count('firmware image size', r.imageSize),
    failure: r.failure === null ? null : oneOf('firmware failure', FLASH_FAILURES, r.failure),
    bundledVersion: textOrNull('bundled firmware version', r.bundledVersion),
    advice: oneOf('update advice', UPDATE_ADVICE, r.advice),
    wrongProduct:
      r.wrongProduct === null || r.wrongProduct === undefined
        ? null
        : {
            device: text(
              'wrong product device',
              record('wrong product', r.wrongProduct).device,
              192,
            ),
            image: text('wrong product image', record('wrong product', r.wrongProduct).image, 192),
          },
    restoreChoices: Array.isArray(r.restoreChoices)
      ? r.restoreChoices.map((raw) => {
          if (r.phase !== 'failed' || r.failure !== 'chooseProduct')
            throw new Error('Unexpected recovery choices');
          const choice = record('restore choice', raw);
          const id = text('product id', choice.id, 64);
          const board = text('board id', choice.board, 64);
          const questionId = count('recovery question id', choice.questionId);
          if (
            !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(id) ||
            !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(board) ||
            questionId === 0 ||
            questionId > 0xffffffff ||
            seen.has(`${id}/${board}`)
          )
            throw new Error('Invalid or duplicate recovery target');
          seen.add(`${id}/${board}`);
          return {
            questionId,
            id,
            name: text('product name', choice.name, 96),
            board,
            boardName: text('board name', choice.boardName, 96),
            ...(choice.model !== undefined && {
              model: choice.model === null ? null : text('model', choice.model, 96),
            }),
            ...(choice.recognitionHint !== undefined && {
              recognitionHint:
                choice.recognitionHint === null
                  ? null
                  : text('recognition hint', choice.recognitionHint, 96),
            }),
            ...(choice.art !== undefined && {
              art: choice.art === null ? null : oneOf('recovery art key', [id], choice.art),
            }),
          };
        })
      : [],
  };
}

/** Validates a `DiagnosticsDto`, throwing on any unknown token or malformed value. */
export function parseDiagnostics(raw: unknown): DiagnosticsDto {
  const r = record('diagnostics', raw);
  const versions = record('versions', r.versions);
  const connection = record('connection health', r.connection);
  const health = record('device health', r.health);
  const host = record('host services', r.host);
  const config = record('config summary', r.config);
  if (!Array.isArray(versions.capabilities)) throw new Error('Solmarin: invalid capabilities.');
  return {
    versions: {
      app: text('app version', versions.app, 64),
      firmware: versions.firmware === null ? null : text('firmware version', versions.firmware, 64),
      protocol: text('protocol version', versions.protocol, 16),
      negotiatedMinor: countOrNull('negotiatedMinor', versions.negotiatedMinor),
      capabilities: versions.capabilities.map((name) =>
        oneOf('capability', CAPABILITY_NAMES, name),
      ),
      deviceHash:
        versions.deviceHash === null ? null : text('device hash', versions.deviceHash, 32),
      identity: parseIdentity(versions.identity),
    },
    connection: {
      generation: count('connection generation', connection.generation),
      state: oneOf('connection state', CONNECTION_STATES, connection.state),
      connectedForSecs: countOrNull('connectedForSecs', connection.connectedForSecs),
      reconnects: count('reconnects', connection.reconnects),
      retryCount: count('retryCount', connection.retryCount),
      lastPongAgeMs: countOrNull('lastPongAgeMs', connection.lastPongAgeMs),
      rttMs: countOrNull('rttMs', connection.rttMs),
    },
    health: {
      deviceUptimeMs: countOrNull('deviceUptimeMs', health.deviceUptimeMs),
      freeBytes: countOrNull('freeBytes', health.freeBytes),
      malformedFrames: count('malformedFrames', health.malformedFrames),
      sequenceGaps: count('sequenceGaps', health.sequenceGaps),
      deviceErrors: count('deviceErrors', health.deviceErrors),
    },
    host: {
      systemVolume: oneOf('host availability', HOST_AVAILABILITIES, host.systemVolume),
      appVolume: oneOf('host availability', HOST_AVAILABILITIES, host.appVolume),
      media: oneOf('host media', HOST_MEDIA, host.media),
      focus: oneOf('host focus', HOST_FOCUS, host.focus),
      inputPermission: oneOf('host input permission', HOST_INPUT_PERMISSIONS, host.inputPermission),
    },
    config: {
      status: oneOf('config status', ['ok', ...CONFIG_NOTICES], config.status),
      schemaVersion: count('schemaVersion', config.schemaVersion),
      customBindings: count('customBindings', config.customBindings),
      macros: count('macros', config.macros),
    },
  };
}

/** Validates a `DeviceInternalsDto`: unknown tokens and non-count figures are rejected. */
export function parseDeviceInternals(raw: unknown): DeviceInternalsDto {
  const r = record('device internals', raw);
  if (typeof r.connected !== 'boolean' || typeof r.supported !== 'boolean') {
    throw new Error('Solmarin: invalid device internals.');
  }
  const metadata = {
    connected: r.connected,
    supported: r.supported,
    connectionGeneration: count('connection generation', r.connectionGeneration),
    snapshotAgeMs: countOrNull('snapshotAgeMs', r.snapshotAgeMs),
  };
  if (r.snapshot === null) return { ...metadata, snapshot: null };
  const s = record('internals snapshot', r.snapshot);
  const n = (name: string): number | null => countOrNull(name, s[name]);
  let chipRevision: { major: number; minor: number } | null = null;
  if (s.chipRevision !== null) {
    const rev = record('chip revision', s.chipRevision);
    chipRevision = { major: count('chip major', rev.major), minor: count('chip minor', rev.minor) };
  }
  const temperature = s.temperatureDeciCelsius;
  if (temperature !== null && !Number.isInteger(temperature)) {
    throw new Error('Solmarin: invalid temperatureDeciCelsius.');
  }
  return {
    ...metadata,
    snapshot: {
      appImageBytes: n('appImageBytes'),
      appPartitionBytes: n('appPartitionBytes'),
      assetBlobBytes: n('assetBlobBytes'),
      assetBlobCapBytes: n('assetBlobCapBytes'),
      flashTotalBytes: n('flashTotalBytes'),
      ramTotalBytes: n('ramTotalBytes'),
      ramStaticBytes: n('ramStaticBytes'),
      ramFreeBytes: n('ramFreeBytes'),
      stackFreeMinBytes: n('stackFreeMinBytes'),
      busyPercent: percentOrNull('busyPercent', s.busyPercent),
      composeMs: n('composeMs'),
      flushMs: n('flushMs'),
      fps: n('fps'),
      chipModel: s.chipModel === null ? null : oneOf('chip model', CHIP_MODELS, s.chipModel),
      chipRevision,
      temperatureDeciCelsius: temperature as number | null,
      uptimeMs: n('uptimeMs'),
      resetReason:
        s.resetReason === null ? null : oneOf('reset reason', RESET_REASONS, s.resetReason),
      edgeQueueHighWater: n('edgeQueueHighWater'),
      droppedEdges: n('droppedEdges'),
      invalidTransitions: n('invalidTransitions'),
      framesIn: n('framesIn'),
      framesOut: n('framesOut'),
      framesRejected: n('framesRejected'),
    },
  };
}

/** Validates an individual action outcome, including test command replies. */
export function parseDeskAction(raw: unknown): DeskActionDto {
  const last = record('desk action', raw);
  if (typeof last.permissionRequired !== 'boolean') {
    throw new Error('Solmarin: invalid desk action.');
  }
  return {
    action: oneOf('desk action', DESK_ACTIONS, last.action),
    result: oneOf('desk result', DESK_RESULTS, last.result),
    permissionRequired: last.permissionRequired,
  };
}

/** Validates a `DeskStatusDto`, throwing on any unknown token or malformed value. */
export function parseDeskStatus(raw: unknown): DeskStatusDto {
  if (typeof raw !== 'object' || raw === null) throw new Error('Solmarin: invalid desk status.');
  const r = raw as Record<string, unknown>;
  const lastAction = r.lastAction === null ? null : parseDeskAction(r.lastAction);
  if (typeof r.highLoad !== 'boolean') throw new Error('Solmarin: invalid highLoad.');
  if (typeof r.pinned !== 'boolean') throw new Error('Solmarin: invalid pinned.');
  return {
    mode: oneOf('display mode', DISPLAY_MODES, r.mode),
    volumePercent: percentOrNull('volumePercent', r.volumePercent),
    muted: boolOrNull('muted', r.muted),
    media: r.media === null ? null : oneOf('media', MEDIA_STATUSES, r.media),
    cpuPercent: percentOrNull('cpuPercent', r.cpuPercent),
    ramPercent: percentOrNull('ramPercent', r.ramPercent),
    highLoad: r.highLoad,
    pressAction: actionOrNull(r.pressAction),
    holdAction: actionOrNull(r.holdAction),
    doublePressAction: actionOrNull(r.doublePressAction),
    buttonActions: buttonActions('buttonActions', r.buttonActions),
    buttonHoldActions: buttonActions('buttonHoldActions', r.buttonHoldActions),
    profileId: profileId(r.profileId),
    profile: textOrNull('profile', r.profile),
    pinned: r.pinned,
    rotateLabel: label('rotateLabel', r.rotateLabel),
    buttonLabels: buttonLabels(r.buttonLabels),
    mediaTitle: textOrNull('mediaTitle', r.mediaTitle),
    mediaArtist: textOrNull('mediaArtist', r.mediaArtist),
    lastAction,
    mic: parseMic(r.mic),
    recentApp: r.recentApp === null ? null : appRef(r.recentApp),
  };
}

function parseMic(raw: unknown): MicDto {
  const r = record('mic', raw);
  if (r.inUse !== null && typeof r.inUse !== 'boolean') throw new Error('Solmarin: invalid mic.');
  if (typeof r.live !== 'boolean' || !Array.isArray(r.devices))
    throw new Error('Solmarin: invalid mic.');
  return {
    muted: oneOf('mic muted', MIC_MUTED_STATES, r.muted),
    inUse: r.inUse,
    live: r.live,
    devices: r.devices.map((raw) => {
      const d = record('mic device', raw);
      return {
        name: text('mic device name', d.name, 256),
        state: oneOf('mic device state', MIC_DEVICE_STATES, d.state),
      };
    }),
  };
}

/** A built-in profile token or a well-formed custom profile id. */
function profileId(value: unknown): ProfileId {
  if (typeof value === 'string' && CUSTOM_PROFILE_ID.test(value)) return value as ProfileId;
  return oneOf('profile', PROFILE_IDS, value);
}

/** Validates an app reference (`recentApp`, a running app). */
export function appRef(raw: unknown): AppRefDto {
  const r = record('app', raw);
  return { id: text('app id', r.id, MAX_APP_ID), name: text('app name', r.name) };
}

function record(name: string, value: unknown): Record<string, unknown> {
  if (typeof value !== 'object' || value === null) throw new Error(`Solmarin: invalid ${name}.`);
  return value as Record<string, unknown>;
}

function text(name: string, value: unknown, max = 1024): string {
  if (typeof value === 'string' && value.length <= max) return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

/** The longest app id the native side accepts. */
const MAX_APP_ID = 128;

/** The longest macro id the native side accepts. */
const MAX_MACRO_ID = 64;

function actionSpec(raw: unknown): ActionSpec {
  const r = record('action', raw);
  switch (oneOf('action kind', ACTION_SPEC_KINDS, r.kind)) {
    case 'shortcut':
      return { kind: 'shortcut', keys: text('shortcut', r.keys) };
    case 'launch':
      return { kind: 'launch', target: text('launch target', r.target) };
    case 'appMute':
      return { kind: 'appMute', app: text('app', r.app, MAX_APP_ID) };
    case 'macro':
      return { kind: 'macro', id: text('macro id', r.id, MAX_MACRO_ID) };
    default:
      return { kind: r.kind } as ActionSpec;
  }
}

function stepSpec(raw: unknown): StepSpec {
  const r = record('step', raw);
  if (oneOf('step kind', STEP_SPEC_KINDS, r.kind) === 'delay') {
    const { ms } = r;
    if (typeof ms !== 'number' || !Number.isInteger(ms) || ms < 50 || ms > 2000) {
      throw new Error('Solmarin: invalid delay.');
    }
    return { kind: 'delay', ms };
  }
  const action = actionSpec(r.action);
  // A step is never a macro, and a view switch runs on the desk, not in a macro.
  if (action.kind === 'macro' || action.kind === 'switchView') {
    throw new Error('Solmarin: invalid step.');
  }
  return { kind: 'action', action };
}

function macroSpec(raw: unknown): MacroSpec {
  const r = record('macro', raw);
  if (!Array.isArray(r.steps) || r.steps.length > 8) throw new Error('Solmarin: invalid steps.');
  return {
    id: text('macro id', r.id, MAX_MACRO_ID),
    name: text('macro name', r.name),
    steps: r.steps.map(stepSpec),
  };
}

function rotateSpec(raw: unknown): RotateSpec {
  const r = record('rotate', raw);
  switch (oneOf('rotate kind', ROTATE_SPEC_KINDS, r.kind)) {
    case 'appVolume':
      return {
        kind: 'appVolume',
        app: text('app', r.app, MAX_APP_ID),
        ...(typeof r.label === 'string' ? { label: text('label', r.label) } : {}),
      };
    case 'shortcuts':
      return {
        kind: 'shortcuts',
        cw: text('shortcut', r.cw),
        ccw: text('shortcut', r.ccw),
        label: text('label', r.label),
      };
    case 'profilePicker':
      return { kind: 'profilePicker' };
    default:
      return { kind: 'systemVolume' };
  }
}

function slotDto(raw: unknown): SlotDto {
  const r = record('slot', raw);
  if (typeof r.overridden !== 'boolean') throw new Error('Solmarin: invalid overridden.');
  return {
    action: r.action === null ? null : actionSpec(r.action),
    label: r.label === null ? null : text('label', r.label),
    deviceLabel: text('device label', r.deviceLabel),
    overridden: r.overridden,
  };
}

function buttonDto(raw: unknown): ButtonDto {
  const r = record('button', raw);
  return { press: slotDto(r.press), hold: slotDto(r.hold) };
}

function profileDto(raw: unknown): ProfileConfigDto {
  const r = record('profile', raw);
  const rotate = record('rotate', r.rotate);
  if (typeof rotate.overridden !== 'boolean') throw new Error('Solmarin: invalid overridden.');
  if (!Array.isArray(r.apps)) throw new Error('Solmarin: invalid apps.');
  if (!Array.isArray(r.buttons) || r.buttons.length !== 3) {
    throw new Error('Solmarin: invalid buttons.');
  }
  return {
    id: profileId(r.id),
    name: text('profile name', r.name),
    custom: bool('custom', r.custom),
    inPinCycle: bool('inPinCycle', r.inPinCycle),
    apps: r.apps.map((app) => text('app id', app, MAX_APP_ID)),
    rotate: {
      spec: rotateSpec(rotate.spec),
      deviceLabel: text('device label', rotate.deviceLabel),
      overridden: rotate.overridden,
    },
    heldRotate: (() => {
      const held = record('held rotate', r.heldRotate);
      if (typeof held.overridden !== 'boolean') throw new Error('Solmarin: invalid overridden.');
      return {
        spec: rotateSpec(held.spec),
        deviceLabel: text('device label', held.deviceLabel),
        overridden: held.overridden,
      };
    })(),
    press: slotDto(r.press),
    hold: slotDto(r.hold),
    doublePress: slotDto(r.doublePress),
    buttons: [buttonDto(r.buttons[0]), buttonDto(r.buttons[1]), buttonDto(r.buttons[2])],
  };
}

/** Validates the action catalog, throwing on any unknown token or malformed value. */
export function parseCatalog(raw: unknown): ActionCatalogEntryDto[] {
  if (!Array.isArray(raw)) throw new Error('Solmarin: invalid action catalog.');
  return raw.map((item: unknown) => {
    const r = record('catalog entry', item);
    if (typeof r.id !== 'string' || r.id === '') throw new Error('Solmarin: invalid catalog id.');
    if (typeof r.runsWhenProtected !== 'boolean') {
      throw new Error('Solmarin: invalid runsWhenProtected.');
    }
    if (r.reason !== null && typeof r.reason !== 'string') {
      throw new Error('Solmarin: invalid catalog reason.');
    }
    return {
      id: r.id,
      slot: oneOf('catalog slot', CATALOG_SLOTS, r.slot),
      scope: oneOf('catalog scope', CATALOG_SCOPES, r.scope),
      verification: oneOf('catalog verification', CATALOG_VERIFICATIONS, r.verification),
      params: oneOf('catalog params', CATALOG_PARAMS, r.params),
      availability: oneOf('catalog availability', CATALOG_AVAILABILITIES, r.availability),
      reason: r.reason,
      runsWhenProtected: r.runsWhenProtected,
    };
  });
}

/** Validates a `ConfigDto`, throwing on any unknown token or malformed value. */
export function parseConfig(raw: unknown): ConfigDto {
  const r = record('config', raw);
  const display = record('display settings', r.display);
  const asa = record('asa settings', r.asa);
  if (typeof r.version !== 'number' || !Number.isInteger(r.version)) {
    throw new Error('Solmarin: invalid config version.');
  }
  if (typeof r.revision !== 'number' || !Number.isInteger(r.revision) || r.revision < 0) {
    throw new Error('Solmarin: invalid config revision.');
  }
  if (typeof asa.reactions !== 'boolean') throw new Error('Solmarin: invalid reactions.');
  if (!Array.isArray(r.profiles)) throw new Error('Solmarin: invalid profiles.');
  if (!Array.isArray(r.macros)) throw new Error('Solmarin: invalid macros.');
  return {
    version: r.version,
    revision: r.revision,
    notice: r.notice === null ? null : oneOf('config notice', CONFIG_NOTICES, r.notice),
    profiles: r.profiles.map(profileDto),
    macros: r.macros.map(macroSpec),
    display: {
      defaultView: oneOf('display mode', DISPLAY_MODES, display.defaultView),
      secondaryView: oneOf('display mode', [...DISPLAY_MODES, 'cycle'], display.secondaryView),
      brightness: brightness(display.brightness),
    },
    asa: {
      reactions: asa.reactions,
      intensity: oneOf('intensity', INTENSITIES, asa.intensity),
    },
  };
}

const ACTIVITY_ACTIONS: readonly string[] = [...MASCOT_ACTIONS, ...DESK_ACTIONS];

/** True when the event's type (and metadata action, if any) are in the closed vocabularies. */
export function isActivityEvent(raw: unknown): raw is ActivityEventDto {
  if (typeof raw !== 'object' || raw === null) return false;
  const e = raw as { type?: unknown; metadata?: { action?: unknown } | null };
  if (!(ACTIVITY_EVENT_TYPES as readonly unknown[]).includes(e.type)) return false;
  const action = e.metadata?.action;
  return action === undefined || (typeof action === 'string' && ACTIVITY_ACTIONS.includes(action));
}

// Paths and hook lines are longer than labels, but still bounded.
const MAX_AI_PATH = 32 * 1024;
const MAX_AI_LINES = 64 * 1024;

export function parseAiTestAlertResult(value: unknown): AiTestAlertResult {
  return oneOf('AI test alert result', AI_TEST_ALERT_RESULTS, value);
}

/** A Unix time in milliseconds. */
function time(name: string, value: unknown): number {
  if (typeof value === 'number' && Number.isFinite(value) && value >= 0) return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

function timeOrNull(name: string, value: unknown): number | null {
  return value === null ? null : time(name, value);
}

function list(name: string, value: unknown): unknown[] {
  if (Array.isArray(value)) return value;
  throw new Error(`Solmarin: invalid ${name}.`);
}

function aiWindow(raw: unknown): AiWindowDto {
  const r = record('usage window', raw);
  const used = r.usedPercent;
  if (typeof used !== 'number' || !Number.isFinite(used) || used < 0) {
    throw new Error('Solmarin: invalid used percent.');
  }
  return {
    kind: oneOf('usage window', AI_WINDOW_KINDS, r.kind),
    label: r.label === null ? null : text('limit label', r.label, 64),
    usedPercent: used,
    resetsAt: timeOrNull('reset time', r.resetsAt),
    windowMinutes: countOrNull('window length', r.windowMinutes),
  };
}

function aiUsage(raw: unknown): AiUsageDto {
  const r = record('usage', raw);
  const usage: AiUsageDto = {
    windows: list('usage windows', r.windows).map(aiWindow),
    readAt: timeOrNull('read time', r.readAt),
    problem: r.problem === null ? null : oneOf('usage problem', AI_USAGE_PROBLEMS, r.problem),
    stale: bool('stale', r.stale),
    reading: bool('reading', r.reading),
  };
  if (r.copilotSignIn !== undefined) {
    usage.copilotSignIn = oneOf('Copilot sign-in source', ['ghCli'], r.copilotSignIn);
  }
  if (r.tokensToday !== undefined) {
    const tokens = record('tokens today', r.tokensToday);
    usage.tokensToday = {
      total: count('total tokens', tokens.total),
      cacheRead: count('tokens read from cache', tokens.cacheRead),
      cacheWrite: count('tokens written to cache', tokens.cacheWrite),
    };
  }
  if (r.tokensReadAt !== undefined) usage.tokensReadAt = time('token read time', r.tokensReadAt);
  if (r.tokensStale !== undefined) usage.tokensStale = bool('stale tokens', r.tokensStale);
  if (r.unlimited !== undefined) usage.unlimited = bool('unlimited usage', r.unlimited);
  if (r.limitsUnavailable !== undefined) {
    usage.limitsUnavailable = bool('unavailable limits', r.limitsUnavailable);
  }
  return usage;
}

function aiAccount(raw: unknown): AiAccountDto {
  const r = record('account', raw);
  return {
    id: text('account id', r.id, 64),
    provider: oneOf('provider', AI_PROVIDERS, r.provider),
    name: text('account name', r.name, 64),
    folder: r.folder === null ? null : text('account folder', r.folder, MAX_AI_PATH),
    usageEnabled: bool('usage switch', r.usageEnabled),
    alertsEnabled: bool('alerts switch', r.alertsEnabled),
    usage: aiUsage(r.usage),
    hooks: oneOf('hook state', AI_HOOK_STATES, r.hooks),
    hookTrust: r.hookTrust === null ? null : oneOf('hook trust', AI_HOOK_TRUST, r.hookTrust),
    alertsNeedVersion:
      r.alertsNeedVersion === null ? null : text('needed version', r.alertsNeedVersion, 32),
    hookFile: text('hook file', r.hookFile, MAX_AI_PATH),
    questionUpdate: bool('question alert update', r.questionUpdate),
    questionVersionUnknown: bool('unknown version for questions', r.questionVersionUnknown),
    lastEventAt: timeOrNull('event time', r.lastEventAt),
    asksAlerts: bool('alerts question', r.asksAlerts),
  };
}

function aiSearch(raw: unknown): AiSearchDto {
  const r = record('search', raw);
  return {
    state: oneOf('search state', AI_SEARCH_STATES, r.state),
    unchecked: list('unchecked folders', r.unchecked).map((folder) =>
      text('unchecked folder', folder, MAX_AI_PATH),
    ),
    costly: list('costly folders', r.costly).map((folder) =>
      text('costly folder', folder, MAX_AI_PATH),
    ),
    full: bool('full list', r.full),
  };
}

function aiSession(raw: unknown): AiSessionDto {
  const r = record('session', raw);
  return {
    id: text('session id', r.id, 128),
    accountId: text('account id', r.accountId, 64),
    state: oneOf('session state', AI_SESSION_STATES, r.state),
    since: time('state time', r.since),
    startedAt: timeOrNull('start time', r.startedAt),
  };
}

export function parseAiSnapshot(raw: unknown): AiSnapshotDto {
  const r = record('AI snapshot', raw);
  return {
    accounts: list('accounts', r.accounts).map(aiAccount),
    sessions: list('sessions', r.sessions).map(aiSession),
    search: aiSearch(r.search),
  };
}

export function parseAiHookPreview(raw: unknown): AiHookPreviewDto {
  const r = record('hook preview', raw);
  return {
    accountId: text('account id', r.accountId, 64),
    file: text('hook file', r.file, MAX_AI_PATH),
    backup: r.backup === null ? null : text('backup file', r.backup, MAX_AI_PATH),
    lines: text('hook lines', r.lines, MAX_AI_LINES),
    fingerprint: text('fingerprint', r.fingerprint, 128),
  };
}
