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
/// How long a late event of a closed session is ignored.
const CLOSED_MEMORY: u64 = MINUTE;
const MAX_PER_ACCOUNT: usize = 32;
/// Agents remembered per session. Only the newest matter.
const MAX_AGENTS: usize = 64;
/// Ends of subagents remembered for sessions that show nothing yet.
const MAX_EARLY_ENDS: usize = 64;

/// What a hook reported, in words no tool owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentEvent {
    /// The person gave the agent something to do.
    Started,
    NeedsYou,
    /// The tool says again that someone is waiting, without saying who.
    StillNeedsYou,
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
    /// The agents that wait for the person and since when, longest first. Never empty in
    /// `NeedsYou`, always empty otherwise. The main agent is `""`.
    waiting: Vec<(String, u64)>,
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
    fn is_late(&mut self, agent: &str, at: u64) -> bool {
        let known = self.heard.iter().position(|(id, _)| id == agent);
        if at < self.all_ended_at
            || self.closed_at.is_some_and(|closed| at <= closed)
            || known.is_some_and(|index| at < self.heard[index].1)
        {
            return true;
        }
        if let Some(index) = known {
            self.heard.remove(index);
        } else if self.heard.len() >= MAX_AGENTS {
            self.heard.remove(0);
        }
        self.heard.push((agent.to_string(), at));
        false
    }

    /// A close from before the newest prompt, which arrived after it. It ends what began before it
    /// and nothing else.
    fn end_before(&mut self, at: u64, now: u64) -> bool {
        self.closed_at = self.closed_at.max(Some(at));
        self.waiting.retain(|(_, since)| *since > at);
        let (next, since) = match self.waiting.first() {
            Some((_, since)) => (SessionState::NeedsYou, *since),
            None if self.state == SessionState::NeedsYou => (SessionState::Working, now),
            None => (self.state, self.since),
        };
        let changed = next != self.state || since != self.since;
        if changed {
            self.expires_at = now + limit(next);
        }
        self.state = next;
        self.since = since;
        changed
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
        use SessionState as S;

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
            let here =
                |end: &EarlyEnd| end.account_id == account_id && end.session_id == session_id;
            if event == E::AgentEnded && !agent.is_empty() {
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
            let state = match event {
                E::Started | E::Resumed | E::StillWorking => S::Working,
                E::NeedsYou | E::StillNeedsYou => S::NeedsYou,
                E::Finished => S::Finished,
                E::Failed => S::Failed,
                // Nothing is known about a session that only reports these.
                E::Recovered | E::Interrupted | E::AgentEnded | E::Ended => return false,
            };
            let mut heard: Vec<(String, u64)> = self
                .early_ends
                .iter()
                .filter(|end| here(end))
                .map(|end| (end.agent.clone(), end.at))
                .collect();
            // Older than the end of its own agent.
            if heard.iter().any(|(id, end)| id == agent && at < *end) {
                return false;
            }
            heard.retain(|(id, _)| id != agent);
            heard.push((agent.to_string(), at));
            self.early_ends.retain(|end| !here(end));
            self.make_room(account_id);
            self.list.push(Session {
                id: session_id.to_string(),
                account_id: account_id.to_string(),
                state,
                since: at,
                started_at: (event == E::Started).then_some(at),
                event_at: at,
                expires_at: now + limit(state),
                waiting: if state == S::NeedsYou {
                    vec![(agent.to_string(), at)]
                } else {
                    Vec::new()
                },
                heard,
                all_ended_at: if state == S::Finished { at } else { 0 },
                prompted_at: if event == E::Started { at } else { 0 },
                closed_at,
            });
            return true;
        };

        let session = &mut self.list[index];
        if session.is_late(agent, at) {
            return false;
        }
        session.event_at = session.event_at.max(at);
        if event == E::Started && agent.is_empty() {
            session.prompted_at = session.prompted_at.max(at);
        }

        match event {
            E::NeedsYou if session.waiting.iter().all(|(id, _)| id != agent) => {
                session.waiting.push((agent.to_string(), at));
                session.waiting.sort_by_key(|(_, since)| *since);
            }
            // It repeats a request that is already known, or is the only sign of one.
            E::StillNeedsYou if session.waiting.is_empty() => {
                session.waiting.push((agent.to_string(), at));
            }
            // The main agent only ends its turn like this when no other agent is left. A request
            // that came after it is not part of that turn.
            E::Finished => {
                session.waiting.retain(|(_, since)| *since > at);
                session.all_ended_at = at;
            }
            E::NeedsYou | E::StillNeedsYou | E::Recovered => {}
            // Whoever reports this no longer waits. The others still do.
            _ => session.waiting.retain(|(id, _)| id != agent),
        }

        let before = session.state;
        let next = match event {
            _ if !session.waiting.is_empty() => S::NeedsYou,
            E::Started | E::StillWorking => S::Working,
            E::Finished => S::Finished,
            E::Interrupted => S::Idle,
            E::Failed => S::Failed,
            // Another agent's older report says nothing about a later failure.
            E::Resumed | E::Recovered if before == S::Failed && at >= session.since => S::Working,
            _ if before == S::NeedsYou => S::Working,
            // A tool that reports late, after the turn ended, must not restart it.
            _ => before,
        };
        if event == E::Started && matches!(before, S::Idle | S::Finished | S::Failed) {
            session.started_at = Some(at);
        }
        // The longest wait is the one that is shown.
        let since = match session.waiting.first() {
            Some((_, since)) => *since,
            None if next == before => session.since,
            None => at,
        };
        let changed = next != before || since != session.since;
        // Any news keeps a working session; the others count from when they began.
        if changed || next == S::Working {
            session.expires_at = now + limit(next);
        }
        session.state = next;
        session.since = since;
        changed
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

    /// Removes what has gone stale. Returns whether anything did.
    pub fn expire(&mut self, now: u64) -> bool {
        let before = self.list.len();
        self.list.retain(|s| now < s.expires_at);
        before != self.list.len()
    }

    /// The computer slept for this long. Neither an agent nor the person could do anything then, so
    /// it does not count towards a limit.
    pub fn slept(&mut self, time: u64) {
        for session in &mut self.list {
            session.expires_at += time;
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
    fn a_finish_clears_only_the_requests_that_came_before_it() {
        // The finish is older than the request, so it leaves that alone, even when it arrives last.
        let sessions = run_agents(&[
            ("", E::Started, 0),
            ("one", E::NeedsYou, 30),
            ("", E::Finished, 20),
        ]);
        assert_eq!(state(&sessions), Some(S::NeedsYou));
        assert_eq!(sessions.list()[0].since, T + 30);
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
            assert_eq!(state(&sessions), Some(S::Working), "{other:?}");
        }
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
