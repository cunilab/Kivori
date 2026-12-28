import { useEffect, useRef, useState } from 'react';
import type { ReactElement } from 'react';
import { toast } from 'sonner';
import {
  Bot,
  Cpu,
  Fingerprint,
  Gamepad2,
  House,
  LayoutGrid,
  Settings,
  type LucideIcon,
} from 'lucide-react';
import { Badge } from '@kivori/ui/components/badge';
import { Button } from '@kivori/ui/components/button';
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
  SidebarRail,
  SidebarTrigger,
  useSidebar,
} from '@kivori/ui/components/sidebar';
import { Toaster } from '@kivori/ui/components/sonner';
import { TooltipProvider } from '@kivori/ui/components/tooltip';
import { AiPage } from './features/ai/AiPage';
import { ControlsPage } from './features/controls/ControlsPage';
import { DevicePage } from './features/device/DevicePage';
import { DisplayPage } from './features/display/DisplayPage';
import { migrateLegacyBuddy } from './features/display/legacy-buddy';
import { HomePage } from './features/home/HomePage';
import { SettingsPage } from './features/settings/SettingsPage';
import { DisplaysPage } from './features/usage-display/DisplaysPage';
import { TouchPage } from './features/usage-display/TouchPage';
import { UsageHome } from './features/usage-display/UsageHome';
import { UsageSetup } from './features/usage-display/UsageSetup';
import { useUsageSetup } from './features/usage-display/use-usage-setup';
import { useUsageDisplaySettings } from './features/usage-display/settings';
import { Onboarding } from './features/onboarding/Onboarding';
import { AccessibilityAskDialog } from './features/permissions/AccessibilityAskDialog';
import { FirmwareOfferDialog } from './features/updates/FirmwareOfferDialog';
import { UpdateDialog } from './features/updates/UpdateDialog';
import { useOnboarding } from './features/onboarding/use-onboarding';
import {
  uiConnection,
  useAppInfo,
  useConnectionStatus,
  useConfig,
  useDeskStatus,
  useUpdateAvailable,
  type UiConnection,
} from './hooks/use-kivori';
import { brandIconUrl } from './lib/brand';
import { appReady, getDeviceCatalog } from './lib/ipc';
import type { DesktopFeature, DeviceCatalogDto, ProductPresentationDto } from './lib/ipc/types';
import { canApplyUsageDisplaySettings, canReadAiAccounts } from './lib/device-support';
import { Page } from './components/kivori/page';
import { openPageTab } from './components/kivori/page-tabs';
import { useDevMode } from './lib/dev-mode';
import { usageSimulationEnabled } from './lib/usage-simulation';
import { format, strings } from './lib/i18n/strings';
import { useTheme } from './lib/theme';
import { cn } from '@kivori/ui/lib/utils';

type PageId = 'home' | 'controls' | 'display' | 'displays' | 'touch' | 'device' | 'ai' | 'settings';
type NavEntry = { id: PageId; label: string; Icon: LucideIcon };

const nav = strings.navigation;
const HOME: NavEntry = { id: 'home', label: nav.home, Icon: House };
const DEVICE: NavEntry = { id: 'device', label: nav.device, Icon: Cpu };
const SETTINGS: NavEntry = { id: 'settings', label: nav.settings, Icon: Settings };
const FEATURE_PAGES: Record<DesktopFeature, NavEntry> = {
  controls: { id: 'controls', label: nav.controls, Icon: Gamepad2 },
  display: { id: 'display', label: nav.display, Icon: LayoutGrid },
  'usage-displays': { id: 'displays', label: nav.displays, Icon: LayoutGrid },
  'ai-accounts': { id: 'ai', label: nav.ai, Icon: Bot },
  touch: { id: 'touch', label: nav.touch, Icon: Fingerprint },
};

function focusPage(): void {
  window.scrollTo({ top: 0 });
  document.querySelector<HTMLElement>('[data-page-title]')?.focus({ preventScroll: true });
}

function ConnectPage({
  products,
  onRecover,
}: {
  products: ProductPresentationDto[];
  onRecover: () => void;
}): ReactElement {
  const t = strings.deviceMenu;
  return (
    <Page title={t.plugTitle} description={t.plugBody}>
      {products.length ? (
        <ul className="space-y-3">
          {products.map((product) => (
            <li key={product.model} className="rounded-lg border p-3">
              <p className="font-medium">{product.displayName}</p>
              {product.recognitionHint && (
                <p className="text-sm text-muted-foreground">{product.recognitionHint}</p>
              )}
            </li>
          ))}
        </ul>
      ) : null}
      <Button variant="outline" className="self-start" onClick={onRecover}>
        {t.recovery}
      </Button>
    </Page>
  );
}

function NavigationItem({
  entry: { id, label, Icon },
  page,
  onNavigate,
}: {
  entry: NavEntry;
  page: PageId;
  onNavigate: (page: PageId) => void;
}): ReactElement {
  const { setOpenMobile } = useSidebar();
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        isActive={page === id}
        aria-current={page === id ? 'page' : undefined}
        tooltip={label}
        onClick={() => {
          setOpenMobile(false);
          onNavigate(id);
        }}
      >
        <Icon aria-hidden="true" />
        <span>{label}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

const DOT: Record<UiConnection, string> = {
  loading: 'bg-muted-foreground/40',
  disconnected: 'bg-muted-foreground/60',
  connecting: 'bg-warning motion-safe:animate-pulse',
  reconnecting: 'bg-warning motion-safe:animate-pulse',
  connected: 'bg-success',
  incompatible: 'bg-destructive',
};

function ConnectionPill({ ui }: { ui: UiConnection }): ReactElement | null {
  if (ui === 'loading') return null;
  return (
    <Badge variant="outline" className="h-7 gap-2 rounded-full px-3" data-state={ui}>
      <span aria-hidden="true" className={cn('size-2 rounded-full', DOT[ui])} />
      {usageSimulationEnabled() ? strings.developer.simulated : strings.connection.status[ui]}
    </Badge>
  );
}

/** Collapse toggle for wide windows; the narrow icon rail is always on screen, so it has none. */
function HeaderTrigger(): ReactElement | null {
  const { isRail } = useSidebar();
  return isRail ? null : <SidebarTrigger aria-label={nav.toggle} className="-ml-1" />;
}

function SidebarRailHandle(): ReactElement | null {
  const { isRail } = useSidebar();
  return isRail ? null : <SidebarRail />;
}

function BrandMark(): ReactElement {
  // The icon's own tile has a transparent margin, so it sits a little larger than a 32 px box.
  return (
    <img
      src={brandIconUrl}
      alt=""
      data-testid="brand-mark"
      draggable={false}
      className="-m-1 size-10 shrink-0 select-none"
    />
  );
}

/** Announces real connection transitions (never the first snapshot) as toasts. */
function useConnectionToasts(ui: UiConnection): void {
  const previous = useRef<UiConnection>('loading');
  useEffect(() => {
    const before = previous.current;
    previous.current = ui;
    if (before === 'loading' || before === ui) return;
    if (ui === 'connected') toast.success(strings.connection.toastConnected);
    else if (before === 'connected') toast.warning(strings.connection.toastLost);
  }, [ui]);
}

export function App(): ReactElement {
  const { resolved: resolvedTheme } = useTheme();
  const [requestedPage, setPage] = useState<PageId>('home');
  const connection = useConnectionStatus();
  const [catalog, setCatalog] = useState<DeviceCatalogDto | null>(null);
  const [seenProduct, setSeenProduct] = useState<ProductPresentationDto | null>(null);
  useEffect(() => {
    let active = true;
    void getDeviceCatalog()
      .then((next) => {
        if (active) setCatalog(next);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  const ui = uiConnection(connection);
  const liveProduct =
    ui === 'connected' && connection?.device?.identity?.known
      ? connection.device.presentation
      : null;
  useEffect(() => {
    if (liveProduct) setSeenProduct(liveProduct);
  }, [liveProduct]);
  const rememberedProduct = seenProduct ?? catalog?.remembered;
  const product = ui === 'connected' || ui === 'incompatible' ? liveProduct : rememberedProduct;
  const features = product?.desktopFeatures ?? [];
  const usageDevice = features.includes('usage-displays');
  const displayPreferences = useUsageDisplaySettings(usageDevice);
  const model = usageDevice ? product?.model : undefined;
  const usageSetup = useUsageSetup(
    model && usageSimulationEnabled() ? `example-${model}` : (model ?? null),
    !!liveProduct,
  );
  const primary = product
    ? [HOME, ...features.map((feature) => FEATURE_PAGES[feature]), DEVICE]
    : ui === 'connected' || ui === 'incompatible'
      ? [HOME, DEVICE]
      : [HOME];
  const page =
    requestedPage === 'settings' ||
    requestedPage === 'device' ||
    primary.some(({ id }) => id === requestedPage)
      ? requestedPage
      : 'home';
  useEffect(() => {
    if (page !== requestedPage) {
      setPage(page);
      focusPage();
    }
  }, [page, requestedPage]);
  const desk = useDeskStatus();
  const updateAvailable = useUpdateAvailable(connection);
  const config = useConfig();
  // Buddy settings used to live in localStorage; carry them over once the config is known.
  const legacyChecked = useRef(false);
  useEffect(() => {
    if (!config || legacyChecked.current) return;
    legacyChecked.current = true;
    migrateLegacyBuddy(config);
  }, [config]);
  const appInfo = useAppInfo();
  // `null` (not answered yet) shows the normal layout: the native answer takes a few milliseconds.
  const onboarding = useOnboarding();
  useConnectionToasts(ui);

  // The first native answer is in: the page has real content, so the core may show the window.
  const reportedReady = useRef(false);
  useEffect(() => {
    if (ui === 'loading' || reportedReady.current) return;
    reportedReady.current = true;
    void appReady();
  }, [ui]);

  const devMode = useDevMode();
  const lastFocused = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const remember = (event: FocusEvent): void => {
      if (event.target instanceof HTMLElement) lastFocused.current = event.target;
    };
    document.addEventListener('focusin', remember);
    return () => document.removeEventListener('focusin', remember);
  }, []);
  const supportKey = `${connection?.connection}:${connection?.connectionGeneration}:${connection?.device?.identity?.known}:${connection?.capabilities.join(',')}:${devMode}:${appInfo?.deviceStudioEnabled}`;
  useEffect(() => {
    if (
      lastFocused.current &&
      !lastFocused.current.isConnected &&
      document.activeElement === document.body
    ) {
      document.querySelector<HTMLElement>('[data-page-title]')?.focus({ preventScroll: true });
    }
  }, [supportKey]);

  const go = (next: PageId): void => {
    setPage(next);
    requestAnimationFrame(focusPage);
  };

  const item = (entry: NavEntry) => (
    <NavigationItem key={entry.id} entry={entry} page={page} onNavigate={go} />
  );

  const allItems = [...primary, DEVICE, SETTINGS];
  const title = allItems.find((entry) => entry.id === page)?.label ?? '';

  if (usageSetup.open && product) {
    return (
      <TooltipProvider>
        <UsageSetup
          key={product.model}
          connection={connection}
          preferences={displayPreferences}
          onFinish={() => {
            usageSetup.finish();
            go('home');
          }}
        />
        <UpdateDialog />
        <Toaster theme={resolvedTheme} position="bottom-right" richColors closeButton />
      </TooltipProvider>
    );
  }

  if (onboarding.completed === false && !usageDevice && product) {
    return (
      <TooltipProvider>
        <Onboarding
          connection={connection}
          config={config}
          updateAvailable={updateAvailable}
          onComplete={onboarding.complete}
        />
        <UpdateDialog />
        <FirmwareOfferDialog />
        <Toaster theme={resolvedTheme} position="bottom-right" richColors closeButton />
      </TooltipProvider>
    );
  }

  return (
    <TooltipProvider>
      <SidebarProvider mobile="rail">
        <Sidebar collapsible="icon">
          <SidebarHeader>
            <div className="flex items-center gap-2.5 px-1 py-1.5">
              <BrandMark />
              <div className="grid leading-tight group-data-[collapsible=icon]:hidden">
                <span className="font-semibold tracking-tight">{strings.appTitle}</span>
                <span className="text-xs text-muted-foreground">{strings.tagline}</span>
              </div>
            </div>
          </SidebarHeader>
          <nav aria-label={nav.label} className="flex min-h-0 flex-1 flex-col">
            <SidebarContent>
              <SidebarGroup>
                <SidebarGroupContent>
                  <SidebarMenu>{primary.map(item)}</SidebarMenu>
                </SidebarGroupContent>
              </SidebarGroup>
            </SidebarContent>
            <SidebarFooter>
              <SidebarMenu>{item(SETTINGS)}</SidebarMenu>
              {appInfo ? (
                <p className="px-2 pb-1 text-xs text-muted-foreground group-data-[collapsible=icon]:hidden">
                  {format(nav.version, { version: appInfo.appVersion })}
                </p>
              ) : null}
            </SidebarFooter>
          </nav>
          <SidebarRailHandle />
        </Sidebar>

        {/* min-w-0: a wide child (a long tab bar) scrolls inside the page instead of widening it. */}
        <SidebarInset className="min-w-0">
          <header className="sticky top-0 z-20 flex h-14 shrink-0 items-center gap-2 border-b bg-background/95 px-4 backdrop-blur-md supports-[backdrop-filter]:bg-background/85">
            <HeaderTrigger />
            <span className="truncate text-sm font-medium" aria-hidden="true">
              {title}
            </span>
            <div className="ml-auto flex shrink-0 items-center gap-2">
              <ConnectionPill ui={ui} />
            </div>
          </header>
          <div className="flex-1">
            {page === 'home' && ui === 'disconnected' && catalog && !product ? (
              <ConnectPage
                products={catalog.announced}
                onRecover={() => {
                  openPageTab('device', 'firmware');
                  go('device');
                }}
              />
            ) : page === 'home' &&
              (liveProduct || connection?.connection === 'disconnected') &&
              product &&
              features.includes('usage-displays') ? (
              <UsageHome
                productName={product.displayName}
                connection={connection}
                actions={features
                  .map((feature) => FEATURE_PAGES[feature].id)
                  .filter((id) => id === 'displays' || id === 'ai' || id === 'touch')}
                onNavigate={go}
              />
            ) : page === 'home' && connection?.device?.identity?.known === false ? (
              <Page title={strings.home.hero.unknown} description={strings.home.hero.unknownBody}>
                <Button
                  variant="outline"
                  className="self-start"
                  onClick={() => {
                    openPageTab('settings', 'updates');
                    go('settings');
                  }}
                >
                  {strings.home.hero.appUpdates}
                </Button>
              </Page>
            ) : page === 'home' ? (
              <HomePage
                connection={connection}
                desk={desk}
                updateAvailable={updateAvailable}
                onNavigate={go}
              />
            ) : page === 'controls' ? (
              <ControlsPage desk={desk} config={config} connection={connection} />
            ) : page === 'display' ? (
              <DisplayPage desk={desk} config={config} connection={connection} />
            ) : page === 'device' ? (
              <DevicePage connection={connection} appInfo={appInfo} />
            ) : page === 'ai' ? (
              <AiPage connected={canReadAiAccounts(connection)} />
            ) : page === 'displays' ? (
              <DisplaysPage
                preferences={displayPreferences}
                connected={!!liveProduct}
                supported={canApplyUsageDisplaySettings(connection)}
              />
            ) : page === 'touch' ? (
              <TouchPage preferences={displayPreferences} />
            ) : page === 'settings' ? (
              <SettingsPage
                connection={connection}
                appInfo={appInfo}
                onRunSetupAgain={() => {
                  if (usageDevice) usageSetup.reopen();
                  else
                    onboarding
                      .restart()
                      .catch(() => toast.error(strings.onboarding.runAgain.failed));
                }}
              />
            ) : null}
          </div>
        </SidebarInset>
      </SidebarProvider>
      <AccessibilityAskDialog
        ready={onboarding.completed === true && onboarding.accessibilityAsked !== null}
        asked={onboarding.accessibilityAsked ?? true}
        onShown={() => void onboarding.markAccessibilityAsked().catch(() => {})}
      />
      <UpdateDialog />
      <FirmwareOfferDialog />
      <Toaster theme={resolvedTheme} position="bottom-right" richColors closeButton />
    </TooltipProvider>
  );
}
