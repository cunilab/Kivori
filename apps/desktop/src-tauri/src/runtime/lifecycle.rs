//! Window + tray + single-instance wiring over the pure [`crate::window_lifecycle`] policy (FR-030,
//! SC-007). The policy decides hide-vs-quit / show-on-reactivate (and is unit-tested standalone); this
//! module only performs the resulting OS action and keeps the device thread alive across hide/close.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use solmarin_protocol::bobber::displays::ControlStatus;
use solmarin_protocol::bobber::ResultKind;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt;

use crate::firmware::UpdateAdvice;
use crate::ipc::dto::{ConnectionStatusDto, StartupSettingsDto};
use crate::runtime::state::AppState;
use crate::window_lifecycle::{LifecycleAction, LifecycleEvent};

const MAIN: &str = "main";
const TRAY_ID: &str = "solmarin";

/// What the tray shows for one connection snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayModel {
    /// The disabled status line at the top of the menu.
    pub status: &'static str,
    /// The hover tooltip.
    pub tooltip: String,
    /// The "Update to vX.Y.Z…" menu item, while an app update is offered (ADR-0015).
    pub app_update: Option<String>,
    /// The "Update Solmarin firmware…" menu item, while a firmware update is offered and no app
    /// update is (the app update comes first).
    pub firmware_update: Option<&'static str>,
}

/// The firmware offer's tray item text.
pub const FIRMWARE_UPDATE_ITEM: &str = "Update Solmarin firmware\u{2026}";

/// Projects the tray's text from the connection snapshot, the firmware update advice, the app
/// version the updater offers, if any, and whether a firmware update is offered. Pure.
#[must_use]
pub fn tray_model(
    status: &ConnectionStatusDto,
    advice: UpdateAdvice,
    app_update: Option<&str>,
    firmware_offer: bool,
) -> TrayModel {
    let line = if status.host != "active" {
        "Paused while locked"
    } else if status.connection == "connected" {
        "Connected"
    } else {
        "Not connected"
    };
    let mut tooltip = format!("Solmarin \u{b7} Desktop {}", env!("CARGO_PKG_VERSION"));
    if let Some(device) = &status.device {
        tooltip.push_str(&format!(" \u{b7} Firmware {}", device.firmware_version));
        if advice == UpdateAdvice::UpdateAvailable {
            tooltip.push_str(" \u{b7} Update available");
        }
    }
    if let Some(version) = app_update {
        tooltip.push_str(&format!(" \u{b7} Solmarin {version} is ready"));
    }
    TrayModel {
        status: line,
        tooltip,
        app_update: app_update.map(|version| format!("Update to v{version}\u{2026}")),
        firmware_update: (firmware_offer && app_update.is_none()).then_some(FIRMWARE_UPDATE_ITEM),
    }
}

/// The tray items that change after the tray is built (managed by Tauri).
struct TrayHandles {
    menu: Menu<Wry>,
    status: MenuItem<Wry>,
    launch: CheckMenuItem<Wry>,
    /// In the menu (below the status line) only while an app update is offered.
    update: MenuItem<Wry>,
    update_shown: std::sync::Mutex<bool>,
    /// In the menu (below the status line) only while a firmware update is offered.
    firmware: MenuItem<Wry>,
    firmware_shown: std::sync::Mutex<bool>,
}

/// Puts `item` in the menu below the status line while `wanted`, and takes it out otherwise.
fn show_item(menu: &Menu<Wry>, item: &MenuItem<Wry>, shown: &std::sync::Mutex<bool>, wanted: bool) {
    let mut shown = shown.lock().expect("tray lock");
    if wanted && !*shown && menu.insert(item, 1).is_ok() {
        *shown = true;
    } else if !wanted && *shown && menu.remove(item).is_ok() {
        *shown = false;
    }
}

/// Whether Solmarin is registered to start at login. The OS entry is the source of truth.
pub fn startup_settings(app: &AppHandle) -> Result<StartupSettingsDto, String> {
    let enabled = app
        .autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())?;
    Ok(StartupSettingsDto::new(enabled))
}

/// Registers or removes the login entry, then mirrors the OS state into the tray check item.
pub fn set_launch_at_login(app: &AppHandle, enabled: bool) -> Result<StartupSettingsDto, String> {
    let launch = app.autolaunch();
    let result = app
        .state::<super::legacy_names::CarryOver>()
        .switch_startup(enabled, |on| {
            if on {
                launch.enable()
            } else {
                launch.disable()
            }
        });
    let settings = startup_settings(app);
    if let (Some(handles), Ok(current)) = (app.try_state::<TrayHandles>(), &settings) {
        let _ = handles.launch.set_checked(current.launch_at_login);
    }
    // Tell open pages what the OS now says, even after a refusal: it is the source of truth.
    if let Ok(current) = &settings {
        crate::ipc::events::emit_startup_changed(app, current);
    }
    result.map_err(|error| error.to_string())?;
    settings
}

/// Applies a fresh connection snapshot to the tray (called from the device thread on change).
pub fn refresh_tray(app: &AppHandle, status: &ConnectionStatusDto) {
    let advice = app
        .try_state::<AppState>()
        .map_or(UpdateAdvice::Unknown, |state| {
            state.firmware_status_snapshot().advice
        });
    let offer = crate::updater::tray_offer(app);
    let firmware_offer = app.try_state::<AppState>().is_some_and(|state| {
        state
            .firmware_offer
            .lock()
            .expect("firmware offer lock")
            .current()
            .offer
            .asks()
    });
    let model = tray_model(status, advice, offer.as_deref(), firmware_offer);
    if let Some(handles) = app.try_state::<TrayHandles>() {
        let _ = handles.status.set_text(model.status);
        if let Some(text) = &model.app_update {
            let _ = handles.update.set_text(text);
        }
        // At most one of the two is wanted, so the order of the two calls does not matter.
        show_item(
            &handles.menu,
            &handles.update,
            &handles.update_shown,
            model.app_update.is_some(),
        );
        show_item(
            &handles.menu,
            &handles.firmware,
            &handles.firmware_shown,
            model.firmware_update.is_some(),
        );
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(model.tooltip));
    }
}

/// Builder hook: a window close request hides the window (the device thread keeps running); the pure
/// policy makes the decision.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    // Only the main window follows the policy; the startup splash is destroyed outright.
    if window.label() != MAIN {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        perform(window, LifecycleEvent::CloseRequested);
    }
}

/// Installs the tray icon: a status line, Open, the Launch at login switch and Quit (and, while an
/// app update is offered, "Update to vX.Y.Z…" below the status line, or else, while a firmware
/// update is offered, "Update Solmarin firmware…").
///
/// # Errors
/// Propagates Tauri errors while building the menu or tray icon.
pub fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let model = tray_model(
        &app.state::<AppState>().status_snapshot(),
        UpdateAdvice::Unknown,
        None,
        false,
    );
    let status = MenuItem::with_id(app, "status", model.status, false, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "Update\u{2026}", true, None::<&str>)?;
    let firmware = MenuItem::with_id(
        app,
        "firmware-update",
        FIRMWARE_UPDATE_ITEM,
        true,
        None::<&str>,
    )?;
    let open = MenuItem::with_id(app, "open", "Open Solmarin", true, None::<&str>)?;
    let enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let launch = CheckMenuItem::with_id(
        app,
        "launch",
        "Launch at login",
        true,
        enabled,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &open, &launch, &quit])?;
    // macOS: a monochrome template (alpha only) the menu bar tints to match light/dark mode. Other
    // platforms keep the full-colour app icon, which stays visible on a dark taskbar.
    // Source artwork: assets/icon/.
    #[cfg(target_os = "macos")]
    let icon = tauri::image::Image::from_bytes(include_bytes!("../../icons/tray-template.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = app
        .default_window_icon()
        .expect("bundled default icon")
        .clone();
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(model.tooltip)
        .icon_as_template(cfg!(target_os = "macos"))
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            // Opens the window on the update dialog.
            "update" => {
                show_main(app);
                let _ = app.emit(crate::updater::SHOW_EVENT, ());
            }
            // Opens the window on the firmware offer dialog.
            "firmware-update" => {
                show_main(app);
                let _ = app.emit(crate::ipc::events::FIRMWARE_OFFER_SHOW, ());
            }
            "launch" => {
                // The check item flips itself on click; the OS entry decides what it ends up as.
                let wanted = !app.autolaunch().is_enabled().unwrap_or(false);
                if let Err(error) = set_launch_at_login(app, wanted) {
                    tracing::warn!(%error, "could not change launch at login");
                }
            }
            "quit" => quit_app(app),
            _ => {}
        })
        .build(app)?;
    app.manage(TrayHandles {
        menu,
        status,
        launch,
        update,
        update_shown: std::sync::Mutex::new(false),
        firmware,
        firmware_shown: std::sync::Mutex::new(false),
    });
    // The updater may already offer something (it starts before the tray).
    refresh_tray(app, &app.state::<AppState>().status_snapshot());
    Ok(())
}

/// Shows + focuses the single main window (dock/taskbar reactivate, tray Open, or a second instance).
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.show();
        let _ = window.set_focus();
        main_reactivated(&window);
    }
}

fn main_reactivated(window: &tauri::WebviewWindow) {
    let _ = window
        .state::<AppState>()
        .lifecycle
        .lock()
        .expect("lifecycle lock")
        .on_event(LifecycleEvent::Reactivated);
}

const FOCUS_WAIT: Duration = Duration::from_millis(1500);
const FOCUS_SAMPLE: Duration = Duration::from_millis(50);

pub struct BobberFocus {
    result: Receiver<BobberFocusResult>,
    deadline: Instant,
}

pub struct BobberFocusResult {
    pub kind: ResultKind,
    pub detail: Option<ControlStatus>,
}

impl BobberFocus {
    pub fn poll(&self) -> Option<BobberFocusResult> {
        match self.result.try_recv() {
            Ok(kind) => Some(kind),
            Err(TryRecvError::Empty) if Instant::now() < self.deadline => None,
            Err(_) => Some(BobberFocusResult {
                kind: ResultKind::Unavailable,
                detail: None,
            }),
        }
    }
}

/// Runs window operations and confirmation away from the serial and UI event loops.
pub fn show_main_for_bobber(
    app: &AppHandle,
    origin: Option<crate::ai::wire::AgentOrigin>,
    active: Arc<AtomicBool>,
) -> BobberFocus {
    let (sender, result) = mpsc::channel();
    let app = app.clone();
    let deadline = Instant::now() + FOCUS_WAIT + Duration::from_millis(750);
    tauri::async_runtime::spawn_blocking(move || {
        use crate::platform::bobber::AgentFocus;
        let current = || Instant::now() < deadline && active.load(Ordering::Relaxed);
        if let Some(origin) = origin.filter(|_| current()) {
            let outcome = match crate::platform::bobber::focus_agent(&origin, current) {
                AgentFocus::Opened(host) => Some(BobberFocusResult {
                    kind: ResultKind::AgentOpened,
                    detail: Some(ControlStatus::AgentOpened(host)),
                }),
                AgentFocus::Attention => Some(BobberFocusResult {
                    kind: ResultKind::Unavailable,
                    detail: Some(ControlStatus::AgentAttention),
                }),
                AgentFocus::Missing => None,
            };
            if let Some(outcome) = outcome {
                let _ = sender.send(outcome);
                return;
            }
        }
        if !current() {
            let _ = sender.send(BobberFocusResult {
                kind: ResultKind::Unavailable,
                detail: None,
            });
            return;
        }
        let kind = app
            .get_webview_window(MAIN)
            .map_or(ResultKind::Unavailable, |window| {
                let _ = window.unminimize();
                let _ = window.show();
                main_reactivated(&window);
                #[cfg(windows)]
                let focused = {
                    use crate::platform::windows::foreground::{
                        request_window_foreground, window_is_foreground,
                    };
                    let Ok(hwnd) = window.hwnd() else {
                        return ResultKind::Unavailable;
                    };
                    let hwnd = windows::Win32::Foundation::HWND(hwnd.0);
                    // Tao's Windows set_focus simulates input on denial. Use the native request once.
                    request_window_foreground(hwnd);
                    move || window_is_foreground(hwnd)
                };
                #[cfg(not(windows))]
                let focused = {
                    let _ = window.set_focus();
                    || window.is_focused().unwrap_or(false)
                };
                let visible = || window.is_visible().unwrap_or(false);
                observe_bobber_focus(
                    || focused() && visible(),
                    visible,
                    || {
                        let _ = window
                            .request_user_attention(Some(tauri::UserAttentionType::Informational));
                    },
                    || {
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() || !active.load(Ordering::Relaxed) {
                            return false;
                        }
                        std::thread::sleep(left.min(FOCUS_SAMPLE));
                        true
                    },
                )
            });
        let _ = sender.send(BobberFocusResult { kind, detail: None });
    });
    // Allow the final sample and attention request to be delivered to the device loop.
    BobberFocus {
        result,
        deadline: deadline + 2 * FOCUS_SAMPLE,
    }
}

fn observe_bobber_focus(
    mut focused: impl FnMut() -> bool,
    visible: impl FnOnce() -> bool,
    attention: impl FnOnce(),
    mut wait: impl FnMut() -> bool,
) -> ResultKind {
    loop {
        if focused() {
            return ResultKind::SolmarinOpened;
        }
        if !wait() {
            break;
        }
    }
    if visible() {
        attention();
        ResultKind::SolmarinWaiting
    } else {
        ResultKind::Unavailable
    }
}

fn quit_app(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        window.state::<AppState>().shutdown();
    }
    app.exit(0);
}

fn perform(window: &Window, event: LifecycleEvent) {
    let action = {
        let state = window.state::<AppState>();
        let mut policy = state.lifecycle.lock().expect("lifecycle lock");
        policy.on_event(event)
    };
    match action {
        LifecycleAction::HideWindow => {
            let _ = window.hide();
        }
        LifecycleAction::ShowWindow => {
            let _ = window.show();
            let _ = window.set_focus();
        }
        LifecycleAction::Quit => quit_app(window.app_handle()),
        LifecycleAction::None => {}
    }
}

#[cfg(test)]
mod bobber_focus_tests {
    use super::*;
    use solmarin_protocol::bobber::ResultKind;
    use std::cell::Cell;

    #[test]
    fn bobber_observes_late_focus_and_requests_attention_only_on_timeout() {
        let polls = Cell::new(0);
        let wait = || {
            polls.set(polls.get() + 1);
            polls.get() < 4
        };
        assert_eq!(
            observe_bobber_focus(
                || polls.get() >= 2,
                || true,
                || panic!("already focused"),
                wait
            ),
            ResultKind::SolmarinOpened
        );
        polls.set(0);
        let attention = Cell::new(0);
        assert_eq!(
            observe_bobber_focus(
                || false,
                || true,
                || attention.set(attention.get() + 1),
                wait
            ),
            ResultKind::SolmarinWaiting
        );
        assert_eq!(polls.get(), 4);
        assert_eq!(attention.get(), 1);
        assert_eq!(
            observe_bobber_focus(|| false, || false, || panic!("window is hidden"), || false),
            ResultKind::Unavailable
        );
    }
}
