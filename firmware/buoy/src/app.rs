//! Screen, touch and sound state shared by the board and the host simulator.

use crate::gesture::{Gesture, Recognizer};
use crate::link::Event;
use crate::melody::{self, Buzz, Player};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Quiet,
    Awake,
    Tickle,
    Pending,
    NotConfirmed,
    Result(ResultKind),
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
}

#[derive(Clone, Copy)]
struct Tap {
    screen: Screen,
    screen_at: u64,
    alert: Option<Alert>,
    open_agent: Option<u16>,
}

struct Pending {
    id: u32,
    kind: ActionKind,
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
    deferred: Option<ActionKind>,
    pending: Option<Pending>,
    next_id: u32,
    last_touch: u64,
    input: Recognizer,
    player: Player,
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
            deferred: None,
            pending: None,
            next_id: 0,
            last_touch: 0,
            input: Recognizer::new(),
            player: Player::new(),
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
        Picture {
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
        }
    }

    pub fn receive(&mut self, event: Event, now: u64) {
        let message = match event {
            Event::State(link) => {
                self.link = link;
                self.screen = Screen::LivingSea;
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
                self.deferred = None;
                self.pending = None;
                self.sign = None;
                self.player.stop();
                return;
            }
            Event::Data(message) => message,
        };
        match message {
            Message::BuoyUsage(mut usage) => {
                usage.count = usage.count.min(usage.accounts.len() as u8);
                let count = usize::from(usage.count);
                self.account = self.account.min(count.saturating_sub(1));
                self.usage = Some((usage, now));
            }
            Message::BuoyAgents(mut agents) => {
                agents.count = agents.count.min(agents.agents.len() as u8);
                self.agents = Some((agents, now));
            }
            Message::BuoyTime(time) => self.time = time.local.map(|time| (time, now)),
            Message::BuoyAlert(alert) => self.receive_alert(alert, now),
            Message::BuoyResult(result)
                if self.pending.as_ref().is_some_and(|p| p.id == result.id) =>
            {
                self.pending = None;
                self.show(Sign::Result(result.kind), now);
            }
            _ => {}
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
        if self.quiet {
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
        self.sign = None;
        self.player.start(notes, now);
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
        if self.pending.as_ref().is_some_and(|p| now >= p.deadline) {
            self.pending = None;
            self.show(Sign::NotConfirmed, now);
        }
        if self.alert.is_none() && !self.quiet && now.saturating_sub(self.last_touch) >= RETURN_MS {
            self.screen = Screen::LivingSea;
        }
        if let Some(gesture) = self.input.update(touched, now) {
            self.last_touch = now;
            self.on_gesture(gesture, now);
        }
        self.player.poll(now)
    }

    fn on_gesture(&mut self, gesture: Gesture, now: u64) {
        if self.quiet && gesture != Gesture::Hold {
            return;
        }
        if !matches!(self.link, LinkState::Connected(_)) && gesture != Gesture::Hold {
            return;
        }
        match gesture {
            Gesture::Tap => {
                let alert = self.alert.map(|(alert, _)| alert);
                self.tap = Some(Tap {
                    screen: self.screen,
                    screen_at: self.screen_at,
                    alert,
                    open_agent: if alert.is_none() && self.screen == Screen::Agents {
                        self.agent_to_open(now)
                    } else {
                        None
                    },
                });
                self.sign = None;
                self.player.stop();
                if let Some(alert) = alert {
                    if alert.kind != AlertKind::NeedsYou {
                        self.alert = None;
                    } else {
                        self.show(Sign::Pending, now);
                    }
                } else {
                    self.advance(now);
                }
            }
            Gesture::TapSettled => {
                if let Some(alert) = self
                    .tap
                    .take()
                    .and_then(|tap| tap.alert)
                    .filter(|alert| alert.kind == AlertKind::NeedsYou)
                {
                    self.request(ActionKind::OpenAlert(alert.id), now);
                }
            }
            Gesture::DoubleTap => {
                if let Some(tap) = self.tap.take() {
                    self.screen = tap.screen;
                    self.screen_at = tap.screen_at;
                    self.deferred = if let Some(alert) = tap.alert {
                        (alert.kind == AlertKind::NeedsYou)
                            .then_some(ActionKind::OpenAlert(alert.id))
                    } else {
                        self.double_tap(tap.open_agent)
                    };
                }
            }
            Gesture::DoubleSettled => {
                if let Some(action) = self.deferred.take() {
                    self.request(action, now);
                }
            }
            Gesture::TripleTap => {
                self.deferred = None;
                self.show(Sign::Tickle, now);
                self.player.start(melody::TICKLE, now);
            }
            Gesture::Hold => {
                self.tap = None;
                self.deferred = None;
                if let Some((alert, _)) = self
                    .alert
                    .filter(|(alert, _)| alert.kind == AlertKind::NeedsYou)
                {
                    self.request(ActionKind::Later(alert.id), now);
                } else {
                    self.quiet = !self.quiet;
                    if self.quiet {
                        self.alert = None;
                        self.player.stop();
                    } else {
                        self.show(Sign::Awake, now);
                    }
                }
            }
        }
    }

    fn double_tap(&mut self, open_agent: Option<u16>) -> Option<ActionKind> {
        match self.screen {
            Screen::LivingSea => {
                let count = self
                    .usage
                    .map_or(1, |(usage, _)| usize::from(usage.count).max(1));
                self.account = (self.account + 1) % count;
            }
            Screen::Clock => self.show_date = !self.show_date,
            Screen::Agents => return open_agent.map(ActionKind::OpenAgent),
            Screen::AllAccounts => {}
        }
        None
    }

    fn advance(&mut self, now: u64) {
        self.screen_at = now;
        self.screen = match self.screen {
            Screen::LivingSea => Screen::AllAccounts,
            Screen::AllAccounts => Screen::Clock,
            Screen::Clock => Screen::Agents,
            Screen::Agents => Screen::LivingSea,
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

    fn request(&mut self, kind: ActionKind, now: u64) {
        if !matches!(self.link, LinkState::Connected(_)) || self.pending.is_some() {
            return;
        }
        if matches!(kind, ActionKind::OpenAlert(id) | ActionKind::Later(id)
            if self.alert.is_some_and(|(alert, _)| alert.id == id))
        {
            self.alert = None;
            self.player.stop();
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.pending = Some(Pending {
            id: self.next_id,
            kind,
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
        if now < pending.next || now >= pending.deadline {
            return None;
        }
        pending.next = now + RETRY_MS;
        Some(Action {
            session,
            id: pending.id,
            kind: pending.kind,
        })
    }
}
