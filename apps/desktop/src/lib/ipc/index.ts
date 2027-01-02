// Typed IPC wrappers — the frontend's ONLY door to the native core (contracts/ipc.md §1).
//
// Selection is decided at the module boundary, not merely at runtime (T124):
//   • Inside Tauri  → real `invoke`/`listen`.
//   • DEV browser   → the lazily-imported `./mock` (the static `import.meta.env.DEV` guard lets Vite
//                     drop `./mock` from production bundles).
//   • Production, not Tauri → throw. Production NEVER silently falls back to mock behaviour.

import { PREVIEW_DIM } from './types';
import { usageSimulationEnabled } from '../usage-simulation';
import type {
  BobberScreenId,
  ScreenPreview,
  AiAccountChange,
  AiHookPreviewDto,
  AiNewAccount,
  AiSnapshotDto,
  AiTestAlertResult,
  ActionCatalogEntryDto,
  ActionSpec,
  AppInfoDto,
  CompanionState,
  ConnectionStatusDto,
  DeviceCatalogDto,
  ActivityEventDto,
  SendableState,
  AnimationTimeline,
  FirmwareOfferDto,
  FirmwareStatusDto,
  SerialAccessDto,
  StartupSettingsDto,
  UpdateStatusDto,
  CarryOverDto,
  OnboardingDto,
  AccessibilityState,
  MascotAction,
  ConfigDto,
  BobberSettingsDto,
  DeviceInternalsDto,
  DiagnosticsDto,
  AppRefDto,
  ControlRef,
  ProfileId,
  RotateSpec,
  SlotSpec,
  MacroSpec,
  DeskActionDto,
  DeskStatusDto,
  DisplayMode,
  Intensity,
} from './types';
import {
  isActivityEvent,
  parseAiHookPreview,
  parseAiSnapshot,
  parseAiTestAlertResult,
  parseCatalog,
  parseConfig,
  parseBobberSettings,
  parseConnectionStatus,
  parseDeviceCatalog,
  parseDeskAction,
  parseDeskStatus,
  parseDeviceInternals,
  parseDiagnostics,
  parseFirmwareOffer,
  parseFirmwareStatus,
  parseSerialAccess,
  parseStartupSettings,
  parseUpdateStatus,
  parseCarryOver,
  parseOnboarding,
  parseAccessibility,
  appRef,
} from './validate';

/// Handle returned by an event subscription; call it to unsubscribe.
export type Unlisten = () => void;

/// A live preview-frame stream (contracts/ipc.md §3). `close()` cancels it natively.
export interface PreviewStream {
  close: () => Promise<void>;
  update?: (animation: AnimationTimeline, elapsedMs: number) => Promise<void>;
}

/// True when running inside the Tauri webview (the core injects this global in v2).
export function isTauri(): boolean {
  return (
    typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window && !usageSimulationEnabled()
  );
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const core = await import('@tauri-apps/api/core');
  return core.invoke<T>(command, args);
}

// Dev-only browser mock, loaded lazily and ONLY in dev builds. The static `import.meta.env.DEV` guard
// is compiled to `false` in production, so bundlers eliminate the `./mock` import from prod output.
async function devMock(): Promise<typeof import('./mock')> {
  if (!import.meta.env.DEV) {
    throw new Error(
      'Solmarin: the native runtime is unavailable and there is no mock in production.',
    );
  }
  return import('./mock');
}

function unavailable(): never {
  throw new Error('Solmarin: the native runtime is unavailable.');
}

export async function getAppInfo(): Promise<AppInfoDto> {
  if (isTauri()) return invoke<AppInfoDto>('get_app_info');
  if (import.meta.env.DEV) return (await devMock()).mockAppInfo();
  return unavailable();
}

/**
 * Tells the native core the first screen is ready, so it shows the main window (and closes the
 * startup splash). A no-op outside Tauri; a failure is swallowed because the core shows the window
 * after a timeout anyway.
 */
export async function appReady(): Promise<void> {
  if (!isTauri()) return;
  try {
    await invoke<void>('app_ready');
  } catch {
    // The native fallback timer covers a missed signal.
  }
}

export async function getConnectionStatus(): Promise<ConnectionStatusDto> {
  if (isTauri()) return parseConnectionStatus(await invoke<unknown>('get_connection_status'));
  if (import.meta.env.DEV) return (await devMock()).mockConnectionStatus();
  return unavailable();
}

export async function getDeviceCatalog(): Promise<DeviceCatalogDto> {
  if (isTauri()) return parseDeviceCatalog(await invoke<unknown>('get_device_catalog'));
  if (import.meta.env.DEV) return (await devMock()).mockDeviceCatalog();
  return unavailable();
}

/** Firmware status belongs to the native runtime and survives Overview navigation. */
export async function getFirmwareStatus(): Promise<FirmwareStatusDto> {
  if (isTauri()) return parseFirmwareStatus(await invoke<unknown>('get_firmware_status'));
  if (import.meta.env.DEV) return (await devMock()).mockFirmwareStatus();
  return unavailable();
}

/** Whether Solmarin may open its USB device (Linux asks for a udev rule; elsewhere always fine). */
export async function getSerialAccess(): Promise<SerialAccessDto> {
  if (isTauri()) return parseSerialAccess(await invoke<unknown>('get_serial_access'));
  if (import.meta.env.DEV) return (await devMock()).mockGetSerialAccess();
  return unavailable();
}

/** Subscribes to USB access changes (`serial-access://changed`); an invalid payload is dropped. */
export async function onSerialAccess(
  handler: (access: SerialAccessDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('serial-access://changed', (event) => {
      try {
        handler(parseSerialAccess(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnSerialAccess(handler);
  return unavailable();
}

/**
 * The one-click fix: asks the desktop for the password prompt, installs the udev rule and looks for
 * the device again. Rejects with a short reason (prompt closed, `pkexec` missing, install failed).
 */
export async function fixSerialAccess(): Promise<SerialAccessDto> {
  if (isTauri()) return parseSerialAccess(await invoke<unknown>('fix_serial_access'));
  if (import.meta.env.DEV) return (await devMock()).mockFixSerialAccess();
  return unavailable();
}

/** Whether Solmarin starts at login, as the OS reports it. */
export async function getStartupSettings(): Promise<StartupSettingsDto> {
  if (isTauri()) return parseStartupSettings(await invoke<unknown>('get_startup_settings'));
  if (import.meta.env.DEV) return (await devMock()).mockGetStartupSettings();
  return unavailable();
}

/** Subscribes to launch-at-login changes (the tray item or this app); an invalid payload is dropped. */
export async function onStartupChanged(
  handler: (settings: StartupSettingsDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('startup://changed', (event) => {
      try {
        handler(parseStartupSettings(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnStartupChanged(handler);
  return unavailable();
}

/** Adds or removes the OS login entry; rejects with the native error string. */
export async function setLaunchAtLogin(enabled: boolean): Promise<StartupSettingsDto> {
  if (isTauri()) {
    return parseStartupSettings(await invoke<unknown>('set_launch_at_login', { enabled }));
  }
  if (import.meta.env.DEV) return (await devMock()).mockSetLaunchAtLogin(enabled);
  return unavailable();
}

/** The app updater's status (ADR-0015). */
export async function getUpdateStatus(): Promise<UpdateStatusDto> {
  if (isTauri()) return parseUpdateStatus(await invoke<unknown>('get_update_status'));
  if (import.meta.env.DEV) return (await devMock()).mockGetUpdateStatus();
  return unavailable();
}

/** Subscribes to updater changes (`updater://status`); an invalid payload is dropped. */
export async function onUpdateStatus(
  handler: (status: UpdateStatusDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('updater://status', (event) => {
      try {
        handler(parseUpdateStatus(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnUpdateStatus(handler);
  return unavailable();
}

/** The tray's "Update to vX.Y.Z…" asks the window to show the update dialog. */
export async function onUpdateDialogRequested(handler: () => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('updater://show', () => handler());
  }
  if (import.meta.env.DEV) return () => {};
  return unavailable();
}

async function updateCommand(
  command: string,
  mock: (m: typeof import('./mock')) => UpdateStatusDto,
  args?: Record<string, unknown>,
): Promise<UpdateStatusDto> {
  if (isTauri()) return parseUpdateStatus(await invoke<unknown>(command, args));
  if (import.meta.env.DEV) return mock(await devMock());
  return unavailable();
}

/** "Check now"; the result arrives as `updater://status`. Offline says nothing. */
export function checkForUpdates(): Promise<UpdateStatusDto> {
  return updateCommand('check_for_updates', (m) => m.mockCheckForUpdates());
}

/** "Install & restart" (and "Try again"). */
export function installUpdate(): Promise<UpdateStatusDto> {
  return updateCommand('install_update', (m) => m.mockInstallUpdate());
}

/** "Later": asks again in 3 days. */
export function snoozeUpdate(): Promise<UpdateStatusDto> {
  return updateCommand('snooze_update', (m) => m.mockDismissUpdate());
}

/** "Skip this version". */
export function skipUpdateVersion(): Promise<UpdateStatusDto> {
  return updateCommand('skip_update_version', (m) => m.mockDismissUpdate());
}

/** "Check for updates automatically". */
export function setAutoUpdateCheck(enabled: boolean): Promise<UpdateStatusDto> {
  return updateCommand('set_auto_update_check', (m) => m.mockSetAutoUpdateCheck(enabled), {
    enabled,
  });
}

/** Whether first-run setup is finished. */
export async function getOnboarding(): Promise<OnboardingDto> {
  if (isTauri()) return parseOnboarding(await invoke<unknown>('get_onboarding'));
  if (import.meta.env.DEV) return (await devMock()).mockGetOnboarding();
  return unavailable();
}

/** What is left to tell someone who came from the app under its earlier name. */
export async function getCarryOver(): Promise<CarryOverDto> {
  if (isTauri()) return parseCarryOver(await invoke<unknown>('get_carry_over'));
  if (import.meta.env.DEV) return (await devMock()).mockGetCarryOver();
  return unavailable();
}

/** The person has read it. */
export async function dismissCarryOver(): Promise<void> {
  if (isTauri()) await invoke('dismiss_carry_over');
}

/**
 * "Don't try again": the settings the app has stay, and no later start copies or asks. Answers with
 * what is still open: while a copy it needs is missing, nothing was done and the app stays up.
 */
export async function forgetEarlierSettings(): Promise<CarryOverDto> {
  if (isTauri()) return parseCarryOver(await invoke<unknown>('forget_earlier_settings'));
  if (import.meta.env.DEV) return (await devMock()).mockGetCarryOver();
  return unavailable();
}

/**
 * "Keep my current settings", when a copy is gone: nothing changes, restarts or asks again. Answers
 * with what is still open.
 */
export async function keepCurrentSettings(): Promise<CarryOverDto> {
  if (isTauri()) return parseCarryOver(await invoke<unknown>('keep_current_settings'));
  if (import.meta.env.DEV) return (await devMock()).mockGetCarryOver();
  return unavailable();
}

/**
 * Which settings to use; `null` asks again at the next start. Choosing the earlier ones restarts
 * the app.
 */
export async function chooseSettings(useEarlier: boolean | null): Promise<void> {
  if (isTauri()) await invoke('choose_settings', { useEarlier });
}

/** Marks first-run setup finished (Finish and Skip setup both end here). */
export async function completeOnboarding(): Promise<OnboardingDto> {
  if (isTauri()) return parseOnboarding(await invoke<unknown>('complete_onboarding'));
  if (import.meta.env.DEV) return (await devMock()).mockSetOnboarding(true);
  return unavailable();
}

/** Reopens first-run setup (the Device page's "Run setup again"). */
export async function restartOnboarding(): Promise<OnboardingDto> {
  if (isTauri()) return parseOnboarding(await invoke<unknown>('restart_onboarding'));
  if (import.meta.env.DEV) return (await devMock()).mockSetOnboarding(false);
  return unavailable();
}

/** Records that the one automatic Accessibility ask was shown, so nothing asks by itself again. */
export async function markAccessibilityAsked(): Promise<OnboardingDto> {
  if (isTauri()) return parseOnboarding(await invoke<unknown>('mark_accessibility_asked'));
  if (import.meta.env.DEV) return (await devMock()).mockMarkAccessibilityAsked();
  return unavailable();
}

/** The Accessibility permission now. Never prompts. */
export async function getAccessibility(): Promise<AccessibilityState> {
  if (isTauri()) return parseAccessibility(await invoke<unknown>('get_accessibility'));
  if (import.meta.env.DEV) return (await devMock()).mockGetAccessibility();
  return unavailable();
}

/** Asks macOS to show its Accessibility prompt; resolves with the state right after. */
export async function requestAccessibility(): Promise<AccessibilityState> {
  if (isTauri()) return parseAccessibility(await invoke<unknown>('request_accessibility'));
  if (import.meta.env.DEV) return (await devMock()).mockGetAccessibility();
  return unavailable();
}

/**
 * Clears this app's own stale Accessibility approval, asks macOS once and opens the Accessibility
 * list; resolves with the state right after the ask. Rejects when there is nothing to reset.
 */
export async function resetAccessibility(): Promise<AccessibilityState> {
  if (isTauri()) return parseAccessibility(await invoke<unknown>('reset_accessibility'));
  if (import.meta.env.DEV) return (await devMock()).mockResetAccessibility();
  return unavailable();
}

/** Opens System Settings at the Accessibility list. */
export async function openAccessibilitySettings(): Promise<void> {
  if (isTauri()) return invoke<void>('open_accessibility_settings');
  if (import.meta.env.DEV) return;
  return unavailable();
}

/** The firmware update offer (ADR-0015, step 6). */
export async function getFirmwareOffer(): Promise<FirmwareOfferDto> {
  if (isTauri()) return parseFirmwareOffer(await invoke<unknown>('get_firmware_offer'));
  if (import.meta.env.DEV) return (await devMock()).mockGetFirmwareOffer();
  return unavailable();
}

/** Subscribes to offer changes (`firmware://offer`); an invalid payload is dropped. */
export async function onFirmwareOffer(
  handler: (offer: FirmwareOfferDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('firmware://offer', (event) => {
      try {
        handler(parseFirmwareOffer(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnFirmwareOffer(handler);
  return unavailable();
}

/** The tray's "Update Solmarin firmware…" asks the window to show the firmware offer dialog. */
export async function onFirmwareOfferRequested(handler: () => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('firmware://show-offer', () => handler());
  }
  if (import.meta.env.DEV) return () => {};
  return unavailable();
}

/** "Update now" on the offer: the same flash as `flashFirmware`; progress is in the firmware status. */
export async function acceptFirmwareOffer(): Promise<void> {
  if (isTauri()) return invoke<void>('accept_firmware_offer');
  if (import.meta.env.DEV) return (await devMock()).mockAcceptFirmwareOffer();
  return unavailable();
}

/** "Later" on an optional offer: asked again when the device next connects. */
export async function dismissFirmwareOffer(): Promise<FirmwareOfferDto> {
  if (isTauri()) return parseFirmwareOffer(await invoke<unknown>('dismiss_firmware_offer'));
  if (import.meta.env.DEV) return (await devMock()).mockDismissFirmwareOffer();
  return unavailable();
}

/** Installs only the bundled firmware on the already-connected device. */
export async function flashFirmware(): Promise<void> {
  if (isTauri()) return invoke<void>('flash_firmware');
  return unavailable();
}

/**
 * Restores the bundled firmware on the one Solmarin device present, even one that cannot connect
 * (wrong firmware, or held in download mode with the BOOT button). A confirmed choice includes
 * the product, board and question ID from the current firmware status.
 */
export async function restoreFirmware(
  product?: string,
  board?: string,
  questionId?: number,
): Promise<void> {
  if (isTauri())
    return invoke<void>('restore_firmware', {
      product: product ?? null,
      board: board ?? null,
      questionId: questionId ?? null,
    });
  return unavailable();
}

export async function dismissFirmwareRestoreChoice(questionId: number): Promise<void> {
  if (isTauri()) return invoke<void>('dismiss_firmware_restore_choice', { questionId });
  return unavailable();
}

export async function listStates(): Promise<CompanionState[]> {
  if (isTauri()) return invoke<CompanionState[]>('list_states');
  if (import.meta.env.DEV) return (await devMock()).mockListStates();
  return unavailable();
}

export async function setDesiredState(state: SendableState): Promise<void> {
  if (isTauri()) return invoke<void>('set_desired_state', { state });
  if (import.meta.env.DEV) return;
  return unavailable();
}

/** Versions, connection health, host services and a config summary. Safe to copy and share. */
export async function getDiagnostics(): Promise<DiagnosticsDto> {
  if (isTauri()) return parseDiagnostics(await invoke<unknown>('get_diagnostics'));
  if (import.meta.env.DEV) return (await devMock()).mockGetDiagnostics();
  return unavailable();
}

/**
 * The developer-mode Device internals card. Asks the device for a fresh snapshot and returns the
 * latest one it answered with, so call it about once a second, and only while the card is visible.
 */
export async function getDeviceInternals(): Promise<DeviceInternalsDto> {
  if (isTauri()) return parseDeviceInternals(await invoke<unknown>('get_device_internals'));
  if (import.meta.env.DEV) return (await devMock()).mockGetDeviceInternals();
  return unavailable();
}

/** The saved settings (display and asa). */
export async function getConfig(): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('get_config'));
  if (import.meta.env.DEV) return (await devMock()).mockGetConfig();
  return unavailable();
}

export async function getBobberSettings(): Promise<BobberSettingsDto> {
  if (isTauri()) return parseBobberSettings(await invoke<unknown>('get_bobber_settings'));
  if (import.meta.env.DEV) return (await devMock()).mockGetBobberSettings();
  return unavailable();
}

export async function setBobberSettings(settings: BobberSettingsDto): Promise<BobberSettingsDto> {
  const validated = parseBobberSettings(settings);
  if (isTauri())
    return parseBobberSettings(
      await invoke<unknown>('set_bobber_settings', { settings: validated }),
    );
  if (import.meta.env.DEV) return (await devMock()).mockSetBobberSettings(validated);
  return unavailable();
}

/** Saves the home view and what a double press shows; rejects with the native error string. */
export async function setDisplaySettings(
  defaultView: DisplayMode,
  secondaryView: DisplayMode | 'cycle',
): Promise<ConfigDto> {
  if (isTauri()) {
    return parseConfig(
      await invoke<unknown>('set_display_settings', { defaultView, secondaryView }),
    );
  }
  if (import.meta.env.DEV) {
    return (await devMock()).mockSetDisplaySettings(defaultView, secondaryView);
  }
  return unavailable();
}

/** Saves the backlight brightness step (1 to 5); the device follows at once. */
export async function setBrightness(step: number): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('set_brightness', { step }));
  if (import.meta.env.DEV) return (await devMock()).mockSetBrightness(step);
  return unavailable();
}

/** Saves Asa's reactions and intensity; rejects with the native error string. */
export async function setAsaSettings(reactions: boolean, intensity: Intensity): Promise<ConfigDto> {
  if (isTauri()) {
    return parseConfig(await invoke<unknown>('set_asa_settings', { reactions, intensity }));
  }
  if (import.meta.env.DEV) return (await devMock()).mockSetAsaSettings(reactions, intensity);
  return unavailable();
}

/** Rebinds one control of a profile; `slot: null` resets it to the built-in. Rejects with the native error string. */
export async function setBinding(
  profile: ProfileId,
  control: ControlRef,
  slot: SlotSpec | null,
): Promise<ConfigDto> {
  if (isTauri()) {
    return parseConfig(await invoke<unknown>('set_binding', { profile, control, slot }));
  }
  if (import.meta.env.DEV) return (await devMock()).mockSetBinding(profile, control, slot);
  return unavailable();
}

/** Changes what the knob does in a profile; `rotate: null` resets it. */
export async function setRotate(profile: ProfileId, rotate: RotateSpec | null): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('set_rotate', { profile, rotate }));
  if (import.meta.env.DEV) return (await devMock()).mockSetRotate(profile, rotate);
  return unavailable();
}

/** Changes what Hold + turn does; `rotate: null` or the profile picker resets it to the picker. */
export async function setHeldRotate(
  profile: ProfileId,
  rotate: RotateSpec | null,
): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('set_held_rotate', { profile, rotate }));
  if (import.meta.env.DEV) return (await devMock()).mockSetHeldRotate(profile, rotate);
  return unavailable();
}

/** Creates or replaces a macro by its id; rejects with the native error string. */
export async function saveMacro(spec: MacroSpec): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('save_macro', { spec }));
  if (import.meta.env.DEV) return (await devMock()).mockSaveMacro(spec);
  return unavailable();
}

/** Deletes a macro; refused (rejects) while a control is bound to it. */
export async function deleteMacro(id: string): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('delete_macro', { id }));
  if (import.meta.env.DEV) return (await devMock()).mockDeleteMacro(id);
  return unavailable();
}

/** Drops every override of one profile. */
export async function resetProfile(profile: ProfileId): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('reset_profile', { profile }));
  if (import.meta.env.DEV) return (await devMock()).mockResetProfile(profile);
  return unavailable();
}

/** Creates a custom profile for an app (a copy of General's bindings, made now). `name` is the
 *  app's display name; the app moves out of any profile that held it. */
export async function addCustomProfile(appId: string, name: string): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('add_custom_profile', { appId, name }));
  if (import.meta.env.DEV) return (await devMock()).mockAddCustomProfile(appId, name);
  return unavailable();
}

/** Pins a profile, or returns to automatic app matching. */
export async function pinProfile(profile: ProfileId | null): Promise<void> {
  if (isTauri()) return invoke<void>('pin_profile', { profile });
  if (import.meta.env.DEV) return (await devMock()).mockPinProfile(profile);
  return unavailable();
}

/** Moves an app into a profile (`'general'` = out of the profile that lists it). */
export async function assignApp(profile: ProfileId, appId: string): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('assign_app', { profile, appId }));
  if (import.meta.env.DEV) return (await devMock()).mockAssignApp(profile, appId);
  return unavailable();
}

/** Renames a custom profile. */
export async function renameProfile(profile: ProfileId, name: string): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('rename_profile', { profile, name }));
  if (import.meta.env.DEV) return (await devMock()).mockRenameProfile(profile, name);
  return unavailable();
}

/** Deletes a custom profile; its apps stop matching it. */
export async function deleteProfile(profile: ProfileId): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('delete_profile', { profile }));
  if (import.meta.env.DEV) return (await devMock()).mockDeleteProfile(profile);
  return unavailable();
}

/** Puts a custom or starter profile in or out of the middle button's pin cycle. */
export async function setProfilePinCycle(profile: ProfileId, enabled: boolean): Promise<ConfigDto> {
  if (isTauri()) {
    return parseConfig(await invoke<unknown>('set_profile_pin_cycle', { profile, enabled }));
  }
  if (import.meta.env.DEV) return (await devMock()).mockSetProfilePinCycle(profile, enabled);
  return unavailable();
}

/** The apps with a window open now. Resolves to an empty list where this OS cannot say. */
export async function listRunningApps(): Promise<AppRefDto[]> {
  if (isTauri()) {
    const raw = await invoke<unknown>('list_running_apps');
    if (!Array.isArray(raw)) throw new Error('Solmarin: invalid running apps.');
    return raw.map(appRef);
  }
  if (import.meta.env.DEV) return (await devMock()).mockListRunningApps();
  return unavailable();
}

const productArt = new Map<string, Promise<string | null>>();

/** Compiled, immutable artwork only. Missing/failed lookups keep the neutral figure. */
export function getProductArt(product: string): Promise<string | null> {
  const cached = productArt.get(product);
  if (cached) return cached;
  const lookup = (async (): Promise<string | null> => {
    if (isTauri()) {
      const url = await invoke<unknown>('get_product_art', { product });
      return typeof url === 'string' &&
        url.length <= 700_000 &&
        /^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(url)
        ? url
        : null;
    }
    if (import.meta.env.DEV) return (await devMock()).mockProductArt(product);
    return null;
  })().catch(() => {
    // A later lookup can recover from a transient IPC failure.
    productArt.delete(product);
    return null;
  });
  productArt.set(product, lookup);
  return lookup;
}

const icons = new Map<string, Promise<string | null>>();

/**
 * An app's icon as a PNG data URL, `null` when none can be read (show a letter). One lookup per
 * app id: the native side caches too, and a failure is simply a letter, never an error.
 */
export function getAppIcon(appId: string): Promise<string | null> {
  const known = icons.get(appId);
  if (known) return known;
  const lookup = (async (): Promise<string | null> => {
    try {
      if (isTauri()) {
        const url = await invoke<unknown>('get_app_icon', { appId });
        return typeof url === 'string' && url.startsWith('data:image/png;base64,') ? url : null;
      }
      if (import.meta.env.DEV) return (await devMock()).mockGetAppIcon(appId);
    } catch {
      // Nothing to show but the letter.
    }
    return null;
  })();
  icons.set(appId, lookup);
  // A miss may be an app that has not started yet: ask again next time.
  void lookup.then((url) => url ?? icons.delete(appId));
  return lookup;
}

/** Resets the main config and keeps the previous file as a backup. */
export async function resetConfig(): Promise<ConfigDto> {
  if (isTauri()) return parseConfig(await invoke<unknown>('reset_config'));
  if (import.meta.env.DEV) return (await devMock()).mockResetConfig();
  return unavailable();
}

/** Subscribes to saved or reset settings; a payload with an unknown token is dropped. */
export async function onConfigChanged(handler: (config: ConfigDto) => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('config://changed', (event) => {
      try {
        handler(parseConfig(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnConfigChanged(handler);
  return unavailable();
}

/** Plays one social reaction on a compatible connected device. */
export async function playMascotAction(action: MascotAction): Promise<void> {
  if (isTauri()) return invoke<void>('play_mascot_action', { action });
  if (import.meta.env.DEV) return;
  return unavailable();
}

/** Returns up to `limit` typed, safe events from this native process session. */
export async function getActivityLog(limit: number): Promise<ActivityEventDto[]> {
  if (isTauri()) {
    const events = await invoke<unknown[]>('get_activity_log', { limit });
    return events.filter(isActivityEvent);
  }
  if (import.meta.env.DEV) return (await devMock()).mockActivityLog();
  return unavailable();
}

/**
 * Fetches a rendered preview frame as RGBA8888 (240×240, row-major) — the canonical RGB565→RGBA
 * expansion happens in Rust (constraint 2). Dev-only command; used for scrub/step, where an exact
 * frame for an exact millisecond is required (SC-011).
 */
export async function renderPreviewFrame(
  state: CompanionState,
  elapsedMs: number,
  animation?: AnimationTimeline,
): Promise<Uint8ClampedArray> {
  if (isTauri()) {
    const buffer = await invoke<ArrayBuffer>('render_preview_frame', {
      state,
      elapsedMs: Math.round(elapsedMs),
      animation,
    });
    return new Uint8ClampedArray(buffer);
  }
  if (import.meta.env.DEV) return (await devMock()).mockPreviewFrame(state, elapsedMs);
  return unavailable();
}

/** Device Studio affordance: identical to {@link setDesiredState} but labelled as a developer action. */
export async function mirrorState(state: SendableState): Promise<void> {
  if (isTauri()) return invoke<void>('mirror_state', { state });
  if (import.meta.env.DEV) return;
  return unavailable();
}

/** Subscribes to connection-status changes; resolves to an unsubscribe handle. */
export async function onConnectionStatus(
  handler: (status: ConnectionStatusDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('connection://status', (event) => {
      try {
        handler(parseConnectionStatus(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) {
    handler((await devMock()).mockConnectionStatus());
    return () => {};
  }
  return unavailable();
}

/** Subscribes to native-issued typed session-activity events. */
export async function onActivityLog(
  handler: (activity: ActivityEventDto) => void,
): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('activity-log://event', (event) => {
      if (isActivityEvent(event.payload)) handler(event.payload);
    });
  }
  if (import.meta.env.DEV) return () => {};
  return unavailable();
}

/**
 * Tries the knob's binding once. A volume knob steps one detent up and back, so the volume ends
 * where it started; two shortcuts send the clockwise one once. The outcome arrives in the desk
 * status and is returned for this invocation; rejects with the native error string.
 */
export async function testRotate(rotate: RotateSpec): Promise<DeskActionDto> {
  if (isTauri()) return parseDeskAction(await invoke<unknown>('test_rotate', { rotate }));
  if (import.meta.env.DEV) return (await devMock()).mockTestRotate(rotate);
  return unavailable();
}

/**
 * Turns the knob on screen: moves the volume its binding names by `detents` steps (positive is
 * clockwise, at most 25 either way) and leaves it there. Any other binding rejects, so it never
 * presses a key.
 */
export async function turnVolume(rotate: RotateSpec, detents: number): Promise<DeskActionDto> {
  if (isTauri()) return parseDeskAction(await invoke<unknown>('turn_volume', { rotate, detents }));
  if (import.meta.env.DEV) return (await devMock()).mockTurnVolume(rotate, detents);
  return unavailable();
}

/** The current desk projection (display mode, monitored values, last action outcome). */
export async function getDeskStatus(): Promise<DeskStatusDto> {
  if (isTauri()) return parseDeskStatus(await invoke<unknown>('get_desk_status'));
  if (import.meta.env.DEV) return (await devMock()).mockDeskStatus();
  return unavailable();
}

/** Selects the device's full-screen view; rejects with the native error string. */
export async function setDisplayMode(mode: DisplayMode): Promise<void> {
  if (isTauri()) return invoke<void>('set_display_mode', { mode });
  if (import.meta.env.DEV) return (await devMock()).mockSetDisplayMode(mode);
  return unavailable();
}

/** Asks the platform whether it supports a screen lock request. */
export async function getComputerLockSupport(): Promise<
  'available' | 'unavailable' | 'unsupported'
> {
  if (isTauri()) {
    const value = await invoke<unknown>('get_computer_lock_support');
    if (value === 'available' || value === 'unavailable' || value === 'unsupported') return value;
    throw new Error('Solmarin: invalid computer lock support.');
  }
  if (import.meta.env.DEV) return 'available';
  return unavailable();
}

export interface UsageScreenFrame {
  taps: number;
  face: number;
  layer: number;
  animated?: boolean;
  revision?: number;
  pixels: Uint8ClampedArray | null;
}

/** Fetches the last verified frame for exactly this connection. */
export async function getUsageScreen(
  generation: number,
  includePixels: boolean,
  previousRevision?: number,
  still = false,
): Promise<UsageScreenFrame | null> {
  if (isTauri()) {
    const buffer = await invoke<ArrayBuffer>('get_usage_screen', {
      generation,
      includePixels,
      previousRevision,
      still,
    });
    if (buffer.byteLength === 0) return null;
    const headerBytes = 11;
    const hasPixels = buffer.byteLength === headerBytes + PREVIEW_DIM * PREVIEW_DIM * 4;
    if (buffer.byteLength !== headerBytes && !(includePixels && hasPixels)) {
      throw new Error('Solmarin: invalid screen frame.');
    }
    const view = new DataView(buffer);
    return {
      taps: view.getUint32(0, true),
      face: view.getUint8(4),
      layer: view.getUint8(5),
      animated: view.getUint8(6) === 1,
      revision: view.getUint32(7, true),
      pixels: hasPixels ? new Uint8ClampedArray(buffer, headerBytes) : null,
    };
  }
  if (import.meta.env.DEV) {
    return usageSimulationEnabled()
      ? (await devMock()).mockGetUsageScreen(generation, includePixels)
      : null;
  }
  return unavailable();
}

/** What a Bobber would show for `screen`, drawn by its renderer. It only reads. */
export async function getPreviewScreen(
  screen: BobberScreenId,
  account: string | null,
): Promise<ScreenPreview> {
  if (isTauri()) {
    const buffer = await invoke<ArrayBuffer>('get_preview_screen', { screen, account });
    if (buffer.byteLength !== PREVIEW_DIM * PREVIEW_DIM * 4) {
      throw new Error('Solmarin: invalid preview picture.');
    }
    return { pixels: new Uint8ClampedArray(buffer) };
  }
  if (import.meta.env.DEV) return (await devMock()).mockGetPreviewScreen(screen, account);
  return unavailable();
}

export async function simulateUsageTap(): Promise<void> {
  if (import.meta.env.DEV && usageSimulationEnabled()) {
    (await devMock()).mockTapUsageDisplay();
  }
}

/** Every bindable action: how each is verified and whether it is available here. */
export async function listActionCatalog(): Promise<ActionCatalogEntryDto[]> {
  if (isTauri()) return parseCatalog(await invoke<unknown>('list_action_catalog'));
  if (import.meta.env.DEV) return (await devMock()).mockListActionCatalog();
  return unavailable();
}

/**
 * Tries one action now, as if its control fired; rejects with the native error string. The outcome
 * is returned for this invocation. Under a protected foreground only system actions run.
 */
export async function testAction(action: ActionSpec): Promise<DeskActionDto> {
  if (isTauri()) return parseDeskAction(await invoke<unknown>('test_action', { action }));
  if (import.meta.env.DEV) return (await devMock()).mockTestAction(action);
  return unavailable();
}

/** One detent of the real knob: 1 is clockwise, -1 the other way. The browser has no knob. */
export async function onKnobTurn(handler: (direction: 1 | -1) => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('knob://turn', (event) => {
      if (event.payload === 1 || event.payload === -1) handler(event.payload);
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnKnobTurn();
  return unavailable();
}

/** Subscribes to desk projection changes; a payload with an unknown token is dropped. */
export async function onDeskStatus(handler: (status: DeskStatusDto) => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('desk://status', (event) => {
      try {
        handler(parseDeskStatus(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnDeskStatus(handler);
  return unavailable();
}

/**
 * Opens a native preview-frame stream at a capped `fps` (contracts/ipc.md §3). Each frame arrives as
 * raw RGBA8888 straight from the shared renderer and is acknowledged, which is what releases the
 * native back-pressure slot. The canvas only blits these bytes — no frame is produced in TypeScript.
 */
export async function openPreviewStream(
  state: CompanionState,
  fps: number,
  onFrame: (frame: Uint8ClampedArray) => void,
  animation?: AnimationTimeline,
  elapsedMs = 0,
): Promise<PreviewStream> {
  if (isTauri()) {
    const { Channel } = await import('@tauri-apps/api/core');
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (buffer): void => {
      onFrame(new Uint8ClampedArray(buffer));
      // Acknowledge so the native producer may render the next frame (bounded in-flight frames).
      void invoke<boolean>('ack_preview_frame', { handle: channel.id }).catch(() => {});
    };
    const handle = await invoke<number>('open_preview_stream', {
      state,
      fps,
      channel,
      animation,
      elapsedMs: Math.round(elapsedMs),
    });
    return {
      update: async (animation, elapsedMs): Promise<void> => {
        await invoke('update_preview_stream', {
          handle,
          animation,
          elapsedMs: Math.round(elapsedMs),
        });
      },
      close: async (): Promise<void> => {
        await invoke<boolean>('close_preview_stream', { handle });
      },
    };
  }
  if (import.meta.env.DEV) return (await devMock()).mockPreviewStream(state, fps, onFrame);
  return unavailable();
}

// AI accounts. Every change answers with the whole snapshot, and `ai://snapshot` pushes later ones.

async function aiSnapshot(
  command: string,
  args: Record<string, unknown> | undefined,
  mocked: (mock: typeof import('./mock')) => AiSnapshotDto | Promise<AiSnapshotDto>,
): Promise<AiSnapshotDto> {
  if (isTauri()) return parseAiSnapshot(await invoke<unknown>(command, args));
  if (import.meta.env.DEV) return mocked(await devMock());
  return unavailable();
}

export function getAiSnapshot(): Promise<AiSnapshotDto> {
  return aiSnapshot('get_ai_snapshot', undefined, (mock) => mock.mockAiSnapshot());
}

/** Looks for signed-in tools. Without `again` only the very first search runs. */
export function searchAiAccounts(again: boolean): Promise<AiSnapshotDto> {
  return aiSnapshot('search_ai_accounts', { again }, (mock) => mock.mockSearchAiAccounts(again));
}

export function addAiAccount(account: AiNewAccount): Promise<AiSnapshotDto> {
  return aiSnapshot('add_ai_account', { account }, (mock) => mock.mockAddAiAccount(account));
}

export function updateAiAccount(change: AiAccountChange): Promise<AiSnapshotDto> {
  return aiSnapshot('update_ai_account', { change }, (mock) => mock.mockUpdateAiAccount(change));
}

/** `keepLines`: leave Solmarin's lines in a settings file that cannot be read. */
export function removeAiAccount(id: string, keepLines: boolean): Promise<AiSnapshotDto> {
  return aiSnapshot('remove_ai_account', { id, keepLines }, (mock) =>
    mock.mockRemoveAiAccount(id, keepLines),
  );
}

/** Reads one account's usage now. A read already running for it is not doubled. */
export function refreshAiUsage(id: string): Promise<AiSnapshotDto> {
  return aiSnapshot('refresh_ai_usage', { id }, (mock) => mock.mockRefreshAiUsage(id));
}

/** Tests the current device link. */
export async function testAiAlert(id: string): Promise<AiTestAlertResult> {
  if (isTauri()) return parseAiTestAlertResult(await invoke<unknown>('test_ai_alert', { id }));
  if (import.meta.env.DEV) return (await devMock()).mockTestAiAlert(id, usageSimulationEnabled());
  return unavailable();
}

export function installAiHooks(
  id: string,
  fingerprint: string,
  updating = false,
): Promise<AiSnapshotDto> {
  return aiSnapshot('install_ai_hooks', { id, fingerprint, updating }, (mock) =>
    mock.mockInstallAiHooks(id, fingerprint, updating),
  );
}

export function removeAiHooks(id: string): Promise<AiSnapshotDto> {
  return aiSnapshot('remove_ai_hooks', { id }, (mock) => mock.mockRemoveAiHooks(id));
}

export function retryAiHookTrust(id: string): Promise<AiSnapshotDto> {
  return aiSnapshot('retry_ai_hook_trust', { id }, (mock) => mock.mockRetryAiHookTrust(id));
}

/** The exact lines installing would add. Changes nothing. */
export async function previewAiHooks(id: string): Promise<AiHookPreviewDto> {
  if (isTauri()) return parseAiHookPreview(await invoke<unknown>('preview_ai_hooks', { id }));
  if (import.meta.env.DEV) return (await devMock()).mockPreviewAiHooks(id);
  return unavailable();
}

export async function onAiSnapshot(handler: (snapshot: AiSnapshotDto) => void): Promise<Unlisten> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<unknown>('ai://snapshot', (event) => {
      try {
        handler(parseAiSnapshot(event.payload));
      } catch {
        // Invalid payloads never reach the UI.
      }
    });
  }
  if (import.meta.env.DEV) return (await devMock()).mockOnAiSnapshot(handler);
  return unavailable();
}
