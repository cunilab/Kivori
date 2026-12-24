//! What each agent session is doing, per account and session, from the events its hooks report.
//!
//! Hooks run as separate processes, so two events can arrive out of order. Each carries the time
//! Kivori's own program started in it; an older one never overwrites a newer one of the same agent.
//!
//! All times here are on the clock of [`super::clock::up_ms`], which nobody can set.

use super::model::SessionState;

const MINUTE: u64 = 60_000;
/// A session that says nothing for this long is taken to be gone.
const WORKING_LIMIT: u64 = 60 * MINUTE;
/// The person may simply be away, so a waiting agent stays much longer.
const NEEDS_YOU_LIMIT: u64 = 12 * 60 * MINUTE;
const ENDED_LIMIT: u64 = 5 * MINUTE;
/// How long a request is still shown without news after the main agent failed or was interrupted.
const ABANDONED_LIMIT: u64 = 30 * MINUTE;
/// Ends of subagents remembered for sessions that show nothing yet.
const MAX_EARLY_ENDS: usize = 64;
/// How long a late event of a closed session is ignored.
const CLOSED_MEMORY: u64 = MINUTE;
const MAX_PER_ACCOUNT: usize = 32;
/// Agents remembered per session. Only the newest matter.
const MAX_AGENTS: usize = 64;

/// What a hook reported, in words no tool owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentEvent {
    /// The person gave the agent something to do.
    Started,
    NeedsYou,
    /// The tool says again that someone is waiting, without saying who.
    StillNeedsYou,
    /// A form or page of an MCP server waits for the person.
    FormShown,
    /// Such a form or page was answered or closed.
    FormAnswered,
    /// A tool ran, so whatever this agent was waiting for has happened.
    Resumed,
    /// A subagent ended.
    AgentEnded,
    /// The model answered again after a failed request.
    Recovered,
    /// The turn ended but background agents are still at work.
    StillWorking,
    Finished,
    Interrupted,
    Failed,
    /// The session closed.
    Ended,
}

/// What an agent waits with. Each kind is answered by its own signal only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// A permission request of a known agent. The main agent is `""`.
    Permission,
    /// A form or page of an MCP server.
    Form,
    /// Only the tool's general reminder, which names no agent.
    Reminder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wait {
    ask: Ask,
    agent: String,
    since: u64,
    /// When it was last heard of.
    news: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub account_id: String,
    pub state: SessionState,
    /// When this state began.
    pub since: u64,
    /// When the current piece of work began, if Kivori saw it begin.
    pub started_at: Option<u64>,
    /// Start time of the newest event applied.
    event_at: u64,
    expires_at: u64,
    /// What the main agent itself does, whoever else waits: `state` shows it when nothing does.
    main: SessionState,
    main_since: u64,
    /// When Kivori heard that it does that.
    main_heard: u64,
    /// The requests that wait for the person. Not empty exactly when `state` is `NeedsYou`.
    waiting: Vec<Wait>,
    /// The newest event of each agent. Agents work side by side, so order only means something
    /// within one of them.
    heard: Vec<(String, u64)>,
    /// When everything was last known to have ended.
    all_ended_at: u64,
    /// When the person last gave the main agent something to do.
    prompted_at: u64,
    /// When the session was last closed, if it opened again. Nothing that old belongs to it.
    closed_at: Option<u64>,
}

impl Session {
    /// Whether this event is older than what is already known. Remembers it if not.
    fn is_late(&mut self, agent: &str, event: AgentEvent, at: u64) -> bool {
        if at < self.all_ended_at || self.closed_at.is_some_and(|closed| at <= closed) {
            return true;
        }
        // Forms are ordered among themselves and a reminder leaves no mark, so that neither makes
        // the agent's other news look old. No agent id holds a control character.
        let form = matches!(event, AgentEvent::FormShown | AgentEvent::FormAnswered);
        let key = if form {
            format!("\u{1}{agent}")
        } else {
            agent.to_string()
        };
        let known = self.heard.iter().position(|(id, _)| *id == key);
        if known.is_some_and(|index| at < self.heard[index].1) {
            return true;
        }
        if event == AgentEvent::StillNeedsYou {
            return false;
        }
        if let Some(index) = known {
            self.heard.remove(index);
        } else if self.heard.len() >= MAX_AGENTS {
            self.heard.remove(0);
        }
        self.heard.push((key, at));
        false
    }

    fn wait(&mut self, ask: Ask, agent: &str, at: u64, now: u64) {
        let known = self
            .waiting
            .iter_mut()
            .find(|wait| wait.ask == ask && wait.agent == agent);
        match known {
            // Asked again: still the same wait.
            Some(wait) => wait.news = now,
            None => self.waiting.push(Wait {
                ask,
                agent: agent.to_string(),
                since: at,
                news: now,
            }),
        }
    }

    /// Ends one agent's wait of this kind. Returns whether there was one.
    fn answer(&mut self, ask: Ask, agent: &str) -> bool {
        let before = self.waiting.len();
        self.waiting
            .retain(|wait| wait.ask != ask || wait.agent != agent);
        before != self.waiting.len()
    }

    /// Takes one agent's news into the waits and into the main agent's own state.
    fn note(&mut self, agent: &str, event: AgentEvent, at: u64, now: u64) {
        use AgentEvent as E;
        use SessionState as S;

        let main = agent.is_empty();
        match event {
            E::NeedsYou => {
                // A reminder that overtook this request was about it.
                self.waiting
                    .retain(|wait| wait.ask != Ask::Reminder || wait.since < at);
                self.wait(Ask::Permission, agent, at, now);
            }
            E::StillNeedsYou if !main => self.wait(Ask::Permission, agent, at, now),
            // It repeats a request that is already known, or is the only sign of one.
            E::StillNeedsYou => {
                if self.waiting.iter().all(|wait| wait.ask == Ask::Form) {
                    self.wait(Ask::Reminder, "", at, now);
                }
            }
            E::FormShown => self.wait(Ask::Form, agent, at, now),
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
            E::Finished if main => {
                self.all_ended_at = at;
                self.waiting.retain(|wait| wait.since > at);
            }
            // The person typed, so no request of the main agent is on screen any more.
            E::Started if main => {
                self.prompted_at = self.prompted_at.max(at);
                if self.main != S::Working {
                    self.started_at = Some(at);
                }
                for ask in [Ask::Permission, Ask::Form, Ask::Reminder] {
                    self.answer(ask, "");
                }
            }
            // This agent stopped. What others ask still waits, and so may a form or a reminder
            // that is not tied to the main agent for certain.
            _ => {
                self.answer(Ask::Permission, agent);
                if !main || event == E::AgentEnded {
                    self.answer(Ask::Form, agent);
                }
            }
        }
        // Another agent's news says nothing about the main one.
        if !main {
            return;
        }
        let next = match event {
            E::Started | E::StillWorking => S::Working,
            E::Finished => S::Finished,
            E::Interrupted => S::Idle,
            E::Failed => S::Failed,
            // It asks for something, so it is at work again.
            E::NeedsYou if at >= self.main_since => S::Working,
            E::Resumed | E::Recovered if self.main == S::Failed && at >= self.main_since => {
                S::Working
            }
            // A tool that reports late, after the turn ended, must not restart it.
            _ => return,
        };
        if next != self.main {
            self.main = next;
            self.main_since = at;
            self.main_heard = now;
        }
    }

    /// Shows the longest wait, or else what the main agent does. Returns whether that changed what
    /// is shown.
    fn show(&mut self, at: u64, now: u64) -> bool {
        use SessionState as S;

        let (next, since) = match self.waiting.iter().map(|wait| wait.since).min() {
            Some(since) => (S::NeedsYou, since),
            None if self.main == self.state => (self.state, self.since),
            None if self.main == S::Working => (S::Working, at),
            None => (self.main, self.main_since),
        };
        let changed = next != self.state || since != self.since;
        // Any news keeps a working session; the others count from when they began.
        if changed || next == S::Working {
            self.expires_at = now + limit(next);
        }
        self.state = next;
        self.since = since;
        changed
    }

    /// After the main agent failed or was interrupted, a request may never be answered, and no hook
    /// says so. It ends after a time without news. Returns whether that changed what is shown.
    fn give_up(&mut self, now: u64) -> bool {
        if !matches!(self.main, SessionState::Failed | SessionState::Idle) {
            return false;
        }
        let stopped = self.main_heard;
        let before = self.waiting.len();
        self.waiting
            .retain(|wait| now < wait.news.max(stopped) + ABANDONED_LIMIT);
        before != self.waiting.len() && self.show(now, now)
    }

    /// A close from before the newest prompt, which arrived after it. It ends what began before it
    /// and nothing else.
    fn end_before(&mut self, at: u64, now: u64) -> bool {
        self.closed_at = self.closed_at.max(Some(at));
        self.waiting.retain(|wait| wait.since > at);
        self.show(now, now)
    }
}

/// A subagent that ended in a session that shows nothing yet.
#[derive(Debug)]
struct EarlyEnd {
    account_id: String,
    session_id: String,
    agent: String,
    at: u64,
}

#[derive(Debug)]
struct Closed {
    account_id: String,
    session_id: String,
    at: u64,
    ignored_until: u64,
}

#[derive(Debug, Default)]
pub struct Sessions {
    list: Vec<Session>,
    closed: Vec<Closed>,
    early_ends: Vec<EarlyEnd>,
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

    /// Applies one event of one agent (`""` for the main one) that happened at `at`. Returns whether
    /// what a screen shows changed.
    pub fn apply(
        &mut self,
        account_id: &str,
        session_id: &str,
        agent: &str,
        event: AgentEvent,
        at: u64,
        now: u64,
    ) -> bool {
        use AgentEvent as E;

        // A wrong time must not freeze a session by dating an event in the future.
        let at = at.min(now);
        self.closed.retain(|closed| now < closed.ignored_until);
        let mut closed_at = None;
        if let Some(index) = self
            .closed
            .iter()
            .position(|closed| closed.account_id == account_id && closed.session_id == session_id)
        {
            // Only the person can open it again, by giving it something to do.
            if event != E::Started || at <= self.closed[index].at {
                return false;
            }
            closed_at = Some(self.closed.remove(index).at);
        }
        let index = self
            .list
            .iter()
            .position(|s| s.account_id == account_id && s.id == session_id);

        if event == E::Ended {
            if let Some(session) = index.map(|index| &mut self.list[index]) {
                if at < session.prompted_at {
                    return session.end_before(at, now);
                }
            }
            self.closed.push(Closed {
                account_id: account_id.to_string(),
                session_id: session_id.to_string(),
                at,
                ignored_until: now + CLOSED_MEMORY,
            });
            self.early_ends
                .retain(|end| end.account_id != account_id || end.session_id != session_id);
            return index.is_some_and(|index| {
                self.list.remove(index);
                true
            });
        }

        let Some(index) = index else {
            let key = (account_id, session_id);
            return self.open(key, agent, event, (at, now), closed_at);
        };

        let session = &mut self.list[index];
        if session.is_late(agent, event, at) {
            return false;
        }
        session.event_at = session.event_at.max(at);
        session.note(agent, event, at, now);
        session.show(at, now)
    }

    /// Starts to follow a session, if this event shows anything of it.
    fn open(
        &mut self,
        (account_id, session_id): (&str, &str),
        agent: &str,
        event: AgentEvent,
        (at, now): (u64, u64),
        closed_at: Option<u64>,
    ) -> bool {
        use AgentEvent as E;

        let here = |end: &EarlyEnd| end.account_id == account_id && end.session_id == session_id;
        match event {
            E::Started
            | E::Resumed
            | E::StillWorking
            | E::NeedsYou
            | E::StillNeedsYou
            | E::FormShown
            | E::Finished
            | E::Failed => {}
            E::AgentEnded => {
                if !agent.is_empty() {
                    if self.early_ends.len() >= MAX_EARLY_ENDS {
                        self.early_ends.remove(0);
                    }
                    self.early_ends.push(EarlyEnd {
                        account_id: account_id.to_string(),
                        session_id: session_id.to_string(),
                        agent: agent.to_string(),
                        at,
                    });
                }
                return false;
            }
            // Nothing is known about a session that only reports these.
            E::Recovered | E::Interrupted | E::FormAnswered | E::Ended => return false,
        }
        let mut session = Session {
            id: session_id.to_string(),
            account_id: account_id.to_string(),
            state: SessionState::Working,
            since: at,
            started_at: (event == E::Started).then_some(at),
            event_at: at,
            expires_at: now + limit(SessionState::Working),
            main: SessionState::Working,
            main_since: at,
            main_heard: now,
            waiting: Vec::new(),
            heard: self
                .early_ends
                .iter()
                .filter(|end| here(end))
                .map(|end| (end.agent.clone(), end.at))
                .collect(),
            all_ended_at: 0,
            prompted_at: 0,
            closed_at,
        };
        // Older than the end of its own agent.
        if session.is_late(agent, event, at) {
            return false;
        }
        session.note(agent, event, at, now);
        session.show(at, now);
        self.early_ends.retain(|end| !here(end));
        self.make_room(account_id);
        self.list.push(session);
        true
    }

    /// Drops the oldest session of an account that has too many.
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
            self.list.remove(oldest);
        }
    }

    /// Removes what has gone stale. Returns whether what a screen shows changed.
    pub fn expire(&mut self, now: u64) -> bool {
        let mut changed = false;
        for session in &mut self.list {
            changed |= session.give_up(now);
        }
        let before = self.list.len();
        self.list.retain(|s| now < s.expires_at);
        changed || before != self.list.len()
    }

    /// The computer slept for this long. Neither an agent nor the person could do anything then, so
    /// it does not count towards a limit.
    pub fn slept(&mut self, time: u64) {
        for session in &mut self.list {
            session.expires_at += time;
            session.main_heard += time;
            for wait in &mut session.waiting {
                wait.news += time;
            }
        }
        for closed in &mut self.closed {
            closed.ignored_until += time;
        }
    }

    pub fn remove_account(&mut self, account_id: &str) {
        self.list.retain(|s| s.account_id != account_id);
        self.early_ends.retain(|end| end.account_id != account_id);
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
        for n in 0..MAX_EARLY_ENDS * 2 {
            sessions.apply("a", &n.to_string(), "one", E::AgentEnded, T, T);
        }
        assert_eq!(sessions.early_ends.len(), MAX_EARLY_ENDS);
        sessions.remove_account("a");
        assert!(sessions.early_ends.is_empty());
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
}
