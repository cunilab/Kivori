import { useCallback, useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactElement, ReactNode } from 'react';
import { toast } from 'sonner';
import { Toaster } from '@solmarin/ui/components/sonner';
import { TooltipProvider } from '@solmarin/ui/components/tooltip';
import { CarriedPanelContext, hasOpenDialog } from './components/solmarin/parts';
import { BobberPage } from './features/ai/BobberPage';
import { setBobberPage, useBobberPage } from './features/ai/bobber-page';
import { useHookWarnings } from './features/ai/use-hook-warnings';
import { CarryOverDialog } from './features/carry-over/CarryOverDialog';
import { DeskPage } from './features/desk/DeskPage';
import { DevicePanel } from './features/desk/DevicePanel';
import { NoteBar } from './features/desk/NoteBar';
import { PermissionPanel, UpdatesPanel } from './features/desk/OtherPanels';
import { isShared, type DeskPanel } from './features/desk/panel';
import { useNotices } from './features/desk/use-notices';
import { useProduct } from './features/desk/use-product';
import { useSteadyProduct } from './features/desk/use-steady-product';
import { RecoveryDialog } from './features/device/RecoveryDialog';
import { FirmwareRunContext } from './features/device/firmware-run';
import { migrateLegacyAsa } from './features/display/legacy-asa';
import { MacrosPage, type Draft as MacroDraft } from './features/macros/MacrosPage';
import { Onboarding } from './features/onboarding/Onboarding';
import { useOnboarding } from './features/onboarding/use-onboarding';
import { SettingsPage } from './features/settings/SettingsPage';
import { useUsageDisplaySettings } from './features/usage-display/settings';
import { UsageSetup } from './features/usage-display/UsageSetup';
import { useUsageSetup } from './features/usage-display/use-usage-setup';
import { useActionCatalog, usePlatform } from './hooks/use-computer';
import {
  uiConnection,
  useAiSnapshot,
  useAppInfo,
  useConfig,
  useConnectionStatus,
  useDeskStatus,
  useUpdateAvailable,
  type UiConnection,
} from './hooks/use-solmarin';
import { appReady, onFirmwareOfferRequested, onUpdateDialogRequested } from './lib/ipc';
import type { ConnectionStatusDto, ProfileId } from './lib/ipc/types';
import { canReadAiAccounts, sessionState } from './lib/device-support';
import { useDevMode } from './lib/dev-mode';
import { format, strings } from './lib/i18n/strings';
import { useTheme } from './lib/theme';
import { usageSimulationEnabled } from './lib/usage-simulation';

type PageId = 'desk' | 'bobber' | 'macros' | 'settings';

const nav = strings.navigation;

/** The connection in a word or two, with the colour that goes with it. */
function standing(
  ui: UiConnection,
  connection: ConnectionStatusDto | null,
  updating: boolean,
): { text: string; tone: string | undefined } {
  const t = strings.desk.device.status;
  if (updating) return { text: t.updating, tone: 'busy' };
  if (usageSimulationEnabled()) return { text: strings.developer.simulated, tone: undefined };
  if (ui === 'connected') {
    const session = sessionState(connection);
    if (session === 'pending') return { text: t.pending, tone: 'busy' };
    if (session === 'unknown') return { text: t.unknown, tone: 'bad' };
    if (session === 'attention') return { text: t.incompatible, tone: 'bad' };
    return { text: t.connected, tone: undefined };
  }
  if (ui === 'incompatible') return { text: t.incompatible, tone: 'bad' };
  if (ui === 'disconnected') return { text: t.disconnected, tone: 'off' };
  return { text: ui === 'loading' ? '' : t[ui], tone: 'busy' };
}

/** Runs `handler` when the tray asks this window to show an update. */
function useShowUpdates(handler: () => void): void {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => {
    let active = true;
    const stops: (() => void)[] = [];
    for (const listen of [onUpdateDialogRequested, onFirmwareOfferRequested]) {
      void listen(() => latest.current())
        .then((stop) => {
          if (active) stops.push(stop);
          else stop();
        })
        .catch(() => {});
    }
    return () => {
      active = false;
      for (const stop of stops) stop();
    };
  }, []);
}

/** Rendered by the carry-over card once it has nothing (more) to tell. */
function Reached({ then }: { then: (done: true) => void }): null {
  useEffect(() => then(true), [then]);
  return null;
}

export function App(): ReactElement {
  const { resolved: resolvedTheme } = useTheme();
  const [requested, setPage] = useState<PageId>('desk');
  const [panel, setPanel] = useState<DeskPanel | null>(null);
  const [chosen, setChosen] = useState<ProfileId | null>(null);
  // A macro page opened from a control starts a new one.
  const [newMacro, setNewMacro] = useState(false);
  const unfinishedMacro = useRef<MacroDraft | null>(null);
  const [restoring, setRestoring] = useState(false);
  const [toldAll, setToldAll] = useState(false);

  const connection = useConnectionStatus();
  const desk = useDeskStatus();
  const updateAvailable = useUpdateAvailable(connection);
  const config = useConfig();
  const appInfo = useAppInfo();
  const catalog = useActionCatalog();
  const platform = usePlatform();
  const current = useProduct(connection);
  const product = useSteadyProduct(current, panel !== null || requested === 'macros');
  const devMode = useDevMode();
  const ai = useAiSnapshot();
  const hasBobber = useBobberPage();
  const hookWarnings = useHookWarnings();
  // A Bobber has its own screens and settings instead of the knob's desk and macros.
  const usageDevice = product.features.includes('usage-displays');
  const preferences = useUsageDisplaySettings(usageDevice);
  const model = usageDevice ? product.model : null;
  const usageSetup = useUsageSetup(
    model && usageSimulationEnabled() ? `example-${model}` : model,
    connection?.connection === 'connected' && connection.device?.identity?.known === true,
  );
  const home: PageId = usageDevice ? 'bobber' : 'desk';
  const pages: [PageId, string][] = usageDevice
    ? [
        ['bobber', product.name],
        ['settings', nav.settings],
      ]
    : [
        ['desk', product.name],
        ...(hasBobber ? ([['bobber', nav.bobber]] as [PageId, string][]) : []),
        ['macros', nav.macros],
        ['settings', nav.settings],
      ];
  const page = pages.some(([id]) => id === requested) ? requested : home;
  // `null` (not answered yet) shows the normal layout: the native answer takes a few milliseconds.
  const onboarding = useOnboarding();
  const ui = uiConnection(connection);

  // Asa settings used to live in localStorage; carry them over once the config is known.
  const legacyChecked = useRef(false);
  useEffect(() => {
    if (!config || legacyChecked.current) return;
    legacyChecked.current = true;
    migrateLegacyAsa(config);
  }, [config]);

  // The first native answer is in: the page has real content, so the core may show the window.
  const reportedReady = useRef(false);
  useEffect(() => {
    if (ui === 'loading' || reportedReady.current) return;
    reportedReady.current = true;
    void appReady();
  }, [ui]);

  const focusTitle = (selector: string): void => {
    requestAnimationFrame(() => {
      if (!hasOpenDialog()) {
        document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true });
      }
    });
  };
  const go = useCallback((next: PageId): void => {
    setPage(next);
    setPanel(null);
    // Move focus to the new page's title so keyboard and screen-reader users land in context.
    focusTitle('[data-page-title]');
  }, []);
  /** Opens a panel from outside the desk, on the product's own page. */
  const open = useCallback(
    (next: DeskPanel): void => {
      setPage(home);
      setPanel(next);
    },
    [home],
  );
  // The product changed under the window: its own page, and what both products have stays open.
  // Whoever had the focus keeps it; only if that is gone, the effect below finds it a place.
  const homeBefore = useRef(home);
  const carried = useRef<DeskPanel | null>(null);
  if (homeBefore.current !== home) carried.current = panel;
  useEffect(() => {
    if (homeBefore.current === home) return;
    homeBefore.current = home;
    setPanel((now) => (now && isShared(now) ? now : null));
    setPage((now) => (now === 'settings' ? now : home));
  }, [home]);
  const closePanel = useCallback(() => setPanel(null), []);

  const controlSetup = onboarding.completed === false && product.controlSetup;
  const inSetup = usageSetup.open || controlSetup;
  const { markAccessibilityAsked } = onboarding;
  const notices = useNotices({
    // A message speaks of the device on the line, also while the page still shows the one before.
    device: current,
    controls: !usageDevice,
    ui,
    connection,
    desk,
    config,
    appInfo,
    // The permission question waits for the card about the earlier app: under it, nobody reads it.
    asked: toldAll && onboarding.completed === true ? onboarding.accessibilityAsked : null,
    onAsked: useCallback(() => {
      markAccessibilityAsked().catch(() => {});
    }, [markAccessibilityAsked]),
    onOpen: open,
    onRestore: useCallback(() => setRestoring(true), []),
    showingOnHome: !inSetup && page === home,
    inSetup,
    // Each kind of device has its own setup.
    setupDone: usageDevice ? !usageSetup.open : onboarding.completed === true,
    firmwareReady: toldAll,
    devices: product.catalog,
  });
  useShowUpdates(() => open({ kind: 'updates' }));

  // What had the focus is gone (a panel closed, a feature went away): go back to the title.
  const lastFocused = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const remember = (event: FocusEvent): void => {
      if (event.target instanceof HTMLElement) lastFocused.current = event.target;
    };
    document.addEventListener('focusin', remember);
    return () => document.removeEventListener('focusin', remember);
  }, []);
  const support = `${connection?.connection}:${connection?.connectionGeneration}:${connection?.device?.identity?.known}:${connection?.capabilities.join(',')}:${devMode}:${appInfo?.deviceStudioEnabled}:${panel?.kind}:${home}`;
  useEffect(() => {
    if (!lastFocused.current || lastFocused.current.isConnected) return;
    let frame = 0;
    const find = (): void => {
      if (document.activeElement !== document.body || hasOpenDialog()) return;
      const title = document.querySelector<HTMLElement>('[data-page-title]');
      if (title) title.focus({ preventScroll: true });
      // A page that still loads has no title yet.
      else frame = requestAnimationFrame(find);
    };
    find();
    return () => cancelAnimationFrame(frame);
  }, [support]);

  const restore = (): void => {
    setRestoring(false);
    void notices.firmware.start('restore');
  };
  const extras = (
    <>
      <RecoveryDialog
        open={restoring}
        onOpenChange={setRestoring}
        disabled={
          notices.firmware.running ||
          notices.firmware.starting ||
          notices.firmware.status?.available !== true
        }
        onRestore={restore}
      />
      <CarryOverDialog>
        <Reached then={setToldAll} />
      </CarryOverDialog>
      <Toaster theme={resolvedTheme} position="bottom-right" richColors closeButton />
    </>
  );
  const renderWindow = (content: ReactNode): ReactElement => (
    <TooltipProvider>
      <FirmwareRunContext value={notices.firmware}>
        <CarriedPanelContext value={panel !== null && carried.current === panel}>
          {content}
        </CarriedPanelContext>
        {extras}
      </FirmwareRunContext>
    </TooltipProvider>
  );
  const setupUpdates =
    inSetup && toldAll && panel?.kind === 'updates' ? (
      <UpdatesPanel connection={connection} onClose={closePanel} />
    ) : notices.setupUpdate ? (
      <NoteBar notice={notices.setupUpdate} busy={notices.busy} onAct={notices.act} />
    ) : inSetup && toldAll && notices.updateReady ? (
      <button
        type="button"
        className="status status--update"
        onClick={() => {
          notices.bringBack();
          open({ kind: 'updates' });
        }}
      >
        {strings.desk.device.updateReady}
      </button>
    ) : null;

  if (usageSetup.open) {
    return renderWindow(
      <UsageSetup
        key={model}
        connection={connection}
        preferences={preferences}
        product={product}
        showFirmware={toldAll}
        updates={setupUpdates}
        onFinish={() => {
          usageSetup.finish();
          go('bobber');
        }}
      />,
    );
  }

  if (controlSetup) {
    return renderWindow(
      <Onboarding
        connection={connection}
        config={config}
        desk={desk}
        product={product}
        updateAvailable={toldAll && updateAvailable && !setupUpdates}
        onRestore={toldAll ? () => setRestoring(true) : undefined}
        showFirmware={toldAll}
        updates={setupUpdates}
        onComplete={onboarding.complete}
      />,
    );
  }

  const status = standing(ui, connection, notices.firmware.running);
  // Its own page shows this in full, so the row on top says it only from another page.
  const agentWaits =
    page !== 'bobber' && ai?.sessions.some((session) => session.state === 'needsYou') === true;
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Escape' && !event.defaultPrevented && panel && !hasOpenDialog()) {
      setPanel(null);
    }
  };
  const deviceShown = page === home && panel?.kind === 'device';
  const homeNotice =
    panel?.kind === 'updates' && notices.notice?.id.startsWith('firmware-failed')
      ? null
      : notices.notice;
  // A Bobber has no desk, so what is opened about the device sits beside its own page.
  const aside = !usageDevice ? null : panel?.kind === 'device' ? (
    <DevicePanel
      connection={connection}
      appInfo={appInfo}
      product={product}
      offer={notices.offer}
      status={status.text}
      onUpdates={() => setPanel({ kind: 'updates' })}
      onRestore={() => setRestoring(true)}
      onClose={closePanel}
    />
  ) : panel?.kind === 'updates' ? (
    <UpdatesPanel connection={connection} onClose={closePanel} />
  ) : panel?.kind === 'permission' ? (
    <PermissionPanel onClose={closePanel} />
  ) : null;

  return renderWindow(
    <div className="app" onKeyDown={onKeyDown}>
      <header className="app-top">
        <nav aria-label={nav.label}>
          {pages.map(([id, name]) => (
            <button
              key={id}
              type="button"
              aria-current={page === id ? 'page' : undefined}
              onClick={() => {
                setNewMacro(false);
                go(id);
              }}
            >
              {name}
              {id === 'bobber' && agentWaits ? (
                <>
                  {' '}
                  <span className="nav-alert">{strings.ai.page.needsYou}</span>
                </>
              ) : null}
            </button>
          ))}
        </nav>
        <div className="app-top__right">
          {notices.updateReady ? (
            <button
              type="button"
              className="status status--update"
              onClick={() => {
                notices.bringBack();
                open({ kind: 'updates' });
              }}
            >
              {strings.desk.device.updateReady}
            </button>
          ) : null}
          {status.text ? (
            <button
              type="button"
              className="status"
              data-testid="status"
              data-state={ui}
              aria-expanded={deviceShown}
              aria-label={format(strings.desk.device.open, { status: status.text })}
              onClick={() => (deviceShown ? setPanel(null) : open({ kind: 'device' }))}
            >
              <span className="dot" data-tone={status.tone} aria-hidden="true" />
              {status.text}
            </button>
          ) : null}
        </div>
      </header>
      {page === 'desk' ? (
        <DeskPage
          product={product}
          connection={connection}
          desk={desk}
          config={config}
          appInfo={appInfo}
          catalog={catalog}
          platform={platform}
          notices={{ ...notices, notice: homeNotice }}
          panel={panel}
          onPanel={setPanel}
          chosen={chosen}
          onChosen={setChosen}
          onNewMacro={() => {
            setNewMacro(true);
            go('macros');
          }}
          onRestore={() => setRestoring(true)}
          statusText={status.text}
        />
      ) : page === 'bobber' ? (
        <BobberPage
          connection={connection}
          connected={canReadAiAccounts(connection)}
          identifying={product.identifying}
          preferences={usageDevice ? preferences : undefined}
          warnings={hookWarnings}
          aside={aside}
          onAsideClose={closePanel}
          notice={
            usageDevice && homeNotice ? (
              <NoteBar notice={homeNotice} busy={notices.busy} onAct={notices.act} />
            ) : null
          }
        />
      ) : page === 'macros' ? (
        <MacrosPage
          config={config}
          catalog={catalog}
          platform={platform}
          startNew={newMacro}
          unfinished={unfinishedMacro}
        />
      ) : (
        <SettingsPage
          connection={connection}
          appInfo={appInfo}
          onOpenBobber={() => {
            setBobberPage(true);
            go('bobber');
          }}
          onRunSetupAgain={() => {
            if (usageDevice) return usageSetup.reopen();
            onboarding.restart().then(
              () => {
                if (product.catalog.list) return;
                // The setup waits for the list; the home page says so when that takes too long.
                void product.catalog.retry();
                go('desk');
              },
              () => toast.error(strings.onboarding.runAgain.failed),
            );
          }}
        />
      )}
    </div>,
  );
}
