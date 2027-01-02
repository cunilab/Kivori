//! Projection of the AI service's in-memory state to the usage and agent display link.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};

use solmarin_protocol::bobber::{
    self, Account, Action, ActionKind, Agent, AgentState, Agents, Alert, AlertKind, Limit,
    LocalTime, Name, ResultKind, Time, Usage,
};
use solmarin_protocol::Message;

use super::clock::Now;
use super::model::{Provider, SessionState, UsageWindow, WindowKind};
use super::service::UsageDto;

pub mod displays;
pub mod preview;

const REFRESH_MS: u64 = 1_000;
const REMIND_MS: u64 = 10 * 60_000;
const TRANSIENT_MS: u64 = 4_000;
const EVENT_AGE_MS: u64 = 15_000;
const MAX_ALERTS: usize = 16;
const RESET_JITTER_MS: u64 = 2_000;
type Request = (AgentKey, u64);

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

#[derive(Clone, Debug)]
pub struct TestAlert {
    pub id: u64,
    pub account: String,
}

#[derive(Default)]
pub struct Snapshot {
    pub accounts: Vec<Reading>,
    pub sessions: Vec<AgentReading>,
    pub test: Option<TestAlert>,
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

fn same_reset(a: Option<u64>, b: Option<u64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.abs_diff(b) <= RESET_JITTER_MS,
        _ => a == b,
    }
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
                        matches!(
                            window.kind,
                            WindowKind::Weekly
                                | WindowKind::FiveHour
                                | WindowKind::Monthly
                                | WindowKind::Budget
                        )
                    } else {
                        window.kind == WindowKind::Other
                    }
            })
            .min_by(|a, b| {
                let by_usage = if choose_main && a.label.is_some() && b.label.is_some() {
                    b.used_percent.total_cmp(&a.used_percent)
                } else {
                    left(a).cmp(&left(b))
                };
                by_usage.then_with(|| b.resets_at.cmp(&a.resets_at))
            })
    };
    best(true).or_else(|| best(false))
}

fn is_stale(usage: &UsageDto, wall: u64) -> bool {
    usage.stale
        || usage.problem.is_some()
        || usage
            .windows
            .iter()
            .any(|window| window.resets_at.is_some_and(|at| at <= wall))
}

fn alert_window(usage: &UsageDto, kind: WindowKind, wall: u64) -> Option<&UsageWindow> {
    if kind == WindowKind::Other {
        headline(usage, wall).filter(|window| window.kind == kind)
    } else {
        window_kind(usage, kind, wall).filter(|window| current(window, wall))
    }
}

type WindowKey = (WindowKind, Option<String>);

fn alert_windows(reading: &Reading, wall: u64) -> Vec<(WindowKey, &UsageWindow)> {
    let usage = &reading.usage;
    if reading.provider == Provider::Antigravity {
        return usage
            .windows
            .iter()
            .filter(|window| current(window, wall))
            .map(|window| ((window.kind, window.label.clone()), window))
            .collect();
    }
    [
        WindowKind::Weekly,
        WindowKind::FiveHour,
        WindowKind::Other,
        WindowKind::Monthly,
        WindowKind::Budget,
    ]
    .into_iter()
    .filter_map(|kind| alert_window(usage, kind, wall).map(|window| ((kind, None), window)))
    .collect()
}

fn limits(reading: &Reading, wall: u64) -> Account {
    let usage = &reading.usage;
    let stale = is_stale(usage, wall);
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
    let headline = limit(headline(usage, wall), Limit::Unknown);
    let tokens = usage
        .tokens_today
        .filter(|_| !usage.tokens_stale)
        .map(|tokens| tokens.total);
    Account {
        name: Name::default(),
        week: limit(window_kind(usage, WindowKind::Weekly, wall), Limit::Unknown),
        five_hours: limit(
            window_kind(usage, WindowKind::FiveHour, wall),
            Limit::Absent,
        ),
        headline: if reading.enabled && usage.limits_unavailable {
            Limit::Unavailable {
                last: headline.last(),
                tokens,
            }
        } else if reading.enabled && usage.unlimited && !stale {
            tokens.map_or(Limit::Unknown, |tokens| Limit::NoLimit { tokens })
        } else {
            headline
        },
    }
}

fn display_name(reading: &Reading, accounts: &[Reading]) -> Name {
    let provider = match reading.provider {
        Provider::Claude => "Claude",
        Provider::Codex => "Codex",
        Provider::Antigravity => "Antigravity",
        Provider::OpenCode => "OpenCode",
        Provider::Copilot => "Copilot",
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

/// One row of the account list the device is sent.
fn account_row(reading: &Reading, accounts: &[Reading], wall: u64) -> Account {
    Account {
        name: display_name(reading, accounts),
        ..limits(reading, wall)
    }
}

/// The sessions of the accounts in `snapshot` with the account's name, most urgent first.
fn agent_rows(snapshot: &Snapshot) -> Vec<(&AgentReading, Name)> {
    let names: HashMap<&str, Name> = snapshot
        .accounts
        .iter()
        .map(|reading| {
            (
                reading.id.as_str(),
                display_name(reading, &snapshot.accounts),
            )
        })
        .collect();
    let mut rows: Vec<_> = snapshot
        .sessions
        .iter()
        .filter_map(|agent| {
            names
                .get(agent.key.account.as_str())
                .map(|&name| (agent, name))
        })
        .collect();
    rows.sort_by_key(|(agent, _)| (state(agent.state).0, Reverse(agent.since)));
    rows
}

/// One row of the agent list. `id` names a request that a tap can open, or is zero.
fn agent_row(agent: &AgentReading, name: Name, id: u16, now: u64) -> Agent {
    let minutes = now.saturating_sub(agent.started_at.unwrap_or(agent.since)) / 60_000;
    Agent {
        name,
        id,
        state: state(agent.state).1,
        minutes: minutes.min(255) as u8,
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

enum Subject {
    Agent(Request),
    Test(u64),
    Usage {
        account: String,
        windows: Vec<(WindowKey, Option<u64>)>,
    },
}

struct Notice {
    name: Name,
    kind: AlertKind,
    subject: Subject,
}

impl Notice {
    fn still_true(&self, snapshot: &Snapshot, wall: u64) -> bool {
        match &self.subject {
            Subject::Agent((key, since)) => {
                let expected = if self.kind == AlertKind::NeedsYou {
                    SessionState::NeedsYou
                } else {
                    SessionState::Finished
                };
                snapshot.sessions.iter().any(|agent| {
                    agent.key == *key && agent.since == *since && agent.state == expected
                })
            }
            Subject::Test(id) => snapshot.test.as_ref().is_some_and(|test| test.id == *id),
            Subject::Usage { account, windows } => snapshot.accounts.iter().any(|reading| {
                reading.id == *account
                    && reading.enabled
                    && !is_stale(&reading.usage, wall)
                    && alert_windows(reading, wall)
                        .into_iter()
                        .any(|(key, window)| {
                            windows.iter().any(|(wanted, reset)| {
                                *wanted == key && same_reset(window.resets_at, *reset)
                            }) && (self.kind == AlertKind::LimitReset
                                || left(window).is_some_and(|left| left <= 20))
                        })
            }),
        }
    }
}

struct Current {
    notice: Notice,
    id: u32,
    shown_until: u64,
    seen: bool,
}

impl Current {
    fn wire(&self, session: u32, kind: AlertKind) -> Message {
        Message::BobberAlert(Alert {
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
    used: bool,
    low: bool,
}

/// Per-device sender. Host-side observations and reminders survive loss of that device's link.
#[derive(Default)]
pub struct Host {
    session: Option<u32>,
    next_refresh: u64,
    agent_handles: HashMap<Request, u16>,
    alert_handles: HashMap<Request, u32>,
    next_handle: u16,
    agents: HashMap<AgentKey, (SessionState, u64)>,
    observed: bool,
    windows: HashMap<(String, WindowKey), KnownWindow>,
    /// The state start identifies which request is being postponed. `None` means opened.
    settled: HashMap<AgentKey, (u64, Option<u64>)>,
    notices: VecDeque<Notice>,
    current: Option<Current>,
    next_alert: u32,
    opening: Option<(Action, Request)>,
    last_result: Option<bobber::Result>,
}

impl Host {
    pub fn disconnect(&mut self) {
        self.session = None;
        self.agent_handles.clear();
        self.alert_handles.clear();
        self.next_handle = 0;
        self.current = None;
        self.opening = None;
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
        for (index, reading) in snapshot.accounts.iter().enumerate() {
            if let Some(row) = usage.accounts.get_mut(index) {
                *row = account_row(reading, &snapshot.accounts, now.wall);
                usage.count += 1;
            }
            self.observe_windows(reading, display_name(reading, &snapshot.accounts), now);
        }
        self.windows.retain(|(account, _), _| {
            snapshot
                .accounts
                .iter()
                .any(|reading| reading.id == *account)
        });

        let rows = agent_rows(snapshot);
        let agents = self.project_agents(&rows, session, now.up);
        let mut messages = vec![
            Message::BobberUsage(usage),
            Message::BobberAgents(agents),
            Message::BobberTime(Time { session, local }),
        ];
        self.refresh_alerts(snapshot, &rows, session, now, &mut messages);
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
                self.queue(Notice {
                    name,
                    kind: AlertKind::Finished,
                    subject: Subject::Agent((agent.key.clone(), agent.since)),
                });
            }
            if let Some(row) = agents.agents.get_mut(index) {
                let id = if agent.state == SessionState::NeedsYou {
                    *self
                        .agent_handles
                        .entry((agent.key.clone(), agent.since))
                        .or_insert_with(|| {
                            self.next_handle = self.next_handle.saturating_add(1);
                            if self.next_handle == u16::MAX {
                                0
                            } else {
                                self.next_handle
                            }
                        })
                } else {
                    0
                };
                *row = agent_row(agent, name, id, now);
                agents.count += 1;
            }
        }
        self.observed = true;
        self.agents = states;
        self.agent_handles.retain(|(key, since), _| {
            self.agents.get(key) == Some(&(SessionState::NeedsYou, *since))
        });
        self.alert_handles.retain(|(key, since), _| {
            self.agents.get(key) == Some(&(SessionState::NeedsYou, *since))
        });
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
        if is_stale(&reading.usage, now.wall) {
            return;
        }
        let mut reset = Vec::new();
        let mut low = Vec::new();
        for (window_key, window) in alert_windows(reading, now.wall) {
            let key = (reading.id.clone(), window_key.clone());
            let old = self.windows.get(&key).copied();
            let next = KnownWindow {
                resets_at: window.resets_at,
                // A provider may correct a used window back to 0% before it ends.
                used: window.used_percent > 0.0
                    || old
                        .is_some_and(|old| old.used && same_reset(old.resets_at, window.resets_at)),
                low: left(window).is_some_and(|left| left <= 20),
            };
            self.windows.insert(key, next);
            // A provider may move the end of an unused window with every reading, so after a
            // long sleep that end has passed without there having been anything to reset.
            let rolled = old
                .filter(|old| old.used)
                .and_then(|old| old.resets_at)
                .is_some_and(|at| {
                    at <= now.wall
                        && next.resets_at.is_some_and(|next| next > at)
                        && !same_reset(Some(at), next.resets_at)
                });
            if rolled {
                reset.push((window_key.clone(), next.resets_at));
            }
            if next.low && (rolled || !old.is_some_and(|old| old.low)) {
                low.push((window_key, next.resets_at));
            }
        }
        for (kind, windows) in [(AlertKind::LimitReset, reset), (AlertKind::UsageLow, low)] {
            if !windows.is_empty() {
                self.queue(Notice {
                    name,
                    kind,
                    subject: Subject::Usage {
                        account: reading.id.clone(),
                        windows,
                    },
                });
            }
        }
    }

    fn queue(&mut self, notice: Notice) {
        if self.notices.len() == MAX_ALERTS {
            self.notices.pop_front();
        }
        self.notices.push_back(notice);
    }

    fn pending(&self, key: &AgentKey, since: u64, now: u64) -> bool {
        self.agents.get(key) == Some(&(SessionState::NeedsYou, since))
            && self.settled.get(key).is_none_or(|&(last, until)| {
                last != since || until.is_some_and(|until| until <= now)
            })
    }

    fn refresh_alerts(
        &mut self,
        snapshot: &Snapshot,
        rows: &[(&AgentReading, Name)],
        session: u32,
        now: Now,
        result: &mut Vec<Message>,
    ) {
        let need = rows
            .iter()
            .find(|(agent, _)| self.pending(&agent.key, agent.since, now.up));
        let end = self.current.as_ref().is_some_and(|current| {
            if matches!(current.notice.subject, Subject::Test(_)) {
                return need.is_some()
                    || self
                        .notices
                        .iter()
                        .any(|notice| notice.still_true(snapshot, now.wall))
                    || !current.notice.still_true(snapshot, now.wall);
            }
            if let (AlertKind::NeedsYou, Subject::Agent((key, since))) =
                (current.notice.kind, &current.notice.subject)
            {
                return !self.pending(key, *since, now.up);
            }
            current.shown_until <= now.up
                || need.is_some()
                || !current.notice.still_true(snapshot, now.wall)
        });
        if end {
            if let Some(current) = self.current.take() {
                result.push(current.wire(session, AlertKind::Cleared));
                if need.is_some()
                    && !current.seen
                    && current.notice.kind != AlertKind::NeedsYou
                    && current.shown_until > now.up
                    && current.notice.still_true(snapshot, now.wall)
                {
                    if self.notices.len() == MAX_ALERTS {
                        self.notices.pop_back();
                    }
                    self.notices.push_front(current.notice);
                }
            }
        }
        if self.current.is_none() {
            let next = if let Some((agent, name)) = need {
                Some(Notice {
                    name: *name,
                    kind: AlertKind::NeedsYou,
                    subject: Subject::Agent((agent.key.clone(), agent.since)),
                })
            } else {
                self.notices
                    .retain(|notice| notice.still_true(snapshot, now.wall));
                self.notices.pop_front().or_else(|| {
                    let test = snapshot.test.as_ref()?;
                    let account = snapshot
                        .accounts
                        .iter()
                        .find(|account| account.id == test.account)?;
                    Some(Notice {
                        name: display_name(account, &snapshot.accounts),
                        kind: AlertKind::NeedsYou,
                        subject: Subject::Test(test.id),
                    })
                })
            };
            if let Some(notice) = next {
                self.next_alert = self.next_alert.wrapping_add(1).max(1);
                if let (AlertKind::NeedsYou, Subject::Agent(request)) =
                    (notice.kind, &notice.subject)
                {
                    self.alert_handles.insert(request.clone(), self.next_alert);
                }
                self.current = Some(Current {
                    notice,
                    id: self.next_alert,
                    shown_until: now.up + TRANSIENT_MS,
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

    pub fn active_test(&self) -> Option<u64> {
        match self.current.as_ref()?.notice.subject {
            Subject::Test(id) => Some(id),
            _ => None,
        }
    }

    pub fn test_receipt(&self, action: Action) -> Option<u64> {
        let current = self.current.as_ref()?;
        if self.session == Some(action.session) && action.kind == ActionKind::Seen(current.id) {
            self.active_test()
        } else {
            None
        }
    }

    pub fn action_before_refresh(&self, action: Action) -> bool {
        if matches!(action.kind, ActionKind::Seen(_)) {
            return true;
        }
        // Deliver the test's reply before a real alert can take its place on the device.
        self.session == Some(action.session)
            && self.current.as_ref().is_some_and(|current| {
                matches!(current.notice.subject, Subject::Test(_))
                    && matches!(action.kind, ActionKind::OpenAlert(id) | ActionKind::Later(id) if id == current.id)
            })
    }

    /// Handles a wire action. A focus request can complete now or through `finish_open`.
    pub fn action(
        &mut self,
        action: Action,
        now: u64,
        open: impl FnOnce() -> Option<ResultKind>,
    ) -> Option<bobber::Result> {
        if Some(action.session) != self.session {
            return None;
        }
        if let ActionKind::Seen(id) = action.kind {
            if let Some(current) = self.current.as_mut().filter(|current| current.id == id) {
                if !current.seen && current.notice.kind != AlertKind::NeedsYou {
                    current.shown_until = now + TRANSIENT_MS;
                }
                current.seen = true;
            }
            return None;
        }
        if let Some(result) = self.last_result {
            if action.id <= result.id {
                return (action.id == result.id).then_some(result);
            }
        }
        if self.opening.is_some() {
            return None;
        }
        let target = match action.kind {
            ActionKind::Later(id) => self
                .current
                .as_ref()
                .filter(|current| current.id == id && current.notice.kind == AlertKind::NeedsYou)
                .and_then(|current| match &current.notice.subject {
                    Subject::Agent(request) => Some(request.clone()),
                    Subject::Usage { .. } | Subject::Test(_) => None,
                }),
            ActionKind::OpenAlert(id) => self
                .alert_handles
                .iter()
                .find_map(|(request, handle)| (*handle == id).then(|| request.clone())),
            ActionKind::OpenAgent(id) if id != 0 => self
                .agent_handles
                .iter()
                .find_map(|(request, handle)| (*handle == id).then(|| request.clone())),
            _ => None,
        };
        let later = matches!(action.kind, ActionKind::Later(_));
        if let Some(request) = target.filter(|(key, since)| {
            self.agents.get(key) == Some(&(SessionState::NeedsYou, *since))
                && (!later || self.pending(key, *since, now))
        }) {
            if later {
                let (key, since) = request;
                self.settled.insert(key, (since, Some(now + REMIND_MS)));
                self.next_refresh = 0;
                Some(self.answer(action, ResultKind::RemindLater))
            } else {
                self.opening = Some((action, request));
                open().and_then(|kind| self.finish_open(kind))
            }
        } else {
            Some(self.answer(action, ResultKind::Unavailable))
        }
    }

    pub fn finish_open(&mut self, kind: ResultKind) -> Option<bobber::Result> {
        let (action, (key, since)) = self.opening.take()?;
        if matches!(kind, ResultKind::AgentOpened | ResultKind::SolmarinOpened) {
            self.settled.insert(key, (since, None));
        }
        self.next_refresh = 0;
        Some(self.answer(action, kind))
    }

    pub fn opening_agent(&self) -> Option<&AgentKey> {
        self.opening.as_ref().map(|(_, (key, _))| key)
    }

    fn answer(&mut self, action: Action, kind: ResultKind) -> bobber::Result {
        let result = bobber::Result {
            session: action.session,
            id: action.id,
            kind,
        };
        self.last_result = Some(result);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_lists_the_first_twelve_accounts_and_agents_can_still_report_from_the_rest() {
        let mut snapshot = Snapshot {
            accounts: (0..=solmarin_protocol::bobber::ACCOUNTS)
                .map(|index| Reading {
                    id: format!("id-{index}"),
                    name: format!("Work {index}"),
                    ..account()
                })
                .collect(),
            ..Snapshot::default()
        };
        let overflow = snapshot.accounts.last().unwrap();
        let mut working = agent(SessionState::Working, 1);
        working.key.account.clone_from(&overflow.id);
        snapshot.sessions.push(working);
        let rows = Host::default().refresh(1, &snapshot, at(1), None);
        let Message::BobberUsage(usage) = &rows[0] else {
            panic!("expected usage rows");
        };
        assert_eq!(
            usize::from(usage.count),
            solmarin_protocol::bobber::ACCOUNTS
        );
        for (row, reading) in usage.accounts.iter().zip(&snapshot.accounts) {
            assert_eq!(row.name, display_name(reading, &snapshot.accounts));
        }
        let Message::BobberAgents(agents) = &rows[1] else {
            panic!("expected agent rows");
        };
        assert_eq!(agents.total, 1);
    }

    #[test]
    fn real_alerts_preempt_a_test_and_never_wait_behind_one() {
        for state in [SessionState::NeedsYou, SessionState::Finished] {
            let mut host = Host::default();
            let mut snap = Snapshot {
                accounts: vec![account()],
                test: Some(TestAlert {
                    id: 7,
                    account: account().id,
                }),
                ..Snapshot::default()
            };
            let first = notice(&host.refresh(1, &snap, at(1), None), AlertKind::NeedsYou).unwrap();
            assert_eq!(host.active_test(), Some(7));
            snap.sessions.push(agent(state, 2));
            let messages = host.refresh(1, &snap, at(2), None);
            let kind = if state == SessionState::Finished {
                AlertKind::Finished
            } else {
                AlertKind::NeedsYou
            };
            let real = notice(&messages, kind).unwrap();
            assert!(real.id > first.id);
            assert_eq!(notice(&messages, AlertKind::Cleared).unwrap().id, first.id);
            assert_eq!(host.active_test(), None);
            let late = Action {
                session: 1,
                id: 0,
                kind: ActionKind::Seen(first.id),
            };
            assert_eq!(host.test_receipt(late), None);

            snap.test.as_mut().unwrap().id = 8;
            let next = host.refresh(1, &snap, at(3), None);
            assert_eq!(notice(&next, kind), Some(real));
            assert_eq!(host.active_test(), None);
        }
    }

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
    fn agent_open_works_after_later_and_after_opening_but_only_for_the_seen_request() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            sessions: vec![agent(SessionState::NeedsYou, 1)],
        };
        let messages = host.refresh(1, &snap, at(1), None);
        let alert = notice(&messages, AlertKind::NeedsYou).unwrap();
        let handle = messages
            .iter()
            .find_map(|message| match message {
                Message::BobberAgents(rows) => Some(rows.agents[0].id),
                _ => None,
            })
            .unwrap();
        let act = |id, kind| Action {
            session: 1,
            id,
            kind,
        };
        host.action(act(1, ActionKind::Later(alert.id)), 2, || unreachable!());
        host.refresh(1, &snap, at(2), None);
        for (id, kind) in [
            (2, ActionKind::OpenAgent(handle)),
            (3, ActionKind::OpenAgent(handle)),
            (4, ActionKind::OpenAlert(alert.id)),
        ] {
            assert_eq!(
                host.action(act(id, kind), id.into(), || Some(
                    ResultKind::SolmarinOpened
                ))
                .unwrap()
                .kind,
                ResultKind::SolmarinOpened,
            );
        }
        snap.sessions[0].since = 5;
        host.refresh(1, &snap, at(5), None);
        assert_eq!(
            host.action(act(5, ActionKind::OpenAgent(handle)), 5, || panic!(
                "stale handle opened a new request"
            ))
            .unwrap()
            .kind,
            ResultKind::Unavailable,
        );
    }

    #[test]
    fn pending_focus_keeps_refreshing_and_retries_return_the_same_waiting_result() {
        let mut host = Host::default();
        let snap = Snapshot {
            test: None,
            accounts: vec![account()],
            sessions: vec![agent(SessionState::NeedsYou, 0)],
        };
        let alert = notice(&host.refresh(1, &snap, at(0), None), AlertKind::NeedsYou).unwrap();
        let open = Action {
            session: 1,
            id: 1,
            kind: ActionKind::OpenAlert(alert.id),
        };
        assert!(host.action(open, 1, || None).is_none());
        assert!(host
            .action(open, 501, || panic!("focus already started"))
            .is_none());
        let refresh = host.refresh(1, &snap, at(1000), None);
        assert_eq!(notice(&refresh, AlertKind::NeedsYou), Some(alert));
        assert!(refresh
            .iter()
            .any(|message| matches!(message, Message::BobberUsage(_))));
        let result = host.finish_open(ResultKind::SolmarinWaiting).unwrap();
        assert_eq!(
            host.action(open, 1501, || panic!("focus already completed")),
            Some(result)
        );
        assert_eq!(
            notice(&host.refresh(1, &snap, at(1502), None), AlertKind::NeedsYou),
            Some(alert)
        );
    }

    #[test]
    fn a_transient_notice_keeps_its_display_time_after_a_late_receipt() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            sessions: vec![agent(SessionState::Working, 0)],
        };
        host.refresh(1, &snap, at(0), None);
        snap.sessions[0].state = SessionState::Finished;
        snap.sessions[0].since = 1;
        let alert = notice(&host.refresh(1, &snap, at(1), None), AlertKind::Finished).unwrap();
        host.action(
            Action {
                session: 1,
                id: 0,
                kind: ActionKind::Seen(alert.id),
            },
            3001,
            || unreachable!(),
        );
        assert!(notice(&host.refresh(1, &snap, at(4001), None), AlertKind::Cleared).is_none());
        assert_eq!(
            notice(&host.refresh(1, &snap, at(7001), None), AlertKind::Cleared)
                .unwrap()
                .id,
            alert.id
        );
    }

    #[test]
    fn low_waits_for_current_readings_and_is_checked_again_before_showing() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            sessions: vec![agent(SessionState::NeedsYou, 0)],
        };
        snap.accounts[0].usage.windows = vec![
            window(WindowKind::Weekly, 90.0, 100),
            window(WindowKind::FiveHour, 30.0, 1),
        ];
        host.refresh(1, &snap, at(1), None);
        snap.sessions[0].state = SessionState::Working;
        assert!(notice(&host.refresh(1, &snap, at(2), None), AlertKind::UsageLow).is_none());
        snap.accounts[0].usage.windows[1].resets_at = Some(200);
        assert!(notice(&host.refresh(1, &snap, at(3), None), AlertKind::UsageLow).is_some());

        let mut host = Host::default();
        snap.sessions[0].state = SessionState::NeedsYou;
        host.refresh(1, &snap, at(4), None);
        snap.sessions[0].state = SessionState::Working;
        snap.accounts[0].usage.windows[0].used_percent = 0.0;
        snap.accounts[0].usage.windows[0].resets_at = Some(400);
        assert!(notice(&host.refresh(1, &snap, at(120), None), AlertKind::UsageLow).is_none());
    }

    #[test]
    fn a_queued_usage_notice_survives_small_reset_shifts_for_the_same_window() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            sessions: vec![agent(SessionState::NeedsYou, 0)],
        };
        let reset = 18_000_000;
        snap.accounts[0].usage.windows = vec![window(WindowKind::FiveHour, 90.0, reset)];
        let messages = host.refresh(1, &snap, at(0), None);
        assert!(notice(&messages, AlertKind::NeedsYou).is_some());
        assert!(notice(&messages, AlertKind::UsageLow).is_none());

        snap.sessions[0].state = SessionState::Working;
        snap.accounts[0].usage.windows[0].resets_at = Some(reset + 1000);
        let messages = host.refresh(1, &snap, at(1000), None);
        assert!(notice(&messages, AlertKind::UsageLow).is_some());

        snap.accounts[0].usage.windows[0].resets_at = Some(reset * 2);
        let messages = host.refresh(1, &snap, at(2000), None);
        assert!(notice(&messages, AlertKind::Cleared).is_some());
    }

    #[test]
    fn after_a_night_asleep_only_a_window_that_was_used_announces_its_reset() {
        const HOUR: u64 = 3_600_000;
        for (used_in_the_evening, announced) in [(0.0, false), (30.0, true)] {
            let mut host = Host::default();
            let mut snap = Snapshot {
                test: None,
                accounts: vec![account()],
                ..Snapshot::default()
            };
            let mut read = |wall: u64, used: f64, resets_at: u64| {
                snap.accounts[0].usage.read_at = Some(wall);
                snap.accounts[0].usage.windows =
                    vec![window(WindowKind::FiveHour, used, resets_at)];
                let messages = host.refresh(1, &snap, at(wall), None);
                notice(&messages, AlertKind::LimitReset).is_some()
            };
            // Codex ends an unused window five hours after each reading; use fixes the end.
            read(HOUR, 0.0, 6 * HOUR);
            read(2 * HOUR, used_in_the_evening, 7 * HOUR);
            assert_eq!(
                read(12 * HOUR, 0.0, 17 * HOUR),
                announced,
                "{used_in_the_evening}% used"
            );
        }
    }

    #[test]
    fn a_used_window_corrected_to_zero_still_announces_its_reset() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            ..Snapshot::default()
        };
        let mut read = |wall: u64, used: f64, resets_at: u64| {
            snap.accounts[0].usage.windows = vec![window(WindowKind::FiveHour, used, resets_at)];
            let messages = host.refresh(1, &snap, at(wall), None);
            notice(&messages, AlertKind::LimitReset).is_some()
        };
        let reset = 18_000_000;
        read(0, 60.0, reset);
        // The provider takes the use back before the window ends.
        read(1_000, 0.0, reset + 1_000);
        read(2_000, 0.0, reset);
        assert!(read(reset + 1_000, 0.0, 2 * reset));
        // That use belonged to the window that ended, not to the new one.
        assert!(!read(2 * reset + 1_000, 0.0, 3 * reset));
    }

    #[test]
    fn only_a_new_window_emits_a_reset_notice() {
        let mut host = Host::default();
        let mut snap = Snapshot {
            test: None,
            accounts: vec![account()],
            ..Snapshot::default()
        };
        let reset = 18_000_000;
        snap.accounts[0].usage.windows = vec![window(WindowKind::FiveHour, 50.0, reset)];
        host.refresh(1, &snap, at(0), None);

        snap.accounts[0].usage.windows[0].resets_at = Some(reset + 1000);
        let messages = host.refresh(1, &snap, at(reset), None);
        assert!(notice(&messages, AlertKind::LimitReset).is_none());

        snap.accounts[0].usage.windows[0] = window(WindowKind::FiveHour, 0.0, reset * 2);
        let messages = host.refresh(1, &snap, at(reset + 1000), None);
        assert!(notice(&messages, AlertKind::LimitReset).is_some());
    }

    #[test]
    fn a_finished_notice_waiting_behind_a_need_only_shows_if_still_true() {
        for still_finished in [true, false] {
            let mut host = Host::default();
            let mut waiting = agent(SessionState::NeedsYou, 0);
            waiting.key.session = "waiting".into();
            let mut snap = Snapshot {
                test: None,
                accounts: vec![account()],
                sessions: vec![waiting, agent(SessionState::Working, 0)],
            };
            host.refresh(1, &snap, at(0), None);
            snap.sessions[1].state = SessionState::Finished;
            snap.sessions[1].since = 1;
            host.refresh(1, &snap, at(1), None);
            snap.sessions[0].state = SessionState::Working;
            if !still_finished {
                snap.sessions[1].state = SessionState::Working;
                snap.sessions[1].since = 2;
            }
            let now = if still_finished { 30_000 } else { 2 };
            let messages = host.refresh(1, &snap, at(now), None);
            assert_eq!(
                notice(&messages, AlertKind::Finished).is_some(),
                still_finished
            );
        }
    }

    fn at(up: u64) -> Now {
        Now { up, wall: up }
    }

    fn agent(state: SessionState, since: u64) -> AgentReading {
        AgentReading {
            key: AgentKey {
                account: "a".into(),
                session: "agent".into(),
            },
            state,
            since,
            started_at: Some(0),
        }
    }

    fn notice(messages: &[Message], kind: AlertKind) -> Option<Alert> {
        messages.iter().find_map(|message| match message {
            Message::BobberAlert(alert) if alert.kind == kind => Some(*alert),
            _ => None,
        })
    }

    fn window(kind: WindowKind, used_percent: f64, resets_at: u64) -> UsageWindow {
        UsageWindow {
            kind,
            label: None,
            used_percent,
            resets_at: Some(resets_at),
            window_minutes: None,
        }
    }

    #[test]
    fn later_survives_reconnect_and_open_retries_cannot_focus_twice() {
        let mut host = Host::default();
        let snap = Snapshot {
            test: None,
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
                Message::BobberAlert(a) if a.kind == AlertKind::NeedsYou => Some(*a),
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
            host.action(open, 600_001, || Some(ResultKind::SolmarinOpened))
                .unwrap()
                .kind,
            ResultKind::SolmarinOpened
        );
        assert_eq!(
            host.action(open, 600_200, || panic!("duplicate action"))
                .unwrap()
                .kind,
            ResultKind::SolmarinOpened
        );
    }

    #[test]
    fn opencode_limits_and_tokens_have_independent_freshness() {
        use super::super::model::TokensToday;

        let mut reading = account();
        reading.provider = Provider::OpenCode;
        reading.usage.tokens_today = Some(TokensToday {
            total: 27,
            cache_read: 1,
            cache_write: 0,
        });
        assert_eq!(limits(&reading, 10).headline, Limit::Unknown);
        reading.usage.unlimited = true;
        assert_eq!(limits(&reading, 10).headline, Limit::NoLimit { tokens: 27 });
        reading.usage.stale = true;
        assert_eq!(limits(&reading, 10).headline, Limit::Unknown);
        reading.usage.unlimited = false;
        reading.usage.limits_unavailable = true;
        reading.usage.windows.push(UsageWindow {
            kind: WindowKind::Budget,
            label: None,
            used_percent: 30.0,
            resets_at: Some(500),
            window_minutes: None,
        });
        let shown = limits(&reading, 10).headline;
        assert!(matches!(
            shown,
            Limit::Unavailable {
                tokens: Some(27),
                ..
            }
        ));
        assert!(shown
            .last()
            .is_some_and(|last| last.stale && last.left == 70));
        reading.usage.tokens_stale = true;
        assert!(matches!(
            limits(&reading, 10).headline,
            Limit::Unavailable { tokens: None, .. }
        ));
    }

    fn account() -> Reading {
        Reading {
            id: "a".into(),
            name: "Claude".into(),
            provider: Provider::Claude,
            enabled: true,
            usage: UsageDto {
                windows: vec![],
                tokens_today: None,
                read_at: Some(1),
                problem: None,
                stale: false,
                reading: false,
                ..UsageDto::default()
            },
        }
    }
}
