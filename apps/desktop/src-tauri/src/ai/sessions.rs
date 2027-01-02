//! What each agent session is doing, per account and session, from the events its hooks report.
//!
//! Hooks run as separate processes, so reports can arrive in any order. Each carries the time
//! Solmarin's own program started in it, and a session is what its reports add up to in that order:
//! it keeps its newest reports and is worked out from them again when one more arrives. Older ones
//! are folded into a checkpoint, and nothing from before that is taken any more.
//!
//! All times here are on the clock of [`super::clock::up_ms`], which nobody can set.

use std::collections::{HashMap, VecDeque};

use super::bobber::AgentKey;
use super::model::{Provider, SessionState};
use super::wire::{AgentOrigin, ProcessIdentity, QuestionCall};

const MINUTE: u64 = 60_000;
/// A session that says nothing for this long is taken to be gone.
const WORKING_LIMIT: u64 = 60 * MINUTE;
/// The person may simply be away, so a waiting agent stays much longer.
const NEEDS_YOU_LIMIT: u64 = 12 * 60 * MINUTE;
const ENDED_LIMIT: u64 = 5 * MINUTE;
/// How long a request is still shown without news after the main agent failed or was interrupted.
const ABANDONED_LIMIT: u64 = 30 * MINUTE;
/// How long the reports of a session that shows nothing, closed or not yet seen, are kept.
const CLOSED_MEMORY: u64 = MINUTE;
const MAX_PER_ACCOUNT: usize = 32;
/// Sessions that show nothing remembered per account. They never take the place of a shown one.
const MAX_HIDDEN: usize = 64;
/// Reports of one session kept as they are. Far more than can overtake one another.
const MAX_REPORTS: usize = 32;
/// Requests of one session that can wait side by side.
const MAX_WAITS: usize = 64;
const MAX_ANSWERED_QUESTIONS: usize = 32;
/// Keep timed-out calls even after their sessions have aged out.
const MAX_EXPIRED_ASYNC_QUESTIONS: usize = 128;
/// An unkeyed permission hook can start shortly after the same tool's answer hook.
const LATE_QUESTION_PERMISSION: u64 = 2_000;
const PROCESS_CHECK_MS: u64 = 5_000;
/// Programs remembered for one session.
const MAX_REPORTERS: usize = 8;

/// What a hook reported, in words no tool owns.
///
/// Declared in the order in which reports of the same moment apply: what ends a request before what
/// raises one, so that a tie never hides a request, a prompt before the finish of its turn, and a
/// close last. A stand-in question comes before the subagent stop that clears it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum AgentEvent {
    /// OpenCode has a question but could not find the agent's parent session.
    StandInQuestionShown,
    /// A subagent ended.
    AgentEnded,
    /// A tool ran, so whatever this agent was waiting for has happened.
    Resumed,
    QuestionAnswered,
    /// The model answered again after a failed request.
    Recovered,
    /// A form or page of an MCP server was answered or closed.
    FormAnswered,
    Failed,
    Interrupted,
    /// The turn ended but background agents are still at work.
    StillWorking,
    /// The person gave the agent something to do.
    Started,
    Finished,
    NeedsYou,
    QuestionShown,
    /// A question that can remain open after its tool and turn complete.
    AsyncQuestionShown,
    /// A permission notice for a question when the tool supplies no call id.
    QuestionPermission,
    /// A form or page of an MCP server waits for the person.
    FormShown,
    /// The tool says again that someone is waiting, without saying who.
    StillNeedsYou,
    /// The session closed.
    Ended,
}

impl AgentEvent {
    /// Whether this alone is enough to show a session nothing is known about.
    fn shows(self) -> bool {
        !matches!(
            self,
            Self::StandInQuestionShown
                | Self::AgentEnded
                | Self::Recovered
                | Self::QuestionAnswered
                | Self::FormAnswered
                | Self::Interrupted
                | Self::Ended
        )
    }
}

/// What an agent waits with. Each kind is answered by its own signal only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// A permission request of a known agent. The main agent is `""`.
    Permission,
    /// A question asked through the agent tool, including a request to approve a plan.
    Question,
    AsyncQuestion,
    /// A form or page of an MCP server.
    Form,
    /// Only the tool's general reminder, which names no agent.
    Reminder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wait {
    ask: Ask,
    agent: String,
    call: Option<QuestionCall>,
    since: u64,
    /// When it was last heard of.
    news: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AnsweredQuestion {
    call: QuestionCall,
    agent: String,
    at: u64,
}

#[derive(Debug)]
struct ExpiredAsyncQuestion {
    key: AgentKey,
    agent: String,
    call: QuestionCall,
}

/// One report of one agent of a session.
#[derive(Debug)]
struct Report {
    /// When the hook that saw it started.
    at: u64,
    event: AgentEvent,
    agent: String,
    call: Option<QuestionCall>,
    /// When Solmarin heard it, which the limits count from.
    heard: u64,
    /// Whether it can show a session that shows nothing yet.
    shows: bool,
}

impl Report {
    /// Its place among the others, whenever it arrived.
    fn order(&self) -> (u64, AgentEvent, &str) {
        (self.at, self.event, &self.agent)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub account_id: String,
    pub state: SessionState,
    /// When this state began.
    pub since: u64,
    /// When the current piece of work began, if Solmarin saw it begin.
    pub started_at: Option<u64>,
    /// Start time of the newest report taken.
    event_at: u64,
    /// When Solmarin heard the newest news.
    heard_at: u64,
    expires_at: u64,
    /// What the main agent itself does, whoever else waits: `state` shows it when nothing does.
    main: SessionState,
    main_since: u64,
    /// When Solmarin heard that it does that.
    main_heard: u64,
    /// The requests that wait for the person. Not empty exactly when `state` is `NeedsYou`.
    waiting: Vec<Wait>,
    answered: VecDeque<AnsweredQuestion>,
    answered_async: VecDeque<(String, QuestionCall)>,
    /// Whether anything reported shows it.
    open: bool,
    /// Whether it closed. Only a new prompt opens it again.
    closed: bool,
    /// Whether the main agent ended a turn with agents still at work, since its last prompt.
    background: bool,
}

impl Session {
    fn new(account_id: &str, id: &str) -> Self {
        Self {
            id: id.to_string(),
            account_id: account_id.to_string(),
            state: SessionState::Working,
            since: 0,
            started_at: None,
            event_at: 0,
            heard_at: 0,
            expires_at: 0,
            main: SessionState::Working,
            main_since: 0,
            main_heard: 0,
            waiting: Vec::new(),
            answered: VecDeque::new(),
            answered_async: VecDeque::new(),
            open: false,
            closed: false,
            background: false,
        }
    }

    fn is(&self, account_id: &str, id: &str) -> bool {
        self.account_id == account_id && self.id == id
    }

    fn is_shown(&self) -> bool {
        !self.closed
            && (self.open
                || self
                    .waiting
                    .iter()
                    .any(|wait| wait.agent == self.id && wait.ask == Ask::Question))
    }

    /// What a screen shows of it.
    fn seen(&self) -> (SessionState, u64, Option<u64>) {
        (self.state, self.since, self.started_at)
    }

    /// Takes one more report, which comes after every one taken before.
    fn take(&mut self, report: &Report) {
        use AgentEvent as E;

        if self.closed {
            // Only the person can open it again, by giving it something to do.
            if report.event != E::Started {
                return;
            }
            *self = Self::new(&self.account_id, &self.id);
        }
        self.event_at = self.event_at.max(report.at);
        self.heard_at = self.heard_at.max(report.heard);
        if report.event == E::Ended {
            self.closed = true;
            return;
        }
        if matches!(report.event, E::QuestionShown | E::StandInQuestionShown)
            && report
                .call
                .as_ref()
                .is_some_and(|call| self.answered.iter().any(|answer| &answer.call == call))
        {
            // This call already ended. Retire a matching agent's unkeyed permission notice too.
            self.answer_question(&report.agent, report.call.as_ref());
            self.show(report.at, report.heard);
            return;
        }
        if report.event == E::QuestionPermission
            && self.answered.iter().any(|answer| {
                answer.agent == report.agent
                    && report.at.saturating_sub(answer.at) <= LATE_QUESTION_PERMISSION
            })
        {
            return;
        }
        if report.shows && !self.open {
            self.open = true;
            self.state = SessionState::Working;
            self.since = report.at;
            self.started_at = (report.event == E::Started).then_some(report.at);
            if self.main == SessionState::Working {
                self.main_since = report.at;
                self.main_heard = report.heard;
            }
        }
        self.note(report);
        self.show(report.at, report.heard);
    }

    fn wait(&mut self, ask: Ask, report: &Report) {
        let call = report
            .call
            .as_ref()
            .filter(|_| matches!(ask, Ask::Question | Ask::AsyncQuestion));
        let room = self.waiting.len() < MAX_WAITS;
        let known = self.waiting.iter_mut().find(|wait| {
            wait.ask == ask
                && match (wait.call.as_ref(), call) {
                    (Some(waiting), Some(call)) => {
                        waiting == call && (ask != Ask::AsyncQuestion || wait.agent == report.agent)
                    }
                    _ => wait.agent == report.agent,
                }
        });
        match known {
            Some(wait) => {
                // A PermissionRequest can report the question without a tool id.
                if wait.call.is_none() {
                    wait.call = call.cloned();
                }
                wait.news = wait.news.max(report.heard);
            }
            // The ones that wait longest are the ones shown.
            None if room => self.waiting.push(Wait {
                ask,
                agent: report.agent.clone(),
                call: call.cloned(),
                since: report.at,
                news: report.heard,
            }),
            None => {}
        }
    }

    /// Ends one agent's wait of this kind. Returns whether there was one.
    fn answer(&mut self, ask: Ask, agent: &str) -> bool {
        let before = self.waiting.len();
        self.waiting
            .retain(|wait| wait.ask != ask || wait.agent != agent);
        before != self.waiting.len()
    }

    fn answer_question(&mut self, agent: &str, call: Option<&QuestionCall>) {
        self.waiting.retain(|wait| {
            wait.ask != Ask::Question
                || match (wait.call.as_ref(), call) {
                    (Some(waiting), Some(call)) => waiting != call,
                    (Some(_), None) => true,
                    (None, _) => wait.agent != agent,
                }
        });
    }

    fn clear_async_questions(&mut self, agent: &str) {
        self.waiting.retain(|wait| {
            if wait.ask != Ask::AsyncQuestion || wait.agent != agent {
                return true;
            }
            if let Some(call) = &wait.call {
                if self.answered_async.len() == MAX_ANSWERED_QUESTIONS {
                    self.answered_async.pop_front();
                }
                self.answered_async
                    .push_back((wait.agent.clone(), call.clone()));
            }
            false
        });
    }

    /// Takes one agent's news into the waits and into the main agent's own state.
    fn note(&mut self, report: &Report) {
        use AgentEvent as E;
        use SessionState as S;

        let Report {
            ref agent,
            event,
            at,
            heard,
            ref call,
            ..
        } = *report;
        let main = agent.is_empty();
        if matches!(event, E::Started | E::Interrupted | E::AgentEnded) {
            self.clear_async_questions(agent);
        }
        // A main agent's question sent before its place was known is filed under its own ID.
        if main && matches!(event, E::Started | E::Interrupted | E::Failed) {
            let own = self.id.clone();
            self.answer(Ask::Question, &own);
        }
        match event {
            E::NeedsYou => self.wait(Ask::Permission, report),
            E::QuestionShown | E::StandInQuestionShown | E::QuestionPermission => {
                self.wait(Ask::Question, report);
            }
            E::AsyncQuestionShown => {
                if call.as_ref().is_none_or(|call| {
                    !self
                        .answered_async
                        .iter()
                        .any(|(seen_agent, seen_call)| seen_agent == agent && seen_call == call)
                }) {
                    self.wait(Ask::AsyncQuestion, report);
                }
            }
            E::QuestionAnswered => {
                self.answer_question(agent, call.as_ref());
                if let Some(call) = call
                    .as_ref()
                    .filter(|call| !self.answered.iter().any(|answer| &answer.call == *call))
                {
                    if self.answered.len() == MAX_ANSWERED_QUESTIONS {
                        self.answered.pop_front();
                    }
                    self.answered.push_back(AnsweredQuestion {
                        call: call.clone(),
                        agent: agent.clone(),
                        at,
                    });
                }
                if main {
                    self.answer(Ask::Reminder, "");
                }
            }
            E::StillNeedsYou if !main => self.wait(Ask::Permission, report),
            // It repeats a request that is already known, or is the only sign of one.
            E::StillNeedsYou => {
                if self.waiting.iter().all(|wait| wait.ask == Ask::Form) {
                    self.wait(Ask::Reminder, report);
                }
            }
            E::FormShown => self.wait(Ask::Form, report),
            E::FormAnswered => {
                self.answer(Ask::Form, agent);
            }
            // A tool ran, which answers its agent's request. A reminder names no agent, so the main
            // agent's next tool counts for it when that agent asked for nothing else.
            E::Resumed => {
                if !self.answer(Ask::Permission, agent) && main {
                    self.answer(Ask::Reminder, "");
                }
            }
            E::Recovered => {}
            // The main agent only ends its turn like this when no other agent is left.
            E::Finished if main => self.waiting.retain(|wait| wait.ask == Ask::AsyncQuestion),
            // The person typed, so no request of the main agent is on screen any more.
            E::Started if main => {
                if self.main != S::Working {
                    self.started_at = Some(at);
                }
                for ask in [Ask::Permission, Ask::Question, Ask::Form, Ask::Reminder] {
                    self.answer(ask, "");
                }
            }
            // This agent stopped. What others ask still waits, and so may a form or a reminder
            // that is not tied to the main agent for certain.
            _ => {
                self.answer(Ask::Permission, agent);
                self.answer(Ask::Question, agent);
                if !main || event == E::AgentEnded {
                    self.answer(Ask::Form, agent);
                }
            }
        }
        // Another agent's news says nothing about the main one.
        if !main {
            return;
        }
        // Work left running may outlast what comes next. Only a new prompt says it is over.
        match event {
            E::StillWorking => self.background = true,
            E::Started => self.background = false,
            _ => {}
        }
        let next = match event {
            // A request shows that it is at work again.
            E::Started
            | E::StillWorking
            | E::NeedsYou
            | E::QuestionShown
            | E::QuestionPermission => S::Working,
            E::Finished => S::Finished,
            E::Interrupted => S::Idle,
            E::Failed => S::Failed,
            E::Resumed | E::Recovered if self.main == S::Failed => S::Working,
            // A tool that reports late, after the turn ended, must not restart it.
            _ => return,
        };
        if next != self.main {
            self.main = next;
            self.main_since = at;
            self.main_heard = heard;
        }
    }

    /// Shows the longest wait, or else what the main agent does.
    fn show(&mut self, at: u64, heard: u64) {
        use SessionState as S;

        let (next, since) = match self.waiting.iter().map(|wait| wait.since).min() {
            Some(since) => (S::NeedsYou, since),
            None if self.main == self.state => (self.state, self.since),
            None if self.main == S::Working => (S::Working, at),
            None => (self.main, self.main_since),
        };
        // Any news keeps a working session; the others count from when they began.
        if next == S::Working {
            self.expires_at = self.heard_at + limit(next);
        } else if next != self.state || since != self.since {
            self.expires_at = heard + limit(next);
        }
        self.state = next;
        self.since = since;
    }

    fn async_question_expired(&self, now: u64) -> bool {
        now.saturating_sub(self.heard_at) >= ABANDONED_LIMIT
            && self
                .waiting
                .iter()
                .any(|wait| wait.ask == Ask::AsyncQuestion)
    }

    /// Ends requests with no further news, including async questions still open after a turn.
    fn give_up(&mut self, now: u64, expired: &mut VecDeque<ExpiredAsyncQuestion>) -> bool {
        let async_expired = self.async_question_expired(now);
        let stopped = matches!(self.main, SessionState::Failed | SessionState::Idle);
        let stopped_at = self.main_heard;
        let before = self.waiting.len();
        self.waiting.retain(|wait| {
            if wait.ask != Ask::AsyncQuestion {
                return !stopped || now < wait.news.max(stopped_at) + ABANDONED_LIMIT;
            }
            if !async_expired {
                return true;
            }
            if let Some(call) = &wait.call {
                if expired.len() == MAX_EXPIRED_ASYNC_QUESTIONS {
                    expired.pop_front();
                }
                expired.push_back(ExpiredAsyncQuestion {
                    key: AgentKey {
                        account: self.account_id.clone(),
                        session: self.id.clone(),
                    },
                    agent: wait.agent.clone(),
                    call: call.clone(),
                });
            }
            false
        });
        let gone = before != self.waiting.len();
        if gone {
            self.show(now, now);
            if async_expired && self.waiting.is_empty() && self.main != SessionState::Working {
                // The question hid this state for a while. Keep its original deadline so a
                // stale finish never becomes visible again when the question goes away.
                self.expires_at = self.main_heard + limit(self.main);
            }
        }
        gone
    }

    fn expired(&self, now: u64) -> bool {
        now >= self.expires_at
            && self
                .waiting
                .iter()
                .all(|wait| wait.ask != Ask::AsyncQuestion)
    }

    fn slept(&mut self, time: u64) {
        self.heard_at += time;
        self.expires_at += time;
        self.main_heard += time;
        for wait in &mut self.waiting {
            wait.news += time;
        }
    }
}

/// What is known of one session, shown or not.
#[derive(Debug)]
struct Track {
    /// What the reports no longer kept add up to.
    checkpoint: Session,
    /// The newest reports, in the order they apply.
    reports: Vec<Report>,
    /// Nothing from before this can be placed any more.
    from: u64,
    /// When it is forgotten, if it shows nothing.
    forget_at: u64,
}

impl Track {
    fn is(&self, session: &Session) -> bool {
        self.checkpoint.is(&session.account_id, &session.id)
    }

    fn add(&mut self, report: Report) {
        let place = self
            .reports
            .partition_point(|other| other.order() <= report.order());
        self.reports.insert(place, report);
        if self.reports.len() > MAX_REPORTS {
            let oldest = self.reports.remove(0);
            // A closed session takes nothing but a prompt. What else it was told is let go without
            // moving on, so that the prompt which opens it again can still be placed.
            if !self.checkpoint.closed || oldest.event == AgentEvent::Started {
                self.checkpoint.take(&oldest);
                self.from = oldest.at;
            }
        }
    }

    /// The session the checkpoint and the reports add up to.
    fn session(&self) -> Session {
        let mut session = self.checkpoint.clone();
        for report in &self.reports {
            session.take(report);
        }
        session
    }

    /// Makes this the checkpoint, so that no later report brings back what it no longer holds.
    fn seal(&mut self, session: Session) {
        self.from = session.event_at;
        self.checkpoint = session;
        self.reports.clear();
    }
}

#[derive(Debug, Default)]
pub struct Sessions {
    /// The sessions that are shown, each as its track gives it.
    list: Vec<Session>,
    tracks: Vec<Track>,
    origins: HashMap<AgentKey, (u64, AgentOrigin)>,
    expired_async: VecDeque<ExpiredAsyncQuestion>,
    copilot_children: Vec<ChildNews>,
    processes: HashMap<AgentKey, ProcessWatch>,
    last_process_check: Option<(u64, u64)>,
}

#[derive(Debug, Default)]
struct ProcessWatch {
    /// The programs that have reported for the session.
    programs: Vec<ProcessIdentity>,
    /// A report came from a program that cannot be told, or from more than are remembered.
    unsure: bool,
    /// A prompt or a request of the main agent has linked the session to them.
    linked: bool,
    /// The last check found that all of them had ended.
    exited: bool,
}

impl ProcessWatch {
    fn remember(&mut self, program: ProcessIdentity) {
        if self.programs.contains(&program) {
            return;
        }
        if self.programs.len() == MAX_REPORTERS {
            self.unsure = true;
        } else {
            self.programs.push(program);
        }
    }

    /// Whether the end of these programs would end the session.
    fn can_end(&self) -> bool {
        self.linked && !self.unsure && !self.programs.is_empty()
    }
}

#[derive(Debug)]
struct ChildNews {
    key: AgentKey,
    at: u64,
    forget_at: u64,
}

const fn limit(state: SessionState) -> u64 {
    match state {
        SessionState::Working => WORKING_LIMIT,
        SessionState::NeedsYou => NEEDS_YOU_LIMIT,
        SessionState::Finished | SessionState::Failed | SessionState::Idle => ENDED_LIMIT,
    }
}

impl Sessions {
    #[must_use]
    pub fn list(&self) -> &[Session] {
        &self.list
    }

    pub fn origin(&self, key: &AgentKey) -> Option<&AgentOrigin> {
        self.origins.get(key).map(|(_, origin)| origin)
    }

    pub fn observe_origin(&mut self, key: AgentKey, at: u64, origin: AgentOrigin) {
        if self
            .list
            .iter()
            .any(|session| session.is(&key.account, &key.session))
            && self.origins.get(&key).is_none_or(|(old, _)| at >= *old)
        {
            self.origins.insert(key, (at, origin));
        }
    }

    /// Remember which programs report for a shown session. A prompt or a request of the main agent
    /// links the session to them, so that it can go once all of them have ended.
    pub fn observe_process(
        &mut self,
        report: &super::wire::Report,
        identify: impl FnOnce(Provider, Option<&AgentOrigin>) -> Option<ProcessIdentity>,
        relayed_by: impl Fn(&AgentOrigin, ProcessIdentity) -> bool,
    ) {
        use AgentEvent as E;

        // One OpenCode server serves many sessions.
        if report.provider == Provider::OpenCode
            || !self
                .list
                .iter()
                .any(|session| session.is(&report.account, &report.session))
        {
            return;
        }
        let watch = self
            .processes
            .entry(AgentKey {
                account: report.account.clone(),
                session: report.session.clone(),
            })
            .or_default();
        // Any report starts the confirmation again.
        watch.exited = false;
        match identify(report.provider, report.origin.as_ref()) {
            Some(program) => watch.remember(program),
            // A hook of a remembered program, running or ended, says nothing new about where the
            // session runs.
            None if report.origin.as_ref().is_some_and(|origin| {
                watch
                    .programs
                    .iter()
                    .any(|&program| relayed_by(origin, program))
            }) => {}
            None => watch.unsure = true,
        }
        watch.linked |= report.agent.is_none()
            && matches!(
                report.event,
                E::Started | E::NeedsYou | E::QuestionShown | E::FormShown
            );
    }

    /// Remove a session after two checks of the same program. Two checks give a report from
    /// another window time to arrive. An unknown observation or a sleep breaks confirmation.
    pub fn expire_exited(
        &mut self,
        now: u64,
        awake: impl FnOnce() -> Option<u64>,
        exited: impl Fn(ProcessIdentity) -> Option<bool>,
    ) -> bool {
        let watched = |session: &Session| {
            matches!(
                session.state,
                SessionState::Working | SessionState::NeedsYou
            ) && !session.background
                && session.waiting.iter().all(|wait| wait.agent.is_empty())
        };
        let key = |session: &Session| AgentKey {
            account: session.account_id.clone(),
            session: session.id.clone(),
        };
        if !self.list.iter().any(|session| {
            watched(session)
                && self
                    .processes
                    .get(&key(session))
                    .is_some_and(ProcessWatch::can_end)
        }) {
            self.reset_process_checks();
            return false;
        }
        if self
            .last_process_check
            .is_some_and(|(last, _)| now.saturating_sub(last) < PROCESS_CHECK_MS)
        {
            return false;
        }
        let Some(awake) = awake() else {
            self.reset_process_checks();
            return false;
        };
        if self
            .last_process_check
            .replace((now, awake))
            .is_some_and(|(last, previous_awake)| {
                now.saturating_sub(last)
                    .saturating_sub(awake.saturating_sub(previous_awake))
                    >= 1_000
            })
        {
            for watch in self.processes.values_mut() {
                watch.exited = false;
            }
            return false;
        }
        let processes = &mut self.processes;
        let tracks = &mut self.tracks;
        let before = self.list.len();
        self.list.retain(|session| {
            let Some(watch) = processes.get_mut(&key(session)) else {
                return true;
            };
            let ended = watched(session)
                && watch.can_end()
                && watch
                    .programs
                    .iter()
                    .all(|&program| exited(program) == Some(true));
            if std::mem::replace(&mut watch.exited, ended) && ended {
                if let Some(track) = tracks.iter_mut().find(|track| track.is(session)) {
                    track.seal(Session::new(&session.account_id, &session.id));
                    track.from = session.event_at.saturating_add(1);
                    track.forget_at = now + CLOSED_MEMORY;
                }
                return false;
            }
            true
        });
        self.forget(now);
        before != self.list.len()
    }

    fn reset_process_checks(&mut self) {
        self.last_process_check = None;
        for watch in self.processes.values_mut() {
            watch.exited = false;
        }
    }

    /// Applies one event of one agent (`""` for the main one) that happened at `at`. Returns whether
    /// what a screen shows changed.
    #[cfg(test)]
    pub fn apply(
        &mut self,
        account_id: &str,
        session_id: &str,
        agent: &str,
        event: AgentEvent,
        at: u64,
        now: u64,
    ) -> bool {
        self.apply_event(account_id, session_id, agent, (event, None), at, now)
    }

    pub fn apply_report(&mut self, report: &super::wire::Report, now: u64) -> bool {
        use AgentEvent as E;

        let agent = report.agent.as_deref().unwrap_or_default();
        let at = report.at.min(now);
        if report.provider == Provider::Copilot
            && agent.is_empty()
            && matches!(report.event, E::NeedsYou | E::FormShown)
            && self.copilot_children.iter().any(|child| {
                child.key.account == report.account
                    && child.key.session == report.session
                    && now < child.forget_at
                    && at <= child.at
            })
        {
            return false;
        }
        let event = if report.provider == Provider::OpenCode
            && report.event == E::QuestionShown
            && agent == report.session
        {
            E::StandInQuestionShown
        } else {
            report.event
        };
        let changed = self.apply_event(
            &report.account,
            &report.session,
            agent,
            (event, report.question_call.as_ref()),
            report.at,
            now,
        );
        // Once ancestry is known, a child stop reaches the parent. It also clears any waits
        // previously sent under the child's own session ID.
        let stand_in_changed = report.provider == Provider::OpenCode
            && event == E::AgentEnded
            && !agent.is_empty()
            && agent != report.session
            && self.apply_event(&report.account, agent, agent, (event, None), report.at, now);
        // A Copilot sub-agent's notification may name only its own ID as the session. Its other
        // hooks name both, which shows that what was filed under its own ID is not a session.
        let stray_dropped = report.provider == Provider::Copilot
            && !agent.is_empty()
            && agent != report.session
            && self.drop_stray(&report.account, agent, at, now);
        changed || stand_in_changed || stray_dropped
    }

    /// Drops what was shown as a session of its own but is a sub-agent's, unless it holds newer
    /// news. Remember both IDs briefly so that older notices cannot recreate the stray session.
    fn drop_stray(&mut self, account_id: &str, session_id: &str, at: u64, now: u64) -> bool {
        if let Some(child) = self
            .copilot_children
            .iter_mut()
            .find(|child| child.key.account == account_id && child.key.session == session_id)
        {
            if child.at <= at {
                child.at = at;
                child.forget_at = now + CLOSED_MEMORY;
            }
        } else {
            let children: Vec<_> = self
                .copilot_children
                .iter()
                .enumerate()
                .filter(|(_, child)| child.key.account == account_id)
                .collect();
            if children.len() >= MAX_HIDDEN {
                if let Some((index, _)) = children
                    .into_iter()
                    .min_by_key(|(_, child)| child.forget_at)
                {
                    self.copilot_children.swap_remove(index);
                }
            }
            self.copilot_children.push(ChildNews {
                key: AgentKey {
                    account: account_id.to_string(),
                    session: session_id.to_string(),
                },
                at,
                forget_at: now + CLOSED_MEMORY,
            });
        }
        let Some(shown) = self
            .list
            .iter()
            .position(|shown| shown.is(account_id, session_id) && shown.event_at <= at)
        else {
            return false;
        };
        self.list.remove(shown);
        self.tracks
            .retain(|track| !track.checkpoint.is(account_id, session_id));
        true
    }

    pub fn apply_event(
        &mut self,
        account_id: &str,
        session_id: &str,
        agent: &str,
        (event, call): (AgentEvent, Option<&QuestionCall>),
        at: u64,
        now: u64,
    ) -> bool {
        // A wrong time must not freeze a session by dating an event in the future.
        let at = at.min(now);
        // Apply the inactivity deadline before new news renews a wait, even between timer ticks.
        let changed = self
            .list
            .iter()
            .any(|session| session.async_question_expired(now))
            && self.expire(now);
        if event == AgentEvent::AsyncQuestionShown
            && call.is_some_and(|call| {
                self.expired_async.iter().any(|question| {
                    question.key.account == account_id
                        && question.key.session == session_id
                        && question.agent == agent
                        && &question.call == call
                })
            })
        {
            return changed;
        }
        self.forget(now);
        let index = self.track(account_id, session_id, now);
        let track = &mut self.tracks[index];
        if at < track.from {
            return changed;
        }
        // Heard after the end of its own subagent although it is older: it shows nothing by itself.
        let ended = !agent.is_empty()
            && track.reports.iter().any(|report| {
                report.event == AgentEvent::AgentEnded && report.agent == agent && report.at > at
            });
        track.add(Report {
            at,
            event,
            call: call.cloned(),
            agent: agent.to_string(),
            heard: now,
            shows: event.shows() && !ended,
        });
        if event == AgentEvent::Ended {
            track.forget_at = now + CLOSED_MEMORY;
        }
        let session = track.session();
        self.put(session) || changed
    }

    /// Where the track of this session is. Makes one if there is none.
    fn track(&mut self, account_id: &str, session_id: &str, now: u64) -> usize {
        if let Some(index) = self
            .tracks
            .iter()
            .position(|track| track.checkpoint.is(account_id, session_id))
        {
            return index;
        }
        let hidden: Vec<usize> = (0..self.tracks.len())
            .filter(|&index| {
                let session = &self.tracks[index].checkpoint;
                session.account_id == account_id
                    && !self
                        .list
                        .iter()
                        .any(|shown| shown.is(account_id, &session.id))
            })
            .collect();
        if hidden.len() >= MAX_HIDDEN {
            // The one nearest to being forgotten anyway.
            let nearest = hidden
                .into_iter()
                .min_by_key(|&index| self.tracks[index].forget_at);
            if let Some(index) = nearest {
                self.tracks.remove(index);
            }
        }
        self.tracks.push(Track {
            checkpoint: Session::new(account_id, session_id),
            reports: Vec::new(),
            from: 0,
            forget_at: now + CLOSED_MEMORY,
        });
        self.tracks.len() - 1
    }

    /// Shows the session as its reports now give it, or no longer. Returns whether what a screen
    /// shows changed.
    fn put(&mut self, session: Session) -> bool {
        let known = self
            .list
            .iter()
            .position(|shown| shown.is(&session.account_id, &session.id));
        match known {
            Some(index) if session.is_shown() => {
                let changed = self.list[index].seen() != session.seen();
                self.list[index] = session;
                changed
            }
            Some(index) => {
                self.list.remove(index);
                true
            }
            None if session.is_shown() => {
                self.make_room(&session.account_id);
                self.list.push(session);
                true
            }
            None => false,
        }
    }

    /// Drops what shows nothing and is old.
    fn forget(&mut self, now: u64) {
        self.copilot_children.retain(|child| now < child.forget_at);
        let list = &self.list;
        self.tracks
            .retain(|track| now < track.forget_at || list.iter().any(|shown| track.is(shown)));
        self.origins.retain(|key, _| {
            list.iter()
                .any(|session| session.is(&key.account, &key.session))
        });
        self.processes.retain(|key, _| {
            list.iter()
                .any(|session| session.is(&key.account, &key.session))
        });
    }

    /// Drops the oldest session of an account that shows too many.
    fn make_room(&mut self, account_id: &str) {
        let count = self
            .list
            .iter()
            .filter(|s| s.account_id == account_id)
            .count();
        if count < MAX_PER_ACCOUNT {
            return;
        }
        if let Some(oldest) = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, s)| s.account_id == account_id)
            .min_by_key(|(_, s)| s.event_at)
            .map(|(index, _)| index)
        {
            let gone = self.list.remove(oldest);
            self.tracks.retain(|track| !track.is(&gone));
        }
    }

    /// Removes what has gone stale. Returns whether what a screen shows changed.
    pub fn expire(&mut self, now: u64) -> bool {
        let mut changed = false;
        for session in &mut self.list {
            let before = session.seen();
            if session.give_up(now, &mut self.expired_async) {
                changed |= session.seen() != before;
                if let Some(track) = self.tracks.iter_mut().find(|track| track.is(session)) {
                    track.seal(session.clone());
                }
            }
        }
        let before = self.list.len();
        for gone in self.list.iter().filter(|s| s.expired(now)) {
            self.tracks.retain(|track| !track.is(gone));
        }
        self.list.retain(|s| !s.expired(now));
        self.forget(now);
        changed || before != self.list.len()
    }

    /// The computer slept for this long. Neither an agent nor the person could do anything then, so
    /// it does not count towards a limit.
    pub fn slept(&mut self, time: u64) {
        self.reset_process_checks();
        for session in &mut self.list {
            session.slept(time);
        }
        for track in &mut self.tracks {
            track.checkpoint.slept(time);
            for report in &mut track.reports {
                report.heard += time;
            }
            track.forget_at += time;
        }
        for child in &mut self.copilot_children {
            child.forget_at += time;
        }
    }

    pub fn remove_account(&mut self, account_id: &str) {
        self.list.retain(|s| s.account_id != account_id);
        self.tracks
            .retain(|track| track.checkpoint.account_id != account_id);
        self.origins.retain(|key, _| key.account != account_id);
        self.processes.retain(|key, _| key.account != account_id);
        self.expired_async
            .retain(|question| question.key.account != account_id);
        self.copilot_children
            .retain(|child| child.key.account != account_id);
    }
}

#[cfg(test)]
mod tests {
    use super::AgentEvent as E;
    use super::SessionState as S;
    use super::*;

    const T: u64 = 1_000_000_000;

    fn run(events: &[(E, u64)]) -> Sessions {
        let mut sessions = Sessions::default();
        for &(event, at) in events {
            sessions.apply("a", "s", "", event, T + at, T + at);
        }
        sessions
    }

    fn state(sessions: &Sessions) -> Option<SessionState> {
        sessions.list().first().map(|s| s.state)
    }

    #[test]
    fn async_questions_survive_work_and_failure_before_the_inactivity_limit() {
        for (clear, expected) in [
            (E::Started, Some(S::Working)),
            (E::Interrupted, Some(S::Idle)),
            (E::Ended, None),
        ] {
            let mut sessions = run(&[
                (E::Started, 0),
                (E::AsyncQuestionShown, 1),
                (E::Resumed, 2),
                (E::StillWorking, 3),
                (E::Failed, 4),
            ]);
            let late = T + ABANDONED_LIMIT + 3;
            assert!(!sessions.expire(late));
            assert_eq!(state(&sessions), Some(S::NeedsYou));
            assert_eq!(sessions.list()[0].since, T + 1);
            assert!(sessions.apply("a", "s", "", clear, late, late));
            assert_eq!(state(&sessions), expected);
            assert!(!sessions.apply("a", "s", "", E::AsyncQuestionShown, T + 1, late));
            assert_eq!(state(&sessions), expected);
        }
    }

    #[test]
    fn async_question_expiry_uses_session_news_and_keeps_timed_out_calls_retired() {
        for end in [E::Resumed, E::Finished] {
            let call = QuestionCall::new("expired call".into()).unwrap();
            let next = QuestionCall::new("next call".into()).unwrap();
            let mut sessions = run(&[(E::Started, 0)]);
            sessions.apply_event(
                "a",
                "s",
                "",
                (E::AsyncQuestionShown, Some(&call)),
                T + 1,
                T + 1,
            );
            let news = T + 15 * MINUTE;
            sessions.apply("a", "s", "", end, news, news);
            let deadline = news + ABANDONED_LIMIT;
            assert!(!sessions.expire(deadline - 1));
            assert_eq!(state(&sessions), Some(S::NeedsYou));
            assert!(sessions.expire(deadline));
            assert_eq!(state(&sessions), (end == E::Resumed).then_some(S::Working));
            let later = news + WORKING_LIMIT + MINUTE;
            sessions.expire(later);
            assert!(!sessions.apply_event(
                "a",
                "s",
                "",
                (E::AsyncQuestionShown, Some(&call)),
                later,
                later
            ));
            assert_eq!(state(&sessions), None);
            assert!(sessions.apply_event(
                "a",
                "s",
                "",
                (E::AsyncQuestionShown, Some(&next)),
                later,
                later
            ));
            assert!(!sessions.expire(later + ABANDONED_LIMIT - 1));
            assert!(sessions.expire(later + ABANDONED_LIMIT));
            assert_eq!(state(&sessions), Some(S::Working));
        }
    }

    #[test]
    fn a_copy_at_the_async_question_deadline_does_not_extend_the_wait() {
        let call = QuestionCall::new("expired call".into()).unwrap();
        let mut sessions = run(&[(E::Started, 0)]);
        let question = (E::AsyncQuestionShown, Some(&call));
        sessions.apply_event("a", "s", "", question, T + 1, T + 1);
        let deadline = T + 1 + ABANDONED_LIMIT;
        assert!(sessions.apply_event("a", "s", "", question, deadline, deadline));
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn reordered_prompts_and_late_duplicates_leave_the_newer_async_question_waiting() {
        let first = QuestionCall::new("first".into()).unwrap();
        let second = QuestionCall::new("second".into()).unwrap();
        let mut sessions = run(&[(E::Started, 0)]);
        for (at, event, call) in [
            (3, E::AsyncQuestionShown, Some(&second)),
            (2, E::Started, None),
            (1, E::AsyncQuestionShown, Some(&first)),
            (4, E::AsyncQuestionShown, Some(&first)),
            (5, E::Finished, None),
        ] {
            sessions.apply_event("a", "s", "", (event, call), T + at, T + 5);
            assert_eq!(state(&sessions), Some(S::NeedsYou));
            assert_eq!(sessions.list()[0].since, T + 3);
        }
        sessions.apply("a", "s", "", E::Started, T + 6, T + 6);
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn async_questions_keep_sessions_and_named_agents_apart() {
        let mut sessions = Sessions::default();
        let call = QuestionCall::new("same-call-id".into()).unwrap();
        for (offset, session, agent) in [(1, "s", ""), (2, "s", "child"), (3, "other", "")] {
            sessions.apply_event(
                "a",
                session,
                agent,
                (E::AsyncQuestionShown, Some(&call)),
                T + offset,
                T + offset,
            );
        }
        sessions.apply("a", "s", "", E::Started, T + 4, T + 4);
        sessions.apply("a", "s", "", E::Finished, T + 5, T + 5);
        assert_eq!(sessions.list()[0].state, S::NeedsYou);
        assert_eq!(sessions.list()[0].since, T + 2);
        sessions.apply("a", "s", "child", E::Started, T + 6, T + 6);
        assert_eq!(sessions.list()[0].state, S::Finished);
        assert_eq!(sessions.list()[1].state, S::NeedsYou);
        assert_eq!(sessions.list()[1].since, T + 3);
    }

    #[test]
    fn question_answers_win_over_later_starts_of_the_same_call() {
        let call = QuestionCall::new("opaque-call-1".into()).unwrap();
        for start in [10, 11] {
            for answer_arrives_first in [true, false] {
                let mut sessions = run(&[(E::Started, 0)]);
                let mut events = [(E::QuestionShown, start), (E::QuestionAnswered, 10)];
                if answer_arrives_first {
                    events.reverse();
                }
                for (event, at) in events {
                    sessions.apply_event("a", "s", "", (event, Some(&call)), T + at, T + 12);
                }
                assert_eq!(state(&sessions), Some(S::Working));
            }
        }
    }

    #[test]
    fn two_questions_in_one_session_are_answered_individually() {
        let first = QuestionCall::new("opaque-call-1".into()).unwrap();
        let second = QuestionCall::new("opaque-call-2".into()).unwrap();
        let mut sessions = run(&[(E::Started, 0)]);
        for (at, event, call) in [
            (1, E::QuestionShown, None), // The same question can also get an unkeyed permission notice.
            (2, E::QuestionShown, Some(&first)),
            (3, E::QuestionShown, Some(&second)),
            (4, E::QuestionAnswered, Some(&first)),
        ] {
            sessions.apply_event("a", "s", "", (event, call), T + at, T + at);
        }
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 3);
        sessions.apply_event(
            "a",
            "s",
            "",
            (E::QuestionAnswered, Some(&second)),
            T + 5,
            T + 5,
        );
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn a_late_unkeyed_permission_notice_does_not_reopen_an_answered_question() {
        let call = QuestionCall::new("first".into()).unwrap();
        let mut sessions = run(&[(E::Started, 0)]);
        for (at, event, call) in [
            (1, E::QuestionShown, Some(&call)),
            (2, E::QuestionAnswered, Some(&call)),
            (3, E::QuestionPermission, None),
        ] {
            sessions.apply_event("a", "s", "helper", (event, call), T + at, T + at);
        }
        assert_eq!(state(&sessions), Some(S::Working));
        sessions.apply("a", "s", "other", E::QuestionPermission, T + 4, T + 4);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        sessions.apply("a", "s", "other", E::QuestionAnswered, T + 5, T + 5);
        let later = T + 3 + LATE_QUESTION_PERMISSION;
        sessions.apply("a", "s", "helper", E::QuestionPermission, later, later);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
    }

    #[test]
    fn an_unkeyed_answer_leaves_parallel_keyed_questions_waiting() {
        let first = QuestionCall::new("first".into()).unwrap();
        let second = QuestionCall::new("second".into()).unwrap();
        let mut sessions = run(&[(E::Started, 0)]);
        for (at, event, call) in [
            (1, E::QuestionShown, Some(&first)),
            (2, E::QuestionShown, Some(&second)),
            (3, E::QuestionAnswered, None),
            (4, E::QuestionAnswered, Some(&first)),
        ] {
            sessions.apply_event("a", "s", "", (event, call), T + at, T + at);
        }
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 2);
    }

    #[test]
    fn follows_a_turn_from_start_through_approval_to_finish() {
        let mut sessions = run(&[(E::Started, 0)]);
        assert_eq!(state(&sessions), Some(S::Working));
        sessions.apply("a", "s", "", E::NeedsYou, T + 10, T + 10);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        // The later notification does not restart the waiting time.
        sessions.apply("a", "s", "", E::NeedsYou, T + 6_000, T + 6_000);
        assert_eq!(sessions.list()[0].since, T + 10);
        sessions.apply("a", "s", "", E::Resumed, T + 7_000, T + 7_000);
        assert_eq!(state(&sessions), Some(S::Working));
        sessions.apply("a", "s", "", E::Finished, T + 9_000, T + 9_000);
        assert_eq!(state(&sessions), Some(S::Finished));
        assert_eq!(sessions.list()[0].started_at, Some(T));
    }

    #[test]
    fn interrupt_failure_and_recovery() {
        assert_eq!(
            state(&run(&[(E::Started, 0), (E::Interrupted, 1)])),
            Some(S::Idle)
        );
        assert_eq!(
            state(&run(&[(E::Started, 0), (E::Failed, 1)])),
            Some(S::Failed)
        );
        assert_eq!(
            state(&run(&[(E::Started, 0), (E::Failed, 1), (E::Recovered, 2)])),
            Some(S::Working)
        );
        // A model answer is not an approval.
        assert_eq!(
            state(&run(&[(E::NeedsYou, 0), (E::Recovered, 1)])),
            Some(S::NeedsYou)
        );
        assert_eq!(state(&run(&[(E::Interrupted, 0)])), None);
    }

    #[test]
    fn late_or_reordered_events_never_undo_newer_ones() {
        // The start arrives after the finish it preceded.
        assert_eq!(
            state(&run(&[(E::Finished, 100), (E::Started, 50)])),
            Some(S::Finished)
        );
        // A tool report delivered after the turn ended.
        assert_eq!(
            state(&run(&[
                (E::Started, 0),
                (E::Finished, 10),
                (E::Resumed, 20)
            ])),
            Some(S::Finished)
        );
        // Anything after the session closed.
        let closed = run(&[(E::Started, 0), (E::Ended, 10), (E::Resumed, 20)]);
        assert_eq!(state(&closed), None);
    }

    #[test]
    fn closing_a_working_session_clears_it_without_a_finished_alert() {
        let mut sessions = run(&[(E::Started, 0)]);
        assert!(sessions.apply("a", "s", "", E::Ended, T + 1, T + 1));
        assert!(sessions.list().is_empty());
    }

    #[test]
    fn accounts_and_sessions_never_share_state() {
        let mut sessions = Sessions::default();
        sessions.apply("work", "s", "", E::NeedsYou, T, T);
        sessions.apply("home", "s", "", E::Started, T, T);
        sessions.apply("home", "other", "", E::Started, T, T);
        sessions.apply("home", "s", "", E::Finished, T + 1, T + 1);
        let states: Vec<_> = sessions
            .list()
            .iter()
            .map(|s| (s.account_id.as_str(), s.id.as_str(), s.state))
            .collect();
        assert_eq!(
            states,
            [
                ("work", "s", S::NeedsYou),
                ("home", "s", S::Finished),
                ("home", "other", S::Working)
            ]
        );
        sessions.remove_account("home");
        assert_eq!(sessions.list().len(), 1);
    }

    #[test]
    fn each_state_expires_on_its_own_clock() {
        for (event, limit) in [
            (E::Started, WORKING_LIMIT),
            (E::NeedsYou, NEEDS_YOU_LIMIT),
            (E::Finished, ENDED_LIMIT),
            (E::Failed, ENDED_LIMIT),
        ] {
            let mut sessions = run(&[(event, 0)]);
            assert!(!sessions.expire(T + limit - 1), "{event:?}");
            assert!(sessions.expire(T + limit), "{event:?}");
        }
        // Tool reports keep a long turn alive.
        let mut sessions = run(&[(E::Started, 0), (E::Resumed, WORKING_LIMIT - 1)]);
        assert!(!sessions.expire(T + WORKING_LIMIT + 1));
    }

    #[test]
    fn an_account_cannot_fill_memory() {
        let mut sessions = Sessions::default();
        for n in 0..100u64 {
            sessions.apply("a", &n.to_string(), "", E::Started, T + n, T + n);
        }
        assert_eq!(sessions.list().len(), MAX_PER_ACCOUNT);
        assert_eq!(sessions.list()[0].id, "68");
    }

    #[test]
    fn sleep_does_not_count_towards_a_limit() {
        let mut sessions = run(&[(E::NeedsYou, 0)]);
        sessions.apply("a", "closed", "", E::Ended, T, T);
        let sleep = 3 * NEEDS_YOU_LIMIT;
        sessions.slept(sleep);
        // A hook the sleep froze reports the closed session late.
        assert!(!sessions.apply("a", "closed", "", E::Resumed, T, T + sleep + 1));
        assert!(!sessions.expire(T + sleep + NEEDS_YOU_LIMIT - 1));
        assert!(sessions.expire(T + sleep + NEEDS_YOU_LIMIT));
    }

    /// Events of several agents of one session: `(agent, event, at)`, arriving in this order.
    fn run_agents(events: &[(&str, E, u64)]) -> Sessions {
        let mut sessions = Sessions::default();
        for &(agent, event, at) in events {
            sessions.apply("a", "s", agent, event, T + at, T + 1_000);
        }
        sessions
    }

    #[test]
    fn an_agent_that_waits_is_shown_whatever_the_others_do() {
        for other in [
            ("", E::Resumed),
            ("two", E::Resumed),
            ("two", E::AgentEnded),
            ("", E::StillWorking),
            ("", E::Started),
            ("", E::Failed),
            ("", E::Interrupted),
        ] {
            let mut sessions = run_agents(&[
                ("", E::Started, 0),
                ("one", E::NeedsYou, 10),
                (other.0, other.1, 20),
            ]);
            assert_eq!(state(&sessions), Some(S::NeedsYou), "{other:?}");
            assert_eq!(sessions.list()[0].since, T + 10, "{other:?}");
            sessions.apply("a", "s", "one", E::Resumed, T + 30, T + 1_000);
            // What the main agent does then: a failure or an interrupt stays one.
            let main = match other {
                ("", E::Failed) => S::Failed,
                ("", E::Interrupted) => S::Idle,
                _ => S::Working,
            };
            assert_eq!(state(&sessions), Some(main), "{other:?}");
        }
    }

    #[test]
    fn the_end_of_the_last_wait_shows_what_the_main_agent_does() {
        for (ending, shown) in [
            (E::Failed, S::Failed),
            (E::Interrupted, S::Idle),
            (E::Finished, S::Finished),
        ] {
            // The finish is older than the request, so it leaves that alone, even when it arrives last.
            let sessions = run_agents(&[
                ("", E::Started, 0),
                ("one", E::NeedsYou, 30),
                ("", ending, 20),
            ]);
            assert_eq!(state(&sessions), Some(S::NeedsYou), "{ending:?}");
            let mut sessions = sessions;
            // A tool of the subagent does not restart a turn that ended.
            assert!(sessions.apply("a", "s", "one", E::Resumed, T + 40, T + 1_000));
            assert_eq!(state(&sessions), Some(shown), "{ending:?}");
            assert_eq!(sessions.list()[0].since, T + 20, "{ending:?}");
        }
        // A new prompt is new work, whatever the screen showed meanwhile.
        let sessions = run_agents(&[
            ("", E::Started, 0),
            ("one", E::NeedsYou, 30),
            ("", E::Finished, 20),
            ("", E::Started, 50),
        ]);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].started_at, Some(T + 50));
    }

    fn opencode_report(
        session: &str,
        agent: Option<&str>,
        event: AgentEvent,
        call: Option<&str>,
        at: u64,
    ) -> super::super::wire::Report {
        super::super::wire::Report {
            token: String::new(),
            provider: Provider::OpenCode,
            account: "a".into(),
            session: session.into(),
            agent: agent.map(Into::into),
            event,
            question_call: call.and_then(|id| QuestionCall::new(id.into())),
            source_event: None,
            at,
            origin: None,
        }
    }

    #[test]
    fn opencode_closes_a_main_stand_in_question_when_the_turn_ends_or_a_new_one_starts() {
        use AgentEvent::{Failed, Finished, Interrupted, QuestionShown, Started};

        for (event, expected) in [
            (Finished, SessionState::Finished),
            (Interrupted, SessionState::Idle),
            (Failed, SessionState::Failed),
            (Started, SessionState::Working),
        ] {
            let mut sessions = Sessions::default();
            sessions.apply("a", "main", "", E::Started, T, T);
            // The lookup for the question failed. A later one found the main session.
            let question = opencode_report("main", Some("main"), QuestionShown, Some("q"), T + 1);
            sessions.apply_report(&question, T + 1);
            assert_eq!(sessions.list()[0].state, SessionState::NeedsYou);
            sessions.apply_report(&opencode_report("main", None, event, None, T + 2), T + 2);
            assert_eq!(sessions.list()[0].state, expected, "{event:?}");
        }
    }

    #[test]
    fn opencode_closes_stand_in_waits_when_the_question_or_child_ends() {
        use AgentEvent::{AgentEnded, QuestionAnswered, QuestionShown};

        let question = ("child", "child", QuestionShown, Some("first"));
        let answer = ("child", "child", QuestionAnswered, Some("first"));
        let second = ("child", "child", QuestionShown, Some("second"));
        let second_answer = ("child", "child", QuestionAnswered, Some("second"));
        let finish = ("child", "child", AgentEnded, None);
        let routed_finish = ("main", "child", AgentEnded, None);
        let other = ("other", "other", QuestionShown, Some("first"));
        let other_answer = ("other", "other", QuestionAnswered, Some("first"));
        let other_finish = ("main", "other", AgentEnded, None);
        for steps in [
            vec![(question, &["child"][..]), (answer, &[])],
            vec![(question, &["child"]), (finish, &[])],
            vec![(question, &["child"]), (routed_finish, &[])],
            vec![
                (question, &["child"]),
                (second, &["child"]),
                (answer, &["child"]),
                (second_answer, &[]),
            ],
            vec![
                (question, &["child"]),
                (second, &["child"]),
                (answer, &["child"]),
                (routed_finish, &[]),
            ],
            vec![(question, &["child"]), (second, &["child"]), (finish, &[])],
            vec![
                (question, &["child"]),
                (other, &["child", "other"]),
                (routed_finish, &["other"]),
                (other_answer, &[]),
            ],
            vec![
                (question, &["child"]),
                (other, &["child", "other"]),
                (answer, &["other"]),
                (other_finish, &[]),
            ],
            vec![
                (question, &["child"]),
                (other, &["child", "other"]),
                (finish, &["other"]),
                (other_finish, &[]),
            ],
        ] {
            // The regular session started before the child asks anything.
            let mut sessions = Sessions::default();
            sessions.apply("a", "main", "", E::Started, T, T);
            for (index, ((session, agent, event, call), waiting)) in steps.into_iter().enumerate() {
                let at = T + 1 + index as u64;
                sessions.apply_report(&opencode_report(session, Some(agent), event, call, at), at);
                let states: Vec<_> = sessions
                    .list()
                    .iter()
                    .map(|s| (s.id.as_str(), s.state))
                    .collect();
                let expected: Vec<_> = std::iter::once(("main", SessionState::Working))
                    .chain(waiting.iter().map(|&id| (id, SessionState::NeedsYou)))
                    .collect();
                assert_eq!(states, expected, "{event:?} for {agent}");
            }
        }
    }

    #[test]
    fn a_close_that_arrives_after_the_next_prompt_leaves_the_session() {
        let mut sessions = run_agents(&[
            ("", E::Started, 0),
            ("one", E::NeedsYou, 5),
            ("", E::Started, 20),
        ]);
        // What waited before the close is gone; the session and the new work are not.
        assert!(sessions.apply("a", "s", "", E::Ended, T + 10, T + 1_000));
        assert_eq!(state(&sessions), Some(S::Working));
        for event in [E::NeedsYou, E::Finished, E::Ended] {
            assert!(
                !sessions.apply("a", "s", "two", event, T + 8, T + 1_000),
                "{event:?}"
            );
        }
        assert_eq!(state(&sessions), Some(S::Working));
        assert!(sessions.apply("a", "s", "", E::Ended, T + 30, T + 1_000));
        assert!(sessions.list().is_empty());
    }

    #[test]
    fn a_reopened_session_takes_nothing_from_before_it_closed() {
        let mut sessions = run_agents(&[
            ("", E::Started, 0),
            ("", E::Ended, 10),
            ("", E::Started, 20),
        ]);
        for (agent, event) in [
            ("one", E::NeedsYou),
            ("", E::StillNeedsYou),
            ("", E::FormShown),
            ("one", E::Finished),
            ("", E::Ended),
        ] {
            assert!(
                !sessions.apply("a", "s", agent, event, T + 10, T + 1_000),
                "{agent} {event:?}"
            );
            assert_eq!(state(&sessions), Some(S::Working), "{agent} {event:?}");
        }
        // Long after the close was forgotten, too.
        let late = T + CLOSED_MEMORY * 5;
        assert!(!sessions.apply("a", "s", "one", E::NeedsYou, T + 9, late));
    }

    #[test]
    fn the_end_of_a_subagent_counts_before_its_session_shows_anything() {
        let mut sessions = Sessions::default();
        assert!(!sessions.apply("a", "s", "one", E::AgentEnded, T + 30, T + 100));
        // Older than the end, so it was answered or dropped with the agent.
        assert!(!sessions.apply("a", "s", "one", E::NeedsYou, T + 20, T + 100));
        assert!(sessions.list().is_empty());
        assert!(sessions.apply("a", "s", "", E::Started, T + 10, T + 100));
        assert!(!sessions.apply("a", "s", "one", E::NeedsYou, T + 25, T + 100));
        assert_eq!(state(&sessions), Some(S::Working));
        // Another session and another agent are not concerned.
        assert!(sessions.apply("a", "other", "one", E::NeedsYou, T + 20, T + 100));
        assert!(sessions.apply("a", "s", "two", E::NeedsYou, T + 20, T + 100));

        let mut sessions = Sessions::default();
        for n in 0..MAX_HIDDEN * 2 {
            sessions.apply("a", &n.to_string(), "one", E::AgentEnded, T, T);
        }
        assert_eq!(sessions.tracks.len(), MAX_HIDDEN);
        sessions.remove_account("a");
        assert!(sessions.tracks.is_empty());
    }

    #[test]
    fn a_form_and_a_permission_request_are_answered_apart() {
        let both = [
            ("", E::Started, 0),
            ("", E::NeedsYou, 10),
            ("", E::FormShown, 20),
        ];
        for (answer, left_since) in [(E::FormAnswered, 10), (E::Resumed, 20)] {
            let mut sessions = run_agents(&both);
            sessions.apply("a", "s", "", answer, T + 30, T + 1_000);
            assert_eq!(state(&sessions), Some(S::NeedsYou), "{answer:?}");
            assert_eq!(sessions.list()[0].since, T + left_since, "{answer:?}");
        }
        // A form answered before it was reported open: the report is late, the permission stays.
        let sessions = run_agents(&[
            ("", E::NeedsYou, 10),
            ("", E::FormAnswered, 30),
            ("", E::FormShown, 20),
        ]);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 10);
        // Nor does a form's news make a later tool report of its agent look old.
        let sessions = run_agents(&[
            ("", E::NeedsYou, 10),
            ("", E::FormShown, 40),
            ("", E::Resumed, 30),
            ("", E::FormAnswered, 50),
        ]);
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn a_question_and_its_permission_report_keep_one_wait_until_the_question_finishes() {
        let mut sessions = run_agents(&[("", E::QuestionShown, 10)]);
        sessions.apply("a", "s", "", E::QuestionShown, T + 20, T + 1_000);
        sessions.apply("a", "s", "", E::Resumed, T + 30, T + 1_000);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 10);
        sessions.apply("a", "s", "", E::QuestionAnswered, T + 40, T + 1_000);
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn a_reminder_names_no_agent_and_is_not_taken_for_a_permission_request() {
        // The only sign of a request: the main agent's next tool answers it, a form's answer does not.
        let mut sessions = run_agents(&[("", E::Started, 0), ("", E::StillNeedsYou, 10)]);
        sessions.apply("a", "s", "", E::FormAnswered, T + 20, T + 1_000);
        sessions.apply("a", "s", "one", E::Resumed, T + 20, T + 1_000);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        sessions.apply("a", "s", "", E::Resumed, T + 30, T + 1_000);
        assert_eq!(state(&sessions), Some(S::Working));

        // The main agent's own request is another wait than the reminder before it.
        let mut sessions = run_agents(&[("", E::StillNeedsYou, 10), ("", E::NeedsYou, 20)]);
        sessions.apply("a", "s", "", E::Resumed, T + 30, T + 1_000);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 10);
        // A reminder that overtook its request is that request.
        let mut sessions = run_agents(&[("", E::StillNeedsYou, 20), ("", E::NeedsYou, 10)]);
        sessions.apply("a", "s", "", E::Resumed, T + 30, T + 1_000);
        assert_eq!(state(&sessions), Some(S::Working));
        // It does not make the main agent's other news look old.
        let mut sessions = run_agents(&[
            ("", E::Started, 0),
            ("", E::StillNeedsYou, 30),
            ("", E::Finished, 20),
        ]);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 30);
        sessions.apply("a", "s", "", E::Resumed, T + 40, T + 1_000);
        assert_eq!(state(&sessions), Some(S::Finished));
    }

    #[test]
    fn a_request_nobody_answers_after_the_main_agent_stopped_ends_in_time() {
        for (ending, shown) in [(E::Failed, S::Failed), (E::Interrupted, S::Idle)] {
            let stopped = 20 * MINUTE;
            let mut sessions = Sessions::default();
            sessions.apply("a", "s", "", E::Started, T, T);
            sessions.apply("a", "s", "one", E::NeedsYou, T, T);
            assert!(!sessions.expire(T + stopped - 1));
            sessions.apply("a", "s", "", ending, T + stopped, T + stopped);
            let end = T + stopped + ABANDONED_LIMIT;
            assert!(!sessions.expire(end - 1), "{ending:?}");
            assert_eq!(state(&sessions), Some(S::NeedsYou), "{ending:?}");
            assert!(sessions.expire(end), "{ending:?}");
            assert_eq!(state(&sessions), Some(shown), "{ending:?}");
            assert_eq!(sessions.list()[0].since, T + stopped);
            assert!(sessions.expire(end + ENDED_LIMIT), "{ending:?}");
            assert!(sessions.list().is_empty());
        }
        // Heard again, it counts from then, and time asleep does not count.
        let mut sessions = Sessions::default();
        sessions.apply("a", "s", "", E::Failed, T, T);
        sessions.apply("a", "s", "one", E::NeedsYou, T, T);
        let again = T + 10 * MINUTE;
        sessions.apply("a", "s", "one", E::NeedsYou, again, again);
        sessions.slept(60 * MINUTE);
        let end = again + 60 * MINUTE + ABANDONED_LIMIT;
        assert!(!sessions.expire(end - 1));
        assert!(sessions.expire(end));
        assert_eq!(state(&sessions), Some(S::Failed));
    }

    #[test]
    fn each_waiting_agent_is_let_go_by_its_own_news_or_by_the_end_of_all() {
        let two = [
            ("one", E::NeedsYou, 10),
            ("two", E::NeedsYou, 20),
            // Says who waits to nobody: it adds no third one.
            ("", E::StillNeedsYou, 30),
        ];
        let mut sessions = run_agents(&two);
        assert_eq!(sessions.list()[0].since, T + 10);
        // One was refused and ended without running its tool.
        assert!(sessions.apply("a", "s", "one", E::AgentEnded, T + 40, T + 1_000));
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 20, "the longest left");
        assert!(sessions.apply("a", "s", "two", E::Resumed, T + 50, T + 1_000));
        assert_eq!(state(&sessions), Some(S::Working));

        let mut sessions = run_agents(&two);
        sessions.apply("a", "s", "", E::Finished, T + 40, T + 1_000);
        assert_eq!(state(&sessions), Some(S::Finished));
        // Started before the end, arrived after it.
        assert!(!sessions.apply("a", "s", "three", E::NeedsYou, T + 35, T + 1_000));
        assert_eq!(state(&sessions), Some(S::Finished));

        // The reminder is the only sign of some requests.
        assert_eq!(
            state(&run_agents(&[
                ("", E::Started, 0),
                ("", E::StillNeedsYou, 10)
            ])),
            Some(S::NeedsYou)
        );
    }

    #[test]
    fn order_counts_within_one_agent_only() {
        // One agent's request overtaken by another's news.
        let request = run_agents(&[
            ("", E::Started, 0),
            ("two", E::Resumed, 20),
            ("one", E::NeedsYou, 10),
        ]);
        assert_eq!(state(&request), Some(S::NeedsYou));
        // Overtaken by its own answer.
        let answered = run_agents(&[
            ("", E::Started, 0),
            ("one", E::Resumed, 20),
            ("one", E::NeedsYou, 10),
        ]);
        assert_eq!(state(&answered), Some(S::Working));
        // An older report of another agent does not undo a failure.
        let failed = run_agents(&[("", E::Failed, 20), ("one", E::Resumed, 10)]);
        assert_eq!(state(&failed), Some(S::Failed));
    }

    #[test]
    fn a_closed_session_opens_again_when_the_person_uses_it() {
        let close = [(E::Started, 0), (E::Ended, 10)];
        let mut sessions = run(&close);
        for late in [E::Started, E::NeedsYou, E::Resumed] {
            assert!(
                !sessions.apply("a", "s", "", late, T + 5, T + 20),
                "{late:?}"
            );
        }
        assert!(!sessions.apply("a", "s", "", E::Resumed, T + 15, T + 20));
        assert!(sessions.apply("a", "s", "", E::Started, T + 2_000, T + 2_100));
        assert!(sessions.apply("a", "s", "", E::NeedsYou, T + 3_000, T + 3_100));
        assert_eq!(state(&sessions), Some(S::NeedsYou));
    }

    /// Every order in which the same reports can arrive.
    fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
        if items.is_empty() {
            return vec![Vec::new()];
        }
        let mut all = Vec::new();
        for first in 0..items.len() {
            let mut rest = items.to_vec();
            let item = rest.remove(first);
            for mut order in orders(&rest) {
                order.insert(0, item.clone());
                all.push(order);
            }
        }
        all
    }

    /// What a screen shows, and when each session's limit ends.
    fn seen(sessions: &Sessions) -> Vec<(String, SessionState, u64, Option<u64>, u64)> {
        sessions
            .list()
            .iter()
            .map(|s| (s.id.clone(), s.state, s.since, s.started_at, s.expires_at))
            .collect()
    }

    #[test]
    fn every_order_of_the_same_reports_shows_the_same() {
        // The reports, and the state and its start that they add up to.
        type Scenario<'a> = (&'a [(&'a str, E, u64)], Option<(SessionState, u64)>);
        let (working, needs_you, idle) = (S::Working, S::NeedsYou, S::Idle);
        let scenarios: [Scenario; 15] = [
            // A form of a subagent that ended; a newer form than the end stays.
            (
                &[
                    ("", E::Started, 10),
                    ("one", E::FormShown, 20),
                    ("one", E::AgentEnded, 30),
                ],
                Some((working, 30)),
            ),
            (
                &[
                    ("", E::Started, 10),
                    ("one", E::AgentEnded, 20),
                    ("one", E::FormShown, 30),
                ],
                Some((needs_you, 30)),
            ),
            // A form answered, and an interrupt, before anything showed the session.
            (
                &[("", E::FormShown, 20), ("", E::FormAnswered, 30)],
                Some((working, 30)),
            ),
            (
                &[("", E::Started, 20), ("", E::Interrupted, 30)],
                Some((idle, 30)),
            ),
            (
                &[
                    ("", E::Started, 10),
                    ("", E::FormShown, 20),
                    ("", E::Interrupted, 30),
                ],
                Some((needs_you, 20)),
            ),
            // A reminder from before an interrupt.
            (
                &[
                    ("", E::Started, 10),
                    ("", E::StillNeedsYou, 20),
                    ("", E::Interrupted, 30),
                ],
                Some((needs_you, 20)),
            ),
            (
                &[("", E::StillNeedsYou, 20), ("", E::Interrupted, 30)],
                Some((needs_you, 20)),
            ),
            // A prompt takes the main agent's request and form off the screen.
            (
                &[
                    ("", E::NeedsYou, 10),
                    ("", E::FormShown, 20),
                    ("", E::Started, 30),
                ],
                Some((working, 30)),
            ),
            // A close, the prompt that opens the session again, and its request.
            (
                &[
                    ("", E::Ended, 20),
                    ("", E::Started, 30),
                    ("", E::NeedsYou, 40),
                ],
                Some((needs_you, 40)),
            ),
            (
                &[
                    ("", E::Started, 10),
                    ("", E::Ended, 20),
                    ("", E::Started, 30),
                    ("", E::NeedsYou, 40),
                ],
                Some((needs_you, 40)),
            ),
            (
                &[
                    ("", E::Started, 10),
                    ("one", E::NeedsYou, 15),
                    ("", E::Ended, 20),
                    ("", E::Started, 30),
                ],
                Some((working, 30)),
            ),
            (
                &[
                    ("", E::Started, 30),
                    ("", E::NeedsYou, 40),
                    ("", E::Ended, 50),
                ],
                None,
            ),
            // A request of a subagent, the reminder of it and the subagent's end.
            (
                &[
                    ("", E::Started, 5),
                    ("one", E::NeedsYou, 10),
                    ("", E::StillNeedsYou, 20),
                    ("one", E::AgentEnded, 30),
                ],
                Some((working, 30)),
            ),
            // Reports of one moment: the request stays.
            (
                &[
                    ("", E::Started, 10),
                    ("one", E::NeedsYou, 10),
                    ("one", E::AgentEnded, 10),
                ],
                Some((needs_you, 10)),
            ),
            (
                &[
                    ("", E::Finished, 10),
                    ("one", E::NeedsYou, 10),
                    ("", E::Started, 10),
                ],
                Some((needs_you, 10)),
            ),
        ];
        for (scenario, shown) in scenarios {
            // All heard at the same moment.
            let expected = seen(&run_agents(scenario));
            let first = expected.first().map(|s| (s.1, s.2 - T));
            assert_eq!(first, shown, "{scenario:?}");
            for order in orders(scenario) {
                assert_eq!(seen(&run_agents(&order)), expected, "{order:?}");
            }
        }
        // One order cannot show the same. A request heard after the end of its own subagent is all
        // that is known of the session, and nothing says there is something to show. Heard before the
        // end, it showed the session, which then stays at work.
        let request = ("one", E::NeedsYou, 20);
        let end = ("one", E::AgentEnded, 30);
        assert_eq!(state(&run_agents(&[request, end])), Some(S::Working));
        assert_eq!(state(&run_agents(&[end, request])), None);
    }

    #[test]
    fn a_late_report_neither_restarts_a_limit_nor_moves_a_state() {
        let mut sessions = run(&[(E::Started, 0), (E::Finished, 20)]);
        let before = seen(&sessions);
        for (agent, event) in [("one", E::NeedsYou), ("", E::Started), ("one", E::Resumed)] {
            let late = T + 4 * MINUTE;
            assert!(!sessions.apply("a", "s", agent, event, T + 10, late));
        }
        assert_eq!(seen(&sessions), before);
        assert!(sessions.expire(T + 20 + ENDED_LIMIT));
    }

    #[test]
    fn folding_old_reports_loses_nothing_that_still_counts() {
        let mut sessions = run_agents(&[("", E::Started, 10), ("one", E::NeedsYou, 20)]);
        let many = MAX_REPORTS as u64 * 3;
        for n in 0..many {
            sessions.apply("a", "s", "two", E::Resumed, T + 30 + n, T + 1_000);
        }
        assert_eq!(sessions.tracks[0].reports.len(), MAX_REPORTS);
        let shown = &sessions.list()[0];
        assert_eq!(shown.seen(), (S::NeedsYou, T + 20, Some(T + 10)));
        // From before what was folded: it has no place any more.
        assert!(!sessions.apply("a", "s", "", E::Ended, T + 15, T + 1_000));
        assert!(sessions.apply("a", "s", "one", E::Resumed, T + 500, T + 1_000));
        assert_eq!(
            sessions.list()[0].seen(),
            (S::Working, T + 500, Some(T + 10))
        );

        // A closed session keeps its close, however much it is told before the next prompt.
        let mut sessions = run(&[(E::Ended, 10)]);
        for n in 0..many {
            sessions.apply("a", "s", "two", E::Resumed, T + 100 + n, T + 1_000);
        }
        assert!(sessions.list().is_empty());
        assert!(sessions.apply("a", "s", "", E::Started, T + 20, T + 1_000));
        assert_eq!(state(&sessions), Some(S::Working));
    }

    #[test]
    fn a_request_let_go_does_not_come_back_with_a_later_report() {
        let mut sessions = run_agents(&[("", E::Failed, 20), ("one", E::NeedsYou, 30)]);
        let end = T + 1_000 + ABANDONED_LIMIT;
        assert!(sessions.expire(end));
        assert!(!sessions.apply("a", "s", "two", E::Resumed, T + 25, end));
        assert!(!sessions.apply("a", "s", "two", E::Resumed, T + 40, end));
        assert_eq!(state(&sessions), Some(S::Failed));
    }

    #[test]
    fn a_session_that_shows_nothing_takes_no_place_and_is_forgotten() {
        let mut sessions = Sessions::default();
        for n in 0..MAX_PER_ACCOUNT as u64 {
            sessions.apply("a", &n.to_string(), "", E::Started, T + n, T + n);
        }
        let shown = seen(&sessions);
        for n in 0..MAX_HIDDEN * 2 {
            let id = format!("hidden-{n}");
            sessions.apply("a", &id, "", E::Ended, T + 100, T + 100);
        }
        assert_eq!(seen(&sessions), shown);
        assert_eq!(sessions.tracks.len(), MAX_PER_ACCOUNT + MAX_HIDDEN);
        sessions.expire(T + 100 + CLOSED_MEMORY);
        assert_eq!(sessions.tracks.len(), MAX_PER_ACCOUNT);
    }

    #[test]
    fn copilot_news_of_a_subagent_ends_the_session_it_was_filed_as_by_itself() {
        use AgentEvent::{NeedsYou, Resumed, Started};

        let copilot = Provider::from_token("copilot").expect("Copilot is supported");
        let report = |session: &str, agent: Option<&str>, event, at| super::super::wire::Report {
            provider: copilot,
            ..opencode_report(session, agent, event, None, at)
        };
        let mut sessions = Sessions::default();
        sessions.apply_report(&report("root", None, Started, T), T);
        // A notification that names only the sub-agent's own session.
        sessions.apply_report(&report("child", None, NeedsYou, T + 1), T + 1);
        assert_eq!(sessions.list().len(), 2);
        // Its next hook names both, so the request is answered and that session goes.
        sessions.apply_report(&report("root", Some("child"), Resumed, T + 2), T + 2);
        assert_eq!(sessions.list().len(), 1);
        assert_eq!(sessions.list()[0].state, SessionState::Working);
        // The same sub-agent may ask again at once.
        sessions.apply_report(&report("child", None, NeedsYou, T + 4), T + 4);
        assert_eq!(sessions.list().len(), 2);
        // News older than that request does not answer it.
        sessions.apply_report(&report("root", Some("child"), Resumed, T + 3), T + 5);
        assert_eq!(sessions.list().len(), 2);
    }

    #[test]
    fn copilot_child_notices_older_than_an_answer_or_stop_do_not_create_sessions() {
        for event in [E::Resumed, E::AgentEnded] {
            let report =
                |account: &str, session: &str, agent, event, at| super::super::wire::Report {
                    provider: Provider::Copilot,
                    account: account.to_string(),
                    ..opencode_report(session, agent, event, None, at)
                };
            let mut sessions = Sessions::default();
            sessions.apply_report(&report("a", "root", None, E::Started, T), T);
            sessions.apply_report(&report("a", "root", Some("child"), event, T + 2), T + 2);
            sessions.apply_report(&report("a", "child", None, E::NeedsYou, T + 1), T + 3);
            assert!(!sessions.list().iter().any(|s| s.is("a", "child")));

            sessions.apply_report(&report("b", "child", None, E::NeedsYou, T + 1), T + 3);
            assert!(sessions.list().iter().any(|s| s.is("b", "child")));
            sessions.apply_report(&report("a", "child", None, E::NeedsYou, T + 4), T + 4);
            assert!(sessions.list().iter().any(|s| s.is("a", "child")));
        }
    }

    #[test]
    fn remembered_copilot_children_are_bounded_and_age_out() {
        let mut sessions = Sessions::default();
        for index in 0..=MAX_HIDDEN {
            let child = index.to_string();
            let at = T + index as u64;
            sessions.apply_report(
                &super::super::wire::Report {
                    provider: Provider::Copilot,
                    ..opencode_report("root", Some(&child), E::AgentEnded, None, at)
                },
                at,
            );
        }
        assert_eq!(sessions.copilot_children.len(), MAX_HIDDEN);
        assert!(sessions
            .copilot_children
            .iter()
            .all(|child| child.key.session != "0"));
        sessions.expire(T + MAX_HIDDEN as u64 + CLOSED_MEMORY);
        assert!(sessions.copilot_children.is_empty());
    }

    #[test]
    fn exited_programs_clear_only_the_sessions_they_can_be_linked_to() {
        let pid = |created| ProcessIdentity { pid: 42, created };
        let report = |session: &str, provider, agent, event, at| super::super::wire::Report {
            provider,
            ..opencode_report(session, agent, event, None, at)
        };
        let mut sessions = Sessions::default();
        let mut observe = |session, provider, agent, event, at, process| {
            let report = report(session, provider, agent, event, at);
            sessions.apply_report(&report, at);
            sessions.observe_process(&report, |_, _| process, |_, _| false);
        };
        use Provider::{Claude, Codex, Copilot, OpenCode};
        observe("ended", Copilot, None, E::Started, T, Some(pid(1)));
        observe("ended", Copilot, None, E::NeedsYou, T + 1, Some(pid(1)));
        observe("living", Claude, None, E::Started, T, Some(pid(2)));
        observe("unknown", Claude, None, E::Started, T, Some(pid(3)));
        observe("missing", Claude, None, E::Started, T, None);
        observe("resumed", Codex, None, E::Started, T, Some(pid(1)));
        observe("resumed", Codex, None, E::Started, T + 2, Some(pid(2)));
        observe("resumed", Codex, None, E::Started, T + 1, Some(pid(1)));
        observe(
            "new-chain-unknown",
            Claude,
            None,
            E::Started,
            T,
            Some(pid(1)),
        );
        observe("new-chain-unknown", Claude, None, E::Started, T + 1, None);
        observe("shared", OpenCode, None, E::Started, T, Some(pid(1)));
        observe(
            "child",
            Copilot,
            Some("child-id"),
            E::NeedsYou,
            T,
            Some(pid(1)),
        );
        observe("child-wait", Claude, None, E::Started, T, Some(pid(1)));
        observe(
            "child-wait",
            Claude,
            Some("child-id"),
            E::NeedsYou,
            T + 1,
            Some(pid(1)),
        );
        observe("finished", Copilot, None, E::Started, T, Some(pid(1)));
        observe("finished", Copilot, None, E::Finished, T + 1, Some(pid(1)));
        observe("background", Claude, None, E::Started, T, Some(pid(1)));
        observe(
            "background",
            Claude,
            None,
            E::StillWorking,
            T + 1,
            Some(pid(1)),
        );

        let probe = |identity: ProcessIdentity| match identity.created {
            1 => Some(true),
            2 => Some(false), // same PID, different birth
            _ => None,
        };
        assert!(!sessions.expire_exited(T + 5_000, || Some(5_000), probe));
        assert!(sessions.expire_exited(T + 10_000, || Some(10_000), probe));
        let mut remaining: Vec<_> = sessions
            .list()
            .iter()
            .map(|session| session.id.as_str())
            .collect();
        remaining.sort_unstable();
        assert_eq!(
            remaining,
            [
                "background",
                "child",
                "child-wait",
                "finished",
                "living",
                "missing",
                "new-chain-unknown",
                "resumed",
                "shared",
                "unknown"
            ],
        );
        sessions.apply_report(
            &report("ended", Copilot, None, E::NeedsYou, T + 10_001),
            T + 10_001,
        );
        assert!(sessions.list().iter().any(|s| s.id == "ended"));
    }

    #[test]
    fn process_checks_confirm_exit_after_awake_time_only() {
        let mut sessions = Sessions::default();
        let report = super::super::wire::Report {
            provider: Provider::Copilot,
            ..opencode_report("root", None, E::Started, None, T)
        };
        sessions.apply_report(&report, T);
        let program = ProcessIdentity { pid: 1, created: 1 };
        sessions.observe_process(&report, |_, _| Some(program), |_, _| false);
        let exited = |_| Some(true);
        assert!(!sessions.expire_exited(T + 5_000, || Some(5_000), exited));
        assert!(!sessions.expire_exited(T + 9_999, || panic!("rechecked too soon"), exited));
        assert!(!sessions.expire_exited(T + 11_000, || Some(5_001), exited));
        assert!(!sessions.expire_exited(T + 16_000, || Some(10_001), exited));
        assert!(sessions.expire_exited(T + 21_000, || Some(15_001), exited));
    }

    #[test]
    fn process_probe_stays_parked_without_a_linked_session() {
        let mut sessions = Sessions::default();
        assert!(!sessions.expire_exited(
            T,
            || panic!("no call without a watch"),
            |_| { panic!("no process to check") }
        ));
    }

    const fn program(created: u64) -> ProcessIdentity {
        ProcessIdentity { pid: 42, created }
    }

    fn claude_report(agent: Option<&str>, event: E, at: u64) -> super::super::wire::Report {
        super::super::wire::Report {
            provider: Provider::Claude,
            origin: Some(AgentOrigin {
                ancestry: vec![program(100)],
                console: None,
                parent: None,
            }),
            ..opencode_report("s", agent, event, None, T + at)
        }
    }

    /// One report of a Claude Code session from `process`, as far as that program can be told.
    fn report_from(
        sessions: &mut Sessions,
        agent: Option<&str>,
        event: E,
        at: u64,
        process: Option<ProcessIdentity>,
    ) {
        let report = claude_report(agent, event, at);
        sessions.apply_report(&report, T + at);
        sessions.observe_process(&report, |_, _| process, |_, _| false);
    }

    /// Whether the session goes once the programs in `ended` have closed.
    fn goes(sessions: &mut Sessions, ended: &[ProcessIdentity]) -> bool {
        let exited = |process| Some(ended.contains(&process));
        sessions.expire_exited(T + 5_000, || Some(5_000), exited);
        sessions.expire_exited(T + 10_000, || Some(10_000), exited)
    }

    #[test]
    fn only_a_hook_that_outlived_its_program_keeps_the_link_without_naming_it() {
        for outlived in [true, false] {
            let mut sessions = Sessions::default();
            report_from(&mut sessions, None, E::Started, 1, Some(program(1)));
            let report = claude_report(None, E::Resumed, 2);
            sessions.apply_report(&report, T + 2);
            sessions.observe_process(
                &report,
                |_, _| None,
                |_, process| outlived && process == program(1),
            );
            assert_eq!(goes(&mut sessions, &[program(1)]), outlived);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_real_origin_uses_passed_through_but_unknown_stays_unknown() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const NO_WINDOW: u32 = 0x0800_0000;
        let mut agent = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut shell = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "exit 0"])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        assert!(shell.wait().unwrap().success());

        let agent_process = ProcessIdentity {
            pid: agent.id(),
            created: 200,
        };
        let origin = AgentOrigin {
            ancestry: vec![
                ProcessIdentity {
                    pid: std::process::id(),
                    created: 400,
                },
                ProcessIdentity {
                    pid: shell.id(),
                    created: 300,
                },
                agent_process,
                ProcessIdentity {
                    pid: std::process::id() + 1,
                    created: 100,
                },
            ],
            console: None,
            parent: Some(agent_process.pid),
        };
        let real_relay = |origin: &AgentOrigin, process: ProcessIdentity| {
            crate::platform::agent_process::relayed_by(origin, process)
        };

        let mut sessions = Sessions::default();
        let started = super::super::wire::Report {
            provider: Provider::Claude,
            origin: Some(origin.clone()),
            ..opencode_report("real", None, E::Started, None, T)
        };
        sessions.apply_report(&started, T);
        sessions.observe_process(&started, |_, _| Some(agent_process), |_, _| false);
        let ended_shell = super::super::wire::Report {
            provider: Provider::Claude,
            origin: Some(origin.clone()),
            ..opencode_report("real", None, E::Resumed, None, T + 1)
        };
        sessions.apply_report(&ended_shell, T + 1);
        sessions.observe_process(&ended_shell, |_, _| None, real_relay);

        assert!(!sessions.expire_exited(
            T + 5_000,
            || Some(5_000),
            |process| { Some(process == agent_process) }
        ));
        assert!(sessions.expire_exited(
            T + 10_000,
            || Some(10_000),
            |process| { Some(process == agent_process) }
        ));

        let mut unknown = Sessions::default();
        unknown.apply_report(&started, T);
        unknown.observe_process(&started, |_, _| Some(agent_process), |_, _| false);
        let unknown_report = super::super::wire::Report {
            session: "real".into(),
            ..claude_report(None, E::Resumed, 2)
        };
        unknown.apply_report(&unknown_report, T + 2);
        unknown.observe_process(&unknown_report, |_, _| None, |_, _| false);
        unknown.observe_process(&ended_shell, |_, _| None, real_relay);
        assert!(!unknown.expire_exited(T + 10_000, || Some(10_000), |_| Some(true)));
        // The first check never removes a session, so only the second one proves the rule.
        assert!(!unknown.expire_exited(T + 15_000, || Some(15_000), |_| Some(true)));

        agent.kill().ok();
        agent.wait().ok();
    }

    #[test]
    fn a_request_links_a_session_whose_prompt_was_not_seen() {
        for request in [E::NeedsYou, E::QuestionShown, E::FormShown] {
            let mut sessions = Sessions::default();
            report_from(&mut sessions, None, request, 1, Some(program(1)));
            assert!(goes(&mut sessions, &[program(1)]), "{request:?}");
        }
        for other in [E::Resumed, E::StillNeedsYou] {
            let mut sessions = Sessions::default();
            report_from(&mut sessions, None, other, 1, Some(program(1)));
            assert!(!goes(&mut sessions, &[program(1)]), "{other:?}");
        }
    }

    #[test]
    fn background_work_is_not_watched_until_the_next_prompt() {
        let background = (E::StillWorking, 2);
        let request = (E::NeedsYou, 3);
        // In the order they happened, and with the news of the background work coming late.
        for order in [[background, request], [request, background]] {
            let mut sessions = Sessions::default();
            report_from(&mut sessions, None, E::Started, 1, Some(program(1)));
            for (event, at) in order {
                report_from(&mut sessions, None, event, at, Some(program(1)));
            }
            assert!(!goes(&mut sessions, &[program(1)]), "{order:?}");
            report_from(&mut sessions, None, E::Started, 4, Some(program(1)));
            assert!(goes(&mut sessions, &[program(1)]), "{order:?}");
        }
    }

    #[test]
    fn a_session_in_two_windows_goes_only_when_both_programs_have_closed() {
        let both = [program(1), program(2)];
        // A second window's question and then news of the first. The second window is also heard
        // before anything linked the session, and through a sub-agent only.
        for (first, second, agent) in [
            (E::Started, E::QuestionShown, None),
            (E::QuestionShown, E::Resumed, None),
            (E::Resumed, E::NeedsYou, None),
            (E::Started, E::Resumed, Some("child")),
        ] {
            for ended in [&both[..1], &both[1..], &both[..]] {
                let mut sessions = Sessions::default();
                report_from(&mut sessions, None, first, 1, Some(both[0]));
                report_from(&mut sessions, agent, second, 2, Some(both[1]));
                report_from(&mut sessions, None, E::Resumed, 3, Some(both[0]));
                assert_eq!(
                    goes(&mut sessions, ended),
                    ended.len() == 2,
                    "{first:?} {second:?} {ended:?}"
                );
            }
        }
    }

    #[test]
    fn a_program_that_cannot_be_told_or_remembered_keeps_the_session() {
        let mut sessions = Sessions::default();
        report_from(&mut sessions, None, E::Started, 1, Some(program(1)));
        report_from(&mut sessions, None, E::Resumed, 2, None);
        report_from(&mut sessions, None, E::Started, 3, Some(program(1)));
        assert!(!goes(&mut sessions, &[program(1)]));

        for (count, removed) in [(MAX_REPORTERS, true), (MAX_REPORTERS + 1, false)] {
            let mut sessions = Sessions::default();
            let all: Vec<_> = (1..=count as u64).map(program).collect();
            for (at, &process) in (1..).zip(&all) {
                report_from(&mut sessions, None, E::Started, at, Some(process));
            }
            assert_eq!(goes(&mut sessions, &all), removed, "{count}");
        }
    }
}
