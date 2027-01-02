// Browser development IPC mock — DEV builds ONLY.
//
// This module is imported lazily behind a static `import.meta.env.DEV` guard (see `./index.ts`), so
// Vite/Rollup drop it entirely from production Tauri bundles (T124). The sentinel below is asserted
// absent from the production build by `scripts/check-mock-excluded.mjs`.

import type {
  AccessibilityState,
  ActionCatalogEntryDto,
  ActionSpec,
  ActivityEventDto,
  AppInfoDto,
  BobberSettingsDto,
  CompanionState,
  ConfigDto,
  DeviceInternalsDto,
  DiagnosticsDto,
  DeviceIdentityDto,
  DeviceCatalogDto,
  ProductPresentationDto,
  FirmwareOfferDto,
  FirmwareStatusDto,
  CarryOverDto,
  OnboardingDto,
  SerialAccessDto,
  StartupSettingsDto,
  UpdateStatusDto,
  MacroSpec,
  StepSpec,
  AppRefDto,
  ConnectionStatusDto,
  ControlRef,
  DeskActionToken,
  DeskActionDto,
  DeskStatusDto,
  DisplayMode,
  Intensity,
  ProfileConfigDto,
  ProfileId,
  RotateSpec,
  SlotDto,
  SlotSpec,
} from './types';
import {
  BOBBER_DISPLAYS,
  CAPABILITY_NAMES,
  CONTROL_REFS,
  COMPANION_STATES,
  MACRO_LIMITS,
  PREVIEW_DIM,
  PROFILE_LIMITS,
} from './types';
import { parseBobberSettings } from './validate';
import { usageSimulationEnabled } from '../usage-simulation';
import {
  mockTapUsageDisplay as tapDisplay,
  mockUsageScreen,
  simulatedArt,
  simulatedConnection,
  simulationPresentation,
} from './mock-usage-screen';
import rotaryArt from '../../../../../products/capstan/recognition.png';

/// A unique marker string; `scripts/check-mock-excluded.mjs` fails if it appears in a prod bundle.
export const MOCK_BUILD_SENTINEL = 'solmarin-ipc-browser-mock-must-not-ship';

export * from './mock-ai';

let bobberSettings: BobberSettingsDto = {
  order: [...BOBBER_DISPLAYS],
  enabled: [true, true, true, true, true, true],
  usageFace: 'livingSeaB',
  clockFace: 'digital',
  hold: 'quiet',
  byItself: true,
  welcome: true,
  clockFormat: 'system',
  brightness: 5,
  volume: 100,
};

export function mockGetBobberSettings(): BobberSettingsDto {
  return parseBobberSettings(bobberSettings);
}

export function mockSetBobberSettings(settings: BobberSettingsDto): BobberSettingsDto {
  bobberSettings = parseBobberSettings(settings);
  return mockGetBobberSettings();
}

export function mockTapUsageDisplay(): void {
  tapDisplay(bobberSettings);
}

export function mockGetUsageScreen(
  generation: number,
  includePixels: boolean,
): ReturnType<typeof mockUsageScreen> {
  return mockUsageScreen(bobberSettings, generation, includePixels);
}

export function mockAppInfo(): AppInfoDto {
  return {
    appVersion: '0.0.0-dev',
    protocolVersion: { major: 0, minor: 1 },
    supportedMajors: [0],
    deviceStudioEnabled: true,
    sourceId: 'c2ff8c4f68de',
  };
}

// Browser preview scenarios for design review: `?mock=connected`, `?mock=incompatible`,
// `?mock=connecting`, `?mock=update` (connected, older firmware) and `?mock=flashfail` (connected,
// last flash failed). Without the parameter the mock is the plain disconnected default.
// Beside any of them, `&fail=devices` never loads the list of devices and `&fail=copies` shows
// settings of the earlier app whose saved copy is missing.
function scenario(): string {
  if (usageSimulationEnabled()) return 'simulated';
  return typeof location === 'undefined'
    ? ''
    : (new URLSearchParams(location.search).get('mock') ?? '');
}

function fails(what: 'devices' | 'copies'): boolean {
  return (
    typeof location !== 'undefined' &&
    new URLSearchParams(location.search).getAll('fail').includes(what)
  );
}

/** The scenarios that show a connected device. */
function connectedScenario(): boolean {
  return ['connected', 'update', 'flashfail'].includes(scenario());
}

let launchAtLogin = false;

export function mockGetStartupSettings(): StartupSettingsDto {
  return { launchAtLogin, platform: scenario() === 'mac' ? 'macos' : 'windows' };
}

// First-run setup. The browser preview starts finished so ordinary pages stay reachable; open
// `?onboarding` to see setup (and `?mock=mac` for the macOS permission step).
let onboardingCompleted: boolean | null = null;
// Whether the one automatic Accessibility ask was made. The preview starts as an install that
// asked already, so the card stays away; `?ask` shows it as an existing install would see it.
let accessibilityAsked: boolean | null = null;

export function mockGetOnboarding(): OnboardingDto {
  onboardingCompleted ??=
    typeof location === 'undefined' || !new URLSearchParams(location.search).has('onboarding');
  accessibilityAsked ??=
    typeof location === 'undefined' || !new URLSearchParams(location.search).has('ask');
  return { completed: onboardingCompleted, accessibilityAsked };
}

export function mockSetOnboarding(completed: boolean): OnboardingDto {
  onboardingCompleted = completed;
  return mockGetOnboarding();
}

export function mockGetCarryOver(): CarryOverDto {
  const missing = fails('copies');
  return {
    oldName: missing ? 'Earlier' : '',
    settings: missing ? 'switching' : null,
    keptFolder: missing ? 'C:/Example/settings-before-the-new-name' : '',
    missingCopies: missing ? ['config.json'] : [],
    missingSettings: [],
    oldAppInstalled: false,
  };
}

export function mockMarkAccessibilityAsked(): OnboardingDto {
  mockGetOnboarding();
  accessibilityAsked = true;
  return mockGetOnboarding();
}

/**
 * Tests only: set the stored state, and the accessibility permission back to its start.
 * `asked` is whether the one automatic Accessibility ask was already made (default: not yet).
 */
export function mockResetOnboarding(completed: boolean, asked = false): void {
  onboardingCompleted = completed;
  accessibilityAsked = asked;
  accessibilityGranted = false;
  launchAtLogin = false;
}

let accessibilityGranted = false;

/** The permission exists on macOS only; the mock grants it when `mockGrantAccessibility` is called. */
export function mockGetAccessibility(): AccessibilityState {
  if (scenario() !== 'mac') return 'notApplicable';
  return accessibilityGranted ? 'granted' : 'missing';
}

/** Stands in for the reset: the stale approval goes away, the permission stays off until granted. */
export function mockResetAccessibility(): AccessibilityState {
  accessibilityGranted = false;
  return mockGetAccessibility();
}

/** Stands in for the user ticking (or, with `false`, unticking) Solmarin in System Settings. */
export function mockGrantAccessibility(granted = true): void {
  accessibilityGranted = granted;
}

const startupListeners = new Set<(settings: StartupSettingsDto) => void>();

export function mockSetLaunchAtLogin(enabled: boolean): StartupSettingsDto {
  launchAtLogin = enabled;
  const settings = mockGetStartupSettings();
  for (const listener of startupListeners) listener(settings);
  return settings;
}

export function mockOnStartupChanged(handler: (settings: StartupSettingsDto) => void): () => void {
  startupListeners.add(handler);
  return () => {
    startupListeners.delete(handler);
  };
}

// USB access (Linux). `?mock=usbdenied` shows the "needs permission" card with its one-click fix,
// `?mock=usbmanual` the same without `pkexec` (a command to copy); the fix then succeeds.
const serialAccessListeners = new Set<(access: SerialAccessDto) => void>();
let usbFixed = false;

export function mockGetSerialAccess(): SerialAccessDto {
  const denied = !usbFixed && ['usbdenied', 'usbmanual'].includes(scenario());
  const canFix = scenario() !== 'usbmanual';
  return {
    denied,
    canFix,
    manualCommand:
      denied && !canFix
        ? 'printf \'%s\\n\' \'SUBSYSTEM=="tty", ATTRS{idVendor}=="2e8a"\' | sudo tee /etc/udev/rules.d/60-solmarin.rules >/dev/null'
        : null,
  };
}

export function mockOnSerialAccess(handler: (access: SerialAccessDto) => void): () => void {
  serialAccessListeners.add(handler);
  return () => {
    serialAccessListeners.delete(handler);
  };
}

export function mockFixSerialAccess(): SerialAccessDto {
  usbFixed = true;
  const access = mockGetSerialAccess();
  for (const listener of serialAccessListeners) listener(access);
  return access;
}

// App updates (ADR-0015). A development build has no updater, so the preview is `disabled`;
// `?mock=appupdate` shows an offered update (and the dialog), `?mock=mac` shows macOS.
const updateListeners = new Set<(status: UpdateStatusDto) => void>();
let updateStatus: UpdateStatusDto | null = null;

function initialUpdateStatus(): UpdateStatusDto {
  const base: UpdateStatusDto = {
    state: 'disabled',
    reason: 'devBuild',
    currentVersion: '0.0.0-dev',
    lastChecked: null,
    autoCheck: true,
    update: null,
    progress: null,
  };
  if (scenario() === 'mac') return { ...base, state: 'unsupported', reason: null };
  if (scenario() !== 'appupdate') return base;
  return {
    ...base,
    state: 'available',
    reason: null,
    lastChecked: new Date().toISOString(),
    update: {
      version: '0.2.0',
      notes:
        '### Features\n\n* Volume knob feels smoother\n* New clock face\n\n### Fixes\n\n* Reconnects faster after sleep',
      date: '2026-10-12T00:00:00Z',
    },
  };
}

function setUpdateStatus(next: UpdateStatusDto): UpdateStatusDto {
  updateStatus = next;
  for (const listener of updateListeners) listener(next);
  return next;
}

export function mockGetUpdateStatus(): UpdateStatusDto {
  updateStatus ??= initialUpdateStatus();
  return updateStatus;
}

export function mockOnUpdateStatus(handler: (status: UpdateStatusDto) => void): () => void {
  updateListeners.add(handler);
  return () => {
    updateListeners.delete(handler);
  };
}

export function mockCheckForUpdates(): UpdateStatusDto {
  const current = mockGetUpdateStatus();
  if (current.state !== 'idle') return current;
  return setUpdateStatus({ ...current, lastChecked: new Date().toISOString() });
}

/** The preview "downloads" (with no size) and then fails, to show the retry path. */
export function mockInstallUpdate(): UpdateStatusDto {
  const current = mockGetUpdateStatus();
  if (!current.update) return current;
  setTimeout(() => setUpdateStatus({ ...current, state: 'failed', progress: null }), 1500);
  return setUpdateStatus({
    ...current,
    state: 'downloading',
    progress: { downloaded: 0, total: null },
  });
}

export function mockDismissUpdate(): UpdateStatusDto {
  const current = mockGetUpdateStatus();
  return setUpdateStatus({
    ...current,
    state: current.state === 'disabled' || current.state === 'unsupported' ? current.state : 'idle',
    update: null,
    progress: null,
  });
}

export function mockSetAutoUpdateCheck(enabled: boolean): UpdateStatusDto {
  return setUpdateStatus({ ...mockGetUpdateStatus(), autoCheck: enabled });
}

// The firmware update offer (ADR-0015, step 6). `?mock=update` offers an update to the connected
// older device; `?mock=incompatible` asks for the required one. "Update now" cannot flash in a
// browser, so it fails like Flash firmware does.
const offerListeners = new Set<(offer: FirmwareOfferDto) => void>();
let firmwareOffer: FirmwareOfferDto | null = null;

function initialFirmwareOffer(): FirmwareOfferDto {
  const none: FirmwareOfferDto = {
    kind: 'none',
    product: null,
    from: null,
    to: null,
    reason: null,
    key: null,
  };
  if (scenario() === 'update') {
    return {
      ...none,
      kind: 'offerOptional',
      product: 'Solmarin Capstan',
      from: '0.1.0',
      to: '0.2.0',
      key: '1:mock:0.2.0',
    };
  }
  if (scenario() === 'incompatible') {
    return { ...none, kind: 'required', to: null, reason: 'protocolTooOld', key: '1::' };
  }
  return none;
}

export function mockGetFirmwareOffer(): FirmwareOfferDto {
  firmwareOffer ??= initialFirmwareOffer();
  return firmwareOffer;
}

export function mockOnFirmwareOffer(handler: (offer: FirmwareOfferDto) => void): () => void {
  offerListeners.add(handler);
  return () => {
    offerListeners.delete(handler);
  };
}

export function mockAcceptFirmwareOffer(): never {
  throw new Error('Open the native Solmarin app to flash firmware.');
}

export function mockDismissFirmwareOffer(): FirmwareOfferDto {
  const next: FirmwareOfferDto = {
    kind: 'none',
    product: null,
    from: null,
    to: null,
    reason: null,
    key: null,
  };
  firmwareOffer = next;
  for (const listener of offerListeners) listener(next);
  return next;
}

/** What a device that reports no identity looks like: the original Solmarin Capstan. */
const mockIdentity: DeviceIdentityDto = {
  product: 'Solmarin Capstan',
  board: 'C3 SuperMini',
  hwRev: null,
  source: 'legacy',
  known: true,
};

const legacyPresentation: ProductPresentationDto = {
  displayName: mockIdentity.product,
  model: 'SLM-CP',
  art: null,
  controlLayout: 'rotary-three-button',
  desktopFeatures: ['controls', 'display'],
  recognitionHint: 'Knob and three buttons',
};

export function mockDeviceCatalog(): DeviceCatalogDto {
  if (fails('devices')) throw new Error('The list of devices is not available.');
  return {
    remembered:
      scenario() === 'none'
        ? null
        : usageSimulationEnabled()
          ? simulationPresentation
          : legacyPresentation,
    announced: [legacyPresentation],
  };
}

export function mockProductArt(key: string): string | null {
  return key === 'capstan' ? rotaryArt : simulatedArt(key);
}

export function mockFirmwareStatus(): FirmwareStatusDto {
  const base: FirmwareStatusDto = {
    available: true,
    phase: 'idle',
    message: 'Firmware ready to flash.',
    imageSize: 786432,
    failure: null,
    bundledVersion: '0.2.0',
    advice: 'unknown',
    wrongProduct: null,
    restoreChoices: [],
  };
  switch (scenario()) {
    case 'simulated':
      return { ...base, bundledVersion: '0.1.1', advice: 'upToDate' };
    case 'incompatible':
      return base;
    case 'update':
      return { ...base, advice: 'updateAvailable' };
    case 'flashfail':
      return {
        ...base,
        phase: 'failed',
        message: 'The device did not enter firmware download mode.',
        failure: 'noDownloadMode',
        advice: 'updateAvailable',
      };
    case 'connected':
      return { ...base, bundledVersion: '0.1.0', advice: 'upToDate' };
    default:
      return {
        ...base,
        available: false,
        message: 'Open the native Solmarin app to flash firmware.',
        imageSize: 0,
        bundledVersion: null,
      };
  }
}

export function mockConnectionStatus(): ConnectionStatusDto {
  const base: ConnectionStatusDto = {
    connection: 'disconnected',
    desired: 'idle',
    reported: null,
    device: null,
    incompatibleReason: null,
    retryCount: 0,
    connectionGeneration: 0,
    capabilities: [],
    mascotInteraction: false,
    mascotAction: null,
    host: 'active',
  };
  switch (scenario()) {
    case 'simulated':
      return simulatedConnection(base);
    case 'connected':
    case 'update':
    case 'flashfail':
      return {
        ...base,
        connection: 'connected',
        reported: 'idle',
        device: {
          presentation: legacyPresentation,
          firmwareVersion: '0.1.0',
          protocolVersion: { major: 0, minor: 1 },
          deviceIdHashShort: '3fa9c1d2',
          identity: mockIdentity,
          build: { sourceId: 'c2ff8c4f68de', dirty: false },
        },
        connectionGeneration: 1,
        capabilities: [...CAPABILITY_NAMES],
        mascotInteraction: true,
      };
    case 'incompatible':
      return {
        ...base,
        connection: 'incompatible',
        incompatibleReason: 'This Solmarin speaks a protocol version this app does not support.',
      };
    case 'connecting':
      return { ...base, connection: 'connecting', retryCount: 2 };
    case 'locked':
      return { ...base, host: 'locked' };
    default:
      return base;
  }
}

export function mockListStates(): CompanionState[] {
  return [...COMPANION_STATES];
}

export function mockActivityLog(): ActivityEventDto[] {
  if (!connectedScenario()) return [];
  const at = (s: number): string => new Date(Date.now() - s * 1000).toISOString();
  const meta = { retryCount: 0, elapsedMs: 0 };
  return [
    {
      id: 1,
      at: at(320),
      type: 'connectionAttempted',
      summary: 'Looking for a Solmarin.',
      severity: 'info',
      source: 'connection',
      outcome: 'started',
      metadata: meta,
    },
    {
      id: 2,
      at: at(318),
      type: 'handshakeSucceeded',
      summary: 'Handshake complete.',
      severity: 'info',
      source: 'connection',
      outcome: 'succeeded',
      metadata: { ...meta, firmwareVersion: '0.1.0', protocolVersion: { major: 0, minor: 1 } },
    },
    {
      id: 3,
      at: at(240),
      type: 'displayModeChanged',
      summary: 'Display view changed.',
      severity: 'info',
      source: 'action',
      outcome: 'applied',
      metadata: meta,
    },
    {
      id: 4,
      at: at(200),
      type: 'deskActionUnverified',
      summary: 'Desk action sent; result unknown.',
      severity: 'warning',
      source: 'action',
      outcome: 'observed',
      metadata: { ...meta, action: 'playPause' },
    },
    {
      id: 5,
      at: at(120),
      type: 'deskActionConfirmed',
      summary: 'Desk action confirmed.',
      severity: 'info',
      source: 'action',
      outcome: 'succeeded',
      metadata: { ...meta, action: 'mute' },
    },
    {
      id: 6,
      at: at(60),
      type: 'heartbeatTimedOut',
      summary: 'Heartbeat timed out.',
      severity: 'error',
      source: 'device',
      outcome: 'timedOut',
      metadata: { ...meta, retryCount: 1 },
    },
    {
      id: 7,
      at: at(55),
      type: 'connectionRecovered',
      summary: 'Connection recovered.',
      severity: 'info',
      source: 'connection',
      outcome: 'succeeded',
      metadata: meta,
    },
  ];
}

const connectedDesk: Partial<DeskStatusDto> = connectedScenario()
  ? {
      media: 'playing',
      mediaTitle: 'Weightless',
      mediaArtist: 'Marconi Union',
      cpuPercent: 87,
      highLoad: true,
      lastAction: { action: 'playPause', result: 'unverified', permissionRequired: false },
      recentApp: { id: 'figma.exe', name: 'Figma' },
    }
  : {};

let deskStatus: DeskStatusDto = {
  mode: 'asa',
  volumePercent: 42,
  muted: false,
  media: null,
  cpuPercent: 23,
  ramPercent: 61,
  highLoad: false,
  pressAction: 'playPause',
  holdAction: 'mute',
  doublePressAction: 'switchView',
  buttonActions: ['previousTrack', 'playPause', 'nextTrack'],
  buttonHoldActions: [null, 'micMute', null],
  profileId: 'general',
  profile: null,
  pinned: false,
  rotateLabel: 'Volume',
  buttonLabels: ['Previous', 'Play/Pause', 'Next'],
  mediaTitle: null,
  mediaArtist: null,
  lastAction: null,
  mic: {
    muted: 'no',
    inUse: null,
    live: false,
    devices: [{ name: 'Built-in Microphone', state: 'live' }],
  },
  recentApp: null,
  ...connectedDesk,
};
const deskListeners = new Set<(status: DeskStatusDto) => void>();

function updateDesk(next: Partial<DeskStatusDto>): void {
  deskStatus = { ...deskStatus, ...next };
  for (const listener of deskListeners) listener(deskStatus);
}

export function mockDeskStatus(): DeskStatusDto {
  return deskStatus;
}

/** Stands in for the person switching to another app: what "add the app in front of me" adds. */
export function mockSetRecentApp(app: AppRefDto | null): void {
  updateDesk({ recentApp: app });
}

/** Stands in for the person using the device: a knob turn, or a press that runs an action. */
export function mockSimulateInput(kind: 'knob' | 'press'): void {
  if (kind === 'knob') {
    updateDesk({ volumePercent: ((deskStatus.volumePercent ?? 0) + 5) % 101 });
    return;
  }
  const last = deskStatus.lastAction?.action === 'playPause' ? 'nextTrack' : 'playPause';
  updateDesk({ lastAction: { action: last, result: 'unverified', permissionRequired: false } });
}

export function mockSetDisplayMode(mode: DisplayMode): void {
  updateDesk({ mode });
}

const ACTION_TOKENS: Record<ActionSpec['kind'], DeskActionToken> = {
  playPause: 'playPause',
  previousTrack: 'previousTrack',
  nextTrack: 'nextTrack',
  systemMute: 'mute',
  micMute: 'micMute',
  appMute: 'appMute',
  shortcut: 'shortcut',
  launch: 'launch',
  switchView: 'switchView',
  macro: 'macro',
};

/** Mirrors native rules loosely: a shortcut/launch needs its text; the outcome is "unverified". */
export function mockTestAction(action: ActionSpec): DeskActionDto {
  if (action.kind === 'shortcut' && !action.keys.trim()) {
    throw new Error('not a valid shortcut');
  }
  if (action.kind === 'launch' && !action.target.trim()) {
    throw new Error('not a valid application');
  }
  if (action.kind === 'appMute' && !action.app.trim()) throw new Error('an app cannot be empty');
  if (action.kind === 'macro' && !config.macros.some((m) => m.id === action.id)) {
    throw new Error('unknown macro');
  }
  // Per-app volume does not exist on macOS: an error, never a fallback to the system mute.
  const unsupported = action.kind === 'appMute' && scenario() === 'mac';
  const result = unsupported
    ? 'error'
    : action.kind === 'systemMute' || action.kind === 'micMute' || action.kind === 'appMute'
      ? 'stateConfirmed'
      : action.kind === 'launch'
        ? 'executionConfirmed'
        : action.kind === 'switchView'
          ? 'stateConfirmed'
          : 'unverified';
  if (action.kind === 'micMute') {
    const muted = deskStatus.mic.muted !== 'yes';
    const devices = deskStatus.mic.devices.map((d) => ({
      ...d,
      state: muted ? ('muted' as const) : ('live' as const),
    }));
    updateDesk({
      mic: {
        ...deskStatus.mic,
        muted: muted ? 'yes' : 'no',
        live: !muted && deskStatus.mic.inUse === true,
        devices,
      },
    });
  }
  const outcome: DeskActionDto = {
    action: ACTION_TOKENS[action.kind],
    result,
    permissionRequired: false,
  };
  updateDesk({
    muted: action.kind === 'systemMute' ? !deskStatus.muted : deskStatus.muted,
    lastAction: outcome,
  });
  return outcome;
}

/** Mirrors the native rotate test: a volume nudge that ends where it began, or the cw shortcut. */
export function mockTestRotate(rotate: RotateSpec): DeskActionDto {
  if (rotate.kind === 'shortcuts' && !rotate.cw.trim()) throw new Error('not a valid shortcut');
  if (rotate.kind === 'appVolume' && !rotate.app.trim()) throw new Error('an app cannot be empty');
  // Per-app volume does not exist on macOS: an error, never a fallback to the system volume.
  const unsupported = rotate.kind === 'appVolume' && scenario() === 'mac';
  const outcome: DeskActionDto = {
    action:
      rotate.kind === 'shortcuts'
        ? 'shortcut'
        : rotate.kind === 'appVolume'
          ? 'appVolume'
          : 'volume',
    result: unsupported ? 'error' : rotate.kind === 'shortcuts' ? 'unverified' : 'stateConfirmed',
    permissionRequired: false,
  };
  updateDesk({ lastAction: outcome });
  return outcome;
}

/** Mirrors the native on-screen turn: two points a step, clamped, and only for a volume. */
export function mockTurnVolume(rotate: RotateSpec, detents: number): DeskActionDto {
  if (rotate.kind !== 'systemVolume' && rotate.kind !== 'appVolume') {
    throw new Error('only a volume can be turned from the app');
  }
  if (detents === 0 || Math.abs(detents) > 25)
    throw new Error('a turn is 1 to 25 steps either way');
  const app = rotate.kind === 'appVolume';
  const outcome: DeskActionDto = {
    action: app ? 'appVolume' : 'volume',
    result: app && scenario() === 'mac' ? 'error' : 'stateConfirmed',
    permissionRequired: false,
  };
  const volume = Math.max(0, Math.min(100, (deskStatus.volumePercent ?? 0) + detents * 2));
  updateDesk({
    volumePercent: app ? deskStatus.volumePercent : volume,
    lastAction: outcome,
  });
  return outcome;
}

const catalogEntry = (
  id: string,
  slot: ActionCatalogEntryDto['slot'],
  scope: ActionCatalogEntryDto['scope'],
  verification: ActionCatalogEntryDto['verification'],
  params: ActionCatalogEntryDto['params'],
  runsWhenProtected: boolean,
  unsupportedReason: string | null = null,
): ActionCatalogEntryDto => ({
  id,
  slot,
  scope,
  verification,
  params,
  availability: unsupportedReason ? 'unsupported' : 'available',
  reason: unsupportedReason,
  runsWhenProtected,
});

/** The native catalog; under `?mock=mac`, App Volume and App Mute are unsupported (macOS has no
 *  per-app volume). */
export function mockListActionCatalog(): ActionCatalogEntryDto[] {
  const appUnsupported = scenario() === 'mac' ? "Per-app volume isn't available on macOS" : null;
  return [
    catalogEntry('systemVolume', 'rotate', 'system', 'confirmed', 'none', true),
    catalogEntry('appVolume', 'rotate', 'app', 'confirmed', 'app', true, appUnsupported),
    catalogEntry('knobShortcuts', 'rotate', 'keyboard', 'unverified', 'shortcutPair', false),
    catalogEntry('playPause', 'discrete', 'media', 'unverified', 'none', true),
    catalogEntry('previousTrack', 'discrete', 'media', 'unverified', 'none', true),
    catalogEntry('nextTrack', 'discrete', 'media', 'unverified', 'none', true),
    catalogEntry('systemMute', 'discrete', 'system', 'confirmed', 'none', true),
    catalogEntry('micMute', 'discrete', 'system', 'confirmed', 'none', true),
    catalogEntry('appMute', 'discrete', 'app', 'confirmed', 'app', true, appUnsupported),
    catalogEntry('shortcut', 'discrete', 'keyboard', 'unverified', 'shortcut', false),
    catalogEntry('launch', 'discrete', 'launch', 'started', 'target', false),
    catalogEntry('macro', 'discrete', 'macro', 'leastOfSteps', 'macro', false),
    catalogEntry('switchView', 'discrete', 'display', 'confirmed', 'none', true),
  ];
}

function actionLabel(action: ActionSpec | null): string {
  switch (action?.kind) {
    case undefined:
      return '';
    case 'playPause':
      return 'Play/Pause';
    case 'previousTrack':
      return 'Previous';
    case 'nextTrack':
      return 'Next';
    case 'systemMute':
    case 'appMute':
      return 'Mute';
    case 'micMute':
      return 'Mic';
    case 'switchView':
      return 'View';
    case 'shortcut':
      return action.keys;
    case 'launch':
      return action.target;
    case 'macro':
      return config.macros.find((m) => m.id === action.id)?.name ?? '';
  }
}

/** What the device calls a knob binding: an app's own name unless it was labelled. */
function rotateLabel(rotate: RotateSpec): string {
  switch (rotate.kind) {
    case 'systemVolume':
      return 'Volume';
    case 'shortcuts':
      return rotate.label;
    case 'appVolume':
      return rotate.label ?? rotate.app.replace(/\.exe$/, '');
    case 'profilePicker':
      return '';
  }
}

function slot(action: ActionSpec | null, label: string | null = null): SlotDto {
  return { action, label, deviceLabel: label ?? actionLabel(action), overridden: false };
}
const key = (keys: string): ActionSpec => ({ kind: 'shortcut', keys });
const media = { kind: 'playPause' } as const;
const micHold = (): SlotDto => slot({ kind: 'micMute' }, 'Mic mute');
const mediaButtons: ProfileConfigDto['buttons'] = [
  { press: slot({ kind: 'previousTrack' }), hold: slot(null) },
  { press: slot(media), hold: micHold() },
  { press: slot({ kind: 'nextTrack' }), hold: slot(null) },
];
/** The meeting profiles: the left button mutes the OS microphones, the others are the app's keys. */
const meetingButtons = (
  buttons: [[string, string], [string, string]],
): ProfileConfigDto['buttons'] => [
  { press: slot({ kind: 'micMute' }), hold: slot(null) },
  {
    press: slot(buttons[0][1] ? key(buttons[0][1]) : null, buttons[0][0] || null),
    hold: micHold(),
  },
  {
    press: slot(buttons[1][1] ? key(buttons[1][1]) : null, buttons[1][0] || null),
    hold: slot(null),
  },
];
const shortcutButtons = (
  buttons: [[string, string], [string, string], [string, string]],
): ProfileConfigDto['buttons'] => [
  {
    press: slot(buttons[0][1] ? key(buttons[0][1]) : null, buttons[0][0] || null),
    hold: slot(null),
  },
  {
    press: slot(buttons[1][1] ? key(buttons[1][1]) : null, buttons[1][0] || null),
    hold: micHold(),
  },
  {
    press: slot(buttons[2][1] ? key(buttons[2][1]) : null, buttons[2][0] || null),
    hold: slot(null),
  },
];
function builtin(
  id: ProfileId,
  name: string,
  apps: string[],
  buttons: ProfileConfigDto['buttons'] = mediaButtons,
  rotate: ProfileConfigDto['rotate']['spec'] = { kind: 'systemVolume' },
): ProfileConfigDto {
  return {
    id,
    name,
    custom: false,
    inPinCycle: true,
    apps,
    rotate: {
      spec: rotate,
      deviceLabel: rotateLabel(rotate),
      overridden: false,
    },
    heldRotate: {
      spec: { kind: 'profilePicker' },
      deviceLabel: '',
      overridden: false,
    },
    press: slot({ kind: 'systemMute' }),
    hold: slot(null),
    doublePress: slot({ kind: 'switchView' }),
    buttons,
  };
}

/** The built-in profiles as Windows resolves them (what `?mock` shows before any override). */
function builtinProfiles(): ProfileConfigDto[] {
  return [
    builtin('general', 'General', []),
    builtin(
      'browser',
      'Browser',
      ['chrome.exe', 'msedge.exe', 'firefox.exe', 'brave.exe'],
      shortcutButtons([
        ['Back', 'Alt+Left'],
        ['Reload', 'Ctrl+R'],
        ['Forward', 'Alt+Right'],
      ]),
    ),
    builtin(
      'code',
      'Code',
      [
        'code.exe',
        'cursor.exe',
        'devenv.exe',
        'idea64.exe',
        'pycharm64.exe',
        'webstorm64.exe',
        'goland64.exe',
        'clion64.exe',
        'rider64.exe',
        'rustrover64.exe',
      ],
      shortcutButtons([
        ['Terminal', 'Ctrl+`'],
        ['Run', 'F5'],
        ['Git', 'Ctrl+Shift+G'],
      ]),
    ),
    builtin('media', 'Media', ['spotify.exe']),
    builtin(
      'zoom',
      'Zoom',
      ['zoom.exe'],
      meetingButtons([
        ['Camera', 'Alt+V'],
        ['Leave', 'Alt+Q'],
      ]),
    ),
    builtin(
      'teams',
      'Teams',
      ['ms-teams.exe', 'teams.exe'],
      meetingButtons([
        ['Camera', 'Ctrl+Shift+O'],
        ['Leave', 'Ctrl+Shift+H'],
      ]),
    ),
    ...[
      builtin(
        'capcut',
        'CapCut',
        ['capcut.exe'],
        shortcutButtons([
          ['Play', 'Space'],
          ['Split', 'Ctrl+B'],
          ['', ''],
        ]),
      ),
      builtin(
        'photoshop',
        'Photoshop',
        ['photoshop.exe'],
        shortcutButtons([
          ['Undo', 'Ctrl+Z'],
          ['Redo', 'Ctrl+Shift+Z'],
          ['Brush', 'B'],
        ]),
      ),
      builtin(
        'aftereffects',
        'After Effects',
        ['afterfx.exe'],
        shortcutButtons([
          ['Undo', 'Ctrl+Z'],
          ['Redo', 'Ctrl+Shift+Z'],
          ['', ''],
        ]),
      ),
      builtin(
        'premiere',
        'Premiere Pro',
        ['adobe premiere pro.exe'],
        shortcutButtons([
          ['', ''],
          ['Play', 'Space'],
          ['', ''],
        ]),
      ),
      builtin(
        'blender',
        'Blender',
        ['blender.exe'],
        shortcutButtons([
          ['Undo', 'Ctrl+Z'],
          ['Redo', 'Ctrl+Shift+Z'],
          ['', ''],
        ]),
      ),
      builtin(
        'claudecode',
        'Claude Code',
        [],
        shortcutButtons([
          ['Search', 'Ctrl+R'],
          ['Transcript', 'Ctrl+O'],
          ['', ''],
        ]),
      ),
      builtin(
        'codex',
        'Codex',
        [],
        shortcutButtons([
          ['Search', 'Ctrl+R'],
          ['Copy', 'Ctrl+O'],
          ['', ''],
        ]),
      ),
      builtin(
        'opencode',
        'OpenCode',
        [],
        shortcutButtons([
          ['', ''],
          ['', ''],
          ['', ''],
        ]),
      ),
    ].map((profile) => ({ ...profile, inPinCycle: false })),
  ];
}

function defaultConfig(): ConfigDto {
  return {
    version: 3,
    revision: 0,
    notice: null,
    profiles: builtinProfiles(),
    macros: [],
    display: { defaultView: 'asa', secondaryView: 'system', brightness: 5 },
    asa: { reactions: true, intensity: 'normal' },
  };
}
let config: ConfigDto = defaultConfig();
const configListeners = new Set<(config: ConfigDto) => void>();

function saveConfig(
  next: Pick<ConfigDto, 'display' | 'asa' | 'profiles'> & Partial<Pick<ConfigDto, 'macros'>>,
  notice: ConfigDto['notice'],
): ConfigDto {
  config = { ...config, ...next, notice, revision: config.revision + 1 };
  for (const listener of configListeners) listener(config);
  return config;
}

/** Keeps the desk status in step with the active profile's bindings. */
function syncDesk(): void {
  const active = config.profiles.find((p) => p.id === deskStatus.profileId);
  if (!active) return;
  const action = (s: SlotDto): DeskStatusDto['holdAction'] =>
    !s.action ? null : s.action.kind === 'systemMute' ? 'mute' : s.action.kind;
  updateDesk({
    pressAction: action(active.press),
    holdAction: action(active.hold),
    doublePressAction: action(active.doublePress),
    buttonActions: [
      action(active.buttons[0].press),
      action(active.buttons[1].press),
      action(active.buttons[2].press),
    ],
    buttonHoldActions: [
      action(active.buttons[0].hold),
      action(active.buttons[1].hold),
      action(active.buttons[2].hold),
    ],
    rotateLabel: active.rotate.deviceLabel,
    buttonLabels: [
      active.buttons[0].press.deviceLabel,
      active.buttons[1].press.deviceLabel,
      active.buttons[2].press.deviceLabel,
    ],
  });
}

const mockStartedAt = Date.now();

/** Richer under `?mock=connected`; every figure is unknown (null) when disconnected. */
export function mockGetDiagnostics(): DiagnosticsDto {
  const connected = connectedScenario();
  const seconds = Math.floor((Date.now() - mockStartedAt) / 1000);
  return {
    versions: {
      app: '0.1.0',
      firmware: connected ? '0.1.0' : null,
      protocol: '0.1',
      negotiatedMinor: connected ? 1 : null,
      capabilities: connected ? [...CAPABILITY_NAMES] : [],
      deviceHash: connected ? '3fa9c1d2' : null,
      identity: connected ? mockIdentity : null,
    },
    connection: {
      generation: connected ? 1 : 0,
      state: connected ? 'connected' : 'disconnected',
      connectedForSecs: connected ? 754 + seconds : null,
      reconnects: connected ? 1 : 0,
      retryCount: 0,
      lastPongAgeMs: connected ? 420 : null,
      rttMs: connected ? 6 : null,
    },
    health: {
      deviceUptimeMs: connected ? 3_723_000 + seconds * 1000 : null,
      freeBytes: connected ? 182_400 : null,
      malformedFrames: connected ? 2 : 0,
      sequenceGaps: 0,
      deviceErrors: 0,
    },
    host: {
      systemVolume: 'available',
      appVolume: scenario() === 'mac' ? 'unsupported' : 'available',
      media: 'observable',
      focus: 'detecting',
      inputPermission:
        scenario() === 'mac' ? (accessibilityGranted ? 'granted' : 'required') : 'notNeeded',
    },
    config: {
      status: 'ok',
      schemaVersion: config.version,
      customBindings: 3,
      macros: config.macros.length,
    },
  };
}

/** Under `?mock=connected`, a plausible snapshot with the temperature left unavailable. */
export function mockGetDeviceInternals(): DeviceInternalsDto {
  const connected = connectedScenario();
  const seconds = Math.floor((Date.now() - mockStartedAt) / 1000);
  return {
    connected,
    connectionGeneration: connected ? 1 : 0,
    snapshotAgeMs: connected ? 0 : null,
    supported: connected,
    snapshot: connected
      ? {
          appImageBytes: 742_880,
          appPartitionBytes: 4_128_768,
          assetBlobBytes: 61_440,
          assetBlobCapBytes: 131_072,
          flashTotalBytes: 4_194_304,
          ramTotalBytes: 320_512,
          ramStaticBytes: 125_600,
          ramFreeBytes: 188_000,
          stackFreeMinBytes: 190_400,
          busyPercent: 12 + (seconds % 5),
          composeMs: 6,
          flushMs: 21,
          fps: 30,
          chipModel: 'esp32c3',
          chipRevision: { major: 0, minor: 4 },
          temperatureDeciCelsius: null,
          uptimeMs: 3_723_000 + seconds * 1000,
          resetReason: 'powerOn',
          edgeQueueHighWater: 6,
          droppedEdges: 0,
          invalidTransitions: 0,
          framesIn: 3_910 + seconds,
          framesOut: 7_802 + seconds * 2,
          framesRejected: 0,
        }
      : null,
  };
}

export function mockGetConfig(): ConfigDto {
  return config;
}

/** Mirrors native rules: a double-press view equal to the default is refused; moving the default
 *  view takes the device there. */
export function mockSetDisplaySettings(
  defaultView: DisplayMode,
  secondaryView: DisplayMode | 'cycle',
): ConfigDto {
  if (secondaryView === defaultView) {
    throw new Error('the double-press view must differ from the default view');
  }
  const moved = defaultView !== config.display.defaultView;
  const saved = saveConfig(
    {
      display: { defaultView, secondaryView, brightness: config.display.brightness },
      asa: config.asa,
      profiles: config.profiles,
    },
    null,
  );
  if (moved) updateDesk({ mode: defaultView });
  return saved;
}

export function mockSetBrightness(step: number): ConfigDto {
  if (!Number.isInteger(step) || step < 1 || step > 5) {
    throw new Error('unknown brightness step');
  }
  return saveConfig(
    {
      display: { ...config.display, brightness: step },
      asa: config.asa,
      profiles: config.profiles,
    },
    null,
  );
}

export function mockSetAsaSettings(reactions: boolean, intensity: Intensity): ConfigDto {
  return saveConfig(
    { display: config.display, asa: { reactions, intensity }, profiles: config.profiles },
    null,
  );
}

export function mockResetConfig(): ConfigDto {
  const fresh = defaultConfig();
  const saved = saveConfig(fresh, null);
  updateDesk({ mode: fresh.display.defaultView, profileId: 'general', profile: null });
  syncDesk();
  return saved;
}

function mockLabel(label: string): string {
  const text = label.trim();
  if (!text) throw new Error('a label cannot be empty');
  if ([...text].length > 32) throw new Error('a label is at most 32 characters');
  if (/[^\u0020-\u007e\u00a0-\u00ff]/.test(text)) {
    throw new Error('a label can only use Latin-1 characters');
  }
  return text;
}

function mockShortcut(keys: string): string {
  if (!keys.trim() || keys.trim().endsWith('+')) throw new Error('not a valid shortcut');
  return keys.trim();
}

/** Native rule: an app id is lowercased, 1 to 128 characters, a name and not a path. */
function mockAppId(app: string): string {
  const id = app.trim().toLowerCase();
  if (!id) throw new Error('an app cannot be empty');
  if (id.length > 128) throw new Error('an app is at most 128 characters');
  if (/[\\/]/.test(id)) throw new Error('an app is a name, not a path');
  return id;
}

function mockAppVolume(rotate: Extract<RotateSpec, { kind: 'appVolume' }>): RotateSpec {
  const app = mockAppId(rotate.app);
  return rotate.label
    ? { kind: 'appVolume', app, label: mockLabel(rotate.label) }
    : { kind: 'appVolume', app };
}

function mockAction(action: ActionSpec): ActionSpec {
  if (action.kind === 'macro' && !config.macros.some((m) => m.id === action.id)) {
    throw new Error('unknown macro');
  }
  if (action.kind === 'appMute') return { kind: 'appMute', app: mockAppId(action.app) };
  if (action.kind === 'shortcut') return { kind: 'shortcut', keys: mockShortcut(action.keys) };
  if (action.kind === 'launch') {
    if (!action.target.trim()) throw new Error('not a valid application');
    return { kind: 'launch', target: action.target.trim() };
  }
  return action;
}

function editProfile(
  id: ProfileId,
  resetting: boolean,
  edit: (profile: ProfileConfigDto, builtin: ProfileConfigDto) => void,
): ConfigDto {
  // One at a time: built-in profiles share parts, and a clone of the list would keep sharing them.
  const profiles = config.profiles.map((p) => structuredClone(p));
  const profile = profiles.find((p) => p.id === id);
  if (!profile) throw new Error('unknown profile');
  const original = builtinProfiles().find((p) => p.id === id) ?? profile;
  if (profile.custom && resetting) {
    throw new Error('a custom profile is reset as a whole, back to General');
  }
  edit(profile, original);
  // A custom profile holds every slot, so none of them reads as changed.
  if (profile.custom) clearOverridden(profile);
  const saved = saveConfig({ display: config.display, asa: config.asa, profiles }, null);
  syncDesk();
  return saved;
}

/** Mirrors native rules loosely: a reset (`null`) restores the built-in slot, an unbound slot
 *  drops its label, and labels and shortcuts are validated. */
export function mockSetBinding(
  profile: ProfileId,
  control: ControlRef,
  slot: SlotSpec | null,
): ConfigDto {
  if (!CONTROL_REFS.includes(control)) throw new Error('unknown or fixed control');
  const next = slot && {
    action: slot.action && mockAction(slot.action),
    label: slot.action && slot.label ? mockLabel(slot.label) : null,
  };
  return editProfile(profile, !next, (target, builtin) => {
    const place = (get: (p: ProfileConfigDto) => SlotDto, put: (d: SlotDto) => void) => {
      put(
        next
          ? { ...slotOf(next.action, next.label), overridden: true }
          : structuredClone(get(builtin)),
      );
    };
    const button = (i: 0 | 1 | 2, which: 'press' | 'hold') =>
      place(
        (p) => p.buttons[i][which] as SlotDto,
        (d) => {
          target.buttons[i][which] = d;
        },
      );
    switch (control) {
      case 'press':
        return place(
          (p) => p.press,
          (d) => {
            target.press = d;
          },
        );
      case 'hold':
        return place(
          (p) => p.hold,
          (d) => {
            target.hold = d;
          },
        );
      case 'button1Press':
        return button(0, 'press');
      case 'button1Hold':
        return button(0, 'hold');
      case 'button2Press':
        return button(1, 'press');
      case 'button2Hold':
        return button(1, 'hold');
      case 'doublePress':
        return place(
          (p) => p.doublePress,
          (d) => {
            target.doublePress = d;
          },
        );
      case 'button3Press':
        return button(2, 'press');
      case 'button3Hold':
        return button(2, 'hold');
    }
  });
}

function slotOf(action: ActionSpec | null, label: string | null): SlotDto {
  return slot(action, label);
}

export function mockSetHeldRotate(profile: ProfileId, rotate: RotateSpec | null): ConfigDto {
  return editProfile(profile, !rotate, (target) => {
    if (!rotate || rotate.kind === 'profilePicker') {
      target.heldRotate = {
        spec: { kind: 'profilePicker' },
        deviceLabel: '',
        overridden: false,
      };
      return;
    }
    const spec: RotateSpec =
      rotate.kind === 'shortcuts'
        ? {
            kind: 'shortcuts',
            cw: mockShortcut(rotate.cw),
            ccw: mockShortcut(rotate.ccw),
            label: mockLabel(rotate.label),
          }
        : rotate.kind === 'appVolume'
          ? mockAppVolume(rotate)
          : rotate;
    target.heldRotate = {
      spec,
      deviceLabel: rotateLabel(spec),
      overridden: true,
    };
  });
}

export function mockSetRotate(profile: ProfileId, rotate: RotateSpec | null): ConfigDto {
  return editProfile(profile, !rotate, (target, builtin) => {
    if (!rotate) {
      target.rotate = structuredClone(builtin.rotate);
      return;
    }
    const spec: RotateSpec =
      rotate.kind === 'shortcuts'
        ? {
            kind: 'shortcuts',
            cw: mockShortcut(rotate.cw),
            ccw: mockShortcut(rotate.ccw),
            label: mockLabel(rotate.label),
          }
        : rotate.kind === 'appVolume'
          ? mockAppVolume(rotate)
          : rotate;
    target.rotate = {
      spec,
      deviceLabel: rotateLabel(spec),
      overridden: true,
    };
  });
}

/** Whether any profile binds macro `id`. */
function macroBound(id: string): boolean {
  const bound = (s: SlotDto): boolean => s.action?.kind === 'macro' && s.action.id === id;
  return config.profiles.some(
    (p) =>
      bound(p.press) ||
      bound(p.hold) ||
      bound(p.doublePress) ||
      p.buttons.some((b) => bound(b.press) || bound(b.hold)),
  );
}

/** Re-derives each macro-bound slot's device label (a rename shows on the device). */
function relabelMacros(profiles: ProfileConfigDto[]): void {
  const fix = (s: SlotDto): void => {
    if (s.action?.kind === 'macro' && s.label === null) {
      s.deviceLabel = actionLabel(s.action);
    }
  };
  for (const p of profiles) {
    fix(p.press);
    fix(p.hold);
    fix(p.doublePress);
    for (const b of p.buttons) {
      fix(b.press);
      fix(b.hold);
    }
  }
}

/** Mirrors the native rules: limits, no nesting, delays of 50 to 2000 ms, at least one action. */
function mockMacro(spec: MacroSpec): MacroSpec {
  const { macros, steps: maxSteps, delayMin, delayMax } = MACRO_LIMITS;
  if (!/^[a-z0-9_-]{1,64}$/.test(spec.id)) {
    throw new Error('a macro id is 1 to 64 of a-z, 0-9, - and _');
  }
  if (spec.steps.length > maxSteps) throw new Error(`a macro has at most ${maxSteps} steps`);
  const steps = spec.steps.map((step): StepSpec => {
    if (step.kind === 'delay') {
      if (step.ms < delayMin || step.ms > delayMax) {
        throw new Error(`a delay is ${delayMin} to ${delayMax} ms`);
      }
      return step;
    }
    const { action } = step;
    if ((action as ActionSpec).kind === 'macro') throw new Error('a macro cannot contain a macro');
    if ((action as ActionSpec).kind === 'switchView') {
      throw new Error('a macro cannot switch the view');
    }
    return {
      kind: 'action',
      action: mockAction(action) as Extract<StepSpec, { kind: 'action' }>['action'],
    };
  });
  if (!steps.some((step) => step.kind === 'action')) {
    throw new Error('a macro needs at least one action step');
  }
  if (!config.macros.some((m) => m.id === spec.id) && config.macros.length >= macros) {
    throw new Error(`at most ${macros} macros`);
  }
  return { id: spec.id, name: mockLabel(spec.name), steps };
}

export function mockSaveMacro(spec: MacroSpec): ConfigDto {
  const saved = mockMacro(spec);
  const exists = config.macros.some((m) => m.id === saved.id);
  const list = exists
    ? config.macros.map((m) => (m.id === saved.id ? saved : m))
    : [...config.macros, saved];
  const profiles = structuredClone(config.profiles);
  config = { ...config, macros: list };
  relabelMacros(profiles);
  const result = saveConfig(
    { display: config.display, asa: config.asa, profiles, macros: list },
    null,
  );
  syncDesk();
  return result;
}

/** Refused while a control is bound to it, so nothing becomes unbound silently. */
export function mockDeleteMacro(id: string): ConfigDto {
  if (macroBound(id)) {
    throw new Error('This macro is still bound to a control. Unbind it first.');
  }
  if (!config.macros.some((m) => m.id === id)) throw new Error('unknown macro');
  return saveConfig(
    {
      display: config.display,
      asa: config.asa,
      profiles: config.profiles,
      macros: config.macros.filter((m) => m.id !== id),
    },
    null,
  );
}

function clearOverridden(profile: ProfileConfigDto): void {
  const slots = [profile.press, profile.hold, profile.doublePress];
  for (const b of profile.buttons) slots.push(b.press, b.hold);
  for (const slot of slots) slot.overridden = false;
  profile.rotate.overridden = false;
  profile.heldRotate.overridden = false;
}

/** The bindings a custom profile starts with: General's as they are now. */
function copyOfGeneral(): Pick<
  ProfileConfigDto,
  'rotate' | 'heldRotate' | 'press' | 'hold' | 'doublePress' | 'buttons'
> {
  const { rotate, heldRotate, press, hold, doublePress, buttons } = structuredClone(
    config.profiles[0],
  );
  const copy = { rotate, heldRotate, press, hold, doublePress, buttons };
  clearOverridden({ ...config.profiles[0], ...copy });
  return copy;
}

/** A built-in goes back to its built-in bindings and app list (apps another profile holds stay
 *  there; apps it had been given return to where they would match); a custom profile goes back to
 *  a fresh copy of General's bindings, keeping its name and apps. */
export function mockResetProfile(profile: ProfileId): ConfigDto {
  const target = config.profiles.find((p) => p.id === profile);
  if (!target) throw new Error('unknown profile');
  if (target.custom) {
    const profiles = structuredClone(config.profiles);
    const fresh = copyOfGeneral();
    Object.assign(profiles.find((p) => p.id === profile) ?? {}, fresh);
    return saveConfig({ display: config.display, asa: config.asa, profiles }, null);
  }
  const profiles = structuredClone(config.profiles);
  const mine = profiles.find((p) => p.id === profile) as ProfileConfigDto;
  const original = builtinProfiles().find((p) => p.id === profile) as ProfileConfigDto;
  const given = mine.apps.filter((app) => !original.apps.includes(app));
  const heldElsewhere = (app: string): boolean =>
    profiles.some((p) => p.id !== profile && p.apps.includes(app));
  Object.assign(mine, {
    ...structuredClone(original),
    apps: original.apps.filter((app) => !heldElsewhere(app)),
  });
  returnApps(profiles, given);
  const saved = saveConfig({ display: config.display, asa: config.asa, profiles }, null);
  syncDesk();
  return saved;
}

/** Apps no profile holds any more go back to the built-in profile that lists them. */
function returnApps(profiles: ProfileConfigDto[], apps: string[]): void {
  for (const app of apps) {
    if (profiles.some((p) => p.apps.includes(app))) continue;
    const owner = builtinProfiles().find((p) => p.apps.includes(app));
    profiles.find((p) => p.id === owner?.id)?.apps.push(app);
  }
}

function mockProfileName(name: string): string {
  const text = name.trim();
  if (!text) throw new Error('a profile name cannot be empty');
  if ([...text].length > PROFILE_LIMITS.nameMax) {
    throw new Error('a profile name is at most 32 characters');
  }
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f]/.test(text)) {
    throw new Error('a profile name cannot hold control characters');
  }
  return text;
}

/** A profile name for an app: its display name cut to the panel's limit with an ellipsis, or the
 *  app id without `.exe`. */
function nameForApp(name: string, app: string): string {
  const flat = (text: string): string => text.split(/\s+/).filter(Boolean).join(' ');
  const chosen = flat(name) || flat(app.replace(/\.exe$/, ''));
  const chars = [...chosen];
  return chars.length > PROFILE_LIMITS.nameMax
    ? `${chars.slice(0, PROFILE_LIMITS.nameMax - 1).join('')}\u2026`
    : chosen;
}

function mockAppKey(app: string): string {
  const id = app.trim().toLowerCase();
  if (!id) throw new Error('an app cannot be empty');
  if (id.length > 128) throw new Error('an app is at most 128 characters');
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f/\\]/.test(id)) throw new Error('an app is a name, not a path');
  return id;
}

/** Moves `app` into `profiles[target]`, out of every other; General simply holds what no one does,
 *  and a built-in app moved to General leaves its built-in profile. */
function moveApp(profiles: ProfileConfigDto[], target: ProfileId, app: string): void {
  const into = profiles.find((p) => p.id === target);
  if (!into) throw new Error('unknown profile');
  for (const p of profiles) p.apps = p.apps.filter((a) => a !== app);
  if (target === 'general') return;
  if (into.apps.length >= PROFILE_LIMITS.apps) throw new Error('a profile lists at most 32 apps');
  into.apps.push(app);
}

export function mockAssignApp(profile: ProfileId, appId: string): ConfigDto {
  const profiles = structuredClone(config.profiles);
  moveApp(profiles, profile, mockAppKey(appId));
  return saveConfig({ display: config.display, asa: config.asa, profiles }, null);
}

export function mockAddCustomProfile(appId: string, name: string): ConfigDto {
  const app = mockAppKey(appId);
  const profiles = structuredClone(config.profiles);
  if (profiles.filter((p) => p.custom).length >= PROFILE_LIMITS.customProfiles) {
    throw new Error('at most 16 custom profiles');
  }
  let n = 1;
  while (profiles.some((p) => p.id === `custom-${n}`)) n += 1;
  const id: ProfileId = `custom-${n}`;
  profiles.push({
    id,
    name: mockProfileName(nameForApp(name, app)),
    custom: true,
    inPinCycle: false,
    apps: [],
    ...copyOfGeneral(),
  });
  moveApp(profiles, id, app);
  return saveConfig({ display: config.display, asa: config.asa, profiles }, null);
}

function mockCustom(profiles: ProfileConfigDto[], id: ProfileId, what: string): ProfileConfigDto {
  const found = profiles.find((p) => p.id === id);
  if (!found) throw new Error('unknown profile');
  if (!found.custom) throw new Error(what);
  return found;
}

export function mockRenameProfile(profile: ProfileId, name: string): ConfigDto {
  const profiles = structuredClone(config.profiles);
  const target = mockCustom(profiles, profile, 'a built-in profile keeps its name');
  target.name = mockProfileName(name);
  return saveConfig({ display: config.display, asa: config.asa, profiles }, null);
}

export function mockSetProfilePinCycle(profile: ProfileId, enabled: boolean): ConfigDto {
  const profiles = structuredClone(config.profiles);
  const target = profiles.find((p) => p.id === profile);
  if (!target) throw new Error('unknown profile');
  if (enabled && !target.inPinCycle && profiles.filter((p) => p.inPinCycle).length >= 10) {
    throw new Error('the device holds at most 10 pinned profiles; unpin one first');
  }
  target.inPinCycle = enabled;
  return saveConfig({ display: config.display, asa: config.asa, profiles }, null);
}

export function mockDeleteProfile(profile: ProfileId): ConfigDto {
  const profiles = structuredClone(config.profiles);
  const target = mockCustom(profiles, profile, 'a built-in profile cannot be deleted');
  const rest = profiles.filter((p) => p !== target);
  returnApps(rest, target.apps);
  const saved = saveConfig({ display: config.display, asa: config.asa, profiles: rest }, null);
  if (deskStatus.profileId === profile) updateDesk({ profileId: 'general', profile: null });
  syncDesk();
  return saved;
}

/** The apps with a window open in the browser preview. */
export function mockListRunningApps(): AppRefDto[] {
  return [
    { id: 'chrome.exe', name: 'Chrome' },
    { id: 'figma.exe', name: 'Figma' },
    { id: 'idea64.exe', name: 'IntelliJ IDEA' },
    { id: 'obs64.exe', name: 'OBS Studio' },
  ];
}

/** The preview has no icons: every app shows its letter. */
export function mockGetAppIcon(appId: string): string | null {
  void appId;
  return null;
}

export function mockOnConfigChanged(handler: (config: ConfigDto) => void): () => void {
  configListeners.add(handler);
  return () => {
    configListeners.delete(handler);
  };
}

/** The browser has no real knob, so nothing ever turns it. */
export function mockOnKnobTurn(): () => void {
  return () => {};
}

export function mockOnDeskStatus(handler: (status: DeskStatusDto) => void): () => void {
  deskListeners.add(handler);
  handler(deskStatus);
  return () => {
    deskListeners.delete(handler);
  };
}

const STATE_TINT: Record<CompanionState, readonly [number, number, number]> = {
  booting: [90, 120, 200],
  idle: [80, 170, 220],
  happy: [250, 205, 70],
  busy: [235, 130, 60],
  sleeping: [120, 110, 200],
  offline: [90, 90, 100],
};

// Deterministic placeholder frame so the browser preview shows something without the real renderer:
// a face-tinted disc that bobs with `elapsedMs`. Real frames come from the shared Rust renderer.
export function mockPreviewFrame(state: CompanionState, elapsedMs: number): Uint8ClampedArray {
  const dim = PREVIEW_DIM;
  const rgba = new Uint8ClampedArray(dim * dim * 4);
  const [fr, fg, fb] = STATE_TINT[state];
  const phase = (elapsedMs % 1000) / 1000;
  const cx = dim / 2;
  const cy = dim / 2 + Math.sin(phase * Math.PI * 2) * 18;
  const radius = 72;
  for (let y = 0; y < dim; y += 1) {
    for (let x = 0; x < dim; x += 1) {
      const i = (y * dim + x) * 4;
      const inFace = Math.hypot(x - cx, y - cy) < radius;
      rgba[i] = inFace ? fr : 12;
      rgba[i + 1] = inFace ? fg : 12;
      rgba[i + 2] = inFace ? fb : 16;
      rgba[i + 3] = 255;
    }
  }
  return rgba;
}

/** Dev-browser stand-in for the native preview stream: a capped interval pushing mock frames. */
export function mockPreviewStream(
  state: CompanionState,
  fps: number,
  onFrame: (frame: Uint8ClampedArray) => void,
): { close: () => Promise<void> } {
  const interval = Math.max(1000 / Math.min(Math.max(fps, 1), 30), 1);
  let step = 0;
  const timer = setInterval(() => {
    onFrame(mockPreviewFrame(state, Math.round((step * 1000) / 30)));
    step += 1;
  }, interval);
  return {
    close: (): Promise<void> => {
      clearInterval(timer);
      return Promise.resolve();
    },
  };
}

/** The mock pins directly without attempting foreground-process detection. */
export function mockPinProfile(profile: ProfileId | null): void {
  const target =
    profile === null ? config.profiles[0] : config.profiles.find((p) => p.id === profile);
  if (!target) throw new Error('unknown profile');
  updateDesk({
    profileId: target.id,
    profile: profile === null ? null : target.name,
    pinned: profile !== null,
  });
  syncDesk();
}

export { mockGetPreviewScreen } from './mock-screens';
