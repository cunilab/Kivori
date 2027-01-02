//! The background device thread — the native owner of device communication.
//!
//! An OS thread (not a webview worker, not a Tauri async task tied to a window) drives the connection:
//! discover → open → pump the [`Session`] → apply desired-state commands → back off + reconnect on I/O
//! loss. It survives window close-to-hide, webview reload, webview loss, and frontend navigation
//! because nothing in its lifetime is tied to the window; it stops only when `cancel` is set (explicit
//! Quit / process shutdown). Snapshot changes are published to the shared cell and emitted as
//! `connection://status`; every lifecycle transition is also recorded as typed session activity and
//! emitted as `activity-log://event`. Real serial behaviour is validated manually (no
//! hardware in host CI).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::action::gesture_value::{GestureValue, ValueUpdate};
use crate::activity::{
    ActivityEventKind, ActivityLog, ActivityMetadata, RuntimeActivityPlanner,
    RuntimeActivityRequest, SessionActivity,
};
use crate::catalog::Catalog;
use crate::companion::CompanionDirector;
use crate::config::ResolvedConfig;
use crate::desk::catalog::{Os, Services, ServicesCell};
use crate::desk::DeskRuntime;
use crate::device::discovery::{default_allowlist, is_candidate, CandidateRotator};
use crate::device::fsm::{ConnectionManager, ManagerEvent};
use crate::device::reconnect::{base_delay_ms, Backoff};
use crate::device::serial::{enumerate, is_permission_denied, SerialPortLink};
use crate::device::session::{Session, SessionConfig, SessionError};
use crate::device::transport::SerialLink;
use crate::firmware::{
    self, FirmwareStatus, FlashFailure, FlashWorkflow, RecoveryTarget, ResumeTarget,
};
use crate::firmware_bundle::{FirmwareBundle, FirmwareImage};
use crate::firmware_offer::{OfferDevice, OfferInputs, OfferTracker};
use crate::identity::{
    decide_recovery, decide_recovery_for_port, missing_required_capabilities, DeviceIdentity,
    RecoveryDecision,
};
use crate::input::{Freshness, InputIngress, LogicalInput, RejectReason};
use crate::ipc::dto::{
    availability_token, connection_status, desk_status_dto, ConnectionStatusDto, DeskStatusDto,
    DiagnosticsSnapshot, HostServicesSnapshot, SerialAccessDto,
};
use crate::ipc::events;
use crate::orchestrator::Orchestrator;
use crate::platform::host_events::{HostEvent, HostPresenceTracker, HostSignal, PresenceAction};
use crate::platform::{self, ActionAvailability, VolumeBackend};
use crate::presentation::{PresentationResolver, ProductSnapshot};
use crate::runtime::bobber::BobberRuntime;
use crate::runtime::lifecycle;
use crate::runtime::recovery_scan::{RecoveryScans, ScanResult};
use crate::runtime::state::{AppState, DeviceCommand};
use solmarin_model::desk::{ActionFeedback, ActionKind, FeedbackKind};
use solmarin_model::internals::DeviceInternals;
use solmarin_model::{Capabilities, CompanionState, ConnectionState, MascotPersonality};
use solmarin_protocol::ByeReason;
use solmarin_protocol::{ErrorCategory, InputEvent, PlayMascotAction, Presentation};

const TICK: Duration = Duration::from_millis(50);

/// The longest a newly opened serial port may remain in `Connecting` without a valid `HelloAck`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often an established session is checked for liveness.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct RememberProduct {
    generation: Option<u32>,
    retry_at: Option<Duration>,
    backoff: Backoff,
}

impl RememberProduct {
    fn save_if_due(&mut self, generation: u32, now: Duration, save: impl FnOnce() -> bool) {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.backoff = Backoff::new();
        } else if self.retry_at.is_none_or(|retry| now < retry) {
            return;
        }
        self.retry_at = (!save()).then(|| now + self.backoff.next_delay());
    }
}

/// Timer policy owned by the device task. It uses elapsed durations rather than `Instant` so the
/// transitions remain deterministic in host tests.
#[derive(Debug, Default)]
pub struct ConnectionDeadlines {
    handshake_deadline: Option<Duration>,
    next_heartbeat: Option<Duration>,
}

impl ConnectionDeadlines {
    /// Starts with no open link or scheduled work.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            handshake_deadline: None,
            next_heartbeat: None,
        }
    }

    /// Starts a new bounded handshake after the serial port opens.
    pub fn on_port_opened(&mut self, now: Duration) {
        self.handshake_deadline = Some(now + HANDSHAKE_TIMEOUT);
        self.next_heartbeat = None;
    }

    /// Replaces the handshake deadline with the first heartbeat deadline.
    pub fn on_handshake_complete(&mut self, now: Duration) {
        self.handshake_deadline = None;
        self.next_heartbeat = Some(now + HEARTBEAT_INTERVAL);
    }

    /// Schedules the next heartbeat after a successful send.
    pub fn on_heartbeat_sent(&mut self, now: Duration) {
        self.next_heartbeat = Some(now + HEARTBEAT_INTERVAL);
    }

    /// Clears timers tied to a serial link that was closed or lost.
    pub fn on_link_lost(&mut self) {
        self.handshake_deadline = None;
        self.next_heartbeat = None;
    }

    #[must_use]
    pub fn handshake_timed_out(&self, now: Duration) -> bool {
        self.handshake_deadline
            .is_some_and(|deadline| now >= deadline)
    }

    #[must_use]
    pub fn heartbeat_due(&self, now: Duration) -> bool {
        self.next_heartbeat.is_some_and(|deadline| now >= deadline)
    }

    #[must_use]
    fn awaiting_handshake(&self) -> bool {
        self.handshake_deadline.is_some()
    }
}

/// Spawns the background device thread and returns its join handle.
// Each argument is a distinct shared cell or channel owned by `setup`; bundling them would only move the list.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn spawn(
    app: AppHandle,
    status: Arc<Mutex<ConnectionStatusDto>>,
    desk_status: Arc<Mutex<DeskStatusDto>>,
    activity_log: Arc<ActivityLog>,
    firmware_status: Arc<Mutex<FirmwareStatus>>,
    diagnostics: Arc<Mutex<DiagnosticsSnapshot>>,
    services_cell: ServicesCell,
    commands: Receiver<DeviceCommand>,
    host_rx: Receiver<HostSignal>,
    cancel: Arc<AtomicBool>,
    config: Arc<ResolvedConfig>,
    knob_gesture: Arc<AtomicBool>,
    firmware_offer: Arc<Mutex<OfferTracker>>,
) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("solmarin-device".to_string())
        .spawn(move || {
            device_loop(
                app,
                status,
                desk_status,
                activity_log,
                firmware_status,
                diagnostics,
                services_cell,
                commands,
                host_rx,
                cancel,
                config,
                knob_gesture,
                firmware_offer,
            );
        })
        .expect("spawn solmarin-device thread")
}

#[allow(clippy::too_many_arguments)]
fn device_loop(
    app: AppHandle,
    status: Arc<Mutex<ConnectionStatusDto>>,
    desk_status: Arc<Mutex<DeskStatusDto>>,
    activity_log: Arc<ActivityLog>,
    firmware_status: Arc<Mutex<FirmwareStatus>>,
    diagnostics: Arc<Mutex<DiagnosticsSnapshot>>,
    services_cell: ServicesCell,
    commands: Receiver<DeviceCommand>,
    host_rx: Receiver<HostSignal>,
    cancel: Arc<AtomicBool>,
    config: Arc<ResolvedConfig>,
    knob_gesture: Arc<AtomicBool>,
    firmware_offer: Arc<Mutex<OfferTracker>>,
) {
    let mut manager = ConnectionManager::new();
    let mut orchestrator = Orchestrator::new();
    let mut session = Session::new(SessionConfig::default());
    let mut companion = CompanionDirector::new(
        config.asa.intensity.personality(),
        config.asa.reactions,
        0x4B49_564F,
        0,
    );
    // Windows, macOS and Linux have real backends; every other target gets the honest "not implemented
    // yet" services so this crate always compiles (`platform::os_services`).
    let main_app = app.clone();
    let services = platform::os_services(Some(Arc::new(move |run| {
        let _ = main_app.run_on_main_thread(run);
    })));
    let backend = Arc::clone(&services.volume);
    // The diagnostics page reads these without going through the desk runtime that owns them.
    let app_volume = Arc::clone(&services.app_volume);
    let mic = Arc::clone(&services.mic);
    let media = Arc::clone(&services.media);
    let synth = Arc::clone(&services.synth);
    let foreground = Arc::clone(&services.foreground);
    let mut diagnostics_publisher = DiagnosticsPublisher::default();
    let mut input_permission = InputPermissionProbe::default();
    let mut desk = DeskRuntime::new(services).with_config(&config);
    let mut last_desk: Option<DeskStatusDto> = None;
    let mut rotary = RotaryPipeline::new(&*backend);
    let mut link: Option<SerialPortLink> = None;
    let mut connected_port: Option<String> = None;
    let mut rotator = CandidateRotator::new();
    let mut retry_at: Option<Instant> = None;
    let mut reconnect_deadline: Option<Instant> = None;
    let mut deadlines = ConnectionDeadlines::default();
    let mut previous_pump = None::<Instant>;
    let mut presence = HostPresenceTracker::new();
    // The configured reactions setting, and whether a locked screen is holding them off.
    let mut self_play_wanted = config.asa.reactions;
    let mut self_play_paused = false;
    // The brightness step to show, and the last asa settings the device was sent (per session).
    let mut brightness = config.display.brightness;
    let mut asa_sent: Option<(u32, u32, MascotPersonality, bool, u8)> = None;
    let mut flash = FlashWorkflow::new(!firmware::bundled_images().images().is_empty(), 0);
    let mut writer = firmware::FlashWriter::default();
    let mut recovery_scans = RecoveryScans::default();
    // Setup initialized the shared status; publishing Idle here could erase a queued reservation.
    drain_firmware_activity(&app, &activity_log, &mut flash);
    let started = Instant::now();
    let mut usage_display = BobberRuntime::new(
        crate::desk::Platform {
            volume: Arc::clone(&backend),
            app_volume: Arc::clone(&app_volume),
            mic: Arc::clone(&mic),
            synth: Arc::clone(&synth),
            media: Arc::clone(&media),
            foreground: Arc::clone(&foreground),
            launch: platform::launch::launch,
        },
        config.usage_display,
    );

    let mut last = connection_status(
        &manager,
        &orchestrator,
        session.reported(),
        session.effective_caps(),
        session.last_mascot_action_applied(),
        session.connection_generation(),
        presence.presence(),
    )
    .with_identity(session.identity())
    .with_build(session.build_info());
    *status.lock().expect("status lock") = last.clone();
    events::emit_status(&app, &last);
    lifecycle::refresh_tray(&app, &last);
    let mut previous_state = manager.state();
    let mut remember = RememberProduct::default();
    let mut ai_demand = None;
    let mut active_session = None;
    let mut activity_planner = RuntimeActivityPlanner::new();
    record(&app, &activity_log, &manager, started);

    while !cancel.load(Ordering::SeqCst) {
        if flash.poll_interrupted_write(&mut writer) {
            drain_firmware_activity(&app, &activity_log, &mut flash);
            publish_firmware_status(&firmware_status, &flash);
        }
        let now = Instant::now();
        if let Some(id) = flash.restore_question() {
            if flash.timeout_restore_choice(now) {
                drain_firmware_activity(&app, &activity_log, &mut flash);
                publish_recovery_question_end(&firmware_status, &flash, id);
            }
        }
        let mut scanned_command =
            match recovery_scans.poll(now, flash.restore_question(), RecoveryTarget::scan) {
                Some(ScanResult::Watch(id, target)) => {
                    if flash.expire_restore_choice(target.ok().as_ref()) {
                        drain_firmware_activity(&app, &activity_log, &mut flash);
                        publish_recovery_question_end(&firmware_status, &flash, id);
                    }
                    None
                }
                Some(ScanResult::Request(command, target)) => Some((command, Some(target))),
                None => None,
            };
        // 1. Apply queued UI commands.
        while let Some((command, scanned)) = scanned_command
            .take()
            .or_else(|| commands.try_recv().ok().map(|command| (command, None)))
        {
            record_observations(
                &app,
                &activity_log,
                plan_device_request(&activity_planner, &command, None),
            );
            match command {
                DeviceCommand::SetDesired(_) | DeviceCommand::MirrorDesired(_)
                    if flash.is_busy() =>
                {
                    // The public command rejects new changes while busy; discard anything queued just
                    // before the device thread reserved the serial session.
                }
                DeviceCommand::SetDesired(state) | DeviceCommand::MirrorDesired(state) => {
                    let mirror = matches!(command, DeviceCommand::MirrorDesired(_));
                    let write_failed = match link.as_mut() {
                        Some(open_link) => {
                            if mirror {
                                session
                                    .mirror_desired(open_link, &manager, &mut orchestrator, state)
                                    .is_err()
                            } else {
                                session
                                    .set_desired(open_link, &manager, &mut orchestrator, state)
                                    .is_err()
                            }
                        }
                        None => {
                            if !mirror {
                                orchestrator.set_desired(state);
                            }
                            false
                        }
                    };
                    if write_failed {
                        recover_link(
                            &mut activity_planner,
                            &mut manager,
                            ManagerEvent::IoError,
                            LinkRecovery::new(
                                &mut link,
                                &mut connected_port,
                                &mut retry_at,
                                &mut deadlines,
                                &flash,
                            )
                            .with_rotator(&mut rotator, started.elapsed()),
                            |observation| {
                                record_observations(&app, &activity_log, [observation]);
                            },
                        );
                    }
                }
                DeviceCommand::PinProfile(profile) => desk.pin_profile(profile.as_ref()),
                DeviceCommand::ApplyConfig(config) => {
                    usage_display.set_settings(config.usage_display);
                    let now = elapsed_ms(started.elapsed());
                    let (personality, self_play) =
                        (config.asa.intensity.personality(), config.asa.reactions);
                    self_play_wanted = self_play;
                    brightness = config.display.brightness;
                    let running = self_play && !self_play_paused;
                    // Restarting the cadence on an unrelated save would delay the next reaction.
                    if (personality, running) != (companion.personality(), companion.self_play()) {
                        companion.set_personality(personality, now);
                        companion.set_self_play(running, now);
                        record_observations(
                            &app,
                            &activity_log,
                            activity_planner.requests(
                                RuntimeActivityRequest::CompanionConfiguration {
                                    personality,
                                    self_play,
                                },
                            ),
                        );
                    }
                    desk.apply_config(&config, &mut |observation| {
                        record_observations(&app, &activity_log, [observation]);
                    });
                }
                DeviceCommand::PlayMascotAction(_) if flash.is_busy() => {}
                DeviceCommand::PlayMascotAction(action) => {
                    let cue = companion.manual(action);
                    record_observations(
                        &app,
                        &activity_log,
                        plan_device_request(
                            &activity_planner,
                            &DeviceCommand::PlayMascotAction(action),
                            Some(&cue),
                        ),
                    );
                    let write_failed = match link.as_mut() {
                        Some(open_link) => session
                            .play_mascot_action(
                                open_link,
                                &manager,
                                cue.action,
                                cue.personality,
                                cue.seed,
                            )
                            .is_err(),
                        None => false,
                    };
                    if write_failed {
                        recover_link(
                            &mut activity_planner,
                            &mut manager,
                            ManagerEvent::IoError,
                            LinkRecovery::new(
                                &mut link,
                                &mut connected_port,
                                &mut retry_at,
                                &mut deadlines,
                                &flash,
                            )
                            .with_rotator(&mut rotator, started.elapsed()),
                            |observation| {
                                record_observations(&app, &activity_log, [observation]);
                            },
                        );
                    }
                }
                DeviceCommand::Refresh => {}
                DeviceCommand::Rediscover => {
                    retry_at = None;
                    rotator = CandidateRotator::new();
                }
                DeviceCommand::RequestInternals => {
                    // A write failure here resurfaces through the next pump, so it is not handled
                    // twice. Nothing is sent while the serial port is reserved for flashing.
                    if let Some(link) = link.as_mut().filter(|_| !flash.is_busy()) {
                        let _ = session.request_internals(link);
                    }
                }
                DeviceCommand::SetDisplayMode(mode)
                    if admits_display_mode(
                        manager.state(),
                        session.effective_caps(),
                        flash.is_busy(),
                    ) =>
                {
                    desk.set_mode(mode, &mut |observation| {
                        record_observations(&app, &activity_log, [observation]);
                    });
                }
                DeviceCommand::SetDisplayMode(_) => {}
                DeviceCommand::TestAction(action, reply) => {
                    desk.test(
                        action,
                        started.elapsed(),
                        &mut |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                        reply,
                    );
                }
                DeviceCommand::DismissRestoreChoice(id) => {
                    if flash.dismiss_restore_choice(id) {
                        publish_recovery_question_end(&firmware_status, &flash, id);
                    }
                }
                flash_command @ (DeviceCommand::FlashFirmware
                | DeviceCommand::RestoreFirmware
                | DeviceCommand::RestoreFirmwareFor { .. }) => {
                    // A queued retry must not replace the active flash/reconnect target.
                    if flash.is_busy() {
                        publish_firmware_status(&firmware_status, &flash);
                        continue;
                    }
                    // A device that cannot be verified (wrong-major firmware, a unit in ROM download
                    // mode) is recovered by identity-free port rules instead of a verified handshake.
                    let recovery = scanned.is_some()
                        || !matches!(flash_command, DeviceCommand::FlashFirmware)
                        || manager.state() == ConnectionState::Incompatible;
                    if recovery && scanned.is_none() {
                        recovery_scans.request(flash_command, Instant::now());
                        continue;
                    }
                    flash.select_image(None);
                    let bundled = if recovery {
                        let current = scanned.expect("recovery request was scanned");
                        if matches!(current, Err(FlashFailure::Timeout)) {
                            flash.fail_preparation_with(FlashFailure::Timeout);
                            drain_firmware_activity(&app, &activity_log, &mut flash);
                            publish_firmware_status(&firmware_status, &flash);
                            continue;
                        }
                        let (target, chosen, chosen_board) = match &flash_command {
                            DeviceCommand::RestoreFirmwareFor {
                                product,
                                board,
                                question_id,
                            } => {
                                let Some(target) = flash.confirm_restore_choice(
                                    *question_id,
                                    product,
                                    board,
                                    current.as_ref().ok(),
                                ) else {
                                    if flash.restore_question().is_none()
                                        && flash.status().failure
                                            != Some(FlashFailure::RecoveryChanged)
                                    {
                                        flash.fail_preparation_with(FlashFailure::RecoveryChanged);
                                    }
                                    drain_firmware_activity(&app, &activity_log, &mut flash);
                                    publish_firmware_status(&firmware_status, &flash);
                                    continue;
                                };
                                (target, Some(product.as_str()), Some(board.as_str()))
                            }
                            _ => match current {
                                Ok(target) => (target, None, None),
                                Err(failure) => {
                                    flash.fail_preparation_with(failure);
                                    drain_firmware_activity(&app, &activity_log, &mut flash);
                                    publish_firmware_status(&firmware_status, &flash);
                                    continue;
                                }
                            },
                        };
                        let decision = match &target {
                            RecoveryTarget::Drive { .. } => decide_recovery(
                                Catalog::embedded(),
                                None,
                                chosen,
                                chosen_board,
                                None,
                            ),
                            RecoveryTarget::Port { port, .. } => decide_recovery_for_port(
                                Catalog::embedded(),
                                &[port],
                                chosen,
                                chosen_board,
                                connected_port.as_deref(),
                                session.identity().as_ref(),
                                manager.state(),
                            ),
                        };
                        let (product, board) = match decision {
                            RecoveryDecision::Proceed { product, board } => (product, board),
                            RecoveryDecision::Choose(options) => {
                                flash.ask_restore_choice(options, target);
                                drain_firmware_activity(&app, &activity_log, &mut flash);
                                publish_firmware_status(&firmware_status, &flash);
                                continue;
                            }
                            RecoveryDecision::Refuse(reason) => {
                                flash.refuse_recovery(reason);
                                drain_firmware_activity(&app, &activity_log, &mut flash);
                                publish_firmware_status(&firmware_status, &flash);
                                continue;
                            }
                        };
                        firmware::image_for(product, board).map(|image| (image, Some(target)))
                    } else {
                        match select_ordinary_flash_image(
                            manager.state(),
                            session.identity(),
                            firmware::bundled_images(),
                        ) {
                            Ok(image) => Some((image, None)),
                            Err(reason) => {
                                flash.fail_preparation_with(reason);
                                drain_firmware_activity(&app, &activity_log, &mut flash);
                                publish_firmware_status(&firmware_status, &flash);
                                continue;
                            }
                        }
                    };
                    let Some((bundled, recovery_target)) = bundled else {
                        flash.select_image(None);
                        flash.fail_preparation_with(firmware::FlashFailure::ImageUnavailable);
                        drain_firmware_activity(&app, &activity_log, &mut flash);
                        publish_firmware_status(&firmware_status, &flash);
                        continue;
                    };
                    flash.select_image(Some(bundled));
                    let requested = if let Some(target) = &recovery_target {
                        flash.request_recovery_target(target)
                    } else {
                        flash.request(
                            manager.state().can_drive_device(),
                            connected_port.as_deref(),
                            manager
                                .device()
                                .map(|device| device.device_id_hash_short.as_str()),
                        )
                    };
                    let Ok(port) = requested else {
                        if !flash.is_busy() {
                            flash.fail_preparation_with(FlashFailure::Unknown);
                        }
                        drain_firmware_activity(&app, &activity_log, &mut flash);
                        publish_firmware_status(&firmware_status, &flash);
                        continue;
                    };
                    drain_firmware_activity(&app, &activity_log, &mut flash);
                    publish_firmware_status(&firmware_status, &flash);

                    // Put the device on its Updating screen before the port goes away. Older firmware
                    // has no such screen, so it simply sees the link drop.
                    if let Some(open_link) = link.as_mut() {
                        if session.supports_host_takeovers() {
                            let _ = session.close(open_link, ByeReason::FirmwareUpdate);
                        }
                    }
                    // This drop closes the serial handle before the flasher opens the same port.
                    link = None;
                    connected_port = None;
                    deadlines.on_link_lost();
                    manager.apply(ManagerEvent::PortRemoved);

                    let resume = run_accepted_firmware_flash(
                        &mut flash,
                        |flashing_status| {
                            *firmware_status.lock().expect("firmware status lock") =
                                flashing_status.clone();
                            firmware::flash_image(
                                bundled,
                                &port,
                                recovery_target,
                                &cancel,
                                &mut writer,
                            )
                        },
                        |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                    );
                    publish_firmware_status(&firmware_status, &flash);
                    retry_at = None;
                    match resume {
                        ResumeTarget::Discovery => reconnect_deadline = None,
                        ResumeTarget::SamePort(_) => {
                            reconnect_deadline = Some(Instant::now() + firmware::RECONNECT_TIMEOUT);
                        }
                    }
                }
            }
            drain_firmware_activity(&app, &activity_log, &mut flash);
        }

        // 1b. Apply host presence (sleep/wake, lock, console). The ack goes out after the goodbye
        // is written, which is what the OS callback is waiting on before it lets the machine sleep.
        while let Ok(signal) = host_rx.try_recv() {
            if signal.confirmed {
                usage_display.presence(signal.event);
            }
            let actions = presence.on_event(signal.event);
            if let Some(kind) = host_activity(signal.event).filter(|_| !actions.is_empty()) {
                record_with_metadata(&app, &activity_log, kind, None);
            }
            for action in actions {
                if let PresenceAction::PauseSelfPlay(paused) = action {
                    self_play_paused = paused;
                    companion
                        .set_self_play(self_play_wanted && !paused, elapsed_ms(started.elapsed()));
                    continue;
                }
                let write_failed = apply_presence_action(
                    action,
                    &mut PresenceTargets {
                        session: &mut session,
                        manager: &mut manager,
                        orchestrator: &mut orchestrator,
                        link: &mut link,
                        connected_port: &mut connected_port,
                        retry_at: &mut retry_at,
                        rotator: &mut rotator,
                        deadlines: &mut deadlines,
                    },
                );
                if write_failed {
                    recover_link(
                        &mut activity_planner,
                        &mut manager,
                        ManagerEvent::IoError,
                        LinkRecovery::new(
                            &mut link,
                            &mut connected_port,
                            &mut retry_at,
                            &mut deadlines,
                            &flash,
                        )
                        .with_rotator(&mut rotator, started.elapsed()),
                        |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                    );
                }
            }
            acknowledge(signal.ack.as_ref());
        }

        // 2. Drive the link: discover + handshake when down (honoring backoff), pump when up.
        // The deadline applies even if the selected port opened but never sends a valid HelloAck.
        if reconnect_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            link = None;
            connected_port = None;
            deadlines.on_link_lost();
            manager.apply(ManagerEvent::PortRemoved);
            flash.reconnect_timed_out();
            drain_firmware_activity(&app, &activity_log, &mut flash);
            publish_firmware_status(&firmware_status, &flash);
            reconnect_deadline = None;
            retry_at = None;
        }
        match link.as_mut() {
            None => {
                previous_pump = None;
                usage_display.disconnect();
                // Asleep, or another user has the console: the port is not ours to open.
                let ready = presence.may_use_port()
                    && retry_at.is_none_or(|deadline| Instant::now() >= deadline);
                if ready {
                    retry_at = None;
                    if manager.state() == solmarin_model::ConnectionState::Error {
                        manager.apply(ManagerEvent::BackoffElapsed);
                    }
                    let ports = enumerate();
                    let candidate = match flash.status().phase {
                        // A drive-only recovery has no port to reopen; discovery finds the board.
                        crate::firmware::FirmwarePhase::Reconnecting => {
                            flash.reconnect_port().map(str::to_string).or_else(|| {
                                rotator.next(&ports, default_allowlist(), started.elapsed())
                            })
                        }
                        _ => rotator.next(&ports, default_allowlist(), started.elapsed()),
                    };
                    // A device that was unplugged takes its "needs permission" card with it.
                    if candidate.is_none()
                        && !ports
                            .iter()
                            .any(|port| is_candidate(port, default_allowlist()))
                        && crate::serial_access::set_denied(false)
                    {
                        events::emit_serial_access(&app, &SerialAccessDto::current());
                    }
                    if candidate.is_none()
                        && manager.state() == ConnectionState::Incompatible
                        && !rotator.any_skipped()
                    {
                        // The incompatible board was unplugged and nothing else is left to try.
                        manager.apply(ManagerEvent::PortRemoved);
                    }
                    if let Some(name) = candidate {
                        let attempt = activity_planner.attempt();
                        record_with_metadata(&app, &activity_log, attempt.kind, attempt.metadata);
                        let opened = match SerialPortLink::open(&name) {
                            Ok(mut opened) => {
                                if crate::serial_access::set_denied(false) {
                                    events::emit_serial_access(&app, &SerialAccessDto::current());
                                }
                                session
                                    .open(&mut opened, &mut manager)
                                    .is_ok()
                                    .then_some(opened)
                            }
                            Err(error) => {
                                // Refused for permission is a state the user can fix, not a
                                // generic failure: say so instead of retrying in silence.
                                let denied = is_permission_denied(&error);
                                if crate::serial_access::set_denied(denied) {
                                    events::emit_serial_access(&app, &SerialAccessDto::current());
                                }
                                None
                            }
                        };
                        if let Some(opened) = opened {
                            link = Some(opened);
                            connected_port = Some(name);
                            deadlines.on_port_opened(started.elapsed());
                        } else {
                            // Recovery attributes the failure to `connected_port` and clears it.
                            connected_port = Some(name);
                            recover_discovery_open_failure(
                                &mut activity_planner,
                                &mut manager,
                                LinkRecovery::new(
                                    &mut link,
                                    &mut connected_port,
                                    &mut retry_at,
                                    &mut deadlines,
                                    &flash,
                                )
                                .with_rotator(&mut rotator, started.elapsed()),
                                |observation| {
                                    record_observations(&app, &activity_log, [observation]);
                                },
                            );
                        }
                    }
                }
            }
            Some(open_link) => {
                session.set_host_ms(elapsed_ms(started.elapsed()));
                let pump_started = Instant::now();
                session.set_host_instant(pump_started);
                let trace_link = tracing::enabled!(target: "solmarin_link", tracing::Level::TRACE);
                let between_pumps = trace_link
                    .then(|| previous_pump.replace(pump_started))
                    .flatten()
                    .map(|previous| pump_started.duration_since(previous));
                let pumped = session.pump(open_link, &mut manager, &mut orchestrator);
                let pump_elapsed = trace_link.then(|| pump_started.elapsed());
                let pump_error = pumped
                    .and_then(|()| {
                        if manager.state().can_drive_device() && !flash.is_busy() {
                            let ai_active =
                                sync_ai_demand(&app, &manager, &session, &mut ai_demand);
                            if let Some(report) = session.take_usage_screen() {
                                usage_display.observe_screen(&report);
                                if let Some(state) = app.try_state::<AppState>() {
                                    let seen = Instant::now();
                                    state.usage_screen.update(
                                        session.connection_generation(),
                                        seen,
                                        report,
                                        session
                                            .device_clock()
                                            .at(elapsed_ms(seen.duration_since(started))),
                                    );
                                }
                            }
                            if ai_active {
                                let extended_usage_lease = manager.device().is_some_and(|device| {
                                    let version = device.firmware_version;
                                    (version.major, version.minor, version.patch) >= (0, 1, 6)
                                });
                                usage_display.drive(
                                    &app,
                                    open_link,
                                    &mut session,
                                    extended_usage_lease,
                                )
                            } else {
                                Ok(())
                            }
                        } else {
                            usage_display.disconnect();
                            Ok(())
                        }
                    })
                    .err();
                if pump_error.is_some() {
                    usage_display.disconnect();
                }
                let now = started.elapsed();
                if let Some(pump_elapsed) = pump_elapsed {
                    let turn_elapsed = pump_started.elapsed();
                    if between_pumps.is_some_and(|gap| gap >= TICK * 2) || turn_elapsed >= TICK * 2
                    {
                        tracing::trace!(target: "solmarin_link", generation = session.connection_generation(),
                            host_ms = elapsed_ms(now), between_pumps_ms = ?between_pumps.map(|gap| gap.as_millis()),
                            pump_ms = pump_elapsed.as_millis(),
                            drive_ms = turn_elapsed.saturating_sub(pump_elapsed).as_millis(),
                            "slow device turn");
                    }
                }
                let event = if let Some(error) = pump_error {
                    Some(if matches!(error, SessionError::PeerClosed) {
                        ManagerEvent::PortRemoved
                    } else {
                        ManagerEvent::IoError
                    })
                } else if manager.state() == solmarin_model::ConnectionState::Connecting
                    && deadlines.handshake_timed_out(now)
                {
                    Some(ManagerEvent::HandshakeTimeout)
                } else if manager.state().can_drive_device() {
                    if deadlines.awaiting_handshake() {
                        deadlines.on_handshake_complete(now);
                        if let Some(port) = connected_port.as_deref() {
                            rotator.record_success(port);
                        }
                    }
                    if deadlines.heartbeat_due(now) {
                        if session.send_ping(open_link, elapsed_ms(now)).is_err() {
                            Some(ManagerEvent::IoError)
                        } else {
                            deadlines.on_heartbeat_sent(now);
                            session
                                .heartbeat_timed_out()
                                .then_some(ManagerEvent::HeartbeatTimeout)
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                if event.is_none() && manager.state().can_drive_device() && !flash.is_busy() {
                    usage_display.drive_peak(&mut session, open_link);
                }

                if event.is_none()
                    && manager.state() == ConnectionState::Incompatible
                    && flash.status().phase != crate::firmware::FirmwarePhase::Reconnecting
                {
                    // The UI keeps showing Incompatible; drop this link and skip the port until it
                    // is unplugged so other candidates (a real Solmarin) get their turn.
                    if let Some(port) = connected_port.take() {
                        rotator.mark_skipped(&port);
                    }
                    link = None;
                    deadlines.on_link_lost();
                } else if let Some(event) = event {
                    if trace_link {
                        let diagnostics = session.diagnostics();
                        tracing::trace!(target: "solmarin_link", generation = session.connection_generation(),
                            host_ms = elapsed_ms(now), ?event, unread_bytes = ?open_link.queued_input_bytes().ok(),
                            malformed_frames = diagnostics.malformed_frames, sequence_gaps = diagnostics.sequence_gaps,
                            "recovering serial link");
                    }
                    recover_link(
                        &mut activity_planner,
                        &mut manager,
                        event,
                        LinkRecovery::new(
                            &mut link,
                            &mut connected_port,
                            &mut retry_at,
                            &mut deadlines,
                            &flash,
                        )
                        .with_rotator(&mut rotator, started.elapsed()),
                        |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                    );
                }
            }
        }

        synchronize_session(
            &mut active_session,
            &session,
            &manager,
            &mut rotary,
            &mut desk,
        );

        // Slice 002: rotary input -> volume -> transient `Presentation` overlay. Paused while a
        // firmware flash owns the serial session: queued input is discarded unexecuted.
        let mut presentations = Vec::new();
        let inputs = session.take_input_events();
        let picks = session.take_profile_picks();
        if !flash.is_busy() {
            // The device's own profile picker: its pick pins a profile (or Auto), and the desk
            // answers with what is now in force. Dropped while a flash owns the session.
            for pick in picks {
                desk.on_profile_pick(pick);
            }
            let now = started.elapsed();
            let freshness = Freshness {
                clock: session.device_clock(),
                host_now_ms: elapsed_ms(now),
            };
            rotary.accept_inputs_fresh(
                &inputs,
                freshness,
                &*backend,
                &mut presentations,
                |input, remaining| {
                    events::emit_knob_turn(&app, &input);
                    desk.on_input_within(&input, now, remaining, &mut |observation| {
                        record_observations(&app, &activity_log, [observation]);
                    })
                },
                |observation| {
                    record_observations(&app, &activity_log, [observation]);
                },
            );
            if rotary.take_volume_failure() {
                desk.report(ActionFeedback {
                    action: ActionKind::Volume,
                    kind: FeedbackKind::Error,
                });
            }
        }
        while let Some(change) = backend.try_recv_change() {
            desk.on_audio_change(&change);
            rotary.on_backend_change(change, &mut presentations, |observation| {
                record_observations(&app, &activity_log, [observation]);
            });
        }
        rotary.observe_backend_availability(&*backend, |observation| {
            record_observations(&app, &activity_log, [observation]);
        });
        if !flash.is_busy()
            && session
                .effective_caps()
                .contains(Capabilities::PRESENTATION_V1)
        {
            if let Some(open_link) = link.as_mut() {
                let write_failed = presentations.into_iter().any(|presentation| {
                    session.send_presentation(open_link, presentation).is_err()
                });
                if write_failed {
                    recover_link(
                        &mut activity_planner,
                        &mut manager,
                        ManagerEvent::IoError,
                        LinkRecovery::new(
                            &mut link,
                            &mut connected_port,
                            &mut retry_at,
                            &mut deadlines,
                            &flash,
                        )
                        .with_rotator(&mut rotator, started.elapsed()),
                        |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                    );
                }
            }
        }

        // M1 desk: status and action feedback, each sent only if the session negotiated it.
        let connected = link.is_some() && manager.state().can_drive_device() && !flash.is_busy();
        let caps = session.effective_caps();
        let desk_system = connected && caps.contains(Capabilities::DESK_STATUS_V1);
        let desk_media = connected && (desk_system || caps.contains(Capabilities::MEDIA_INFO_V1));
        desk.set_system_sampling(desk_system);
        media.set_observing(
            desk_media
                || (connected
                    && session.supports_bobber_displays()
                    && usage_display.media_needed()),
        );
        let mascot_presence = connected && caps.contains(Capabilities::MASCOT_INTERACTION);
        let display_presence =
            connected && session.supports_bobber_displays() && usage_display.welcome_needed();
        platform::bobber::set_lock_observing(mascot_presence || display_presence);
        let desk_out = desk.tick(started.elapsed(), &mut |observation| {
            record_observations(&app, &activity_log, [observation]);
        });
        if !flash.is_busy() && manager.state().can_drive_device() {
            if let Some(open_link) = link.as_mut() {
                let mut write_failed = desk_out.status.is_some_and(|desk_status| {
                    session.send_status(open_link, desk_status).is_err()
                });
                for feedback in desk_out.feedback {
                    write_failed |= session.send_feedback(open_link, feedback).is_err();
                }
                if let Some(info) = desk_out.media_info {
                    write_failed |= session.send_media_info(open_link, info).is_err();
                }
                if let Some(labels) = desk_out.controls {
                    write_failed |= session.send_control_labels(open_link, labels).is_err();
                }
                if let Some(mic) = desk_out.mic {
                    write_failed |= session.send_mic_state(open_link, mic).is_err();
                }
                if let Some(choices) = desk_out.picker {
                    write_failed |= session.send_profile_choices(open_link, choices).is_err();
                }
                if let Some(holds) = desk_out.holds {
                    write_failed |= session.send_hold_actions(open_link, holds).is_err();
                }
                if let Some(picker) = desk_out.held_turn_picker {
                    write_failed |= session.send_held_turn_mode(open_link, picker).is_err();
                }
                if write_failed {
                    recover_link(
                        &mut activity_planner,
                        &mut manager,
                        ManagerEvent::IoError,
                        LinkRecovery::new(
                            &mut link,
                            &mut connected_port,
                            &mut retry_at,
                            &mut deadlines,
                            &flash,
                        )
                        .with_rotator(&mut rotator, started.elapsed()),
                        |observation| {
                            record_observations(&app, &activity_log, [observation]);
                        },
                    );
                }
            }
        }
        let desk_snapshot = desk_status_dto(&desk);
        if last_desk.as_ref() != Some(&desk_snapshot) {
            *desk_status.lock().expect("desk status lock") = desk_snapshot.clone();
            events::emit_desk_status(&app, &desk_snapshot);
            last_desk = Some(desk_snapshot);
        }

        drain_session_activity(&app, &activity_log, &mut session);

        if flash.status().phase == crate::firmware::FirmwarePhase::Reconnecting
            && manager.state().can_drive_device()
        {
            if let (Some(port), Some(device)) = (connected_port.as_deref(), manager.device()) {
                if flash.handshake(port, &device.device_id_hash_short, true) {
                    drain_firmware_activity(&app, &activity_log, &mut flash);
                    publish_firmware_status(&firmware_status, &flash);
                    reconnect_deadline = None;
                }
            }
        }

        // A device that runs idle life itself gets the settings (once per session, and again on any
        // change) and no self-play from here: it keeps moving even when this loop stalls.
        if !flash.is_busy() && manager.state().can_drive_device() && session.supports_idle_life() {
            if let (Some(nonce), Some(open_link)) = (session.current_session(), link.as_mut()) {
                let key = (
                    session.connection_generation(),
                    nonce,
                    companion.personality(),
                    companion.self_play(),
                    brightness,
                );
                if asa_sent != Some(key) {
                    asa_sent = Some(key);
                    let write_failed = session
                        .send_asa_settings(open_link, key.2, key.3, key.4)
                        .is_err();
                    if write_failed {
                        recover_link(
                            &mut activity_planner,
                            &mut manager,
                            ManagerEvent::IoError,
                            LinkRecovery::new(
                                &mut link,
                                &mut connected_port,
                                &mut retry_at,
                                &mut deadlines,
                                &flash,
                            )
                            .with_rotator(&mut rotator, started.elapsed()),
                            |observation| {
                                record_observations(&app, &activity_log, [observation]);
                            },
                        );
                    }
                }
            }
        }

        // The desktop owns ambient behavior only for a device without idle life. Suppressed or
        // disconnected states consume due opportunities, preventing stale antics from firing
        // immediately after focus work or reconnect.
        let companion_state =
            if manager.state().can_drive_device() && session.supports_mascot_interaction() {
                session
                    .reported()
                    .unwrap_or_else(|| orchestrator.desired().to_companion())
            } else {
                CompanionState::Offline
            };
        let cue = if session.supports_idle_life() {
            None
        } else {
            companion.poll(elapsed_ms(started.elapsed()), companion_state)
        };
        if let Some(cue) = cue {
            record_observations(
                &app,
                &activity_log,
                activity_planner.requests(RuntimeActivityRequest::SocialAction {
                    action: cue.action,
                    personality: cue.personality,
                    seed: cue.seed,
                    autonomous: true,
                }),
            );
            let write_failed = match link.as_mut() {
                Some(open_link) => session
                    .play_mascot_action(open_link, &manager, cue.action, cue.personality, cue.seed)
                    .is_err(),
                None => false,
            };
            if write_failed {
                recover_link(
                    &mut activity_planner,
                    &mut manager,
                    ManagerEvent::IoError,
                    LinkRecovery::new(
                        &mut link,
                        &mut connected_port,
                        &mut retry_at,
                        &mut deadlines,
                        &flash,
                    )
                    .with_rotator(&mut rotator, started.elapsed()),
                    |observation| {
                        record_observations(&app, &activity_log, [observation]);
                    },
                );
            }
        }

        // A later write failure must also cancel queued actions before the loop waits.
        synchronize_session(
            &mut active_session,
            &session,
            &manager,
            &mut rotary,
            &mut desk,
        );
        // The app updater never installs during a knob gesture (ADR-0015).
        knob_gesture.store(rotary.gesture_open(), Ordering::Relaxed);

        // Refresh only metadata; IPC may already have reserved Preparing in the shared cell.
        let selected = session
            .identity()
            .filter(|_| manager.state().can_drive_device())
            .and_then(|device| firmware::image_for(device.product, device.board));
        let offer_device = offer_device(&manager, &session);
        let device_version = match &offer_device {
            OfferDevice::Connected { firmware, .. } => Some(firmware.as_str()),
            _ => None,
        };
        flash.refresh_image(
            selected,
            device_version,
            &mut firmware_status.lock().expect("firmware status lock"),
        );

        // 3. Publish + emit the snapshot on change.
        let snapshot = connection_status(
            &manager,
            &orchestrator,
            session.reported(),
            session.effective_caps(),
            session.last_mascot_action_applied(),
            session.connection_generation(),
            presence.presence(),
        )
        .with_identity(session.identity())
        .with_build(session.build_info());
        let product = session.identity().and_then(|identity| identity.resolve());
        sync_ai_demand(&app, &manager, &session, &mut ai_demand);
        if manager.state() == ConnectionState::Connected {
            if let Some(((product, _), state)) =
                product.zip(app.try_state::<super::state::AppState>())
            {
                remember.save_if_due(snapshot.connection_generation, started.elapsed(), || {
                    let saved = state
                        .config
                        .lock()
                        .expect("config lock")
                        .remember_product(product);
                    if saved.is_err() {
                        tracing::warn!("the last known product could not be saved");
                    }
                    saved.is_ok()
                });
            }
        }
        if snapshot != last {
            *status.lock().expect("status lock") = snapshot.clone();
            events::emit_status(&app, &snapshot);
            lifecycle::refresh_tray(&app, &snapshot);
            last = snapshot;
        }

        // 3b. The firmware update offer (ADR-0015, step 6), decided after the snapshot so the
        // dialog and the tray read the same status. Nothing here flashes; "Update now" queues the
        // ordinary `FlashFirmware`.
        let app_update_due = crate::updater::app_update_due(&app);
        let (evaluation, offer) = {
            let mut tracker = firmware_offer.lock().expect("firmware offer lock");
            let evaluation = tracker.evaluate(
                started.elapsed(),
                &OfferInputs {
                    device: &offer_device,
                    generation: session.connection_generation(),
                    image: selected.map(|image| image.identity()),
                    restorable: !firmware::bundled_images().images().is_empty(),
                    host_major: solmarin_protocol::PROTOCOL_MAJOR,
                    app_update_due,
                    flashing: flash.is_busy(),
                    gesture: rotary.gesture_open(),
                },
            );
            let product = last
                .device
                .as_ref()
                .and_then(|device| device.identity.as_ref())
                .map(|identity| identity.product.clone());
            (
                evaluation,
                crate::ipc::dto::firmware_offer_dto(tracker.current(), product),
            )
        };
        if evaluation.shown {
            record_with_metadata(
                &app,
                &activity_log,
                ActivityEventKind::FirmwareOfferShown,
                None,
            );
        }
        if evaluation.changed {
            events::emit_firmware_offer(&app, &offer);
            lifecycle::refresh_tray(&app, &last);
        }

        let system_volume = backend.availability();
        let app_volume_availability = app_volume.availability();
        // The action catalog reads this instead of guessing from the OS. Input synthesis reports
        // no availability of its own for media keys, so they keep the OS expectation; it may
        // restrict keyboard shortcuts (Linux on Wayland).
        let expected = Services::expected(Os::current());
        Services::publish(
            &services_cell,
            Services {
                volume: system_volume.clone(),
                input: expected.input,
                keyboard: synth.keyboard_availability().unwrap_or(expected.keyboard),
                app_volume: app_volume_availability.clone(),
                mic: mic.availability(),
            },
        );
        diagnostics_publisher.publish(
            &diagnostics,
            &manager,
            &session,
            HostServicesSnapshot {
                system_volume: availability_token(&system_volume),
                app_volume: availability_token(&app_volume_availability),
                media: if media.status().is_some() {
                    "observable"
                } else {
                    "notObservable"
                },
                focus: if matches!(foreground.foreground(), platform::Foreground::Unknown) {
                    "unknown"
                } else {
                    "detecting"
                },
                input_permission: if desk
                    .last_action()
                    .is_some_and(|last| last.permission_required)
                {
                    "required"
                } else {
                    input_permission.get(desk.needs_key_events())
                },
            },
        );

        // 4. Record typed activity for every lifecycle transition (connect, incompatible,
        //    disconnect, recoverable error, reconnect attempt) — T105.
        let current_state = manager.state();
        if observe_connection_transition(
            &mut activity_planner,
            &mut previous_state,
            current_state,
            |observation| record_observations(&app, &activity_log, [observation]),
        ) {
            record(&app, &activity_log, &manager, started);
        }

        // With a link open, wake as soon as device bytes arrive (TICK is only the upper bound);
        // otherwise pace discovery and backoff with a plain sleep.
        if link
            .as_mut()
            .is_none_or(|open_link| open_link.wait(TICK).is_err())
        {
            std::thread::sleep(TICK);
        }
    }

    // Quit: tell the device this is on purpose, so it shows Offline at once instead of waiting
    // out its host-silence timeout. Best effort; `AppState::shutdown` is joining this thread.
    usage_display.disconnect();
    media.set_observing(false);
    platform::bobber::set_lock_observing(false);
    if let Some(open_link) = link.as_mut() {
        let _ = session.close(open_link, ByeReason::Shutdown);
    }
}

fn sync_ai_demand(
    app: &AppHandle,
    manager: &ConnectionManager,
    session: &Session,
    previous: &mut Option<(u32, u64)>,
) -> bool {
    let demand = (manager.state() == ConnectionState::Connected
        && session.supports_bobber()
        && session
            .identity()
            .and_then(|identity| identity.resolve())
            .is_some_and(|(product, _)| {
                product
                    .desktop_features
                    .contains(&crate::catalog::DesktopFeature::AiAccounts)
            }))
    .then_some((session.connection_generation(), session.device_epoch()));
    if *previous != demand {
        if let Some(ai) = app.try_state::<crate::ai::service::AiService>() {
            ai.set_demand(demand);
            *previous = demand;
        }
    }
    demand.is_some()
}

/// Writes the device its goodbye before the host sleeps or hands the port away. A device that
/// negotiated host takeovers shows Sleeping; an older one gets the plain `Shutdown` and shows
/// Offline at once. Closing the session also discards queued input, so nothing queued before the
/// sleep can run after it.
///
/// # Errors
/// The write error, if the link failed. The session is closed either way.
pub fn send_sleep_notice<L: SerialLink>(
    session: &mut Session,
    link: &mut L,
) -> Result<(), SessionError<L::Error>> {
    let reason = if session.supports_host_takeovers() {
        ByeReason::HostSleeping
    } else {
        ByeReason::Shutdown
    };
    session.close(link, reason)
}

/// The device-loop state a presence action changes.
pub struct PresenceTargets<'a, L> {
    pub session: &'a mut Session,
    pub manager: &'a mut ConnectionManager,
    pub orchestrator: &'a mut Orchestrator,
    pub link: &'a mut Option<L>,
    pub connected_port: &'a mut Option<String>,
    pub retry_at: &'a mut Option<Instant>,
    pub rotator: &'a mut CandidateRotator,
    pub deadlines: &'a mut ConnectionDeadlines,
}

/// Applies one [`PresenceAction`] (self-play is the caller's, as it needs the companion).
/// Returns whether a write to the device failed and the link needs recovering.
///
/// Releasing the link is not a failure: it drops the handle, clears the connection timers and
/// leaves the manager `Disconnected` with no retry count, so a wake starts from a clean slate.
pub fn apply_presence_action<L: SerialLink>(
    action: PresenceAction,
    targets: &mut PresenceTargets<'_, L>,
) -> bool {
    match action {
        PresenceAction::SendSleepNotice => {
            // Best effort: `ReleaseLink` follows whether or not the write got through.
            if let Some(open_link) = targets.link.as_mut() {
                let _ = send_sleep_notice(targets.session, open_link);
            }
            false
        }
        PresenceAction::ReleaseLink => {
            *targets.link = None;
            *targets.connected_port = None;
            targets.deadlines.on_link_lost();
            targets.manager.apply(ManagerEvent::PortRemoved);
            *targets.retry_at = None;
            false
        }
        PresenceAction::RediscoverNow => {
            *targets.retry_at = None;
            *targets.rotator = CandidateRotator::new();
            false
        }
        PresenceAction::StateOverride(state) => {
            targets.orchestrator.set_host_override(state);
            match targets.link.as_mut() {
                Some(open_link) => targets
                    .session
                    .resend_desired(open_link, targets.manager, targets.orchestrator)
                    .is_err(),
                None => false,
            }
        }
        PresenceAction::PauseSelfPlay(_) => false,
    }
}

/// Lets the OS callback that is waiting on the goodbye carry on.
pub fn acknowledge(ack: Option<&SyncSender<()>>) {
    if let Some(ack) = ack {
        // Capacity one and a single sender: a full or closed channel means the OS gave up already.
        let _ = ack.try_send(());
    }
}

const fn host_activity(event: HostEvent) -> Option<ActivityEventKind> {
    match event {
        HostEvent::Suspending => Some(ActivityEventKind::HostSuspending),
        HostEvent::Resumed => Some(ActivityEventKind::HostResumed),
        HostEvent::Locked => Some(ActivityEventKind::HostLocked),
        HostEvent::Unlocked => Some(ActivityEventKind::HostUnlocked),
        HostEvent::ConsoleDisconnected | HostEvent::ConsoleConnected => None,
    }
}

/// Synchronizes session-owned actions and input before execution, and after any link failure.
pub fn synchronize_session(
    active: &mut Option<(u32, u32)>,
    session: &Session,
    manager: &ConnectionManager,
    rotary: &mut RotaryPipeline,
    desk: &mut DeskRuntime,
) {
    let current = session
        .current_session()
        .filter(|_| manager.state().can_drive_device() && session.can_sync_state())
        .map(|nonce| (session.connection_generation(), nonce));
    if *active == current {
        return;
    }
    if active.is_some() {
        desk.on_session_end();
        rotary.on_connection_state(
            ConnectionState::Connected,
            ConnectionState::Disconnected,
            None,
        );
    }
    rotary.on_connection_state(
        if active.is_some() {
            ConnectionState::Connected
        } else {
            ConnectionState::Disconnected
        },
        manager.state(),
        current.map(|(_, nonce)| nonce),
    );
    if current.is_some() {
        desk.on_session_begin();
    }
    *active = current;
}

/// The Slice 002 rotary pipeline owned by the device task: input ingress -> gesture value ->
/// presentation resolver, plus the typed activity for its failures.
///
/// `Presentation` carries only the transient volume overlay. Its `primary` is the interaction
/// channel (`Idle` unless a volume write is known to have failed); the companion director and the
/// device's mascot state still own the screen.
pub struct RotaryPipeline {
    session: Option<u32>,
    ingress: InputIngress,
    gesture_value: GestureValue,
    resolver: PresentationResolver,
    volume_failed: bool,
    audio_available: bool,
    /// A new volume-failure streak began since the last [`Self::take_volume_failure`].
    failure_started: bool,
}

impl RotaryPipeline {
    /// Starts with no session. The resolver's initial nonce is a placeholder: every entry to
    /// `Connected` rebinds it (and restarts `revision`) before any `Presentation` is resolved.
    #[must_use]
    pub fn new(backend: &dyn VolumeBackend) -> Self {
        Self {
            session: None,
            ingress: InputIngress::new(),
            gesture_value: GestureValue::new(),
            resolver: PresentationResolver::new(0),
            volume_failed: false,
            audio_available: is_available(backend),
            failure_started: false,
        }
    }

    /// Whether a knob gesture is open now (an app update never installs during one).
    #[must_use]
    pub fn gesture_open(&self) -> bool {
        self.ingress.gesture_open()
    }

    /// Scopes input to the accepted nonce, including reconnects between observed state changes.
    pub fn on_connection_state(
        &mut self,
        _previous: ConnectionState,
        current: ConnectionState,
        session: Option<u32>,
    ) {
        let session = session.filter(|_| current.can_drive_device());
        if self.session == session {
            return;
        }
        self.ingress.end_session();
        self.gesture_value.end_session();
        if let Some(nonce) = session {
            self.ingress.begin_session(nonce);
            self.resolver.begin_session(nonce);
        }
        self.session = session;
    }

    /// Validates decoded input in order and hands each one to `desk` (the desk pipeline, which
    /// owns the active profile). Input `desk` returns `true` for belongs to a Volume gesture and
    /// also drives the volume loop, queueing any resulting presentations. Rejected input is
    /// dropped unexecuted and recorded by safe category only (never its payload). Input age is
    /// not judged here; see [`Self::accept_inputs_fresh`].
    pub fn accept_inputs(
        &mut self,
        events: &[InputEvent],
        backend: &dyn VolumeBackend,
        presentations: &mut Vec<Presentation>,
        mut desk: impl FnMut(LogicalInput) -> bool,
        observe: impl FnMut(SessionActivity),
    ) {
        self.accept_inputs_fresh(
            events,
            Freshness::default(),
            backend,
            presentations,
            |input, _remaining| desk(input),
            observe,
        );
    }

    /// [`Self::accept_inputs`] plus the age rule (issue #26): after the session and gesture
    /// checks, a discrete action older than the freshness limit is dropped and recorded as
    /// `InputStale`. Normal detents and gesture boundaries are always delivered. `desk` also receives
    /// how much longer the action may wait in the action queue.
    pub fn accept_inputs_fresh(
        &mut self,
        events: &[InputEvent],
        freshness: Freshness,
        backend: &dyn VolumeBackend,
        presentations: &mut Vec<Presentation>,
        mut desk: impl FnMut(LogicalInput, Duration) -> bool,
        mut observe: impl FnMut(SessionActivity),
    ) {
        for event in events {
            match self.ingress.accept(event) {
                Ok(Some(input)) => {
                    if input.is_discrete() && freshness.is_stale(event.device_ms) {
                        observe(SessionActivity::new(ActivityEventKind::InputStale, None));
                        continue;
                    }
                    if !desk(input, freshness.remaining(event.device_ms)) {
                        continue;
                    }
                    // Value detents of one gesture are staged and written once per pass, so a fast
                    // spin costs one OS round trip and one `Presentation`, not one per detent.
                    if let LogicalInput::Detent {
                        gesture_id,
                        direction,
                    } = input
                    {
                        self.gesture_value.stage_detent(gesture_id, direction);
                        continue;
                    }
                    self.flush_staged(backend, presentations, &mut observe);
                    if let Some(update) = self.gesture_value.on_input(input, backend) {
                        self.push_update(update, presentations, &mut observe);
                    }
                }
                Ok(None) => {}
                Err(reason) => observe(SessionActivity::new(
                    match reason {
                        RejectReason::NoSession | RejectReason::StaleSession => {
                            ActivityEventKind::InputStaleSessionRejected
                        }
                        // Both are input that fits no gesture the device could have produced.
                        RejectReason::UnknownGesture | RejectReason::ControlMismatch => {
                            ActivityEventKind::InputUnstartedGestureRejected
                        }
                    },
                    Some(ActivityMetadata::HostDiagnostic {
                        category: ErrorCategory::BadPayload,
                    }),
                )),
            }
        }
        self.flush_staged(backend, presentations, &mut observe);
    }

    fn flush_staged(
        &mut self,
        backend: &dyn VolumeBackend,
        presentations: &mut Vec<Presentation>,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        if let Some(update) = self.gesture_value.flush(backend) {
            self.push_update(update, presentations, observe);
        }
    }

    /// Routes one backend-originated volume change. Every percent here was read from the OS by the
    /// owning audio thread, so `Confirmed` still only ever follows a real backend read.
    pub fn on_backend_change(
        &mut self,
        change: platform::VolumeChange,
        presentations: &mut Vec<Presentation>,
        mut observe: impl FnMut(SessionActivity),
    ) {
        let update = match change.origin {
            platform::ChangeOrigin::External => {
                self.gesture_value.on_external_change(change.percent)
            }
            platform::ChangeOrigin::EndpointRebind => {
                observe(SessionActivity::new(
                    ActivityEventKind::AudioEndpointChanged,
                    None,
                ));
                self.gesture_value.on_endpoint_rebind(change.percent)
            }
            // Solmarin's own write, echoed back; `set()` already confirmed it via its read-back.
            platform::ChangeOrigin::Solmarin => None,
        };
        if let Some(update) = update {
            self.push_update(update, presentations, &mut observe);
        }
    }

    /// Records `AudioEndpointLost` when the backend stops being available.
    pub fn observe_backend_availability(
        &mut self,
        backend: &dyn VolumeBackend,
        mut observe: impl FnMut(SessionActivity),
    ) {
        let available = is_available(backend);
        if self.audio_available && !available {
            observe(SessionActivity::new(
                ActivityEventKind::AudioEndpointLost,
                None,
            ));
        }
        self.audio_available = available;
    }

    fn push_update(
        &mut self,
        update: ValueUpdate,
        presentations: &mut Vec<Presentation>,
        observe: &mut impl FnMut(SessionActivity),
    ) {
        // One entry per failure streak: a failing backend fails every detent of a gesture.
        if update.failed && !self.volume_failed {
            observe(SessionActivity::new(
                ActivityEventKind::VolumeWriteFailed,
                None,
            ));
            self.failure_started = true;
        }
        self.volume_failed = update.failed;
        presentations.push(self.resolver.resolve(&ProductSnapshot::with_value(update)));
    }
}

impl RotaryPipeline {
    /// Whether a new streak of failed volume writes began since the last call: shown once on the
    /// device as a volume Error, so a failed turn is never silent (gate 9).
    pub fn take_volume_failure(&mut self) -> bool {
        std::mem::take(&mut self.failure_started)
    }
}

fn is_available(backend: &dyn VolumeBackend) -> bool {
    matches!(backend.availability(), ActionAvailability::Available { .. })
}

fn elapsed_ms(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX)
}

/// Live display changes use current effective support and never stage a mode while flashing.
#[must_use]
pub fn admits_display_mode(
    state: ConnectionState,
    effective_caps: Capabilities,
    firmware_busy: bool,
) -> bool {
    state.can_drive_device()
        && effective_caps.contains(Capabilities::DESK_STATUS_V1)
        && !firmware_busy
}

/// Selects only the current connected identity's image for an ordinary flash, without reserving a port.
///
/// # Errors
/// Pending/disconnected sessions are refused; an absent exact image never falls back to another pair.
pub fn select_ordinary_flash_image<'bundle, 'image>(
    state: ConnectionState,
    identity: Option<DeviceIdentity>,
    images: &'bundle FirmwareBundle<'image>,
) -> Result<&'bundle FirmwareImage<'image>, FlashFailure> {
    let identity = identity
        .filter(|_| state.can_drive_device())
        .ok_or(FlashFailure::Unknown)?;
    images
        .get(identity.product, identity.board)
        .ok_or(FlashFailure::ImageUnavailable)
}

/// Maps the real device-command boundary through the shared runtime activity planner.
///
/// A social command is observable only after the director has supplied its closed personality and
/// seed values, so callers pass that cue on the accepted command path.
#[must_use]
pub fn plan_device_request(
    activity_planner: &RuntimeActivityPlanner,
    command: &DeviceCommand,
    social_cue: Option<&PlayMascotAction>,
) -> Vec<SessionActivity> {
    let request = match command {
        DeviceCommand::SetDesired(state) => Some(RuntimeActivityRequest::State {
            state: *state,
            mirrored: false,
        }),
        DeviceCommand::MirrorDesired(state) => Some(RuntimeActivityRequest::State {
            state: *state,
            mirrored: true,
        }),
        DeviceCommand::PlayMascotAction(_) => {
            social_cue.map(|cue| RuntimeActivityRequest::SocialAction {
                action: cue.action,
                personality: cue.personality,
                seed: cue.seed,
                autonomous: false,
            })
        }
        DeviceCommand::FlashFirmware
        | DeviceCommand::RestoreFirmware
        | DeviceCommand::RestoreFirmwareFor { .. }
        | DeviceCommand::DismissRestoreChoice(_)
        | DeviceCommand::Refresh
        | DeviceCommand::Rediscover
        | DeviceCommand::RequestInternals
        | DeviceCommand::SetDisplayMode(_)
        | DeviceCommand::TestAction(_, _)
        | DeviceCommand::ApplyConfig(_)
        | DeviceCommand::PinProfile(_) => None,
    };
    request.map_or_else(Vec::new, |request| activity_planner.requests(request))
}

/// Runs the accepted synchronous flash path and delivers queued observations after each workflow
/// transition, including before the potentially blocking flasher callback.
pub fn run_accepted_firmware_flash(
    flash: &mut FlashWorkflow,
    run_flash: impl FnOnce(&FirmwareStatus) -> Result<(), FlashFailure>,
    mut observe: impl FnMut(SessionActivity),
) -> ResumeTarget {
    flash.drain_activity().into_iter().for_each(&mut observe);
    flash.mark_serial_released();
    flash.drain_activity().into_iter().for_each(&mut observe);
    flash.mark_flashing();
    flash.drain_activity().into_iter().for_each(&mut observe);
    let result = run_flash(flash.status());
    let resume = flash.finish(result);
    flash.drain_activity().into_iter().for_each(observe);
    resume
}

/// The device-loop state a link recovery tears down and reschedules.
pub struct LinkRecovery<'a> {
    link: &'a mut Option<SerialPortLink>,
    connected_port: &'a mut Option<String>,
    retry_at: &'a mut Option<Instant>,
    deadlines: &'a mut ConnectionDeadlines,
    flash: &'a FlashWorkflow,
    /// Candidate bookkeeping plus the elapsed time to stamp failures with; absent in pinned or
    /// host-test recoveries, which then attribute nothing to a port.
    rotator: Option<(&'a mut CandidateRotator, Duration)>,
}

impl<'a> LinkRecovery<'a> {
    pub fn new(
        link: &'a mut Option<SerialPortLink>,
        connected_port: &'a mut Option<String>,
        retry_at: &'a mut Option<Instant>,
        deadlines: &'a mut ConnectionDeadlines,
        flash: &'a FlashWorkflow,
    ) -> Self {
        Self {
            link,
            connected_port,
            retry_at,
            deadlines,
            flash,
            rotator: None,
        }
    }

    /// Attributes the failure to the port that was being tried, so discovery rotates past it.
    #[must_use]
    pub fn with_rotator(mut self, rotator: &'a mut CandidateRotator, now: Duration) -> Self {
        self.rotator = Some((rotator, now));
        self
    }
}

/// Applies the real link-recovery state change and yields its closed activity observations.
///
/// Tauri recording remains in the caller, allowing host tests to exercise this exact production
/// adapter with an absent serial link.
pub fn recover_link(
    activity_planner: &mut RuntimeActivityPlanner,
    manager: &mut ConnectionManager,
    event: ManagerEvent,
    recovery: LinkRecovery<'_>,
    observe: impl FnMut(SessionActivity),
) {
    let failure_kind = connection_event_kind(&event);
    let handshake_timeout = matches!(event, ManagerEvent::HandshakeTimeout);
    // The connection log otherwise only says "Error": name the cause (no port or payload).
    tracing::info!(?event, "device link lost");
    manager.apply(event);
    *recovery.link = None;
    let failed_port = recovery.connected_port.take();
    if let (Some((rotator, now)), Some(port)) = (recovery.rotator, failed_port) {
        if handshake_timeout {
            rotator.record_handshake_timeout(&port, now);
        } else {
            rotator.record_failure(&port, now);
        }
    }
    recovery.deadlines.on_link_lost();
    if recovery.flash.status().phase == crate::firmware::FirmwarePhase::Reconnecting {
        *recovery.retry_at = None;
    } else {
        let backoff = base_delay_ms(manager.retry_count());
        *recovery.retry_at = Some(Instant::now() + Duration::from_millis(backoff));
    }
    activity_planner
        .failure(failure_kind, recovery.retry_at.is_some())
        .into_iter()
        .for_each(observe);
}

/// Recovers a discovery attempt whose serial open or `Hello` write failed.
///
/// A failed serial open never reached `Connecting`; it is still a failed connection attempt, so it
/// enters the same I/O-failure backoff as a failed `Hello` write instead of retrying every tick.
pub fn recover_discovery_open_failure(
    activity_planner: &mut RuntimeActivityPlanner,
    manager: &mut ConnectionManager,
    recovery: LinkRecovery<'_>,
    observe: impl FnMut(SessionActivity),
) {
    if manager.state() == ConnectionState::Disconnected {
        manager.apply(ManagerEvent::PortOpened);
    }
    recover_link(
        activity_planner,
        manager,
        ManagerEvent::IoError,
        recovery,
        observe,
    );
}

/// Observes the exact lifecycle transition used by the device loop.
///
/// Recovery stays pending through intermediate states and is emitted only when the new state is
/// connected. The return value tells the caller whether it must record the manager snapshot.
pub fn observe_connection_transition(
    activity_planner: &mut RuntimeActivityPlanner,
    previous_state: &mut ConnectionState,
    current_state: ConnectionState,
    observe: impl FnMut(SessionActivity),
) -> bool {
    if current_state == *previous_state {
        return false;
    }
    if current_state == ConnectionState::Connected {
        activity_planner.recovered().into_iter().for_each(observe);
    }
    *previous_state = current_state;
    true
}

/// Publishes [`DiagnosticsSnapshot`] at most once a second and remembers when each connection
/// came up.
#[derive(Default)]
struct DiagnosticsPublisher {
    last_published: Option<Instant>,
    /// The internals snapshot in the last publish; a new one is published at once so the card
    /// does not wait out the interval.
    last_internals: Option<DeviceInternals>,
    last_internals_received_at: Option<Instant>,
    last_session: Option<(ConnectionState, u32)>,
    /// The identity in the last publish, published at once when it arrives.
    last_identity: Option<DeviceIdentity>,
    connected_since: Option<Instant>,
    connections: u32,
}

impl DiagnosticsPublisher {
    const INTERVAL: Duration = Duration::from_secs(1);

    fn publish(
        &mut self,
        cell: &Mutex<DiagnosticsSnapshot>,
        manager: &ConnectionManager,
        session: &Session,
        host: HostServicesSnapshot,
    ) {
        let now = Instant::now();
        // Track the connection every loop so a short blip is not missed between publishes.
        let connected = manager.state().can_drive_device();
        if connected && self.connected_since.is_none() {
            self.connected_since = Some(now);
            self.connections = self.connections.saturating_add(1);
        } else if !connected {
            self.connected_since = None;
        }
        let internals = session.internals();
        let identity = session.identity();
        let received_at = session.internals_received_at();
        let session_key = (manager.state(), session.connection_generation());
        if self.last_session == Some(session_key)
            && received_at == self.last_internals_received_at
            && internals == self.last_internals
            && identity == self.last_identity
            && self
                .last_published
                .is_some_and(|at| now.duration_since(at) < Self::INTERVAL)
        {
            return;
        }
        self.last_published = Some(now);
        self.last_internals = internals;
        self.last_internals_received_at = received_at;
        self.last_session = Some(session_key);
        self.last_identity = identity;
        let device = manager.device().filter(|_| connected);
        *cell.lock().expect("diagnostics lock") = DiagnosticsSnapshot {
            connection: crate::ipc::dto::connection_token(manager.state()),
            connection_generation: session.connection_generation(),
            firmware_version: device.map(|d| {
                format!(
                    "{}.{}.{}",
                    d.firmware_version.major, d.firmware_version.minor, d.firmware_version.patch
                )
            }),
            device_hash: device.map(|d| d.device_id_hash_short.clone()),
            negotiated_caps: session.negotiated_caps(),
            effective_caps: session.effective_caps(),
            negotiated_minor: device.map(|d| {
                d.protocol_version
                    .minor
                    .min(solmarin_protocol::PROTOCOL_MINOR)
            }),
            connected_since: self.connected_since,
            reconnects: self.connections.saturating_sub(1),
            retry_count: manager.retry_count(),
            session: session.diagnostics(),
            host,
            internals,
            internals_received_at: received_at,
            identity: session.identity().filter(|_| connected),
        };
    }
}

/// What the firmware offer needs to know about the device: its hash, version, identity and
/// whether it lacks a capability its product requires; or the major of an incompatible one.
fn offer_device(manager: &ConnectionManager, session: &Session) -> OfferDevice {
    match (manager.state(), manager.device()) {
        (ConnectionState::Connected, Some(device)) => {
            let identity = session.identity();
            let version = &device.firmware_version;
            OfferDevice::Connected {
                hash: device.device_id_hash_short.clone(),
                firmware: format!("{}.{}.{}", version.major, version.minor, version.patch),
                identity,
                missing_capabilities: identity.is_some_and(|identity| {
                    missing_required_capabilities(&identity, session.negotiated_caps())
                }),
            }
        }
        (ConnectionState::Incompatible, _) => OfferDevice::Incompatible {
            device_major: manager.incompatible_major(),
        },
        _ => OfferDevice::Absent,
    }
}

fn publish_firmware_status(status: &Mutex<FirmwareStatus>, workflow: &FlashWorkflow) {
    *status.lock().expect("firmware status lock") = workflow.status().clone();
}

fn publish_recovery_question_end(
    status: &Mutex<FirmwareStatus>,
    workflow: &FlashWorkflow,
    id: u32,
) {
    let mut status = status.lock().expect("firmware status lock");
    // A queued answer or retry has already reserved Preparing and cleared the shared choices.
    if status
        .restore_choices
        .first()
        .is_some_and(|choice| choice.question_id == id)
    {
        *status = workflow.status().clone();
    }
}

/// Records the manager's lifecycle transition as typed activity and emits it to the webview.
fn record(
    app: &AppHandle,
    activity_log: &ActivityLog,
    manager: &ConnectionManager,
    started: Instant,
) {
    tracing::info!(connection = ?manager.state(), retries = manager.retry_count(), "device connection changed");
    let elapsed_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
    let event = activity_log.record(
        ActivityEventKind::ConnectionStateChanged,
        Some(ActivityMetadata::Connection {
            state: manager.state(),
            retry_count: manager.retry_count(),
            elapsed_ms,
        }),
    );
    events::emit_activity_log(app, &event);
}

fn drain_session_activity(app: &AppHandle, activity_log: &ActivityLog, session: &mut Session) {
    record_observations(app, activity_log, session.drain_activity());
}

fn drain_firmware_activity(app: &AppHandle, activity_log: &ActivityLog, flash: &mut FlashWorkflow) {
    record_observations(app, activity_log, flash.drain_activity());
}

fn record_observations(
    app: &AppHandle,
    activity_log: &ActivityLog,
    observations: impl IntoIterator<Item = SessionActivity>,
) {
    for observation in observations {
        let event = activity_log.record(observation.kind, observation.metadata);
        events::emit_activity_log(app, &event);
    }
}

fn record_with_metadata(
    app: &AppHandle,
    activity_log: &ActivityLog,
    kind: ActivityEventKind,
    metadata: Option<ActivityMetadata>,
) {
    let event = activity_log.record(kind, metadata);
    events::emit_activity_log(app, &event);
}

fn connection_event_kind(event: &ManagerEvent) -> ActivityEventKind {
    match event {
        ManagerEvent::IoError => ActivityEventKind::ConnectionIoFailure,
        ManagerEvent::HandshakeTimeout => ActivityEventKind::HandshakeTimedOut,
        ManagerEvent::HeartbeatTimeout => ActivityEventKind::HeartbeatTimedOut,
        ManagerEvent::PortRemoved => ActivityEventKind::ConnectionDisconnected,
        ManagerEvent::BackoffElapsed => ActivityEventKind::ConnectionRetryScheduled,
        ManagerEvent::PortOpened | ManagerEvent::HandshakeOk(_) => {
            ActivityEventKind::ConnectionOpened
        }
        ManagerEvent::HandshakeIncompatible { .. } => ActivityEventKind::IncompatibleFirmware,
    }
}

/// The Accessibility check behind the diagnostics "input permission" row, re-read at most once a
/// second (the loop ticks far faster than anyone can toggle the setting). It reads `notNeeded`
/// while no current binding presses keys, since nothing else needs the permission.
#[derive(Default)]
struct InputPermissionProbe {
    last: Option<(Instant, &'static str)>,
}

impl InputPermissionProbe {
    const INTERVAL: Duration = Duration::from_secs(1);

    fn get(&mut self, needed: bool) -> &'static str {
        if !needed {
            return "notNeeded";
        }
        if let Some((at, token)) = self.last {
            if at.elapsed() < Self::INTERVAL {
                return token;
            }
        }
        let token = Self::token(platform::permissions::accessibility());
        self.last = Some((Instant::now(), token));
        token
    }

    const fn token(state: platform::permissions::Accessibility) -> &'static str {
        match state {
            platform::permissions::Accessibility::Granted => "granted",
            platform::permissions::Accessibility::Missing => "required",
            platform::permissions::Accessibility::NotApplicable => "notNeeded",
        }
    }
}

#[cfg(test)]
mod diagnostics_tests {
    use super::*;

    #[test]
    fn remembering_a_product_retries_failures_with_backoff_and_stops_after_success() {
        let mut remember = RememberProduct::default();
        let mut tried = Vec::new();
        for (generation, ms, saved) in [
            (1, 0, false),
            (1, 100, false),
            (1, 250, false),
            (1, 500, false),
            (1, 750, true),
            (1, 900, true),
            (2, 950, true),
        ] {
            remember.save_if_due(generation, Duration::from_millis(ms), || {
                tried.push(ms);
                saved
            });
        }
        assert_eq!(tried, [0, 250, 750, 950]);
    }

    #[test]
    fn the_input_permission_row_is_not_needed_while_no_binding_presses_keys() {
        let mut probe = InputPermissionProbe::default();
        assert_eq!(probe.get(false), "notNeeded");
        assert!(probe.last.is_none(), "it does not even ask the OS");
        use platform::permissions::Accessibility::{Granted, Missing, NotApplicable};
        assert_eq!(InputPermissionProbe::token(Missing), "required");
        assert_eq!(InputPermissionProbe::token(Granted), "granted");
        assert_eq!(InputPermissionProbe::token(NotApplicable), "notNeeded");
    }

    #[test]
    fn connection_boundaries_bypass_the_diagnostics_publish_interval() {
        let mut previous = DiagnosticsSnapshot::initial();
        previous.connection = "connected";
        previous.internals = Some(DeviceInternals::default());
        let host = previous.host;
        let cell = Mutex::new(previous);
        let mut publisher = DiagnosticsPublisher {
            last_published: Some(Instant::now()),
            last_session: Some((ConnectionState::Connected, 0)),
            ..Default::default()
        };
        let mut manager = ConnectionManager::new();
        let session = Session::new(SessionConfig::default());
        publisher.publish(&cell, &manager, &session, host);
        assert_eq!(cell.lock().unwrap().connection, "disconnected");
        assert!(cell.lock().unwrap().internals.is_none());
        manager.apply(ManagerEvent::PortOpened);
        publisher.publish(&cell, &manager, &session, host);
        assert_eq!(cell.lock().unwrap().connection, "connecting");
        publisher.last_session = Some((manager.state(), 99));
        cell.lock().unwrap().connection_generation = 99;
        publisher.publish(&cell, &manager, &session, host);
        assert_eq!(cell.lock().unwrap().connection_generation, 0);
    }
}
