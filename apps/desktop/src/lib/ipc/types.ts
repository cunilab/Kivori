// DTOs crossing the desktop-core ↔ webview IPC boundary. Mirrors contracts/ipc.md §4 exactly; these
// are the ONLY shapes the webview sees (no raw device ids, payload bytes, serial handles, or paths).

export type SendableState = 'idle' | 'happy' | 'busy' | 'sleeping';
export type CompanionState = 'booting' | 'idle' | 'happy' | 'busy' | 'sleeping' | 'offline';
export type MascotPersonality = 'cozy' | 'playful' | 'calm';
export type MascotAction = 'greet' | 'pet' | 'tickle' | 'surprise' | 'comfort';
export type ConnectionState =
  'connecting' | 'connected' | 'incompatible' | 'disconnected' | 'error';

export interface ProtocolVersion {
  major: number;
  minor: number;
}

export interface AppInfoDto {
  appVersion: string;
  protocolVersion: ProtocolVersion;
  supportedMajors: number[];
  deviceStudioEnabled: boolean;
  /** The firmware source id of the checkout this app was built from (12 hex digits); `null` when built without git. */
  sourceId?: string | null;
}

/** Where a device's identity came from: `legacy` means it reported none (the fixed identity from ADR-0014). */
export const IDENTITY_SOURCES = ['legacy', 'build', 'chip'] as const;
export type IdentitySource = (typeof IDENTITY_SOURCES)[number];

/** Which product and board a connected device is. Names are display names, never ids. */
export interface DeviceIdentityDto {
  product: string;
  board: string;
  /** `null` until provisioning burned a revision. */
  hwRev: number | null;
  source: IdentitySource;
  /** Whether this app knows both the product and the board. */
  known: boolean;
}

/** Physical layouts that the desktop can illustrate. */
export const CONTROL_LAYOUTS = ['rotary-three-button'] as const;
export const DESKTOP_FEATURES = [
  'controls',
  'display',
  'usage-displays',
  'ai-accounts',
  'touch',
] as const;
export type DesktopFeature = (typeof DESKTOP_FEATURES)[number];

/** Customer metadata from the compiled catalog. It never authorizes live features. */
export interface ProductPresentationDto {
  displayName: string;
  model: string;
  /** Opaque compiled artwork key, never a filesystem path or URL. */
  art: string | null;
  /** Recognized physical control arrangement; null when none is declared. */
  controlLayout: (typeof CONTROL_LAYOUTS)[number] | null;
  desktopFeatures?: readonly DesktopFeature[];
  recognitionHint?: string | null;
}

export interface DeviceCatalogDto {
  remembered: ProductPresentationDto | null;
  announced: ProductPresentationDto[];
}

/** Which exact firmware build a device runs; only a device that reports it has one. */
export interface DeviceBuildDto {
  /** The firmware source id: 12 lowercase hex digits; `null` when the firmware was built without git. */
  sourceId: string | null;
  /** Built with uncommitted changes in the firmware's files. */
  dirty: boolean;
}

export interface DeviceInfoDto {
  presentation: ProductPresentationDto | null;
  firmwareVersion: string;
  protocolVersion: ProtocolVersion;
  deviceIdHashShort: string;
  /** `null` while a device that reports its identity has not yet. */
  identity: DeviceIdentityDto | null;
  /** `null` (or absent) when the firmware does not report its build (older firmware). */
  build?: DeviceBuildDto | null | undefined;
}

export const FIRMWARE_PHASES = [
  'idle',
  'preparing',
  'flashing',
  'reconnecting',
  'succeeded',
  'failed',
] as const;
/** Why the last firmware attempt failed; the UI owns the wording. */
export const FLASH_FAILURES = [
  'portBusy',
  'noDownloadMode',
  'writeFailed',
  'timeout',
  'cancelled',
  'writeInterrupted',
  'imageUnavailable',
  'reconnectTimedOut',
  'wrongProduct',
  'chooseProduct',
  'recoveryChanged',
  'usbSocketUnavailable',
  'bootDriveUnconfirmed',
  'unknown',
] as const;
export type FlashFailure = (typeof FLASH_FAILURES)[number];
/** Whether the connected device should be updated to the firmware bundled with this app. */
export const UPDATE_ADVICE = ['upToDate', 'updateAvailable', 'deviceNewer', 'unknown'] as const;
export type UpdateAdvice = (typeof UPDATE_ADVICE)[number];

/** Which OS this build runs on, for the wording of the start-at-login switch. */
/**
 * Whether first-run setup is finished (or was skipped), and whether Solmarin already made its one
 * automatic macOS Accessibility ask (after that it never asks by itself again).
 */
export interface OnboardingDto {
  completed: boolean;
  accessibilityAsked: boolean;
}

/** The macOS Accessibility permission; `notApplicable` on every other OS. */
export const ACCESSIBILITY_STATES = ['granted', 'missing', 'notApplicable'] as const;
export type AccessibilityState = (typeof ACCESSIBILITY_STATES)[number];

export const STARTUP_PLATFORMS = ['windows', 'macos', 'linux', 'other'] as const;
export type StartupPlatform = (typeof STARTUP_PLATFORMS)[number];

/**
 * Whether Solmarin may open its USB device. Only Linux can refuse (no udev rule yet): `denied` is
 * true while the last attempt was refused for permission, `canFix` while the one-click fix can run
 * (`pkexec` is installed), and `manualCommand` is that fix as one command to copy when it cannot.
 */
export interface SerialAccessDto {
  denied: boolean;
  canFix: boolean;
  manualCommand: string | null;
}

/** Whether Solmarin starts at login; read from the OS entry, never stored in the config file. */
export interface StartupSettingsDto {
  launchAtLogin: boolean;
  platform: StartupPlatform;
}

/** The app updater's states (ADR-0015). `disabled` and `unsupported` never make a request. */
export const UPDATE_STATES = [
  'disabled',
  'unsupported',
  'idle',
  'checking',
  'available',
  'downloading',
  'readyToRestart',
  'failed',
] as const;
export type UpdateState = (typeof UPDATE_STATES)[number];
/** Why the updater is off: a development build, no public key yet, or a wrong endpoint. */
export const UPDATE_DISABLED_REASONS = ['devBuild', 'noKey', 'badEndpoint'] as const;
export type UpdateDisabledReason = (typeof UPDATE_DISABLED_REASONS)[number];

/** An offered release. `notes` is plain text: render it as text, never as HTML. */
export interface UpdateReleaseDto {
  version: string;
  notes: string;
  date: string | null;
}

export interface UpdateStatusDto {
  state: UpdateState;
  /** Set only while `state` is `disabled`. */
  reason: UpdateDisabledReason | null;
  currentVersion: string;
  /** The last check that got an answer this session (UTC ISO-8601). */
  lastChecked: string | null;
  autoCheck: boolean;
  /** Set while `available`, `downloading`, `readyToRestart` or `failed`. */
  update: UpdateReleaseDto | null;
  /** Set while `downloading`; `total` is `null` when the size is unknown. */
  progress: { downloaded: number; total: number | null } | null;
}

/**
 * What the app says about the connected device's firmware (ADR-0015, step 6): an optional update,
 * a required one, "update the app", waiting for an app update first, or nothing.
 */
export const FIRMWARE_OFFER_KINDS = [
  'none',
  'offerOptional',
  'required',
  'updateApp',
  'deferredForAppUpdate',
] as const;
export type FirmwareOfferKind = (typeof FIRMWARE_OFFER_KINDS)[number];
/** Why an update is required: an older protocol, or a capability the product needs is missing. */
export const FIRMWARE_REQUIRED_REASONS = ['protocolTooOld', 'missingCapabilities'] as const;
export type FirmwareRequiredReason = (typeof FIRMWARE_REQUIRED_REASONS)[number];

export interface FirmwareOfferDto {
  kind: FirmwareOfferKind;
  /** The device's product name, when known (only with `offerOptional` or `required`). */
  product: string | null;
  /** The device's firmware version, with `offerOptional`. */
  from: string | null;
  /** Exact target version; null for protocol recovery before target resolution. */
  to: string | null;
  /** Set only with `required`. */
  reason: FirmwareRequiredReason | null;
  /** Changes per device, bundled version and connection: the dialog opens by itself once per key. */
  key: string | null;
}

export interface FirmwareStatusDto {
  available: boolean;
  phase: (typeof FIRMWARE_PHASES)[number];
  message: string;
  imageSize: number;
  /** Set only while `phase` is `failed`. */
  failure: FlashFailure | null;
  /** Firmware version bundled in this app, when known. */
  bundledVersion: string | null;
  advice: UpdateAdvice;
  /** Both names; set only with the `wrongProduct` failure. */
  wrongProduct: { device: string; image: string } | null;
  /** The product/board pairs to pick from; set only with the `chooseProduct` failure. */
  restoreChoices: {
    questionId: number;
    id: string;
    name: string;
    board: string;
    boardName: string;
    model?: string | null;
    recognitionHint?: string | null;
    art?: string | null;
  }[];
}

export const CAPABILITY_NAMES = [
  'mascotInteraction',
  'physicalInputV1',
  'presentationV1',
  'buttonInputV1',
  'deskStatusV1',
  'actionFeedbackV1',
  'doublePressV1',
  'mediaInfoV1',
  'controlLabelsV1',
  'contextButtonsV1',
  'hostTakeoversV1',
  'quietAckV1',
  'deviceInternalsV1',
  'idleLifeV1',
  'micStateV1',
  'productIdentityV1',
  'buildInfoV1',
  'heldRotationV1',
  'profilePickerV1',
  'holdRingV1',
  'knobHoldV1',
  'heldTurnModeV1',
  'bobberLinkV1',
  'bobberDisplaysV1',
  'usageTokensV1',
  'usageLimitStatusV1',
  'usageScreenV1',
  'usageStepV1',
] as const;
export type CapabilityName = (typeof CAPABILITY_NAMES)[number];

export const HOST_AVAILABILITIES = ['available', 'unsupported', 'unavailable'] as const;
export const HOST_MEDIA = ['observable', 'notObservable'] as const;
export const HOST_FOCUS = ['detecting', 'unknown'] as const;
/** What the computer is doing, as `ConnectionStatusDto.host` reports it. */
export const HOST_PRESENCES = ['active', 'locked', 'sleeping'] as const;
export type HostPresence = (typeof HOST_PRESENCES)[number];

export const HOST_INPUT_PERMISSIONS = ['required', 'granted', 'notNeeded', 'unknown'] as const;

/**
 * Diagnostics for the card and clipboard projection. Unknown values are `null`.
 * The clipboard omits the internal connection generation used to reject stale replies.
 * Carries no port, path or raw device id; the device is only its short hash.
 */
export interface DiagnosticsDto {
  versions: {
    app: string;
    firmware: string | null;
    /** This app's protocol version, `major.minor`. */
    protocol: string;
    negotiatedMinor: number | null;
    capabilities: CapabilityName[];
    deviceHash: string | null;
    /** Which product and board the connected device is. */
    identity: DeviceIdentityDto | null;
  };
  connection: {
    generation: number;
    state: ConnectionState;
    connectedForSecs: number | null;
    reconnects: number;
    retryCount: number;
    lastPongAgeMs: number | null;
    rttMs: number | null;
  };
  health: {
    deviceUptimeMs: number | null;
    freeBytes: number | null;
    malformedFrames: number;
    sequenceGaps: number;
    deviceErrors: number;
  };
  host: {
    systemVolume: (typeof HOST_AVAILABILITIES)[number];
    appVolume: (typeof HOST_AVAILABILITIES)[number];
    media: (typeof HOST_MEDIA)[number];
    focus: (typeof HOST_FOCUS)[number];
    inputPermission: (typeof HOST_INPUT_PERMISSIONS)[number];
  };
  config: {
    status: 'ok' | ConfigNotice;
    schemaVersion: number;
    customBindings: number;
    macros: number;
  };
}

export const CHIP_MODELS = ['esp32c3', 'rp2040'] as const;
export const RESET_REASONS = [
  'powerOn',
  'software',
  'watchdog',
  'brownout',
  'deepSleep',
  'other',
] as const;

/**
 * The developer-mode Device internals card (ADR-0013). `snapshot` is `null` until the device has
 * answered on this connection; inside it, `null` means the device cannot measure that value, never 0.
 */
export interface DeviceInternalsDto {
  connectionGeneration: number;
  /** Age since the native session accepted this report, not since the IPC read. */
  snapshotAgeMs: number | null;
  connected: boolean;
  /** The connected device's firmware reports internals. */
  supported: boolean;
  snapshot: {
    appImageBytes: number | null;
    appPartitionBytes: number | null;
    assetBlobBytes: number | null;
    assetBlobCapBytes: number | null;
    flashTotalBytes: number | null;
    ramTotalBytes: number | null;
    ramStaticBytes: number | null;
    ramFreeBytes: number | null;
    stackFreeMinBytes: number | null;
    busyPercent: number | null;
    composeMs: number | null;
    flushMs: number | null;
    fps: number | null;
    chipModel: (typeof CHIP_MODELS)[number] | null;
    chipRevision: { major: number; minor: number } | null;
    /** Tenths of a degree Celsius. */
    temperatureDeciCelsius: number | null;
    uptimeMs: number | null;
    resetReason: (typeof RESET_REASONS)[number] | null;
    edgeQueueHighWater: number | null;
    droppedEdges: number | null;
    invalidTransitions: number | null;
    framesIn: number | null;
    framesOut: number | null;
    framesRejected: number | null;
  } | null;
}

export interface ConnectionStatusDto {
  connection: ConnectionState;
  desired: SendableState;
  reported: CompanionState | null;
  device: DeviceInfoDto | null;
  incompatibleReason: string | null;
  retryCount: number;
  /** Within-process device-session identity; changes when device uptime may reset. */
  connectionGeneration: number;
  capabilities: CapabilityName[];
  mascotInteraction: boolean;
  mascotAction: MascotActionAppliedDto | null;
  /** `locked` shows the sleeping asa; `sleeping` means the port was released for a suspend. */
  host: HostPresence;
}

export interface MascotActionAppliedDto {
  action: MascotAction;
  personality: MascotPersonality;
  seed: number;
  appliedAtMs: number;
}

/** Closed activity-event vocabulary: runtime validation rejects any other token. */
export const ACTIVITY_EVENT_TYPES = [
  'connectionAttempted',
  'connectionOpened',
  'handshakeStarted',
  'handshakeSucceeded',
  'connectionRetryScheduled',
  'incompatibleFirmware',
  'connectionIoFailure',
  'handshakeTimedOut',
  'heartbeatTimedOut',
  'connectionRecovered',
  'connectionDisconnected',
  'connectionStateChanged',
  'deviceNegotiated',
  'personalityConfigured',
  'selfPlayConfigured',
  'stateRequested',
  'mirroredStateRequested',
  'manualSocialActionRequested',
  'autonomousSocialActionRequested',
  'socialActionApplied',
  'stateSynchronized',
  'deviceStateObserved',
  'deviceDiagnosticFraming',
  'deviceDiagnosticChecksum',
  'deviceDiagnosticVersion',
  'deviceDiagnosticPayload',
  'deviceSequenceGap',
  'deviceDisplayFault',
  'deviceLinkLost',
  'deviceDiagnosticUnknown',
  'deviceError',
  'deviceBusy',
  'deviceTimedOut',
  'protocolMalformedFrame',
  'protocolSequenceGap',
  'actionRequested',
  'actionCompleted',
  'actionFailed',
  'deviceDiscovered',
  'deviceRejected',
  'protocolMessageRejected',
  'protocolFailed',
  'firmwareUpdateStarted',
  'firmwareUpdateCompleted',
  'firmwareUpdateFailed',
  'firmwareAvailable',
  'firmwareUnavailable',
  'firmwareFlashRequested',
  'firmwarePreparing',
  'firmwareSerialReleased',
  'firmwareFlasherStarted',
  'firmwareFlashSucceeded',
  'firmwareReconnectWaiting',
  'firmwareReconnectTimedOut',
  'firmwarePostFlashVerified',
  'firmwarePreparationRejected',
  'sessionNonceUnavailable',
  'inputStaleSessionRejected',
  'inputUnstartedGestureRejected',
  'inputStale',
  'volumeWriteFailed',
  'audioEndpointChanged',
  'audioEndpointLost',
  'displayModeChanged',
  'deskActionRequested',
  'deskActionConfirmed',
  'deskActionUnverified',
  'deskActionFailed',
  'deskActionPermissionRequired',
  'configSaved',
  'configRecovered',
  'configReset',
  'configSaveFailed',
  'hostSuspending',
  'hostResumed',
  'hostLocked',
  'hostUnlocked',
  'appUpdateCheckFailed',
  'appUpdateAvailable',
  'appUpdateInstallStarted',
  'appUpdateInstallFailed',
  'firmwareOfferShown',
  'firmwareOfferAccepted',
  'firmwareOfferLater',
] as const;
export type ActivityEventType = (typeof ACTIVITY_EVENT_TYPES)[number];

export const MASCOT_ACTIONS: readonly MascotAction[] = [
  'greet',
  'pet',
  'tickle',
  'surprise',
  'comfort',
];

export const DISPLAY_MODES = ['asa', 'clock', 'volume', 'media', 'system'] as const;
export type DisplayMode = (typeof DISPLAY_MODES)[number];

export const INTENSITIES = ['low', 'normal', 'high'] as const;
export type Intensity = (typeof INTENSITIES)[number];
/** Low, Normal and High are the calm, cozy and playful personalities. */
export const INTENSITY_PERSONALITY: Record<Intensity, MascotPersonality> = {
  low: 'calm',
  normal: 'cozy',
  high: 'playful',
};
export const CONFIG_NOTICES = [
  'recoveredCorrupt',
  'recoveredNewerVersion',
  'migrated',
  'backupFailed',
] as const;
export type ConfigNotice = (typeof CONFIG_NOTICES)[number];

/** The built-in profiles; a custom profile's id is `custom-<n>`. */
export const PROFILE_IDS = [
  'general',
  'browser',
  'code',
  'media',
  'zoom',
  'teams',
  'capcut',
  'photoshop',
  'aftereffects',
  'premiere',
  'blender',
  'claudecode',
  'codex',
  'opencode',
] as const;
export type BuiltinProfileId = (typeof PROFILE_IDS)[number];
export type ProfileId = BuiltinProfileId | `custom-${number}`;
/** A custom profile's id: `custom-` and 1 to 4 digits. */
export const CUSTOM_PROFILE_ID = /^custom-\d{1,4}$/;
/** The native limits, checked again there. */
export const PROFILE_LIMITS = { customProfiles: 16, apps: 32, nameMax: 32, pinned: 10 } as const;

/** Controls `setBinding` targets. */
export const CONTROL_REFS = [
  'press',
  'hold',
  'doublePress',
  'button1Press',
  'button1Hold',
  'button2Press',
  'button2Hold',
  'button3Press',
  'button3Hold',
] as const;
export type ControlRef = (typeof CONTROL_REFS)[number];

export type ActionSpec =
  | { kind: 'playPause' }
  | { kind: 'previousTrack' }
  | { kind: 'nextTrack' }
  | { kind: 'systemMute' }
  /** Mutes every microphone the OS has, not an app's own mute button. */
  | { kind: 'micMute' }
  /** `app` is the lowercase executable name on Windows (`spotify.exe`), at most 128 characters. */
  | { kind: 'appMute'; app: string }
  | { kind: 'shortcut'; keys: string }
  | { kind: 'launch'; target: string }
  /** Switches the screen between the views chosen under Display. Not valid as a macro step. */
  | { kind: 'switchView' }
  /** Runs a saved macro by its id. Never valid as a macro's own step. */
  | { kind: 'macro'; id: string };
export const ACTION_SPEC_KINDS = [
  'playPause',
  'previousTrack',
  'nextTrack',
  'systemMute',
  'micMute',
  'appMute',
  'shortcut',
  'launch',
  'switchView',
  'macro',
] as const;

export const STEP_SPEC_KINDS = ['action', 'delay'] as const;
/** One step of a macro: run an action (never a macro), or wait. */
export type StepSpec =
  | {
      kind: 'action';
      action: Exclude<ActionSpec, { kind: 'macro' } | { kind: 'switchView' }>;
    }
  | { kind: 'delay'; ms: number };
/** A user macro: its steps run in order. `id` is stable (a-z, 0-9, - and _); bindings name it. */
export interface MacroSpec {
  id: string;
  name: string;
  steps: StepSpec[];
}
/** The native limits, checked again there. */
export const MACRO_LIMITS = { macros: 32, steps: 8, delayMin: 50, delayMax: 2000 } as const;

export const ROTATE_SPEC_KINDS = [
  'systemVolume',
  'shortcuts',
  'appVolume',
  'profilePicker',
] as const;
export type RotateSpec =
  | { kind: 'systemVolume' }
  | { kind: 'shortcuts'; cw: string; ccw: string; label: string }
  /** One app's volume. `label` defaults to the app's name without `.exe`. */
  | { kind: 'appVolume'; app: string; label?: string }
  /** Hold + turn opens the profile picker on the device. */
  | { kind: 'profilePicker' };

/** A replacement for one slot: `action: null` = explicitly unbound. */
export interface SlotSpec {
  action: ActionSpec | null;
  label?: string | null;
}

export interface SlotDto {
  /** `null` = unbound. */
  action: ActionSpec | null;
  /** The custom label; `null` = the action's own. */
  label: string | null;
  /** What the device shows (`''` = unbound). */
  deviceLabel: string;
  /** Changed from the built-in. */
  overridden: boolean;
}

export interface ProfileConfigDto {
  id: ProfileId;
  name: string;
  /** The user's own profile: it can be renamed and deleted. Built-ins cannot. */
  custom: boolean;
  /** Pinned to the device: the knob's Hold-and-turn picker offers it and the middle button's Hold
   *  cycle visits it. */
  inPinCycle: boolean;
  /** Foreground app ids that select this profile (empty for General). */
  apps: string[];
  rotate: { spec: RotateSpec; deviceLabel: string; overridden: boolean };
  /** Hold + turn. The default is the profile picker on the device. */
  heldRotate: { spec: RotateSpec; deviceLabel: string; overridden: boolean };
  press: SlotDto;
  hold: SlotDto;
  /** Knob double press. The default action switches the screen view. */
  doublePress: SlotDto;
  buttons: [ButtonDto, ButtonDto, ButtonDto];
}
export interface ButtonDto {
  press: SlotDto;
  hold: SlotDto;
}

/** Backlight steps, 1 (dimmest, still clearly on) to 5 (full). */
export const BRIGHTNESS_STEPS = 5;

/** The saved settings. `secondaryView: 'cycle'` = a double press steps through every view. */
export interface ConfigDto {
  version: number;
  /** Counts saves and resets in this run: a lower revision is a stale copy. */
  revision: number;
  notice: ConfigNotice | null;
  /** Every profile as resolved: the built-ins with the user's overrides (General first), then the
   *  user's own profiles in list order. */
  profiles: ProfileConfigDto[];
  /** The user's macros, in the order they were created. */
  macros: MacroSpec[];
  display: { defaultView: DisplayMode; secondaryView: DisplayMode | 'cycle'; brightness: number };
  asa: { reactions: boolean; intensity: Intensity };
}
export const MEDIA_STATUSES = ['playing', 'paused', 'stopped'] as const;
export type MediaStatus = (typeof MEDIA_STATUSES)[number];
export const DESK_ACTIONS = [
  'volume',
  'playPause',
  'mute',
  'micMute',
  'shortcut',
  'launch',
  'previousTrack',
  'nextTrack',
  'appVolume',
  'appMute',
  'macro',
  'switchView',
] as const;
export type DeskActionToken = (typeof DESK_ACTIONS)[number];
export const DESK_RESULTS = [
  'processing',
  'stateConfirmed',
  'executionConfirmed',
  'unverified',
  'error',
] as const;
export type DeskResult = (typeof DESK_RESULTS)[number];

export interface DeskActionDto {
  action: DeskActionToken;
  result: DeskResult;
  /** The OS needs a permission first (macOS Accessibility). */
  permissionRequired: boolean;
}

/** An app by foreground id (Windows: `code.exe`; macOS: bundle id) and display name. */
export interface AppRefDto {
  id: string;
  name: string;
}

/** Desk projection. Every unknown value is `null` (never guessed). */
/** Whether the microphones are muted: `yes` only when every one reads muted, never a guess. */
export const MIC_MUTED_STATES = ['yes', 'partial', 'no', 'unknown'] as const;
export type MicMutedState = (typeof MIC_MUTED_STATES)[number];
export const MIC_DEVICE_STATES = [
  'muted',
  'live',
  'unknown',
  'cannotMuteIdle',
  'cannotMuteLive',
  'cannotMuteUnknown',
] as const;
export type MicDeviceState = (typeof MIC_DEVICE_STATES)[number];

export interface MicDeviceDto {
  name: string;
  state: MicDeviceState;
}

/** The computer's microphones. Device names are for this window only; the activity log has none. */
export interface MicDto {
  muted: MicMutedState;
  /** An app is using a microphone; `null` where the OS does not say (never read as "no"). */
  inUse: boolean | null;
  /** The "Live" cue: in use AND unmuted. Unknown on either side is `false`. */
  live: boolean;
  devices: MicDeviceDto[];
}

export interface DeskStatusDto {
  mode: DisplayMode;
  volumePercent: number | null;
  muted: boolean | null;
  media: MediaStatus | null;
  cpuPercent: number | null;
  ramPercent: number | null;
  highLoad: boolean;
  /** Press, Hold and Double press; `null` = unbound. */
  pressAction: DeskActionToken | null;
  holdAction: DeskActionToken | null;
  doublePressAction: DeskActionToken | null;
  /** The three contextual buttons' Press, left to right; `null` = unbound. */
  buttonActions: [DeskActionToken | null, DeskActionToken | null, DeskActionToken | null];
  /** The three contextual buttons' Hold; `null` = unbound. */
  buttonHoldActions: [DeskActionToken | null, DeskActionToken | null, DeskActionToken | null];
  /** The active profile (the config UI keys its tabs by it). */
  profileId: ProfileId;
  /** The active profile's name as the device shows it; `null` = the General fallback. */
  profile: string | null;
  /** The profile was pinned on the device instead of following the app in front. */
  pinned: boolean;
  /** What the knob does, as the device labels it; `''` = suspended here. */
  rotateLabel: string;
  /** Each contextual button's device label; `''` = unbound or suspended here. */
  buttonLabels: [string, string, string];
  /** Now playing, when observable: `null` = unknown, `''` = the player shared none. */
  mediaTitle: string | null;
  mediaArtist: string | null;
  lastAction: DeskActionDto | null;
  mic: MicDto;
  /** The last app in front that is not Solmarin itself (`null` = none yet). */
  recentApp: AppRefDto | null;
}

export const CATALOG_SLOTS = ['rotate', 'discrete'] as const;
export const CATALOG_SCOPES = [
  'system',
  'app',
  'media',
  'display',
  'keyboard',
  'launch',
  'macro',
] as const;
export const CATALOG_VERIFICATIONS = [
  'confirmed',
  'started',
  'unverified',
  'leastOfSteps',
] as const;
export const CATALOG_PARAMS = [
  'none',
  'app',
  'shortcut',
  'shortcutPair',
  'target',
  'macro',
] as const;
export const CATALOG_AVAILABILITIES = ['available', 'unsupported', 'unavailable'] as const;

/**
 * One bindable action. `unsupported` = this OS or build cannot (shown disabled, with `reason`);
 * `unavailable` = not right now.
 */
export interface ActionCatalogEntryDto {
  id: string;
  slot: (typeof CATALOG_SLOTS)[number];
  scope: (typeof CATALOG_SCOPES)[number];
  verification: (typeof CATALOG_VERIFICATIONS)[number];
  params: (typeof CATALOG_PARAMS)[number];
  availability: (typeof CATALOG_AVAILABILITIES)[number];
  reason: string | null;
  /** Runs while the foreground is a protected surface. */
  runsWhenProtected: boolean;
}

export type ActivitySeverity = 'info' | 'warning' | 'error';
export type ActivitySource =
  'connection' | 'action' | 'device' | 'protocol' | 'firmware' | 'config' | 'update';
export type ActivityOutcome =
  | 'observed'
  | 'started'
  | 'succeeded'
  | 'failed'
  | 'rejected'
  | 'retrying'
  | 'applied'
  | 'synchronized'
  | 'busy'
  | 'timedOut'
  | 'available'
  | 'unavailable';
export type ActivityConnectionState = ConnectionState;
export type ActivityDiagnosticCategory =
  'io' | 'handshake' | 'version' | 'framing' | 'checksum' | 'timeout' | 'busy' | 'badPayload';
export type ProtocolMalformedCategory = 'framing' | 'checksum' | 'version' | 'payload';

/** Fixed activity metadata allowlist. Optional fields are omitted by Rust when unavailable. */
export interface ActivityMetadataDto {
  connection?: ActivityConnectionState;
  retryCount: number;
  elapsedMs: number;
  diagnosticCategory?: ActivityDiagnosticCategory;
  diagnosticCode?: number;
  firmwareVersion?: string;
  protocolVersion?: ProtocolVersion;
  deviceIdHashShort?: string;
  capabilities?: number;
  state?: SendableState;
  personality?: MascotPersonality;
  selfPlay?: boolean;
  /** A mascot action name, or (for desk events) a desk action token. */
  action?: MascotAction | DeskActionToken;
  seed?: number;
  appliedAtMs?: number;
  autonomous?: boolean;
  protocolCategory?: ProtocolMalformedCategory;
  payloadLen?: number;
  sequence?: number;
  skipped?: number;
  reported?: CompanionState;
}

/** One native-issued, typed and allowlisted activity event. */
export interface ActivityEventDto {
  id: number;
  at: string;
  type: ActivityEventType;
  summary: string;
  severity: ActivitySeverity;
  source: ActivitySource;
  outcome: ActivityOutcome;
  metadata: ActivityMetadataDto | null;
}

/** Every companion state, in canonical display order. */
export const COMPANION_STATES: readonly CompanionState[] = [
  'booting',
  'idle',
  'happy',
  'busy',
  'sleeping',
  'offline',
];

/** States a host may request the device enter (a subset of {@link COMPANION_STATES}). */
export const SENDABLE_STATES: readonly SendableState[] = ['idle', 'happy', 'busy', 'sleeping'];

/** Panel edge length in pixels (square). Matches `DeviceProfile::SOLMARIN_240`. */
export const PREVIEW_DIM = 240;

/** Canonical preview stream rate (frames per second); the native side caps to this. */
export const PREVIEW_FPS = 30;
/** Semantic changes replayed by the shared Rust animator; no animation math in React. */
export interface AnimationEvent {
  atMs: number;
  state: CompanionState;
}

/** One deterministic social reaction replayed by the native mascot animator. */
export interface MascotActionEvent {
  atMs: number;
  action: MascotAction;
  personality: MascotPersonality;
  seed: number;
  /** Original device uptime from an applied-action acknowledgment. */
  deviceAppliedAtMs?: number;
  /** Device session in which the action was applied. */
  connectionGeneration?: number;
}

export interface AnimationTimeline {
  initialState: CompanionState;
  events: AnimationEvent[];
  actionEvents: MascotActionEvent[];
  /** Asa's own idle moments, replayed by the same code the firmware runs (fixed seed). */
  idleLife?: { personality: MascotPersonality; selfPlay: boolean };
}
export const MAX_ANIMATION_EVENTS = 256;

export const BOBBER_DISPLAYS = ['usage', 'clock', 'agents', 'focus', 'music', 'load'] as const;
export const BOBBER_USAGE_FACES = [
  'livingSeaB',
  'livingSeaA',
  'rings',
  'fuelDial',
  'allAccounts',
  'willItLast',
] as const;
export const BOBBER_CLOCK_FACES = ['digital', 'hands', 'clockWithUsage'] as const;
export const BOBBER_HOLD_ACTIONS = ['quiet', 'microphone', 'lock'] as const;
export const BOBBER_CLOCK_FORMATS = ['system', 'twelveHour', 'twentyFourHour'] as const;

export type BobberDisplay = (typeof BOBBER_DISPLAYS)[number];
type Six<T> = [T, T, T, T, T, T];

export interface BobberSettingsDto {
  order: Six<BobberDisplay>;
  /** Indexed by BOBBER_DISPLAYS, not by the customized order. */
  enabled: Six<boolean>;
  usageFace: (typeof BOBBER_USAGE_FACES)[number];
  clockFace: (typeof BOBBER_CLOCK_FACES)[number];
  hold: (typeof BOBBER_HOLD_ACTIONS)[number];
  byItself: boolean;
  welcome: boolean;
  clockFormat: (typeof BOBBER_CLOCK_FORMATS)[number];
  brightness: number;
  volume: number;
}

// AI accounts. The native core reads usage, receives agent events and owns every file; the
// webview only shows the result. No prompt, reply or credential ever appears in these shapes.

export const AI_PROVIDERS = ['claude', 'codex', 'antigravity', 'opencode', 'copilot'] as const;
export type AiProvider = (typeof AI_PROVIDERS)[number];

export const AI_TEST_ALERT_RESULTS = [
  'received',
  'disconnected',
  'alertsOff',
  'alreadyRunning',
  'notReceived',
] as const;
export type AiTestAlertResult = (typeof AI_TEST_ALERT_RESULTS)[number];

/** Which limit a window is. `scoped` is a narrower weekly limit (for example one model). */
export const AI_WINDOW_KINDS = [
  'fiveHour',
  'weekly',
  'scoped',
  'other',
  'monthly',
  'budget',
] as const;
export type AiWindowKind = (typeof AI_WINDOW_KINDS)[number];

export const AI_USAGE_PROBLEMS = [
  'notInstalled',
  'signedOut',
  'timeout',
  'noAnswer',
  'badFormat',
  'noLimits',
  'costReported',
  'failed',
] as const;
export type AiUsageProblem = (typeof AI_USAGE_PROBLEMS)[number];

export const AI_HOOK_STATES = ['notInstalled', 'installed', 'outdated', 'unreadable'] as const;
export type AiHookState = (typeof AI_HOOK_STATES)[number];
export const AI_HOOK_TRUST = ['trusted', 'off', 'needed'] as const;
export type AiHookTrust = (typeof AI_HOOK_TRUST)[number];

export const AI_SESSION_STATES = ['idle', 'working', 'needsYou', 'finished', 'failed'] as const;
export type AiSessionState = (typeof AI_SESSION_STATES)[number];

export interface AiWindowDto {
  kind: AiWindowKind;
  /** The tool's own name for a `scoped` limit; `null` otherwise. */
  label: string | null;
  usedPercent: number;
  /** Unix time in milliseconds; `null` when the tool gives none. */
  resetsAt: number | null;
  windowMinutes: number | null;
}

export interface AiUsageDto {
  /** The last good reading, kept while `problem` explains why it is not newer. */
  windows: AiWindowDto[];
  /** Copilot only: a non-folder sign-in source to explain on the account card. */
  copilotSignIn?: 'ghCli';
  tokensToday?: { total: number; cacheRead: number; cacheWrite: number };
  tokensReadAt?: number;
  tokensStale?: boolean;
  unlimited?: boolean;
  limitsUnavailable?: boolean;
  readAt: number | null;
  problem: AiUsageProblem | null;
  stale: boolean;
  reading: boolean;
}

export interface AiAccountDto {
  id: string;
  provider: AiProvider;
  name: string;
  /** `null` means the tool's default folder. */
  folder: string | null;
  usageEnabled: boolean;
  alertsEnabled: boolean;
  usage: AiUsageDto;
  hooks: AiHookState;
  /** Codex only: whether it will run the lines. `null` until it has been asked. */
  hookTrust: AiHookTrust | null;
  /** The oldest version alerts are made for, when the installed one is known to be older. */
  alertsNeedVersion: string | null;
  /** The settings file the alert lines live in. */
  hookFile: string;
  questionUpdate: boolean;
  questionVersionUnknown: boolean;
  lastEventAt: number | null;
  /** A search found it and alerts were never turned on: the one question covers it. */
  asksAlerts: boolean;
}

export interface AiSessionDto {
  id: string;
  accountId: string;
  state: AiSessionState;
  /** When this state began. */
  since: number;
  /** When the current piece of work began; `null` if Solmarin did not see it start. */
  startedAt: number | null;
}

/** The most accounts Solmarin keeps. */
export const AI_ACCOUNTS_MAX = 12;

export const AI_SEARCH_STATES = ['never', 'running', 'done'] as const;
export type AiSearchState = (typeof AI_SEARCH_STATES)[number];

/** How the search for signed-in tools stands. */
export interface AiSearchDto {
  state: AiSearchState;
  /** Folders for which the last search got no clear answer. */
  unchecked: string[];
  /** Folders a search does not ask about again, because asking may have cost something. */
  costly: string[];
  /** The list was full, so the last search did not ask about every folder. */
  full: boolean;
}

/** What is left to tell someone who came from the app under its earlier name. */
export interface CarryOverDto {
  oldName: string;
  /**
   * What is open about the earlier settings: some are still to copy (`unmarked`: and that could not
   * be noted), the two versions differ (`ask`), or the earlier ones are chosen and not in place yet.
   */
  settings: 'pending' | 'unmarked' | 'ask' | 'switching' | null;
  /** Where this app's settings are kept before earlier ones replace them. */
  keptFolder: string;
  /** Files that should be in `keptFolder` and are not; the settings can't be put back without them. */
  missingCopies: string[];
  /** Full paths of this app's own settings files that were gone when it started. */
  missingSettings: string[];
  /** macOS: the old app is still installed. */
  oldAppInstalled: boolean;
}

export interface AiSnapshotDto {
  accounts: AiAccountDto[];
  sessions: AiSessionDto[];
  search: AiSearchDto;
}

export interface AiHookPreviewDto {
  accountId: string;
  file: string;
  /** Where the untouched original is copied, or `null` if no copy will be made. */
  backup: string | null;
  /** The lines Solmarin would write. Empty when the file is current. */
  lines: string;
  /** Identifies the file as previewed; installing is refused if it changed since. */
  fingerprint: string;
}

export interface AiNewAccount {
  provider: AiProvider;
  name: string;
  folder: string | null;
}

export interface AiAccountChange {
  id: string;
  name: string;
  usageEnabled: boolean;
  alertsEnabled: boolean;
}

/** The longest account name that fits on the round usage display. */
export const AI_NAME_MAX = 16;

/** The words beside Bobber's figure, each with a preview picture. */
export type BobberScreenId =
  'level' | 'detail' | 'all' | 'agents' | 'need' | 'done' | 'stopped' | 'next';

/** A preview picture: the device renderer's frame, or a fixed example in the browser mock. */
export type ScreenPreview = { pixels: Uint8ClampedArray } | { example: string };
