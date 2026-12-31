//! Desktop side of the usage display link. Platform queries and action confirmations are bounded.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use kivori_model::desk::MediaStatus;
use kivori_protocol::buoy::displays::{
    ClockFormat, Control, ControlKind, ControlResult, ControlStatus, Display, DisplaySettings,
    Hold, Load, Preferences, Welcome,
};
use kivori_protocol::buoy::{ActionKind, Result as OpenResult};
use kivori_protocol::usage_screen::{Report, Surface};
use kivori_protocol::Message;
use tauri::{AppHandle, Manager};

use crate::ai::buoy::{self, displays, Snapshot};
use crate::ai::clock::Now;
use crate::ai::service::AiService;
use crate::desk::actions::{execute_buoy, BuoyOutcome, Platform};
use crate::device::session::{Session, SessionError};
use crate::device::transport::SerialLink;
use crate::platform::{self, host_events::HostEvent, system::SystemMonitor, system::SystemProbe};
use crate::runtime::lifecycle;

const IDLE_SAMPLE_MS: u64 = 5_000;
const LOAD_SAMPLE_MS: u64 = 1_000;
const FORMAT_SAMPLE_MS: u64 = 60_000;
const WELCOME_MS: u64 = 5_000;
const CONTROL_MS: u64 = 2_300;
const MEDIA_CONFIRM_MS: u64 = 1_400;
const PEAK_SEND_MS: u64 = 50;
const PEAK_PLAYBACK_FRESH: Duration = Duration::from_secs(2);
const SCREEN_FRESH_MS: u64 = 750;

fn query<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = tx.send(call());
    });
    rx
}

struct PendingControl {
    request: Control,
    until: u64,
    phase: ControlPhase,
}

enum ControlPhase {
    Sending(mpsc::Receiver<BuoyOutcome>),
    Lock,
    Media {
        before: Option<MediaStatus>,
        sent_at: Instant,
        until: u64,
    },
}

fn media_result(
    before: Option<MediaStatus>,
    reading: Option<(MediaStatus, Instant)>,
    sent_at: Instant,
    elapsed: bool,
) -> Option<ControlStatus> {
    let observed = reading
        .filter(|(_, at)| *at > sent_at)
        .map(|(status, _)| status);
    match observed {
        Some(MediaStatus::Playing) if before != observed => Some(ControlStatus::MediaPlaying),
        Some(MediaStatus::Paused) if before != observed => Some(ControlStatus::MediaPaused),
        Some(MediaStatus::Playing | MediaStatus::Paused) if elapsed => {
            Some(ControlStatus::MediaNoChange)
        }
        Some(MediaStatus::Stopped) if elapsed => Some(ControlStatus::MediaNoPlayback),
        None if elapsed => Some(ControlStatus::MediaDispatched),
        _ => None,
    }
}

pub(super) struct BuoyRuntime {
    platform: Arc<Platform>,
    settings: DisplaySettings,
    host: buoy::Host,
    nonce: Option<u32>,
    revision: u64,
    active: Arc<AtomicBool>,
    focus: Option<lifecycle::BuoyFocus>,
    last_focus: Option<ControlResult>,
    control: Option<PendingControl>,
    last_control: Option<ControlResult>,
    last_settings: Option<Preferences>,
    music_visible: Option<(u32, u64)>,
    meter: platform::buoy::OutputMeter,
    peak_at: u64,
    history: displays::UsageHistory,
    monitor: SystemMonitor<Box<dyn SystemProbe>>,
    load: Option<Load>,
    load_at: u64,
    absence: displays::Absence,
    idle_at: u64,
    idle: Option<mpsc::Receiver<Option<u64>>>,
    unlock_at: Option<u64>,
    welcome: Option<(Welcome, u64)>,
    welcome_enabled: bool,
    keep_absence: bool,
    locked: bool,
    twelve_hour: bool,
    format_at: u64,
    format: Option<mpsc::Receiver<Option<bool>>>,
}

impl BuoyRuntime {
    pub(super) fn new(platform: Platform, settings: DisplaySettings) -> Self {
        Self {
            platform: Arc::new(platform),
            settings,
            host: Default::default(),
            nonce: None,
            revision: 0,
            active: Arc::new(false.into()),
            focus: None,
            last_focus: None,
            control: None,
            last_control: None,
            last_settings: None,
            music_visible: None,
            meter: Default::default(),
            peak_at: 0,
            history: Default::default(),
            monitor: SystemMonitor::new(platform::buoy::system_probe()),
            load: None,
            load_at: 0,
            absence: Default::default(),
            idle_at: 0,
            idle: None,
            unlock_at: None,
            welcome: None,
            welcome_enabled: false,
            keep_absence: false,
            locked: false,
            twelve_hour: false,
            format_at: 0,
            format: None,
        }
    }

    pub(super) fn set_settings(&mut self, settings: DisplaySettings) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        self.last_settings = None;
        self.format_at = 0;
        if !settings.welcome || !settings.by_itself {
            self.clear_welcome();
        }
        if !settings.shows(Display::Load) {
            self.monitor.reset();
            self.load_at = 0;
            self.load = None;
        }
    }

    pub(super) fn media_needed(&self) -> bool {
        self.settings.shows(Display::Music)
    }

    pub(super) fn welcome_needed(&self) -> bool {
        self.settings.welcome && self.settings.by_itself
    }

    pub(super) fn presence(&mut self, event: HostEvent) {
        let now = Now::read();
        match event {
            HostEvent::Locked => self.locked = true,
            HostEvent::Unlocked => self.locked = false,
            _ => {}
        }
        if event == HostEvent::Suspending {
            self.music_visible = None;
            self.meter.peak(false);
            self.history.suspended(now.wall);
            self.keep_absence = self.welcome_enabled;
        }
        if self.welcome_enabled {
            match event {
                HostEvent::Locked => self.absence.lock(now.up),
                HostEvent::Unlocked => self.unlock_at = Some(now.up),
                _ => {}
            }
        }
    }

    pub(super) fn disconnect(&mut self) {
        if self.nonce.take().is_none() {
            return;
        }
        self.active.store(false, Ordering::Relaxed);
        self.host.disconnect();
        self.focus = None;
        self.last_focus = None;
        self.control = None;
        self.last_control = None;
        self.last_settings = None;
        self.music_visible = None;
        self.meter.peak(false);
        self.peak_at = 0;
        self.monitor.reset();
        self.load_at = 0;
        self.load = None;
        self.format = None;
        self.format_at = 0;
        self.idle = None;
        self.idle_at = 0;
        if !self.keep_absence {
            self.clear_welcome();
        }
    }

    pub(super) fn observe_screen(&mut self, report: &Report) {
        self.music_visible = matches!(
            report.surface,
            Surface::Music(_) | Surface::MusicMeter { .. }
        )
        .then(|| (report.session, Now::read().up));
    }

    pub(super) fn drive_peak<L: SerialLink>(&mut self, session: &mut Session, link: &mut L) {
        let now = Now::read().up;
        let wanted = platform::buoy::OutputMeter::AVAILABLE
            && session.supports_usage_media()
            && self.media_needed()
            && self.music_visible.is_some_and(|(nonce, at)| {
                self.nonce == Some(nonce) && now.saturating_sub(at) < SCREEN_FRESH_MS
            })
            && self
                .platform
                .media
                .status_reading()
                .is_some_and(|(status, at)| {
                    status == MediaStatus::Playing && at.elapsed() < PEAK_PLAYBACK_FRESH
                });
        let peak = self.meter.peak(wanted);
        if let Some(peak) = peak.filter(|_| now >= self.peak_at) {
            self.peak_at = now + PEAK_SEND_MS;
            session.send_usage_media_level(link, peak);
        }
    }

    fn clear_welcome(&mut self) {
        self.welcome_enabled = false;
        self.absence.clear();
        self.idle = None;
        self.idle_at = 0;
        self.unlock_at = None;
        self.welcome = None;
    }

    fn connect(&mut self, nonce: u32, displays: bool, now: Now) {
        if self.nonce == Some(nonce) {
            let enabled = displays && self.welcome_needed();
            if enabled && !self.welcome_enabled && self.locked {
                self.absence.lock(now.up);
            }
            self.welcome_enabled = enabled;
            return;
        }
        self.disconnect();
        self.nonce = Some(nonce);
        self.active = Arc::new(true.into());
        self.welcome_enabled = displays && self.welcome_needed();
        self.keep_absence = false;
        if self.welcome_enabled && self.locked {
            self.absence.lock(now.up);
        }
    }

    fn preferences(&mut self, nonce: u32, now: u64) -> Preferences {
        if self.settings.clock_format == ClockFormat::System {
            if let Some(read) = self.format.as_ref().and_then(poll) {
                self.format = None;
                self.twelve_hour = read.unwrap_or(false);
            }
            if self.format.is_none() && now >= self.format_at {
                self.format = Some(query(platform::buoy::twelve_hour));
                self.format_at = now + FORMAT_SAMPLE_MS;
            }
        }
        let twelve_hour = match self.settings.clock_format {
            ClockFormat::System => self.twelve_hour,
            ClockFormat::TwelveHour => true,
            ClockFormat::TwentyFourHour => false,
        };
        Preferences {
            session: nonce,
            settings: self.settings,
            twelve_hour,
        }
    }

    fn observe_welcome(&mut self, nonce: u32, now: u64, snapshot: &Snapshot) {
        if !self.welcome_enabled {
            return;
        }
        self.absence.observe(snapshot);
        let unlock = self
            .unlock_at
            .take()
            .and_then(|at| self.absence.unlock(at, snapshot));
        let idle_return = self.idle.as_ref().and_then(poll).and_then(|age| {
            self.idle = None;
            age.and_then(|age| self.absence.idle(age, now, snapshot))
        });
        if let Some(welcome) = unlock.or(idle_return) {
            self.welcome = Some((
                Welcome {
                    session: nonce,
                    ..welcome
                },
                now + WELCOME_MS,
            ));
        }
        if self.idle.is_none() && now >= self.idle_at {
            self.idle = Some(query(platform::buoy::idle_ms));
            self.idle_at = now + IDLE_SAMPLE_MS;
        }
    }

    fn send_control_result<L: SerialLink>(
        &mut self,
        session: &mut Session,
        link: &mut L,
        request: Control,
        status: ControlStatus,
    ) -> Result<(), SessionError<L::Error>> {
        let result = ControlResult {
            session: request.session,
            id: request.id,
            status,
        };
        self.last_control = Some(result);
        session.send_buoy(link, &Message::BuoyControlResult(result))
    }

    fn drive_controls<L: SerialLink>(
        &mut self,
        session: &mut Session,
        link: &mut L,
        now: u64,
        locked: bool,
    ) -> Result<(), SessionError<L::Error>> {
        if let Some(pending) = self.control.as_mut() {
            let status = match &pending.phase {
                ControlPhase::Sending(job) => match poll(job) {
                    Some(BuoyOutcome::Ready(status)) => Some(status),
                    Some(BuoyOutcome::WaitForLock) => {
                        pending.phase = ControlPhase::Lock;
                        locked.then_some(ControlStatus::Locked)
                    }
                    Some(BuoyOutcome::WaitForMedia(before, sent_at))
                        if session.supports_usage_media() =>
                    {
                        pending.phase = ControlPhase::Media {
                            before,
                            sent_at,
                            until: (now + MEDIA_CONFIRM_MS).min(pending.until),
                        };
                        media_result(
                            before,
                            self.platform.media.status_reading(),
                            sent_at,
                            now >= pending.until,
                        )
                    }
                    Some(BuoyOutcome::WaitForMedia(..)) => Some(ControlStatus::MediaDispatched),
                    None => None,
                },
                ControlPhase::Lock => locked.then_some(ControlStatus::Locked),
                ControlPhase::Media {
                    before,
                    sent_at,
                    until,
                } => media_result(
                    *before,
                    self.platform.media.status_reading(),
                    *sent_at,
                    now >= *until,
                ),
            };
            let timeout = if pending.request.kind == ControlKind::PlayPause {
                ControlStatus::MediaNoReply
            } else {
                ControlStatus::Unconfirmed
            };
            if let Some(status) = status.or_else(|| (now >= pending.until).then_some(timeout)) {
                let request = pending.request;
                self.control = None;
                self.send_control_result(session, link, request, status)?;
            }
        }
        for (request, not_before) in session.take_buoy_controls() {
            if request.id == 0 {
                continue;
            }
            if let Some(last) = self.last_control.filter(|last| last.id >= request.id) {
                if last.id == request.id {
                    session.send_buoy(link, &Message::BuoyControlResult(last))?;
                }
                continue;
            }
            if self.control.is_some() {
                continue;
            }
            let allowed = match request.kind {
                ControlKind::PlayPause => self.settings.shows(Display::Music),
                ControlKind::Microphone => self.settings.hold == Hold::Microphone,
                ControlKind::Lock => self.settings.hold == Hold::Lock,
            };
            if !allowed {
                self.send_control_result(session, link, request, ControlStatus::Unavailable)?;
                continue;
            }
            if locked && request.kind == ControlKind::Lock {
                self.send_control_result(session, link, request, ControlStatus::Locked)?;
                continue;
            }
            // Counted from before the request can have arrived: however late it is read, nothing
            // is written after the board has said "not confirmed" (3 s after it sent it).
            let deadline = not_before.map(|at| at + std::time::Duration::from_millis(CONTROL_MS));
            let Some(deadline) = deadline.filter(|at| std::time::Instant::now() < *at) else {
                self.send_control_result(session, link, request, ControlStatus::Unconfirmed)?;
                continue;
            };
            let platform = Arc::clone(&self.platform);
            let active = Arc::clone(&self.active);
            let job = query(move || {
                execute_buoy(
                    request.kind,
                    &platform,
                    Arc::new(move || {
                        active.load(Ordering::Relaxed) && std::time::Instant::now() < deadline
                    }),
                )
            });
            self.control = Some(PendingControl {
                request,
                until: now + CONTROL_MS,
                phase: ControlPhase::Sending(job),
            });
        }
        Ok(())
    }

    fn send_open_result<L: SerialLink>(
        &self,
        session: &mut Session,
        link: &mut L,
        result: OpenResult,
    ) -> Result<(), SessionError<L::Error>> {
        if let Some(detail) = self.last_focus.filter(|detail| detail.id == result.id) {
            session.send_buoy(link, &Message::BuoyControlResult(detail))
        } else {
            session.send_buoy(link, &Message::BuoyResult(result))
        }
    }

    pub(super) fn drive<L: SerialLink>(
        &mut self,
        app: &AppHandle,
        link: &mut L,
        session: &mut Session,
    ) -> Result<(), SessionError<L::Error>> {
        let Some(nonce) = session
            .current_session()
            .filter(|_| session.supports_buoy())
        else {
            self.disconnect();
            return Ok(());
        };
        let now = Now::read();
        let displays = session.supports_buoy_displays();
        self.connect(nonce, displays, now);
        let ai = app
            .try_state::<AiService>()
            .filter(|ai| ai.serves_session(session.connection_generation()));
        let revision = ai.as_ref().map_or(0, |ai| ai.buoy_revision());
        let actions = session.take_buoy_actions();
        let due = self.host.due(nonce, now.up);
        let refresh = due
            || self.revision != revision
            || actions
                .iter()
                .any(|action| !matches!(action.kind, ActionKind::Seen(_)));
        if displays {
            let preferences = self.preferences(nonce, now.up);
            if refresh || self.last_settings != Some(preferences) {
                session.send_buoy(link, &Message::BuoySettings(preferences))?;
                self.last_settings = Some(preferences);
            }
            self.drive_controls(session, link, now.up, self.locked)?;
        }
        if let Some(outcome) = self.focus.as_ref().and_then(lifecycle::BuoyFocus::poll) {
            self.focus = None;
            if let Some(result) = self.host.finish_open(outcome.kind) {
                self.last_focus = outcome.detail.map(|status| ControlResult {
                    session: nonce,
                    id: result.id,
                    status,
                });
                self.send_open_result(session, link, result)?;
            }
        }
        let (early, actions): (Vec<_>, _) = actions
            .into_iter()
            .partition(|&action| self.host.action_before_refresh(action));
        for action in early {
            if let (Some(ai), Some(id)) = (&ai, self.host.test_receipt(action)) {
                ai.finish_test_alert(id, true);
            }
            if let Some(result) = self.host.action(action, now.up, || None) {
                self.send_open_result(session, link, result)?;
            }
        }
        if refresh {
            self.revision = revision;
            let mut snapshot = ai
                .as_ref()
                .map_or_else(Snapshot::default, |ai| ai.buoy_snapshot());
            self.observe_welcome(nonce, now.up, &snapshot);
            let test = snapshot.test.as_ref().map(|test| test.id);
            if self.welcome.is_some_and(|(_, until)| now.up < until) {
                snapshot.test = None;
            }
            let messages = self
                .host
                .refresh(nonce, &snapshot, now, platform::local_date_time());
            if let (Some(ai), Some(id)) = (&ai, test) {
                if self.host.active_test() != Some(id) {
                    ai.finish_test_alert(id, false);
                }
            }
            for message in messages {
                let message = match message {
                    Message::BuoyUsage(usage) => Message::BuoyUsage(usage.for_usage_caps(
                        session.supports_usage_tokens(),
                        session.supports_usage_limit_status(),
                    )),
                    message => message,
                };
                let sequence = session.next_outbound_sequence();
                session.send_buoy(link, &message)?;
                if displays && matches!(message, Message::BuoyUsage(_)) {
                    let detail = self.history.details(
                        nonce,
                        sequence,
                        &snapshot,
                        now,
                        platform::buoy::local_at,
                    );
                    session.send_buoy(link, &Message::BuoyUsageDetails(detail))?;
                }
            }
            if displays {
                self.send_displays(session, link, nonce, now.up)?;
            }
        }
        for action in actions {
            if let Some(result) = self.host.action(action, now.up, || None) {
                self.send_open_result(session, link, result)?;
            }
            if self.focus.is_none() {
                if let Some(key) = self.host.opening_agent() {
                    let origin = ai
                        .as_ref()
                        .and_then(|ai| ai.buoy_agent_origin(key))
                        .filter(|_| displays);
                    self.focus = Some(lifecycle::show_main_for_buoy(
                        app,
                        origin,
                        Arc::clone(&self.active),
                    ));
                }
            }
        }
        Ok(())
    }

    fn send_displays<L: SerialLink>(
        &mut self,
        session: &mut Session,
        link: &mut L,
        nonce: u32,
        now: u64,
    ) -> Result<(), SessionError<L::Error>> {
        if self.settings.shows(Display::Load) {
            if self.load.is_none() || now >= self.load_at {
                let sample = self.monitor.sample();
                self.load_at = now + LOAD_SAMPLE_MS;
                self.load = Some(Load {
                    session: nonce,
                    cpu: sample.cpu_percent,
                    memory: sample.ram_percent,
                    high: sample.high_load,
                });
            }
            if let Some(load) = self.load {
                session.send_buoy(link, &Message::BuoyLoad(load))?;
            }
        }
        if self.settings.shows(Display::Music) {
            let media = displays::media(nonce, self.platform.media.as_ref());
            session.send_buoy(link, &Message::BuoyMedia(media))?;
        }
        if let Some((welcome, until)) = self.welcome {
            if now < until {
                session.send_buoy(link, &Message::BuoyWelcome(welcome))?;
            } else {
                self.welcome = None;
            }
        }
        Ok(())
    }
}

fn poll<T>(result: &mpsc::Receiver<T>) -> Option<T> {
    result.try_recv().ok()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::convert::Infallible;
    use std::time::{Duration, Instant};

    use kivori_model::{Capabilities, ProtocolVersion};
    use kivori_protocol::{
        encode_message, FirmwareVersion, HelloAck, Identity, IdentitySource, PROTOCOL_MAJOR,
        PROTOCOL_MINOR,
    };

    use super::*;
    use crate::device::fsm::ConnectionManager;
    use crate::device::nonce::FixedNonceSource;
    use crate::device::session::SessionConfig;
    use crate::orchestrator::Orchestrator;
    use crate::platform::{
        FakeAppVolumeBackend, FakeForeground, FakeInputSynth, FakeMediaObserver, FakeMicBackend,
        FakeMicQuirk, FakeVolumeBackend, MicMute,
    };

    const NONCE: u32 = 7;

    #[test]
    fn playback_feedback_requires_an_observed_state_and_waits_for_changes() {
        let sent_at = Instant::now();
        let fresh = |status| Some((status, sent_at + Duration::from_millis(1)));
        let playing = Some(MediaStatus::Playing);
        let paused = Some(MediaStatus::Paused);
        assert_eq!(
            media_result(playing, fresh(MediaStatus::Playing), sent_at, false),
            None
        );
        assert_eq!(
            media_result(playing, fresh(MediaStatus::Paused), sent_at, false),
            Some(ControlStatus::MediaPaused)
        );
        assert_eq!(
            media_result(paused, fresh(MediaStatus::Playing), sent_at, false),
            Some(ControlStatus::MediaPlaying)
        );
        assert_eq!(
            media_result(playing, fresh(MediaStatus::Playing), sent_at, true),
            Some(ControlStatus::MediaNoChange)
        );
        assert_eq!(
            media_result(playing, None, sent_at, true),
            Some(ControlStatus::MediaDispatched)
        );
        assert_eq!(
            media_result(playing, fresh(MediaStatus::Stopped), sent_at, true),
            Some(ControlStatus::MediaNoPlayback)
        );
        for stale in [
            MediaStatus::Playing,
            MediaStatus::Paused,
            MediaStatus::Stopped,
        ] {
            let old = Some((stale, sent_at - Duration::from_millis(1)));
            assert_eq!(media_result(playing, old, sent_at, false), None);
            assert_eq!(
                media_result(playing, old, sent_at, true),
                Some(ControlStatus::MediaDispatched)
            );
        }
    }

    /// A port that holds what the board has sent and the app has not read yet.
    #[derive(Default)]
    struct Port {
        arrived: VecDeque<u8>,
        sent: u16,
    }

    impl Port {
        fn arrive(&mut self, message: Message) {
            let mut wire = heapless::Vec::new();
            let version = ProtocolVersion::new(PROTOCOL_MAJOR, PROTOCOL_MINOR);
            encode_message(&message, version, self.sent, &mut wire).expect("encode");
            self.sent += 1;
            self.arrived.extend(wire);
        }
    }

    impl SerialLink for Port {
        type Error = Infallible;

        fn read(&mut self, buf: &mut [u8]) -> Result<usize, Infallible> {
            let n = buf.len().min(self.arrived.len());
            for (to, from) in buf.iter_mut().zip(self.arrived.drain(..n)) {
                *to = from;
            }
            Ok(n)
        }

        fn write(&mut self, buf: &[u8]) -> Result<usize, Infallible> {
            Ok(buf.len())
        }
    }

    /// Holds Buoy for a microphone request that the app reads `busy` after it last found the port
    /// empty, and gives what was answered and how the microphone is left.
    fn microphone_request_read_after(
        busy: Option<Duration>,
        split: bool,
    ) -> (ControlStatus, MicMute) {
        let mut session = Session::with_nonce_source(
            SessionConfig::default(),
            Box::new(FixedNonceSource::new(vec![NONCE])),
        );
        let (mut port, mut manager, mut orchestrator) = (
            Port::default(),
            ConnectionManager::new(),
            Orchestrator::new(),
        );
        session.open(&mut port, &mut manager).expect("open");
        port.arrive(Message::HelloAck(HelloAck {
            device_caps: Capabilities::PRODUCT_IDENTITY_V1
                .union(Capabilities::BUOY_LINK_V1)
                .union(Capabilities::BUOY_DISPLAYS_V1),
            device_id: [7; 16],
            firmware_version: FirmwareVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            nonce_echo: NONCE,
        }));
        port.arrive(Message::Identity(Identity {
            session: NONCE,
            product: 2,
            board: 2,
            hw_rev: None,
            source: IdentitySource::Build,
        }));
        if let Some(busy) = busy {
            session.set_host_instant(Instant::now().checked_sub(busy).expect("uptime"));
        }
        session
            .pump(&mut port, &mut manager, &mut orchestrator)
            .expect("handshake");
        assert!(session.supports_buoy_displays());

        let mic = Arc::new(FakeMicBackend::new().with_device("Mic", FakeMicQuirk::Works));
        let platform = Platform {
            volume: Arc::new(FakeVolumeBackend::new(50)),
            app_volume: Arc::new(FakeAppVolumeBackend::new()),
            mic: mic.clone(),
            synth: Arc::new(FakeInputSynth::new(Ok(()))),
            media: Arc::new(FakeMediaObserver::default()),
            foreground: Arc::new(FakeForeground::default()),
            launch: |_| Ok(()),
        };
        let mut runtime = BuoyRuntime::new(
            platform,
            DisplaySettings {
                hold: Hold::Microphone,
                ..DisplaySettings::DEFAULT
            },
        );
        runtime.connect(NONCE, true, Now::read());
        port.arrive(Message::BuoyControl(Control {
            session: NONCE,
            id: 1,
            kind: ControlKind::Microphone,
        }));
        session.set_host_instant(Instant::now());
        if split {
            let rest = port.arrived.split_off(2);
            session
                .pump(&mut port, &mut manager, &mut orchestrator)
                .expect("partial request");
            port.arrived = rest;
        }
        session
            .pump(&mut port, &mut manager, &mut orchestrator)
            .expect("request");
        for _ in 0..1_000 {
            runtime
                .drive_controls(&mut session, &mut port, Now::read().up, false)
                .expect("drive");
            if let Some(result) = runtime.last_control {
                let devices = runtime.platform.mic.devices().expect("devices");
                return (result.status, devices[0].mute);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no result");
    }

    #[test]
    fn a_request_that_may_be_old_when_it_is_read_changes_nothing() {
        assert_eq!(
            microphone_request_read_after(Some(Duration::from_secs(5)), false),
            (ControlStatus::Unconfirmed, MicMute::Live)
        );
        assert_eq!(
            microphone_request_read_after(Some(Duration::ZERO), false),
            (ControlStatus::MicrophoneMuted, MicMute::Muted)
        );
    }

    #[test]
    fn a_split_request_keeps_the_deadline_from_before_its_first_byte() {
        assert_eq!(
            microphone_request_read_after(Some(Duration::from_secs(5)), true),
            (ControlStatus::Unconfirmed, MicMute::Live)
        );
    }

    #[test]
    fn a_request_without_a_known_arrival_bound_changes_nothing() {
        assert_eq!(
            microphone_request_read_after(None, false),
            (ControlStatus::Unconfirmed, MicMute::Live)
        );
    }
}
