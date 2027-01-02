//! Solmarin desktop native core (library side).
//!
//! Host-side preview rendering for Device Studio uses the SAME shared `solmarin-renderer` as the
//! firmware (constitution Principle II). The Tauri command surface, connection manager, and window
//! lifecycle are added in their feature phases; the binary (`main.rs`) wires them together.

pub mod action;
pub mod activity;
pub mod ai;
pub mod catalog;
#[cfg(test)]
#[path = "../catalog_art.rs"]
mod catalog_art;
#[cfg(test)]
#[path = "../catalog_build.rs"]
mod catalog_build;
mod catalog_embedded;
pub mod companion;
pub mod config;
pub mod desk;
pub mod device;
pub mod firmware;
pub mod firmware_bundle;
pub mod firmware_marker;
pub mod firmware_offer;
pub mod identity;
pub mod input;
pub mod ipc;
pub mod orchestrator;
pub mod platform;
pub mod presentation;
pub mod render;
pub mod runtime;
pub mod serial_access;
pub mod startup;
pub mod uf2;
pub mod updater;
#[cfg(feature = "virtual-device")]
pub mod virtual_device;
pub mod window_lifecycle;

fn application_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// Launches the Tauri application runtime. Called by the thin `main.rs` binary.
pub fn run() {
    // Structured, redacted logging (ADR-0005): raw payloads are never logged (no `debug-payloads`).
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();

    let context = application_context();
    // App updates (ADR-0015): only a Windows release build with the endpoint and public key in its
    // config registers the updater plugin; any other build makes no request at all.
    let updates = updater::availability(context.config());

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            runtime::lifecycle::show_main(app);
        }))
        .plugin(carry_over())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![window_lifecycle::AUTOSTART_ARG]),
        ))
        .on_window_event(runtime::lifecycle::on_window_event)
        .setup(move |app| {
            use tauri::Manager;
            let (commands_tx, commands_rx) = std::sync::mpsc::channel();
            let (host_tx, host_rx) = std::sync::mpsc::channel();
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let status = std::sync::Arc::new(std::sync::Mutex::new(ipc::dto::initial_status()));
            let activity_log = std::sync::Arc::new(activity::ActivityLog::new(256));
            // Per-user, per-machine: `app_local_data_dir` is Local (not Roaming) AppData on Windows.
            // Without it the app still runs on defaults; saving settings then reports an error.
            let config_store = app.path().app_local_data_dir().map_or_else(
                |_| config::ConfigStore::detached(),
                |dir| config::ConfigStore::open(&dir),
            );
            match config_store.notice() {
                Some(
                    config::ConfigNotice::RecoveredCorrupt
                    | config::ConfigNotice::RecoveredNewerVersion,
                ) => {
                    activity_log.record(activity::ActivityEventKind::ConfigRecovered, None);
                }
                Some(config::ConfigNotice::BackupFailed) => {
                    activity_log.record(activity::ActivityEventKind::ConfigSaveFailed, None);
                }
                Some(config::ConfigNotice::Migrated) => {
                    activity_log.record(activity::ActivityEventKind::ConfigSaved, None);
                }
                None => {}
            }
            if config_store.usage_display_recovered() {
                activity_log.record(activity::ActivityEventKind::ConfigRecovered, None);
            }
            let resolved = config_store.resolved();
            let desk_status = std::sync::Arc::new(std::sync::Mutex::new(
                ipc::dto::initial_desk_status(&resolved),
            ));
            let firmware_status =
                std::sync::Arc::new(std::sync::Mutex::new(firmware::initial_status()));
            let diagnostics = std::sync::Arc::new(std::sync::Mutex::new(
                ipc::dto::DiagnosticsSnapshot::initial(),
            ));
            let services = desk::catalog::ServicesCell::default();
            let knob_gesture = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let firmware_offer =
                std::sync::Arc::new(std::sync::Mutex::new(firmware_offer::OfferTracker::new()));
            let auto_update_check = config_store.file().updates.auto_check;
            let device_thread = runtime::device_task::spawn(
                app.handle().clone(),
                std::sync::Arc::clone(&status),
                std::sync::Arc::clone(&desk_status),
                std::sync::Arc::clone(&activity_log),
                std::sync::Arc::clone(&firmware_status),
                std::sync::Arc::clone(&diagnostics),
                std::sync::Arc::clone(&services),
                commands_rx,
                host_rx,
                std::sync::Arc::clone(&cancel),
                resolved,
                std::sync::Arc::clone(&knob_gesture),
                std::sync::Arc::clone(&firmware_offer),
            );
            app.manage(
                runtime::state::AppState::new_with_firmware(
                    cfg!(feature = "device-studio"),
                    status,
                    activity_log,
                    firmware_status,
                    commands_tx,
                    cancel,
                    device_thread,
                )
                .with_desk_status(desk_status)
                .with_diagnostics(diagnostics)
                .with_services(services)
                .with_firmware_offer(firmware_offer)
                .with_config(std::sync::Arc::new(std::sync::Mutex::new(config_store))),
            );
            // After the device thread exists, so the first lock or sleep notice has a reader.
            app.manage(runtime::state::HostEventsHandle::start(host_tx));
            // AI accounts and agent events (ADR-0020). Nothing here waits for a tool.
            let ai_handle = app.handle().clone();
            let home = app.path().home_dir().ok();
            app.manage(ai::service::AiService::start(
                ai::service::Places {
                    // Without a home folder the tools' default folders are unknown: save nothing.
                    data: home
                        .as_ref()
                        .and_then(|_| app.path().app_local_data_dir().ok()),
                    home: home.unwrap_or_default(),
                    program: ai::this_program(),
                    around: ai::discovery::Around::here(app.path().config_dir().ok()),
                },
                Box::new(move |snapshot| ipc::events::emit_ai_snapshot(&ai_handle, snapshot)),
            ));
            // The first check is 30 s away: startup never waits on the network.
            updater::start(app.handle(), updates, knob_gesture, auto_update_check);
            runtime::legacy_names::carry_over_autostart(app.handle());
            runtime::lifecycle::build_tray(app.handle())?;
            // The window is configured hidden. A login launch keeps it that way (tray only). Any
            // other launch shows it once the frontend calls `app_ready`, behind a splash if that
            // is slow (see `runtime::splash`).
            let readiness = std::sync::Arc::new(runtime::splash::Readiness::default());
            app.manage(std::sync::Arc::clone(&readiness));
            if app
                .state::<runtime::legacy_names::CarryOver>()
                .starts_hidden(std::env::args())
            {
                *app.state::<runtime::state::AppState>()
                    .lifecycle
                    .lock()
                    .expect("lifecycle lock") = window_lifecycle::WindowLifecycle::hidden();
            } else {
                runtime::splash::watch_startup(app.handle(), readiness);
            }
            Ok(())
        });

    #[cfg(feature = "device-studio")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        ipc::gnome::get_gnome_focus_status,
        ipc::gnome::gnome_shortcut_policy,
        ipc::gnome::enable_gnome_focus,
        ipc::gnome::logout_gnome,
        ipc::ai::get_ai_snapshot,
        ipc::ai::search_ai_accounts,
        ipc::ai::add_ai_account,
        ipc::ai::update_ai_account,
        ipc::ai::remove_ai_account,
        ipc::ai::refresh_ai_usage,
        ipc::ai::test_ai_alert,
        ipc::ai::preview_ai_hooks,
        ipc::ai::install_ai_hooks,
        ipc::ai::remove_ai_hooks,
        ipc::ai::retry_ai_hook_trust,
        ipc::commands::get_app_info,
        ipc::commands::app_ready,
        runtime::legacy_names::get_carry_over,
        runtime::legacy_names::dismiss_carry_over,
        runtime::legacy_names::forget_earlier_settings,
        runtime::legacy_names::keep_current_settings,
        runtime::legacy_names::choose_settings,
        ipc::commands::get_connection_status,
        ipc::commands::get_device_catalog,
        ipc::commands::list_states,
        ipc::commands::set_desired_state,
        ipc::commands::get_config,
        ipc::commands::get_bobber_settings,
        ipc::commands::set_bobber_settings,
        ipc::commands::get_computer_lock_support,
        ipc::usage_screen::get_usage_screen,
        ipc::usage_screen::get_preview_screen,
        ipc::commands::get_onboarding,
        ipc::commands::complete_onboarding,
        ipc::commands::restart_onboarding,
        ipc::commands::mark_accessibility_asked,
        ipc::commands::keyboard_shortcuts_status,
        ipc::commands::enable_keyboard_shortcuts,
        ipc::commands::get_accessibility,
        ipc::commands::request_accessibility,
        ipc::commands::reset_accessibility,
        ipc::commands::open_accessibility_settings,
        ipc::commands::get_startup_settings,
        ipc::commands::set_launch_at_login,
        ipc::commands::set_display_settings,
        ipc::commands::set_brightness,
        ipc::commands::set_asa_settings,
        ipc::commands::set_binding,
        ipc::commands::set_rotate,
        ipc::commands::set_held_rotate,
        ipc::commands::reset_profile,
        ipc::commands::add_custom_profile,
        ipc::commands::assign_app,
        ipc::commands::rename_profile,
        ipc::commands::delete_profile,
        ipc::commands::set_profile_pin_cycle,
        ipc::commands::list_running_apps,
        ipc::commands::get_app_icon,
        ipc::commands::get_product_art,
        ipc::commands::reset_config,
        ipc::commands::save_macro,
        ipc::commands::delete_macro,
        ipc::commands::play_mascot_action,
        ipc::commands::get_activity_log,
        ipc::commands::get_firmware_status,
        ipc::commands::get_diagnostics,
        ipc::commands::get_device_internals,
        ipc::commands::flash_firmware,
        ipc::commands::restore_firmware,
        ipc::commands::dismiss_firmware_restore_choice,
        ipc::commands::render_preview_frame,
        ipc::commands::mirror_state,
        ipc::commands::get_desk_status,
        ipc::commands::pin_profile,
        ipc::commands::set_display_mode,
        ipc::commands::list_action_catalog,
        ipc::commands::test_action,
        ipc::commands::test_rotate,
        ipc::commands::turn_volume,
        ipc::commands::get_update_status,
        ipc::commands::check_for_updates,
        ipc::commands::install_update,
        ipc::commands::snooze_update,
        ipc::commands::skip_update_version,
        ipc::commands::set_auto_update_check,
        ipc::commands::get_firmware_offer,
        ipc::commands::get_serial_access,
        ipc::commands::fix_serial_access,
        ipc::commands::accept_firmware_offer,
        ipc::commands::dismiss_firmware_offer,
        ipc::channels::open_preview_stream,
        ipc::channels::close_preview_stream,
        ipc::channels::ack_preview_frame,
        ipc::channels::update_preview_stream,
    ]);
    #[cfg(not(feature = "device-studio"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        ipc::gnome::get_gnome_focus_status,
        ipc::gnome::gnome_shortcut_policy,
        ipc::gnome::enable_gnome_focus,
        ipc::gnome::logout_gnome,
        ipc::ai::get_ai_snapshot,
        ipc::ai::search_ai_accounts,
        ipc::ai::add_ai_account,
        ipc::ai::update_ai_account,
        ipc::ai::remove_ai_account,
        ipc::ai::refresh_ai_usage,
        ipc::ai::test_ai_alert,
        ipc::ai::preview_ai_hooks,
        ipc::ai::install_ai_hooks,
        ipc::ai::remove_ai_hooks,
        ipc::ai::retry_ai_hook_trust,
        ipc::commands::get_app_info,
        ipc::commands::app_ready,
        runtime::legacy_names::get_carry_over,
        runtime::legacy_names::dismiss_carry_over,
        runtime::legacy_names::forget_earlier_settings,
        runtime::legacy_names::keep_current_settings,
        runtime::legacy_names::choose_settings,
        ipc::commands::get_connection_status,
        ipc::commands::get_device_catalog,
        ipc::commands::list_states,
        ipc::commands::set_desired_state,
        ipc::commands::get_config,
        ipc::commands::get_bobber_settings,
        ipc::commands::set_bobber_settings,
        ipc::commands::get_computer_lock_support,
        ipc::usage_screen::get_usage_screen,
        ipc::usage_screen::get_preview_screen,
        ipc::commands::get_onboarding,
        ipc::commands::complete_onboarding,
        ipc::commands::restart_onboarding,
        ipc::commands::mark_accessibility_asked,
        ipc::commands::keyboard_shortcuts_status,
        ipc::commands::enable_keyboard_shortcuts,
        ipc::commands::get_accessibility,
        ipc::commands::request_accessibility,
        ipc::commands::reset_accessibility,
        ipc::commands::open_accessibility_settings,
        ipc::commands::get_startup_settings,
        ipc::commands::set_launch_at_login,
        ipc::commands::set_display_settings,
        ipc::commands::set_brightness,
        ipc::commands::set_asa_settings,
        ipc::commands::set_binding,
        ipc::commands::set_rotate,
        ipc::commands::set_held_rotate,
        ipc::commands::reset_profile,
        ipc::commands::add_custom_profile,
        ipc::commands::assign_app,
        ipc::commands::rename_profile,
        ipc::commands::delete_profile,
        ipc::commands::set_profile_pin_cycle,
        ipc::commands::list_running_apps,
        ipc::commands::get_app_icon,
        ipc::commands::get_product_art,
        ipc::commands::reset_config,
        ipc::commands::save_macro,
        ipc::commands::delete_macro,
        ipc::commands::play_mascot_action,
        ipc::commands::get_activity_log,
        ipc::commands::get_firmware_status,
        ipc::commands::get_diagnostics,
        ipc::commands::get_device_internals,
        ipc::commands::flash_firmware,
        ipc::commands::restore_firmware,
        ipc::commands::dismiss_firmware_restore_choice,
        ipc::commands::get_desk_status,
        ipc::commands::pin_profile,
        ipc::commands::set_display_mode,
        ipc::commands::list_action_catalog,
        ipc::commands::test_action,
        ipc::commands::test_rotate,
        ipc::commands::turn_volume,
        ipc::commands::get_update_status,
        ipc::commands::check_for_updates,
        ipc::commands::install_update,
        ipc::commands::snooze_update,
        ipc::commands::skip_update_version,
        ipc::commands::set_auto_update_check,
        ipc::commands::get_firmware_offer,
        ipc::commands::get_serial_access,
        ipc::commands::fix_serial_access,
        ipc::commands::accept_firmware_offer,
        ipc::commands::dismiss_firmware_offer,
    ]);

    updater::register(builder, updates)
        .build(context)
        .expect("error while building the Solmarin application")
        .run(|app_handle, event| match event {
            // A macOS terminate (Cmd+Q, Quit Apple event, logout) arrives only as `Exit`, never
            // `ExitRequested`; without this the media helper outlives the app. Idempotent.
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit => {
                use tauri::Manager;
                app_handle.state::<runtime::state::AppState>().shutdown();
                if let Some(ai) = app_handle.try_state::<ai::service::AiService>() {
                    ai.shutdown();
                }
            }
            // macOS Dock click while the window is hidden (FR-030 re-activate).
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => runtime::lifecycle::show_main(app_handle),
            _ => {}
        });
}

/// Brings the settings of the app's earlier names over. A plugin, because plugins are set up before
/// the windows exist: the webview must not have created its own storage yet.
fn carry_over<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    use tauri::Manager;
    tauri::plugin::Builder::new("carry-over")
        .setup(|app, _| {
            let data = app.path().app_local_data_dir().ok();
            let adoption = data.as_deref().map_or(config::Adoption::Nothing, |dir| {
                config::adopt_earlier_config(dir)
            });
            match adoption {
                config::Adoption::Done => {
                    tracing::info!("settings adopted from an earlier app data folder");
                }
                config::Adoption::Switched => {
                    tracing::info!("earlier settings put in place, as chosen");
                }
                config::Adoption::Incomplete(_) | config::Adoption::Switching => {
                    tracing::warn!("earlier settings could not all be adopted yet");
                }
                config::Adoption::Ask => {
                    tracing::info!("earlier and current settings differ; the person is asked");
                }
                config::Adoption::Nothing => {}
            }
            let applications: Vec<_> = if cfg!(target_os = "macos") {
                let own = app
                    .path()
                    .home_dir()
                    .ok()
                    .map(|home| home.join("Applications"));
                std::iter::once("/Applications".into()).chain(own).collect()
            } else {
                Vec::new()
            };
            #[cfg(target_os = "linux")]
            platform::linux::gnome::remove_earlier_extension();
            app.manage(runtime::legacy_names::CarryOver::at_start(
                adoption,
                data,
                &applications,
            ));
            Ok(())
        })
        .build()
}
