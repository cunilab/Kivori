//! Projection of the AI service's in-memory state to the Buoy wire link.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};

use kivori_protocol::buoy::{
    self, Account, Action, ActionKind, Agent, AgentState, Agents, Alert, AlertKind, Limit,
    LocalTime, Name, ResultKind, Time, Usage,
};
use kivori_protocol::Message;

use super::clock::Now;
use super::model::{Provider, SessionState, UsageWindow, WindowKind};
use super::service::UsageDto;

const REFRESH_MS: u64 = 1_000;
const REMIND_MS: u64 = 10 * 60_000;
const TRANSIENT_MS: u64 = 4_000;
const EVENT_AGE_MS: u64 = 15_000;
const MAX_ALERTS: usize = 16;

/// Native-only account projection. File paths and hook settings are omitted at the source.
pub struct Reading {
    pub id: String,
    pub name: String,
    pub provider: Provider,
    pub enabled: bool,
    pub usage: UsageDto,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentKey {
    pub account: String,
    pub session: String,
}

/// Times on the running clock, so reminder and ordering decisions survive wall-clock changes.
pub struct AgentReading {
    pub key: AgentKey,
    pub state: SessionState,
    pub since: u64,
    pub started_at: Option<u64>,
}

#[derive(Default)]
pub struct Snapshot {
    pub accounts: Vec<Reading>,
    pub sessions: Vec<AgentReading>,
}

fn left(window: &UsageWindow) -> Option<u8> {
    let used = window.used_percent;
    if !used.is_finite() {
        return None;
    }
    let left = 100.0 - used.clamp(0.0, 100.0);
    Some(if left > 0.0 && left < 1.0 {
        1
    } else {
        left.floor() as u8
    })
}

fn current(window: &UsageWindow, wall: u64) -> bool {
    window.resets_at.is_none_or(|at| at > wall) && left(window).is_some()
}

fn window_kind(usage: &UsageDto, kind: WindowKind, wall: u64) -> Option<&UsageWindow> {
    usage
        .windows
        .iter()
        .filter(|window| window.kind == kind)
        .min_by_key(|window| {
            (
                !current(window, wall),
                left(window).unwrap_or(u8::MAX),
                Reverse(window.resets_at),
            )
        })
}

fn headline(usage: &UsageDto, wall: u64) -> Option<&UsageWindow> {
    let best = |choose_main| {
        usage
            .windows
            .iter()
            .filter(|window| {
                current(window, wall)
                    && if choose_main {
                        matches!(window.kind, WindowKind::Weekly | WindowKind::FiveHour)
                    } else {
                        window.kind == WindowKind::Other
                    }
            })
            .min_by_key(|window| (left(window).unwrap_or(u8::MAX), Reverse(window.resets_at)))
    };
    best(true).or_else(|| best(false))
}

fn limits(reading: &Reading, wall: u64) -> Account {
    let usage = &reading.usage;
    let stale = usage.stale
        || usage.problem.is_some()
        || usage
            .windows
            .iter()
            .any(|window| window.resets_at.is_some_and(|at| at <= wall));
    let limit = |window: Option<&UsageWindow>, missing| {
        let Some(window) = window.filter(|_| reading.enabled) else {
            return missing;
        };
        if window.resets_at.is_some_and(|at| at <= wall) {
            return Limit::Passed;
        }
        let Some(left) = left(window) else {
            return Limit::Unknown;
        };
        let age = window
            .resets_at
            .map_or(u64::from(u16::MAX), |at| at.saturating_sub(wall));
        let valid_ms = age.min(u64::from(u16::MAX)) as u16;
        if stale {
            Limit::Stale { left, valid_ms }
        } else {
            Limit::Fresh { left, valid_ms }
        }
    };
    Account {
        name: Name::default(),
        week: limit(window_kind(usage, WindowKind::Weekly, wall), Limit::Unknown),
        five_hours: limit(
            window_kind(usage, WindowKind::FiveHour, wall),
            Limit::Absent,
        ),
        headline: limit(headline(usage, wall), Limit::Unknown),
    }
}

fn display_name(reading: &Reading, accounts: &[Reading]) -> Name {
    let provider = match reading.provider {
        Provider::Claude => "Claude",
        Provider::Codex => "Codex",
    };
    if accounts
        .iter()
        .filter(|other| other.provider == reading.provider)
        .count()
        > 1
    {
        Name::from_text(&format!("{provider} {}", reading.name))
    } else {
        Name::from_text(provider)
    }
}

fn state(state: SessionState) -> (u8, AgentState) {
    match state {
        SessionState::NeedsYou => (0, AgentState::NeedsYou),
        SessionState::Failed => (1, AgentState::Failed),
        SessionState::Working => (2, AgentState::Working),
        SessionState::Finished => (3, AgentState::Finished),
        SessionState::Idle => (4, AgentState::Idle),
    }
}

#[derive(Clone)]
struct Notice {
    name: Name,
    kind: AlertKind,
    target: Option<(AgentKey, u64)>,
    expires: u64,
}

struct Current {
    notice: Notice,
    id: u32,
    shown_until: u64,
    seen: bool,
}

impl Current {
    fn wire(&self, session: u32, kind: AlertKind) -> Message {
        Message::BuoyAlert(Alert {
            session,
            id: self.id,
            kind,
            name: self.notice.name,
        })
    }
}

#[derive(Clone, Copy)]
struct KnownWindow {
    resets_at: Option<u64>,
    low: bool,
}

/// Per-device sender. Host-side observations and reminders survive loss of that device's link.
#[derive(Default)]
pub struct Host {
    session: Option<u32>,
    next_refresh: u64,
    agent_handles: HashMap<AgentKey, u16>,
    next_handle: u16,
    agents: HashMap<AgentKey, (SessionState, u64)>,
    observed: bool,
    windows: HashMap<(String, WindowKind), KnownWindow>,
    /// The state start identifies which request is being postponed. `None` means opened.
    settled: HashMap<AgentKey, (u64, Option<u64>)>,
    notices: VecDeque<Notice>,
    current: Option<Current>,
    next_alert: u32,
    last_result: Option<buoy::Result>,
}

impl Host {
    pub fn disconnect(&mut self) {
        self.session = None;
        self.agent_handles.clear();
        self.next_handle = 0;
        self.current = None;
        self.last_result = None;
    }

    #[must_use]
    pub fn due(&self, session: u32, now: u64) -> bool {
        self.session != Some(session) || now >= self.next_refresh
    }

    pub fn refresh(
        &mut self,
        session: u32,
        snapshot: &Snapshot,
        now: Now,
        local: Option<LocalTime>,
    ) -> Vec<Message> {
        if self.session != Some(session) {
            self.disconnect();
            self.session = Some(session);
        }
        self.next_refresh = now.up + REFRESH_MS;
        let mut usage = Usage {
            session,
            ..Usage::default()
        };
        let mut names = HashMap::new();
        for (index, reading) in snapshot.accounts.iter().enumerate() {
            let name = display_name(reading, &snapshot.accounts);
            names.insert(reading.id.as_str(), name);
            if let Some(row) = usage.accounts.get_mut(index) {
                *row = Account {
                    name,
                    ..limits(reading, now.wall)
                };
                usage.count += 1;
            }
            self.observe_windows(reading, name, now);
        }
        self.windows
            .retain(|(account, _), _| names.contains_key(account.as_str()));

        let mut rows: Vec<_> = snapshot
            .sessions
            .iter()
            .filter_map(|agent| {
                names
                    .get(agent.key.account.as_str())
                    .copied()
                    .map(|name| (agent, name))
            })
            .collect();
        rows.sort_by_key(|(agent, _)| (state(agent.state).0, Reverse(agent.since)));
        let agents = self.project_agents(&rows, session, now.up);
        let mut messages = vec![
            Message::BuoyUsage(usage),
            Message::BuoyAgents(agents),
            Message::BuoyTime(Time { session, local }),
        ];
        self.refresh_alerts(&rows, session, now.up, &mut messages);
        messages
    }

    fn project_agents(&mut self, rows: &[(&AgentReading, Name)], session: u32, now: u64) -> Agents {
        let mut agents = Agents {
            session,
            total: rows.len().min(usize::from(u16::MAX)) as u16,
            ..Agents::default()
        };
        let mut states = HashMap::new();
        for (index, &(agent, name)) in rows.iter().enumerate() {
            let observation = (agent.state, agent.since);
            states.insert(agent.key.clone(), observation);
            if self.observed
                && agent.state == SessionState::Finished
                && now.saturating_sub(agent.since) < EVENT_AGE_MS
                && self.agents.get(&agent.key) != Some(&observation)
            {
                self.queue(name, AlertKind::Finished, now);
            }
            if let Some(row) = agents.agents.get_mut(index) {
                let id = *self
                    .agent_handles
                    .entry(agent.key.clone())
                    .or_insert_with(|| {
                        self.next_handle = self.next_handle.saturating_add(1);
                        if self.next_handle == u16::MAX {
                            0
                        } else {
                            self.next_handle
                        }
                    });
                let minutes = now.saturating_sub(agent.started_at.unwrap_or(agent.since)) / 60_000;
                *row = Agent {
                    name,
                    id,
                    state: state(agent.state).1,
                    minutes: minutes.min(255) as u8,
                };
                agents.count += 1;
            }
        }
        self.observed = true;
        self.agents = states;
        self.agent_handles
            .retain(|key, _| self.agents.contains_key(key));
        self.settled.retain(|key, (since, _)| {
            self.agents.get(key) == Some(&(SessionState::NeedsYou, *since))
        });
        agents
    }

    fn observe_windows(&mut self, reading: &Reading, name: Name, now: Now) {
        if !reading.enabled {
            self.windows
                .retain(|(account, _), _| account != &reading.id);
            return;
        }
        if reading.usage.stale || reading.usage.problem.is_some() {
            return;
        }
        let mut reset = false;
        let mut low = false;
        for kind in [WindowKind::Weekly, WindowKind::FiveHour, WindowKind::Other] {
            let window = if kind == WindowKind::Other {
                headline(&reading.usage, now.wall).filter(|window| window.kind == kind)
            } else {
                window_kind(&reading.usage, kind, now.wall)
            };
            let Some(window) = window.filter(|window| current(window, now.wall)) else {
                continue;
            };
            let key = (reading.id.clone(), kind);
            let next = KnownWindow {
                resets_at: window.resets_at,
                low: left(window).is_some_and(|left| left <= 20),
            };
            let old = self.windows.insert(key, next);
            let rolled = old
                .and_then(|old| old.resets_at)
                .is_some_and(|at| at <= now.wall && next.resets_at.is_some_and(|next| next > at));
            reset |= rolled;
            low |= next.low && (rolled || !old.is_some_and(|old| old.low));
        }
        if reset {
            self.queue(name, AlertKind::LimitReset, now.up);
        }
        if low {
            self.queue(name, AlertKind::UsageLow, now.up);
        }
    }

    fn queue(&mut self, name: Name, kind: AlertKind, now: u64) {
        if self.notices.len() == MAX_ALERTS {
            self.notices.pop_front();
        }
        self.notices.push_back(Notice {
            name,
            kind,
            target: None,
            expires: now + EVENT_AGE_MS,
        });
    }

    fn pending(&self, key: &AgentKey, since: u64, now: u64) -> bool {
        self.agents.get(key) == Some(&(SessionState::NeedsYou, since))
            && self.settled.get(key).is_none_or(|&(last, until)| {
                last != since || until.is_some_and(|until| until <= now)
            })
    }

    fn refresh_alerts(
        &mut self,
        rows: &[(&AgentReading, Name)],
        session: u32,
        now: u64,
        result: &mut Vec<Message>,
    ) {
        let need = rows
            .iter()
            .find(|(agent, _)| self.pending(&agent.key, agent.since, now));
        let end = self
            .current
            .as_ref()
            .is_some_and(|current| match &current.notice.target {
                Some((key, since)) => !self.pending(key, *since, now),
                None => current.shown_until <= now || need.is_some(),
            });
        if end {
            if let Some(current) = self.current.take() {
                result.push(current.wire(session, AlertKind::Cleared));
            }
        }
        if self.current.is_none() {
            let next = if let Some((agent, name)) = need {
                Some(Notice {
                    name: *name,
                    kind: AlertKind::NeedsYou,
                    target: Some((agent.key.clone(), agent.since)),
                    expires: u64::MAX,
                })
            } else {
                while self.notices.front().is_some_and(|next| next.expires <= now) {
                    self.notices.pop_front();
                }
                self.notices.pop_front()
            };
            if let Some(notice) = next {
                self.next_alert = self.next_alert.wrapping_add(1).max(1);
                self.current = Some(Current {
                    notice,
                    id: self.next_alert,
                    shown_until: now + TRANSIENT_MS,
                    seen: false,
                });
            }
        }
        if let Some(current) = &self.current {
            // An outstanding need renews its lease. The device acknowledges retries without playing a tune again.
            if current.notice.kind == AlertKind::NeedsYou || !current.seen {
                result.push(current.wire(session, current.notice.kind));
            }
        }
    }

    /// Handles one validated request. The caller supplies a focus operation without agent control.
    pub fn action(
        &mut self,
        action: Action,
        now: u64,
        open: impl FnOnce() -> ResultKind,
    ) -> Option<buoy::Result> {
        if Some(action.session) != self.session {
            return None;
        }
        if let ActionKind::Seen(id) = action.kind {
            if let Some(current) = self.current.as_mut().filter(|current| current.id == id) {
                current.seen = true;
            }
            return None;
        }
        if let Some(result) = self.last_result {
            if action.id <= result.id {
                return (action.id == result.id).then_some(result);
            }
        }
        let target = match action.kind {
            ActionKind::OpenAlert(id) | ActionKind::Later(id) => self
                .current
                .as_ref()
                .filter(|current| current.id == id)
                .and_then(|current| current.notice.target.clone()),
            ActionKind::OpenAgent(id) if id != 0 => {
                self.agent_handles.iter().find_map(|(key, handle)| {
                    if *handle != id {
                        return None;
                    }
                    self.agents.get(key).map(|(_, since)| (key.clone(), *since))
                })
            }
            _ => None,
        };
        let kind = if let Some((key, since)) =
            target.filter(|(key, since)| self.pending(key, *since, now))
        {
            let later = matches!(action.kind, ActionKind::Later(_));
            let result = if later {
                ResultKind::RemindLater
            } else {
                open()
            };
            let retry = match result {
                ResultKind::RemindLater => Some(now + REMIND_MS),
                ResultKind::Unavailable => Some(now + TRANSIENT_MS),
                _ => None,
            };
            self.settled.insert(key, (since, retry));
            result
        } else {
            ResultKind::Unavailable
        };
        let result = buoy::Result {
            session: action.session,
            id: action.id,
            kind,
        };
        self.last_result = Some(result);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_and_expires_windows_like_the_preview() {
        let mut reading = account();
        reading.usage.windows = vec![UsageWindow {
            kind: WindowKind::Weekly,
            label: None,
            used_percent: 99.5,
            resets_at: Some(2000),
            window_minutes: None,
        }];
        assert_eq!(
            limits(&reading, 1000).week,
            Limit::Fresh {
                left: 1,
                valid_ms: 1000
            }
        );
        assert_eq!(limits(&reading, 1000).five_hours, Limit::Absent);
        assert_eq!(limits(&reading, 2000).week, Limit::Passed);
        assert_eq!(limits(&reading, 2000).headline, Limit::Unknown);
    }

    #[test]
    fn later_survives_reconnect_and_open_retries_cannot_focus_twice() {
        let mut host = Host::default();
        let snap = Snapshot {
            accounts: vec![account()],
            sessions: vec![AgentReading {
                key: AgentKey {
                    account: "a".into(),
                    session: "agent".into(),
                },
                state: SessionState::NeedsYou,
                since: 1,
                started_at: Some(1),
            }],
        };
        let at = |up| Now { up, wall: up };
        let first = host.refresh(10, &snap, at(1), None);
        let get_alert = |messages: &[Message]| {
            messages.iter().find_map(|m| match m {
                Message::BuoyAlert(a) if a.kind == AlertKind::NeedsYou => Some(*a),
                _ => None,
            })
        };
        let alert = get_alert(&first).unwrap();
        let later = Action {
            session: 10,
            id: 1,
            kind: ActionKind::Later(alert.id),
        };
        assert_eq!(
            host.action(later, 1, || panic!("later never opens"))
                .unwrap()
                .kind,
            ResultKind::RemindLater
        );
        host.disconnect();
        assert!(get_alert(&host.refresh(11, &snap, at(600_000), None)).is_none());
        let alert = get_alert(&host.refresh(11, &snap, at(600_001), None)).unwrap();
        let open = Action {
            session: 11,
            id: 1,
            kind: ActionKind::OpenAlert(alert.id),
        };
        assert_eq!(
            host.action(open, 600_001, || ResultKind::KivoriOpened)
                .unwrap()
                .kind,
            ResultKind::KivoriOpened
        );
        assert_eq!(
            host.action(open, 600_200, || panic!("duplicate action"))
                .unwrap()
                .kind,
            ResultKind::KivoriOpened
        );
    }

    fn account() -> Reading {
        Reading {
            id: "a".into(),
            name: "Claude".into(),
            provider: Provider::Claude,
            enabled: true,
            usage: UsageDto {
                windows: vec![],
                read_at: Some(1),
                problem: None,
                stale: false,
                reading: false,
            },
        }
    }
}
