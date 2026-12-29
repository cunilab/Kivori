//! Screen, touch and sound state shared by the board and the host simulator.

use crate::gesture::{Gesture, Recognizer, TAP_WINDOW_MS};
use crate::link::Event;
use crate::melody::{self, Buzz, Player};
use kivori_protocol::buoy::displays::{
    ClockFace, Control, ControlKind, ControlStatus, Display, DisplaySettings, Hold, Load, Media,
    MediaState, UsageDetail, UsageDetails, UsageFace, Welcome,
};
pub use kivori_protocol::buoy::screen::Notice as Sign;
use kivori_protocol::buoy::{
    Action, ActionKind, AgentState, Agents, Alert, AlertKind, LocalTime, ResultKind, Usage,
};
use kivori_protocol::Message;

const DATA_MS: u64 = 3_000;
const SIGN_MS: u64 = 1_800;
const ALERT_MS: u64 = 4_000;
const RETURN_MS: u64 = 60_000;
const RESULT_MS: u64 = 3_000;
const RETRY_MS: u64 = 500;
const PAGE_MS: u64 = 4_000;
const FOCUS_MS: u64 = 25 * 60_000;
const SLIDE_MS: u64 = 105;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkState {
    #[default]
    Waiting,
    Connected(u32),
    Closed,
    Sleeping,
    UpdateApp,
    UpdateBuoy,
    Updating,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    LivingSea,
    AllAccounts,
    Clock,
    Agents,
    SeaA,
    Rings,
    FuelDial,
    Forecast,
    Hands,
    ClockWithUsage,
    Focus,
    Music,
    Load,
}

impl Screen {
    const fn display(self) -> Display {
        match self {
            Self::LivingSea
            | Self::AllAccounts
            | Self::SeaA
            | Self::Rings
            | Self::FuelDial
            | Self::Forecast => Display::Usage,
            Self::Clock | Self::Hands | Self::ClockWithUsage => Display::Clock,
            Self::Agents => Display::Agents,
            Self::Focus => Display::Focus,
            Self::Music => Display::Music,
            Self::Load => Display::Load,
        }
    }

    const fn for_display(display: Display, settings: DisplaySettings) -> Self {
        match display {
            Display::Usage => match settings.usage_face {
                UsageFace::LivingSeaB => Self::LivingSea,
                UsageFace::LivingSeaA => Self::SeaA,
                UsageFace::Rings => Self::Rings,
                UsageFace::FuelDial => Self::FuelDial,
                UsageFace::AllAccounts => Self::AllAccounts,
                UsageFace::WillItLast => Self::Forecast,
            },
            Display::Clock => match settings.clock_face {
                ClockFace::Digital => Self::Clock,
                ClockFace::Hands => Self::Hands,
                ClockFace::ClockWithUsage => Self::ClockWithUsage,
            },
            Display::Agents => Self::Agents,
            Display::Focus => Self::Focus,
            Display::Music => Self::Music,
            Display::Load => Self::Load,
        }
    }
}

/// Everything needed to draw, taken as a small copy before starting the display transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub link: LinkState,
    pub screen: Screen,
    pub account: usize,
    pub page: usize,
    pub show_date: bool,
    pub usage: Usage,
    pub has_usage: bool,
    pub agents: Option<Agents>,
    pub time: Option<LocalTime>,
    pub alert: Option<Alert>,
    pub sign: Option<Sign>,
    pub extras: Extras,
    pub motion: TouchMotion,
}

/// What a picture shows on top. Drawing and touch both take it from [`Picture::layer`], so a touch
/// cannot be for something that another thing covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// A passing sign, over everything else.
    Sign(Sign),
    /// The plain screen that says there is no link.
    Offline,
    Welcome(Welcome),
    Alert(Alert),
    Display(Screen),
}

impl Picture {
    pub fn layer(&self) -> Layer {
        if let Some(sign @ (Sign::FocusDone | Sign::FocusReset)) = self.sign {
            return Layer::Sign(sign);
        }
        let connected = matches!(self.link, LinkState::Connected(_));
        // Without the link only a running or paused focus timer is left to show.
        if !connected && !self.extras.focus.started {
            return Layer::Offline;
        }
        if let Some(sign) = self.sign {
            Layer::Sign(sign)
        } else if !connected {
            Layer::Display(Screen::Focus)
        } else if let Some(welcome) = self.extras.welcome {
            Layer::Welcome(welcome)
        } else if let Some(alert) = self.alert {
            Layer::Alert(alert)
        } else {
            Layer::Display(self.screen)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchMotion {
    #[default]
    Still,
    Nudge,
    Slide(i32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub detail: UsageDetail,
    pub twelve_hour: bool,
    pub focus: Focus,
    pub music: Option<Media>,
    pub music_level: u8,
    pub load: Option<Load>,
    pub memory: bool,
    pub welcome: Option<Welcome>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub seconds: u16,
    pub running: bool,
    /// There is a timer to show on a powered board without the host.
    pub started: bool,
}

struct Timer {
    remaining: u64,
    ends: Option<u64>,
}

impl Timer {
    const fn new() -> Self {
        Self {
            remaining: FOCUS_MS,
            ends: None,
        }
    }

    fn view(&self, now: u64) -> Focus {
        Focus {
            seconds: self
                .ends
                .map_or(self.remaining, |end| end.saturating_sub(now))
                .div_ceil(1_000) as u16,
            running: self.ends.is_some(),
            started: self.ends.is_some() || self.remaining != FOCUS_MS,
        }
    }

    fn toggle(&mut self, now: u64) {
        if let Some(end) = self.ends.take() {
            self.remaining = end.saturating_sub(now);
        } else {
            if self.remaining == 0 {
                self.remaining = FOCUS_MS;
            }
            self.ends = Some(now + self.remaining);
        }
    }

    fn finished(&mut self, now: u64) -> bool {
        if self.ends.is_some_and(|end| now >= end) {
            self.ends = None;
            self.remaining = 0;
            true
        } else {
            false
        }
    }
}

struct DisplayData {
    settings: DisplaySettings,
    active: bool,
    ready: bool,
    twelve_hour: bool,
    usage_seq: Option<u16>,
    details: Option<UsageDetails>,
    media: Option<(Media, u64)>,
    peak: Option<(u8, u64)>,
    load: Option<(Load, u64)>,
    memory: bool,
    welcome: Option<(Welcome, u64)>,
    last_welcome: Option<u32>,
    timer: Timer,
}

impl DisplayData {
    const fn new() -> Self {
        Self {
            settings: DisplaySettings::DEFAULT,
            active: false,
            ready: false,
            twelve_hour: false,
            usage_seq: None,
            details: None,
            media: None,
            peak: None,
            load: None,
            memory: false,
            welcome: None,
            last_welcome: None,
            timer: Timer::new(),
        }
    }

    fn music_level(&self, now: u64) -> u8 {
        const FALL_MS: u64 = 396;
        self.peak.map_or(0, |(peak, at)| {
            let elapsed = now.saturating_sub(at) / 33 * 33;
            (u64::from(peak) * FALL_MS.saturating_sub(elapsed) / FALL_MS) as u8
        })
    }

    fn first(&self) -> Screen {
        self.settings
            .order
            .into_iter()
            .find(|&display| self.settings.shows(display))
            .map_or(Screen::LivingSea, |display| {
                Screen::for_display(display, self.settings)
            })
    }

    fn advance(&self, screen: Screen) -> Screen {
        let order = self.settings.order;
        let index = order
            .iter()
            .position(|&display| display == screen.display())
            .unwrap_or(0);
        for offset in 1..=order.len() {
            let display = order[(index + offset) % order.len()];
            if self.settings.shows(display) {
                return Screen::for_display(display, self.settings);
            }
        }
        self.first()
    }
}

#[derive(Clone, Copy)]
enum Request {
    Agent(ActionKind),
    Control(ControlKind),
}

/// What a double tap does once no third tap can follow.
#[derive(Clone, Copy)]
enum Deferred {
    Request(Request),
    Focus,
    NextAccount,
    Date,
    Memory,
}

/// What the finger came down on.
#[derive(Clone, Copy)]
struct Contact {
    held: Held,
    /// The agent that the Agents display was asking for.
    open_agent: Option<u16>,
}

/// What a hold would do, as it stood when the finger came down.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Held {
    link: LinkState,
    layer: Layer,
    hold: Hold,
    /// Saved settings are in, so the PC can be asked.
    ready: bool,
}

/// The first tap of a burst: what it was for.
#[derive(Clone, Copy)]
struct Tap {
    layer: Layer,
    open_agent: Option<u16>,
}

struct Pending {
    id: u32,
    request: Request,
    deadline: u64,
    next: u64,
}

pub struct App {
    link: LinkState,
    screen: Screen,
    account: usize,
    screen_at: u64,
    show_date: bool,
    usage: Option<(Usage, u64)>,
    agents: Option<(Agents, u64)>,
    time: Option<(LocalTime, u64)>,
    alert: Option<(Alert, u64)>,
    /// Latest notice and whether the host explicitly cleared it. A local dismissal only hides it.
    latest_alert: Option<(u32, bool)>,
    seen: Option<u32>,
    quiet: bool,
    sign: Option<(Sign, u64)>,
    tap: Option<Tap>,
    contact: Option<Contact>,
    deferred: Option<Deferred>,
    pending: Option<Pending>,
    next_id: u32,
    last_touch: u64,
    input: Recognizer,
    player: Player,
    displays: DisplayData,
    nudged: bool,
    slide_at: Option<u64>,
    focus_done_pending: bool,
    settled_taps: u32,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            link: LinkState::Waiting,
            screen: Screen::LivingSea,
            account: 0,
            screen_at: 0,
            show_date: false,
            usage: None,
            agents: None,
            time: None,
            alert: None,
            latest_alert: None,
            seen: None,
            quiet: false,
            sign: None,
            tap: None,
            contact: None,
            deferred: None,
            pending: None,
            next_id: 0,
            last_touch: 0,
            input: Recognizer::new(),
            player: Player::new(),
            displays: DisplayData::new(),
            nudged: false,
            slide_at: None,
            focus_done_pending: false,
            settled_taps: 0,
        }
    }

    pub fn picture(&self, now: u64) -> Picture {
        let usage = self
            .usage
            .filter(|&(_, at)| now.saturating_sub(at) < DATA_MS);
        let mut readings = usage.map_or_else(Usage::default, |(mut usage, at)| {
            let age = now.saturating_sub(at) as u32;
            for account in &mut usage.accounts[..usize::from(usage.count)] {
                account.week = account.week.at(age);
                account.five_hours = account.five_hours.at(age);
                account.headline = account.headline.at(age);
            }
            usage
        });
        // The nonce has no visual meaning and must not invalidate the frame cache.
        readings.session = 0;
        let agents = self
            .agents
            .filter(|&(_, at)| now.saturating_sub(at) < DATA_MS)
            .map(|(agents, _)| agents);
        let rows = match self.screen {
            Screen::AllAccounts => readings.count,
            Screen::Agents => agents.map_or(0, |agents| agents.count),
            _ => 0,
        };
        let pages = u64::from(rows).div_ceil(3).max(1);
        let page = (now.saturating_sub(self.screen_at) / PAGE_MS % pages) as usize;
        let mut picture = Picture {
            link: self.link,
            screen: self.screen,
            account: self.account,
            page,
            show_date: self.show_date,
            usage: readings,
            has_usage: usage.is_some(),
            agents,
            time: self
                .time
                .filter(|&(_, at)| now.saturating_sub(at) < DATA_MS)
                .map(|(time, _)| time),
            alert: self.alert.map(|(alert, _)| alert),
            sign: if self.quiet {
                Some(Sign::Quiet)
            } else {
                self.sign.map(|(sign, _)| sign)
            },
            extras: Extras {
                detail: usage
                    .and(self.displays.details)
                    .map_or_else(UsageDetail::default, |details| {
                        details.accounts[self.account]
                    }),
                twelve_hour: self.displays.twelve_hour,
                focus: if self.screen == Screen::Focus
                    || !matches!(self.link, LinkState::Connected(_))
                {
                    self.displays.timer.view(now)
                } else {
                    Focus::default()
                },
                music: self
                    .displays
                    .media
                    .filter(|(_, at)| now.saturating_sub(*at) < DATA_MS)
                    .map(|(media, _)| Media {
                        session: 0,
                        ..media
                    }),
                music_level: 0,
                load: self
                    .displays
                    .load
                    .filter(|(_, at)| now.saturating_sub(*at) < DATA_MS)
                    .map(|(load, _)| Load { session: 0, ..load }),
                memory: self.displays.memory,
                welcome: self.displays.welcome.map(|(welcome, _)| welcome),
            },
            motion: if self.nudged {
                TouchMotion::Nudge
            } else if let Some(start) = self
                .slide_at
                .filter(|at| now.saturating_sub(*at) < SLIDE_MS)
            {
                TouchMotion::Slide(if now.saturating_sub(start) < 50 { 7 } else { 3 })
            } else {
                TouchMotion::Still
            },
        };
        if picture.layer() == Layer::Display(Screen::Music)
            && picture
                .extras
                .music
                .is_some_and(|media| media.state == MediaState::Playing)
        {
            picture.extras.music_level = self.displays.music_level(now);
        }
        picture
    }

    pub fn receive(&mut self, event: Event, now: u64) {
        let message = match event {
            Event::State(link) => {
                self.set_link(link, false, now);
                return;
            }
            Event::DisplaysConnected(session) => {
                self.set_link(LinkState::Connected(session), true, now);
                return;
            }
            Event::Usage(usage, seq) => {
                self.displays.usage_seq = Some(seq);
                self.displays.details = None;
                self.receive_usage(usage, now);
                return;
            }
            Event::Data(message) => message,
        };
        match message {
            Message::BuoyUsage(usage) => self.receive_usage(usage, now),
            Message::BuoyAgents(mut agents) => {
                agents.count = agents.count.min(agents.agents.len() as u8);
                self.agents = Some((agents, now));
            }
            Message::BuoyTime(time) => self.time = time.local.map(|time| (time, now)),
            Message::BuoyAlert(alert) if !self.displays.active || self.displays.ready => {
                self.receive_alert(alert, now);
            }
            Message::BuoyResult(result)
                if self.pending.as_ref().is_some_and(|p| {
                    p.id == result.id && matches!(p.request, Request::Agent(_))
                }) =>
            {
                self.pending = None;
                self.show(Sign::Result(result.kind), now);
            }
            Message::BuoySettings(preferences) if preferences.settings.valid() => {
                self.apply_settings(preferences.settings, preferences.twelve_hour, now);
            }
            Message::BuoyUsageDetails(details)
                if self.displays.usage_seq == Some(details.usage_seq) =>
            {
                self.displays.details = Some(details);
            }
            Message::BuoyMedia(media) if self.displays.settings.shows(Display::Music) => {
                self.displays.media = Some((media, now));
                if media.state != MediaState::Playing {
                    self.displays.peak = None;
                }
            }
            Message::UsageMediaLevel(level) if self.link == LinkState::Connected(level.session) => {
                let picture = self.picture(now);
                if picture.layer() == Layer::Display(Screen::Music)
                    && picture
                        .extras
                        .music
                        .is_some_and(|media| media.state == MediaState::Playing)
                    && level.peak <= 63
                    && level.peak >= picture.extras.music_level
                {
                    self.displays.peak = Some((level.peak, now));
                }
            }
            Message::BuoyLoad(load) if self.displays.settings.shows(Display::Load) => {
                self.displays.load = Some((load, now));
            }
            Message::BuoyWelcome(welcome) => self.receive_welcome(welcome, now),
            Message::BuoyControlResult(result)
                if self.pending.as_ref().is_some_and(|p| p.id == result.id) =>
            {
                self.pending = None;
                self.show(Sign::Control(result.status), now);
            }
            _ => {}
        }
    }

    fn set_link(&mut self, link: LinkState, displays: bool, now: u64) {
        self.link = link;
        self.displays.active = displays;
        self.displays.ready = false;
        self.screen = if self.displays.timer.view(now).started {
            Screen::Focus
        } else if displays {
            self.displays.first()
        } else {
            Screen::LivingSea
        };
        self.account = 0;
        self.screen_at = now;
        self.show_date = false;
        self.usage = None;
        self.agents = None;
        self.time = None;
        self.alert = None;
        self.latest_alert = None;
        self.seen = None;
        self.tap = None;
        self.settled_taps = 0;
        self.nudged = false;
        self.slide_at = None;
        self.deferred = None;
        self.pending = None;
        if self.sign.is_none_or(|(sign, _)| sign != Sign::FocusDone) {
            self.sign = None;
            self.player.stop();
        }
        self.displays.usage_seq = None;
        self.displays.details = None;
        self.displays.media = None;
        self.displays.peak = None;
        self.displays.load = None;
        self.displays.welcome = None;
        self.displays.last_welcome = None;
        self.last_touch = now;
    }

    fn receive_usage(&mut self, mut usage: Usage, now: u64) {
        usage.count = usage.count.min(usage.accounts.len() as u8);
        let count = usize::from(usage.count);
        self.account = self.account.min(count.saturating_sub(1));
        self.usage = Some((usage, now));
    }

    fn apply_settings(&mut self, settings: DisplaySettings, twelve_hour: bool, now: u64) {
        let first = !self.displays.ready;
        self.displays.ready = true;
        self.displays.twelve_hour = twelve_hour;
        if !first && self.displays.settings == settings {
            return;
        }
        let current = self.screen.display();
        let volume_changed = !first && self.displays.settings.volume != settings.volume;
        self.displays.settings = settings;
        self.screen =
            if !settings.shows(current) || (first && !self.displays.timer.view(now).started) {
                self.displays.first()
            } else {
                Screen::for_display(current, settings)
            };
        self.screen_at = now;
        self.last_touch = now;
        self.tap = None;
        self.deferred = None;
        self.nudged = false;
        self.slide_at = None;
        if !settings.welcome || !settings.by_itself {
            self.displays.welcome = None;
        }
        if !settings.by_itself && self.alert.is_some_and(|(alert, _)| usage_popup(alert.kind)) {
            self.alert = None;
            self.player.stop();
        }
        if !settings.shows(Display::Music) {
            self.displays.media = None;
        }
        if !settings.shows(Display::Load) {
            self.displays.load = None;
        }
        if settings.volume == 0 {
            self.player.stop();
        } else if volume_changed && !self.quiet {
            self.play(melody::VOLUME, now);
        }
    }

    fn receive_welcome(&mut self, welcome: Welcome, now: u64) {
        if !self.displays.ready || self.displays.last_welcome == Some(welcome.id) {
            return;
        }
        self.displays.last_welcome = Some(welcome.id);
        let settings = self.displays.settings;
        if settings.by_itself
            && settings.welcome
            && (welcome.finished != 0 || welcome.needs_you != 0)
            && !self.quiet
            && self.displays.timer.ends.is_none()
        {
            self.displays.welcome = Some((welcome, now + ALERT_MS));
        }
    }

    fn receive_alert(&mut self, alert: Alert, now: u64) {
        if self.latest_alert.is_some_and(|(id, _)| alert.id < id) {
            return;
        }
        if alert.kind == AlertKind::Cleared {
            self.latest_alert = Some((alert.id, true));
            if self.alert.is_some_and(|(active, _)| active.id <= alert.id) {
                self.alert = None;
                self.player.stop();
            }
            return;
        }
        self.seen = Some(alert.id);
        if let Some((_, cleared)) = self.latest_alert.filter(|(id, _)| alert.id == *id) {
            if !cleared
                && alert.kind == AlertKind::NeedsYou
                && !self.quiet
                && self.pending.is_none()
            {
                if self.alert.is_none()
                    && self.sign.is_some_and(|(sign, _)| {
                        sign == Sign::NotConfirmed || sign == Sign::Result(ResultKind::Unavailable)
                    })
                {
                    self.sign = None;
                }
                self.alert = Some((alert, now));
            }
            return;
        }
        self.latest_alert = Some((alert.id, false));
        if self.quiet
            || (!self.displays.settings.by_itself && usage_popup(alert.kind))
            || (self.displays.timer.ends.is_some() && alert.kind != AlertKind::NeedsYou)
        {
            return;
        }
        let notes = match alert.kind {
            AlertKind::NeedsYou => melody::NEED,
            AlertKind::Finished => melody::DONE,
            AlertKind::UsageLow => melody::LOW,
            AlertKind::LimitReset => melody::RESET,
            AlertKind::Cleared => return,
        };
        self.alert = Some((alert, now));
        self.displays.welcome = None;
        self.sign = None;
        self.play(notes, now);
    }

    /// Samples the sensor and services the buzzer. No wire I/O or drawing runs here.
    pub fn sample(&mut self, touched: bool, now: u64) -> Option<Buzz> {
        if self.sign.is_some_and(|(_, until)| now >= until) {
            self.sign = None;
        }
        if self.alert.is_some_and(|(alert, at)| {
            let duration = if alert.kind == AlertKind::NeedsYou {
                DATA_MS
            } else {
                ALERT_MS
            };
            now.saturating_sub(at) >= duration
        }) {
            self.alert = None;
        }
        if let Some(pending) = self.pending.as_ref().filter(|p| now >= p.deadline) {
            let sign = if matches!(pending.request, Request::Control(ControlKind::PlayPause)) {
                Sign::Control(ControlStatus::MediaNoReply)
            } else {
                Sign::NotConfirmed
            };
            self.pending = None;
            self.show(sign, now);
        }
        if self.displays.welcome.is_some_and(|(_, until)| now >= until) {
            self.displays.welcome = None;
        }
        if self.displays.timer.finished(now) {
            self.focus_done_pending = !self.quiet;
            self.last_touch = now;
        }
        if self.focus_done_pending && self.alert.is_none() && self.sign.is_none() {
            self.focus_done_pending = false;
            if !self.quiet {
                self.show(Sign::FocusDone, now);
                self.play(melody::DONE, now);
            }
        }
        // Without the link only the focus timer is ever shown, so going home would leave the
        // screen for one that is not on it, and no touch would reach the timer.
        if matches!(self.link, LinkState::Connected(_))
            && self.alert.is_none()
            && self.sign.is_none()
            && !self.quiet
            && self.displays.welcome.is_none()
            && self.displays.timer.ends.is_none()
            && self.displays.settings.by_itself
            && now.saturating_sub(self.last_touch) >= RETURN_MS
        {
            let home = if self.displays.active {
                self.displays.first()
            } else {
                Screen::LivingSea
            };
            if self.screen != home {
                self.screen = home;
                self.screen_at = now;
            }
        }
        let pressed = self.input.pressing();
        let gesture = self.input.update(touched, now);
        if !pressed && self.input.pressing() {
            let held = self.hold_for(now);
            let open_agent = if held.layer == Layer::Display(Screen::Agents) {
                self.agent_to_open(now)
            } else {
                None
            };
            self.contact = Some(Contact { held, open_agent });
            if self.touch_enabled(now) {
                self.last_touch = now;
                self.slide_at = None;
                self.nudged = self.tap.is_none() && self.deferred.is_none();
            }
        }
        if self
            .input
            .pressing_for(now)
            .is_some_and(|elapsed| elapsed >= TAP_WINDOW_MS)
        {
            self.nudged = false;
        }
        if let Some(gesture) = gesture {
            self.last_touch = now;
            self.on_gesture(gesture, now);
        }
        self.player.poll(now)
    }

    fn hold_for(&self, now: u64) -> Held {
        Held {
            link: self.link,
            layer: self.picture(now).layer(),
            hold: self.displays.settings.hold,
            ready: self.displays.ready,
        }
    }

    fn touch_enabled(&self, now: u64) -> bool {
        !self.quiet
            && (matches!(self.link, LinkState::Connected(_))
                || self.displays.timer.view(now).started)
    }

    fn on_gesture(&mut self, gesture: Gesture, now: u64) {
        if !self.touch_enabled(now) && gesture != Gesture::Hold {
            return;
        }
        match gesture {
            Gesture::Tap => {
                self.tap = self
                    .contact
                    .filter(|contact| contact.held.link == self.link)
                    .map(|contact| Tap {
                        layer: contact.held.layer,
                        open_agent: contact.open_agent,
                    });
                if matches!(
                    self.tap,
                    Some(Tap {
                        layer: Layer::Alert(Alert {
                            kind: AlertKind::NeedsYou,
                            ..
                        }),
                        ..
                    })
                ) {
                    self.player.stop();
                }
            }
            Gesture::TapSettled => {
                self.nudged = false;
                if let Some(tap) = self.tap.take() {
                    self.settled_taps = self.settled_taps.wrapping_add(1);
                    self.settle_tap(tap, now);
                }
            }
            Gesture::DoubleTap => {
                self.nudged = false;
                // Both fingers must have come down on the same thing.
                let second = self.contact.map(|contact| contact.held.layer);
                if let Some(tap) = self.tap.take().filter(|tap| second == Some(tap.layer)) {
                    self.deferred = self.double_tap(tap);
                }
            }
            Gesture::DoubleSettled => match self.deferred.take() {
                Some(Deferred::Request(request)) => self.request(request, now),
                Some(Deferred::Focus) => self.displays.timer.toggle(now),
                Some(Deferred::NextAccount) => {
                    let count = self
                        .usage
                        .map_or(1, |(usage, _)| usize::from(usage.count).max(1));
                    self.account = (self.account + 1) % count;
                }
                Some(Deferred::Date) => self.show_date = !self.show_date,
                Some(Deferred::Memory) => self.displays.memory = !self.displays.memory,
                None => {}
            },
            Gesture::TripleTap => {
                self.nudged = false;
                self.deferred = None;
                self.show(Sign::Tickle, now);
                self.play(melody::TICKLE, now);
            }
            Gesture::Hold => {
                self.nudged = false;
                self.tap = None;
                self.deferred = None;
                // What the finger came down for may be gone, or something new may cover it.
                let held = self.hold_for(now);
                if self.contact.take().map(|contact| contact.held) != Some(held) {
                    return;
                }
                if let Layer::Alert(Alert {
                    kind: AlertKind::NeedsYou,
                    id,
                    ..
                }) = held.layer
                {
                    self.request(Request::Agent(ActionKind::Later(id)), now);
                } else if held.layer == Layer::Display(Screen::Focus) {
                    self.displays.timer = Timer::new();
                    self.focus_done_pending = false;
                    self.show(Sign::FocusReset, now);
                } else if !self.quiet && self.displays.settings.hold != Hold::Quiet {
                    let kind = if self.displays.settings.hold == Hold::Microphone {
                        ControlKind::Microphone
                    } else {
                        ControlKind::Lock
                    };
                    if self.displays.ready {
                        self.request(Request::Control(kind), now);
                    } else {
                        self.show(Sign::Control(ControlStatus::Unavailable), now);
                    }
                } else {
                    self.quiet = !self.quiet;
                    if self.quiet {
                        self.alert = None;
                        self.displays.welcome = None;
                        self.player.stop();
                    } else {
                        self.show(Sign::Awake, now);
                    }
                }
            }
        }
    }

    fn settle_tap(&mut self, tap: Tap, now: u64) {
        let popup = self.alert.is_some() || self.displays.welcome.is_some();
        match tap.layer {
            Layer::Alert(alert) if alert.kind == AlertKind::NeedsYou => {
                self.request(Request::Agent(ActionKind::OpenAlert(alert.id)), now);
            }
            Layer::Alert(alert) => {
                if self.alert.is_some_and(|(active, _)| active.id == alert.id) {
                    self.alert = None;
                    self.player.stop();
                }
            }
            Layer::Welcome(seen) => {
                if self
                    .displays
                    .welcome
                    .is_some_and(|(welcome, _)| welcome.id == seen.id)
                {
                    self.displays.welcome = None;
                    if self.displays.settings.shows(Display::Agents) {
                        self.screen = Screen::Agents;
                        self.screen_at = now;
                        self.slide_at = Some(now);
                        self.alert = None;
                        self.player.stop();
                    }
                }
            }
            // A tap on a sign closes it. What it covers stays as it is.
            Layer::Sign(seen) => {
                if self.sign.is_some_and(|(sign, _)| sign == seen) {
                    self.sign = None;
                    self.player.stop();
                }
            }
            Layer::Display(screen) if !popup && self.screen == screen => {
                self.sign = None;
                self.player.stop();
                self.advance(now);
                if self.screen != screen {
                    self.slide_at = Some(now);
                }
            }
            Layer::Display(_) | Layer::Offline => {}
        }
    }

    /// The effect waits for [`Gesture::DoubleSettled`]: a third tap makes it a tickle instead.
    fn double_tap(&self, tap: Tap) -> Option<Deferred> {
        let screen = match tap.layer {
            Layer::Alert(alert) if alert.kind == AlertKind::NeedsYou => {
                let open = Request::Agent(ActionKind::OpenAlert(alert.id));
                return Some(Deferred::Request(open));
            }
            Layer::Display(screen)
                if self.alert.is_none()
                    && self.displays.welcome.is_none()
                    && self.screen == screen =>
            {
                screen
            }
            _ => return None,
        };
        match screen {
            Screen::LivingSea
            | Screen::SeaA
            | Screen::Rings
            | Screen::FuelDial
            | Screen::Forecast => Some(Deferred::NextAccount),
            Screen::Clock | Screen::Hands | Screen::ClockWithUsage => Some(Deferred::Date),
            Screen::Agents => tap
                .open_agent
                .map(|id| Deferred::Request(Request::Agent(ActionKind::OpenAgent(id)))),
            Screen::Focus => Some(Deferred::Focus),
            Screen::Music => Some(Deferred::Request(Request::Control(ControlKind::PlayPause))),
            Screen::Load => Some(Deferred::Memory),
            Screen::AllAccounts => None,
        }
    }

    fn advance(&mut self, now: u64) {
        self.screen_at = now;
        if self.displays.active
            || self.screen == Screen::Focus && !matches!(self.link, LinkState::Connected(_))
        {
            if matches!(self.link, LinkState::Connected(_)) {
                self.screen = self.displays.advance(self.screen);
            }
            return;
        }
        self.screen = match self.screen {
            Screen::LivingSea => Screen::AllAccounts,
            Screen::AllAccounts => Screen::Clock,
            Screen::Clock => Screen::Agents,
            Screen::Agents => Screen::LivingSea,
            _ => self.displays.first(),
        };
    }

    fn agent_to_open(&self, now: u64) -> Option<u16> {
        let (agents, _) = self
            .agents
            .filter(|(_, at)| now.saturating_sub(*at) < DATA_MS)?;
        agents.agents[..usize::from(agents.count)]
            .iter()
            .find(|agent| agent.state == AgentState::NeedsYou && agent.id != 0)
            .map(|agent| agent.id)
    }

    fn request(&mut self, request: Request, now: u64) {
        if !matches!(self.link, LinkState::Connected(_)) || self.pending.is_some() {
            return;
        }
        if matches!(request, Request::Agent(ActionKind::OpenAlert(id) | ActionKind::Later(id))
            if self.alert.is_some_and(|(alert, _)| alert.id == id))
        {
            self.alert = None;
            self.player.stop();
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.pending = Some(Pending {
            id: self.next_id,
            request,
            deadline: now + RESULT_MS,
            next: now,
        });
        self.show(Sign::Pending, now);
    }

    fn show(&mut self, sign: Sign, now: u64) {
        let duration = if sign == Sign::Pending {
            RESULT_MS
        } else {
            SIGN_MS
        };
        self.sign = Some((sign, now + duration));
    }

    /// Takes the next receipt or request. A lost request or result retries with the same ID.
    pub fn action(&mut self, now: u64) -> Option<Action> {
        let LinkState::Connected(session) = self.link else {
            return None;
        };
        if let Some(alert) = self.seen.take() {
            return Some(Action {
                session,
                id: 0,
                kind: ActionKind::Seen(alert),
            });
        }
        let pending = self.pending.as_mut()?;
        let Request::Agent(kind) = pending.request else {
            return None;
        };
        if now < pending.next || now >= pending.deadline {
            return None;
        }
        pending.next = now + RETRY_MS;
        Some(Action {
            session,
            id: pending.id,
            kind,
        })
    }

    pub fn control(&mut self, now: u64) -> Option<Control> {
        let LinkState::Connected(session) = self.link else {
            return None;
        };
        let pending = self.pending.as_mut()?;
        let Request::Control(kind) = pending.request else {
            return None;
        };
        if now < pending.next || now >= pending.deadline {
            return None;
        }
        // Sent once, unlike an agent request: the PC counts a request's time from when it gets it,
        // so a later copy could be acted on after this board has said "not confirmed".
        pending.next = pending.deadline;
        Some(Control {
            session,
            id: pending.id,
            kind,
        })
    }

    fn play(&mut self, notes: &'static [melody::Note], now: u64) {
        if self.volume() > 0 {
            self.player.start(notes, now);
        }
    }

    pub const fn volume(&self) -> u8 {
        self.displays.settings.volume
    }

    pub fn buzzer_volume(&self) -> u8 {
        if self.sign.is_some_and(|(sign, _)| sign == Sign::FocusDone) {
            self.volume().min(45)
        } else {
            self.volume()
        }
    }

    pub const fn buzzer_output(&self) -> Buzz {
        self.player.output()
    }

    pub const fn brightness(&self) -> u8 {
        self.displays.settings.brightness
    }

    pub const fn settled_taps(&self) -> u32 {
        self.settled_taps
    }

    pub const fn nudged(&self) -> bool {
        self.nudged
    }
}

fn usage_popup(kind: AlertKind) -> bool {
    matches!(kind, AlertKind::UsageLow | AlertKind::LimitReset)
}
