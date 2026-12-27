import { useCallback, useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactElement } from 'react';
import { toast } from 'sonner';
import { Toaster } from '@kivori/ui/components/sonner';
import { TooltipProvider } from '@kivori/ui/components/tooltip';
import { BuoyPage } from './features/ai/BuoyPage';
import { setBuoyPage, useBuoyPage } from './features/ai/buoy-page';
import { DeskPage } from './features/desk/DeskPage';
import type { DeskPanel } from './features/desk/panel';
import { useNotices } from './features/desk/use-notices';
import { useProduct } from './features/desk/use-product';
import { RecoveryDialog } from './features/device/RecoveryDialog';
import { migrateLegacyBuddy } from './features/display/legacy-buddy';
import { MacrosPage } from './features/macros/MacrosPage';
import { Onboarding } from './features/onboarding/Onboarding';
import { useOnboarding } from './features/onboarding/use-onboarding';
import { SettingsPage } from './features/settings/SettingsPage';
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
} from './hooks/use-kivori';
import {
  appReady,
  onFirmwareOfferRequested,
  onUpdateDialogRequested,
  restoreFirmware,
} from './lib/ipc';
import type { ConnectionStatusDto, ProfileId } from './lib/ipc/types';
import { sessionState } from './lib/device-support';
import { useDevMode } from './lib/dev-mode';
import { format, strings } from './lib/i18n/strings';
import { useTheme } from './lib/theme';
import { errorText } from './lib/utils';

type PageId = 'desk' | 'buoy' | 'macros' | 'settings';

const nav = strings.navigation;

/** The connection in a word or two, with the colour that goes with it. */
function standing(
  ui: UiConnection,
  connection: ConnectionStatusDto | null,
  updating: boolean,
): { text: string; tone: string | undefined } {
  const t = strings.desk.device.status;
  if (updating) return { text: t.updating, tone: 'wait' };
  if (ui === 'connected') {
    const session = sessionState(connection);
    if (session === 'pending') return { text: t.pending, tone: 'wait' };
    if (session === 'unknown') return { text: t.unknown, tone: 'bad' };
    if (session === 'attention') return { text: t.incompatible, tone: 'bad' };
    return { text: t.connected, tone: undefined };
  }
  if (ui === 'incompatible') return { text: t.incompatible, tone: 'bad' };
  if (ui === 'disconnected') return { text: t.disconnected, tone: 'off' };
  return { text: ui === 'loading' ? '' : t[ui], tone: 'wait' };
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

export function App(): ReactElement {
  const { resolved: resolvedTheme } = useTheme();
  const [page, setPage] = useState<PageId>('desk');
  const [panel, setPanel] = useState<DeskPanel | null>(null);
  const [chosen, setChosen] = useState<ProfileId | null>(null);
  // A macro page opened from a control starts a new one.
  const [newMacro, setNewMacro] = useState(false);
  const [restoring, setRestoring] = useState(false);

  const connection = useConnectionStatus();
  const desk = useDeskStatus();
  const updateAvailable = useUpdateAvailable(connection);
  const config = useConfig();
  const appInfo = useAppInfo();
  const catalog = useActionCatalog();
  const platform = usePlatform();
  const product = useProduct(connection);
  const devMode = useDevMode();
  const ai = useAiSnapshot();
  const hasBuoy = useBuoyPage();
  // `null` (not answered yet) shows the normal layout: the native answer takes a few milliseconds.
  const onboarding = useOnboarding();
  const ui = uiConnection(connection);

  // Buddy settings used to live in localStorage; carry them over once the config is known.
  const legacyChecked = useRef(false);
  useEffect(() => {
    if (!config || legacyChecked.current) return;
    legacyChecked.current = true;
    migrateLegacyBuddy(config);
  }, [config]);

  // The first native answer is in: the page has real content, so the core may show the window.
  const reportedReady = useRef(false);
  useEffect(() => {
    if (ui === 'loading' || reportedReady.current) return;
    reportedReady.current = true;
    void appReady();
  }, [ui]);

  const focusTitle = (selector: string): void => {
    requestAnimationFrame(() =>
      document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true }),
    );
  };
  const go = useCallback((next: PageId): void => {
    setPage(next);
    setPanel(null);
    // Move focus to the new page's title so keyboard and screen-reader users land in context.
    focusTitle('[data-page-title]');
  }, []);
  /** Opens a panel from outside the desk, on whatever page the window is. */
  const open = useCallback((next: DeskPanel): void => {
    setPage('desk');
    setPanel(next);
    focusTitle('[data-panel-title]');
  }, []);

  const { markAccessibilityAsked } = onboarding;
  const notices = useNotices({
    product: product.name,
    ui,
    connection,
    desk,
    config,
    appInfo,
    asked: onboarding.completed === true ? onboarding.accessibilityAsked : null,
    onAsked: useCallback(() => {
      markAccessibilityAsked().catch(() => {});
    }, [markAccessibilityAsked]),
    onOpen: open,
    onRestore: useCallback(() => setRestoring(true), []),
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
  const support = `${connection?.connection}:${connection?.connectionGeneration}:${connection?.device?.identity?.known}:${connection?.capabilities.join(',')}:${devMode}:${appInfo?.deviceStudioEnabled}:${panel?.kind}`;
  useEffect(() => {
    if (
      lastFocused.current &&
      !lastFocused.current.isConnected &&
      document.activeElement === document.body
    ) {
      document.querySelector<HTMLElement>('[data-page-title]')?.focus({ preventScroll: true });
    }
  }, [support]);

  const restore = (): void => {
    setRestoring(false);
    restoreFirmware()
      .then(notices.firmware.refresh)
      .catch((error: unknown) =>
        toast.error(strings.firmwareUpdate.failed, { description: errorText(error) }),
      );
  };
  const extras = (
    <>
      <RecoveryDialog
        open={restoring}
        onOpenChange={setRestoring}
        disabled={notices.firmware.running || notices.firmware.status?.available === false}
        onRestore={restore}
      />
      <Toaster theme={resolvedTheme} position="bottom-right" richColors closeButton />
    </>
  );

  if (onboarding.completed === false) {
    return (
      <TooltipProvider>
        <Onboarding
          connection={connection}
          config={config}
          desk={desk}
          product={product}
          updateAvailable={updateAvailable}
          onComplete={onboarding.complete}
        />
        {extras}
      </TooltipProvider>
    );
  }

  const status = standing(ui, connection, notices.firmware.running);
  const pages: [PageId, string][] = [
    ['desk', product.name],
    ...(hasBuoy ? ([['buoy', nav.buoy]] as [PageId, string][]) : []),
    ['macros', nav.macros],
    ['settings', nav.settings],
  ];
  // Its own page shows this in full, so the row on top says it only from another page.
  const agentWaits =
    page !== 'buoy' && ai?.sessions.some((session) => session.state === 'needsYou') === true;
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === 'Escape' && !event.defaultPrevented && panel) setPanel(null);
  };

  return (
    <TooltipProvider>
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
                {id === 'buoy' && agentWaits ? (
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
                aria-expanded={page === 'desk' && panel?.kind === 'device'}
                aria-label={format(strings.desk.device.open, { status: status.text })}
                onClick={() =>
                  page === 'desk' && panel?.kind === 'device'
                    ? setPanel(null)
                    : open({ kind: 'device' })
                }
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
            notices={notices}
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
        ) : page === 'buoy' ? (
          <BuoyPage />
        ) : page === 'macros' ? (
          <MacrosPage config={config} catalog={catalog} platform={platform} startNew={newMacro} />
        ) : (
          <SettingsPage
            connection={connection}
            appInfo={appInfo}
            onOpenBuoy={() => {
              setBuoyPage(true);
              go('buoy');
            }}
            onRunSetupAgain={() => {
              onboarding.restart().catch(() => toast.error(strings.onboarding.runAgain.failed));
            }}
          />
        )}
      </div>
      {extras}
    </TooltipProvider>
  );
}
