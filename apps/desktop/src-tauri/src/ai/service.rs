//! The running whole: the account list, each account's latest usage, the agent sessions, when to read
//! again, and the snapshot the webview shows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::hooks::{self, HookError, Target};
use super::model::{Account, HookState, Provider, SessionState, UsageProblem, UsageWindow};
use super::now_ms;
use super::process::find_program;
use super::providers::{tool, ReadContext};
use super::receiver::Receiver;
use super::sessions::{AgentEvent, Sessions};
use super::store::{AccountError, AccountStore};
use super::wire::Report;

const ENDPOINT_FILE: &str = "ai-endpoint.json";
const WORK_DIR: &str = "ai-read";
/// How often an account is read.
const POLL_EVERY: u64 = 5 * 60_000;
/// The soonest an account is read again because an agent finished.
const AFTER_FINISH_GAP: u64 = 30_000;
/// Numbers older than this are marked as old.
const STALE_AFTER: u64 = 3 * POLL_EVERY;
/// The longest one tool may take to answer.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(5);
/// How long "last event" may lag behind before the webview is told again.
const HEARD_EVERY: u64 = 60_000;

/// Reads one account's usage. Replaced in tests.
pub type Reader =
    dyn Fn(Provider, Option<&Path>) -> Result<Vec<UsageWindow>, UsageProblem> + Send + Sync;
/// Told about every new snapshot.
pub type Notify = dyn Fn(&Snapshot) + Send + Sync;

/// Where things are on this computer.
#[derive(Debug, Clone)]
pub struct Places {
    /// The person's home folder, where the tools keep their default folders.
    pub home: PathBuf,
    /// Kivori's own data folder. `None` when there is none: nothing is then saved.
    pub data: Option<PathBuf>,
    /// Kivori's own program, which the hook lines run.
    pub program: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDto {
    pub windows: Vec<UsageWindow>,
    pub read_at: Option<u64>,
    pub problem: Option<UsageProblem>,
    pub stale: bool,
    pub reading: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    pub id: String,
    pub provider: Provider,
    pub name: String,
    pub folder: Option<String>,
    pub usage_enabled: bool,
    pub alerts_enabled: bool,
    pub usage: UsageDto,
    pub hooks: HookState,
    pub hook_file: String,
    pub last_event_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    pub id: String,
    pub account_id: String,
    pub state: SessionState,
    pub since: u64,
    pub started_at: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub accounts: Vec<AccountDto>,
    pub sessions: Vec<SessionDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookPreviewDto {
    pub account_id: String,
    pub file: String,
    pub backup: Option<String>,
    pub lines: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewAccount {
    pub provider: Provider,
    pub name: String,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountChange {
    pub id: String,
    pub name: String,
    pub usage_enabled: bool,
    pub alerts_enabled: bool,
}

#[derive(Debug, Default)]
struct Usage {
    windows: Vec<UsageWindow>,
    read_at: Option<u64>,
    problem: Option<UsageProblem>,
    reading: bool,
    /// When the newest read began.
    started: u64,
    /// An agent finished since then.
    wanted: bool,
}

impl Usage {
    fn due(&self, now: u64) -> bool {
        let since = now.saturating_sub(self.started);
        !self.reading && (since >= POLL_EVERY || (self.wanted && since >= AFTER_FINISH_GAP))
    }
}

#[derive(Debug)]
struct State {
    store: AccountStore,
    sessions: Sessions,
    usage: HashMap<String, Usage>,
    heard: HashMap<String, u64>,
}

struct Shared {
    state: Mutex<State>,
    places: Places,
    reader: Box<Reader>,
    notify: Box<Notify>,
}

/// Cheap to clone; every clone is the same service.
#[derive(Clone)]
pub struct AiService {
    shared: Arc<Shared>,
    receiver: Arc<Mutex<Option<Receiver>>>,
}

/// A held lock is never poisoned into uselessness: every change is one complete step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads through the installed tool.
fn read_with_tool(
    places: &Places,
    provider: Provider,
    folder: Option<&Path>,
) -> Result<Vec<UsageWindow>, UsageProblem> {
    let tool = tool(provider);
    let program = find_program(tool.program(), &places.home).ok_or(UsageProblem::NotInstalled)?;
    let work_dir = places
        .data
        .as_ref()
        .ok_or(UsageProblem::Failed)?
        .join(WORK_DIR);
    std::fs::create_dir_all(&work_dir).map_err(|_| UsageProblem::Failed)?;
    tool.read_usage(&ReadContext {
        program: &program,
        folder,
        work_dir: &work_dir,
        timeout: READ_TIMEOUT,
    })
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl AiService {
    /// The service without its listener and timer.
    #[must_use]
    pub fn new(places: Places, reader: Box<Reader>, notify: Box<Notify>) -> Self {
        let store = AccountStore::open(places.data.as_deref(), &places.home);
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    store,
                    sessions: Sessions::default(),
                    usage: HashMap::new(),
                    heard: HashMap::new(),
                }),
                places,
                reader,
                notify,
            }),
            receiver: Arc::default(),
        }
    }

    /// The service the app runs: listening for hooks and reading usage on a timer.
    #[must_use]
    pub fn start(places: Places, notify: Box<Notify>) -> Self {
        let tools = places.clone();
        let reader = Box::new(move |provider, folder: Option<&Path>| {
            read_with_tool(&tools, provider, folder)
        });
        let service = Self::new(places, reader, notify);
        service.listen();
        let timer = service.clone();
        let spawned = std::thread::Builder::new()
            .name("ai-poll".into())
            .spawn(move || loop {
                timer.tick(now_ms());
                std::thread::sleep(TICK);
            });
        if spawned.is_err() {
            tracing::warn!("AI usage cannot be read on a timer");
        }
        service
    }

    fn listen(&self) {
        let Some(data) = &self.shared.places.data else {
            return;
        };
        let service = self.clone();
        match Receiver::start(&data.join(ENDPOINT_FILE), move |report| {
            service.report(&report, now_ms());
        }) {
            Ok(receiver) => *lock(&self.receiver) = Some(receiver),
            Err(error) => tracing::warn!(kind = ?error.kind(), "agent events cannot be received"),
        }
    }

    /// Stops listening and removes the address file.
    pub fn shutdown(&self) {
        lock(&self.receiver).take();
    }

    fn publish(&self) -> Snapshot {
        let snapshot = self.snapshot();
        (self.shared.notify)(&snapshot);
        snapshot
    }

    fn target(&self, state: &State, account: &Account) -> Target {
        let places = &self.shared.places;
        Target {
            provider: account.provider,
            account_id: account.id.clone(),
            file: tool(account.provider).hook_file(&state.store.config_dir(account)),
            program: places.program.clone(),
            endpoint: places.data.clone().unwrap_or_default().join(ENDPOINT_FILE),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let now = now_ms();
        let state = lock(&self.shared.state);
        let accounts = state
            .store
            .accounts()
            .iter()
            .map(|account| {
                let target = self.target(&state, account);
                let usage = state.usage.get(&account.id);
                let billed = account.usage_billed.then_some(UsageProblem::CostReported);
                let read_at = usage.and_then(|u| u.read_at);
                AccountDto {
                    id: account.id.clone(),
                    provider: account.provider,
                    name: account.name.clone(),
                    folder: account.folder.as_deref().map(text),
                    usage_enabled: account.usage_enabled,
                    alerts_enabled: account.alerts_enabled,
                    usage: UsageDto {
                        windows: usage.map(|u| u.windows.clone()).unwrap_or_default(),
                        read_at,
                        problem: billed.or_else(|| usage.and_then(|u| u.problem)),
                        stale: read_at.is_some_and(|at| now.saturating_sub(at) > STALE_AFTER),
                        reading: usage.is_some_and(|u| u.reading),
                    },
                    hooks: hooks::state(&target),
                    hook_file: text(&target.file),
                    last_event_at: state.heard.get(&account.id).copied(),
                }
            })
            .collect();
        let sessions = state
            .sessions
            .list()
            .iter()
            .map(|session| SessionDto {
                id: session.id.clone(),
                account_id: session.account_id.clone(),
                state: session.state,
                since: session.since,
                started_at: session.started_at,
            })
            .collect();
        Snapshot { accounts, sessions }
    }

    /// Drops expired sessions and starts the reads that are due.
    pub fn tick(&self, now: u64) {
        let (expired, due) = {
            let mut state = lock(&self.shared.state);
            let expired = state.sessions.expire(now);
            let due: Vec<String> = state
                .store
                .accounts()
                .iter()
                .filter(|account| account.usage_enabled && !account.usage_billed)
                .filter(|account| state.usage.get(&account.id).is_none_or(|u| u.due(now)))
                .map(|account| account.id.clone())
                .collect();
            (expired, due)
        };
        if expired {
            self.publish();
        }
        for id in due {
            self.read(&id, now);
        }
    }

    /// Reads one account in the background, unless it is already being read.
    fn read(&self, id: &str, now: u64) {
        let (provider, folder) = {
            let mut state = lock(&self.shared.state);
            let Some(account) = state.store.get(id) else {
                return;
            };
            if !account.usage_enabled || account.usage_billed {
                return;
            }
            let found = (account.provider, account.folder.clone());
            let usage = state.usage.entry(id.to_string()).or_default();
            if usage.reading {
                return;
            }
            usage.reading = true;
            usage.wanted = false;
            usage.started = now;
            found
        };
        self.publish();
        let service = self.clone();
        let id = id.to_string();
        std::thread::spawn(move || {
            let result = (service.shared.reader)(provider, folder.as_deref());
            service.finish_read(&id, result, now_ms());
        });
    }

    fn finish_read(&self, id: &str, result: Result<Vec<UsageWindow>, UsageProblem>, now: u64) {
        {
            let mut state = lock(&self.shared.state);
            // Removed while it was being read.
            let Some(usage) = state.usage.get_mut(id) else {
                return;
            };
            usage.reading = false;
            match result {
                Ok(windows) => {
                    usage.windows = windows;
                    usage.read_at = Some(now);
                    usage.problem = None;
                }
                Err(problem) => {
                    usage.problem = Some(problem);
                    // These say the old numbers belong to a sign-in that no longer has them.
                    if matches!(problem, UsageProblem::SignedOut | UsageProblem::NoLimits) {
                        usage.windows.clear();
                        usage.read_at = None;
                    }
                    if problem == UsageProblem::CostReported
                        && state.store.set_billed(id, true).is_err()
                    {
                        tracing::warn!("a billed usage read could not be remembered");
                    }
                }
            }
        }
        self.publish();
    }

    /// Applies one report from a hook.
    pub fn report(&self, report: &Report, now: u64) {
        let changed = {
            let mut state = lock(&self.shared.state);
            let known = state.store.get(&report.account).is_some_and(|account| {
                account.provider == report.provider && account.alerts_enabled
            });
            if !known {
                return;
            }
            let heard = state.heard.insert(report.account.clone(), now);
            let changed = state.sessions.apply(
                &report.account,
                &report.session,
                report.event,
                report.at,
                now,
            );
            if changed && report.event == AgentEvent::Finished {
                state
                    .usage
                    .entry(report.account.clone())
                    .or_default()
                    .wanted = true;
            }
            // Once a minute even when nothing else changes, so "last event" stays right.
            changed || heard.is_none_or(|at| at / HEARD_EVERY != now / HEARD_EVERY)
        };
        if changed {
            self.publish();
        }
    }

    pub fn add(&self, new: &NewAccount) -> Result<Snapshot, AccountError> {
        let account =
            lock(&self.shared.state)
                .store
                .add(new.provider, &new.name, new.folder.as_deref())?;
        self.read(&account.id, now_ms());
        Ok(self.publish())
    }

    pub fn update(&self, change: &AccountChange) -> Result<Snapshot, AccountError> {
        let read = {
            let mut state = lock(&self.shared.state);
            let before = state
                .store
                .get(&change.id)
                .ok_or(AccountError::Unknown)?
                .usage_enabled;
            state.store.update(
                &change.id,
                &change.name,
                change.usage_enabled,
                change.alerts_enabled,
            )?;
            if !change.alerts_enabled {
                state.sessions.remove_account(&change.id);
            }
            let turned_on = change.usage_enabled && !before;
            if turned_on {
                // Turning reading on again is the person's choice to try after a billed read.
                state.store.set_billed(&change.id, false)?;
                // Start over, but remember a read that is still running: never two at once.
                if let Some(usage) = state.usage.get_mut(&change.id) {
                    *usage = Usage {
                        reading: usage.reading,
                        started: usage.started,
                        ..Usage::default()
                    };
                }
            }
            turned_on
        };
        if read {
            self.read(&change.id, now_ms());
        }
        Ok(self.publish())
    }

    /// Forgets an account and takes its own hook lines out.
    pub fn remove(&self, id: &str) -> Result<Snapshot, &'static str> {
        {
            let mut state = lock(&self.shared.state);
            let account = state
                .store
                .get(id)
                .ok_or(AccountError::Unknown.code())?
                .clone();
            match hooks::remove(&self.target(&state, &account)) {
                Ok(()) => {}
                // With alerts never on there is nothing of Kivori's in a file it cannot read.
                Err(_) if !account.alerts_enabled => {}
                Err(error) => return Err(error.code()),
            }
            state.store.remove(id).map_err(AccountError::code)?;
            state.sessions.remove_account(id);
            state.usage.remove(id);
            state.heard.remove(id);
        }
        Ok(self.publish())
    }

    /// Reads now, for the "test" button.
    pub fn refresh(&self, id: &str) -> Result<Snapshot, AccountError> {
        if lock(&self.shared.state).store.get(id).is_none() {
            return Err(AccountError::Unknown);
        }
        self.read(id, now_ms());
        Ok(self.publish())
    }

    fn account_target(&self, state: &State, id: &str) -> Result<Target, &'static str> {
        let account = state.store.get(id).ok_or(AccountError::Unknown.code())?;
        if self.shared.places.data.is_none() || self.shared.places.program.as_os_str().is_empty() {
            // The lines would have nothing to run, or the forwarder nowhere to look for Kivori.
            return Err(HookError::Failed.code());
        }
        Ok(self.target(state, account))
    }

    pub fn preview_hooks(&self, id: &str) -> Result<HookPreviewDto, &'static str> {
        let state = lock(&self.shared.state);
        let preview = hooks::preview(&self.account_target(&state, id)?).map_err(HookError::code)?;
        Ok(HookPreviewDto {
            account_id: id.to_string(),
            file: text(&preview.file),
            backup: preview.backup.as_deref().map(text),
            lines: preview.lines,
            fingerprint: preview.fingerprint,
        })
    }

    pub fn install_hooks(&self, id: &str, fingerprint: &str) -> Result<Snapshot, &'static str> {
        {
            let mut state = lock(&self.shared.state);
            let target = self.account_target(&state, id)?;
            hooks::install(&target, fingerprint).map_err(HookError::code)?;
            state
                .store
                .set_alerts(id, true)
                .map_err(AccountError::code)?;
        }
        Ok(self.publish())
    }

    pub fn remove_hooks(&self, id: &str) -> Result<Snapshot, &'static str> {
        {
            let mut state = lock(&self.shared.state);
            let target = self.account_target(&state, id)?;
            hooks::remove(&target).map_err(HookError::code)?;
            state
                .store
                .set_alerts(id, false)
                .map_err(AccountError::code)?;
            state.sessions.remove_account(id);
        }
        Ok(self.publish())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;
    use crate::ai::model::WindowKind;

    fn window(used_percent: f64) -> Vec<UsageWindow> {
        vec![UsageWindow {
            kind: WindowKind::FiveHour,
            label: None,
            used_percent,
            resets_at: None,
            window_minutes: Some(300),
        }]
    }

    struct Setup {
        root: tempfile::TempDir,
        service: AiService,
        /// Each read asks for its answer here and waits for it.
        asked: mpsc::Receiver<(Option<PathBuf>, mpsc::Sender<Answer>)>,
        reads: Arc<AtomicUsize>,
        /// Every snapshot the webview was told about.
        told: Arc<Mutex<Vec<Snapshot>>>,
    }

    type Answer = Result<Vec<UsageWindow>, UsageProblem>;

    fn places(root: &Path) -> Places {
        Places {
            home: root.join("home"),
            data: Some(root.join("data")),
            program: root.join("kivori-desktop"),
        }
    }

    fn service(root: tempfile::TempDir) -> Setup {
        let (ask, asked) = mpsc::channel::<(Option<PathBuf>, mpsc::Sender<Answer>)>();
        let ask = Mutex::new(ask);
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&reads);
        let reader: Box<Reader> = Box::new(move |_, folder| {
            counted.fetch_add(1, Ordering::SeqCst);
            let (answer, wait) = mpsc::channel();
            let _ = lock(&ask).send((folder.map(Path::to_path_buf), answer));
            wait.recv().unwrap_or(Err(UsageProblem::Failed))
        });
        let told = Arc::new(Mutex::new(Vec::new()));
        let telling = Arc::clone(&told);
        let service = AiService::new(
            places(root.path()),
            reader,
            Box::new(move |snapshot| lock(&telling).push(snapshot.clone())),
        );
        Setup {
            root,
            service,
            asked,
            reads,
            told,
        }
    }

    fn setup() -> Setup {
        let root = tempfile::tempdir().unwrap();
        for name in ["home", "work", "play"] {
            std::fs::create_dir_all(root.path().join(name)).unwrap();
        }
        service(root)
    }

    const WAIT: Duration = Duration::from_secs(5);

    impl Setup {
        /// Adds a Claude account with its own folder, with alerts on.
        fn account(&self, name: &str) -> String {
            let folder = self.root.path().join(name);
            let added = self
                .service
                .add(&NewAccount {
                    provider: Provider::Claude,
                    name: name.to_string(),
                    folder: Some(text(&folder)),
                })
                .unwrap();
            let id = added.accounts.last().unwrap().id.clone();
            self.service
                .update(&AccountChange {
                    id: id.clone(),
                    name: name.to_string(),
                    usage_enabled: true,
                    alerts_enabled: true,
                })
                .unwrap();
            id
        }

        /// Answers the next read and waits until the service has taken it.
        fn answer(&self, id: &str, answer: Answer) -> Option<PathBuf> {
            let (folder, send) = self.asked.recv_timeout(WAIT).expect("a read");
            send.send(answer).unwrap();
            self.wait_until_read(id);
            folder
        }

        fn wait_until_read(&self, id: &str) {
            let end = Instant::now() + WAIT;
            while self.dto(id).usage.reading {
                assert!(Instant::now() < end, "the read did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn dto(&self, id: &str) -> AccountDto {
            self.service
                .snapshot()
                .accounts
                .into_iter()
                .find(|account| account.id == id)
                .unwrap()
        }

        fn hear(&self, account: &str, session: &str, event: AgentEvent, now: u64) {
            self.service.report(
                &Report {
                    token: String::new(),
                    provider: Provider::Claude,
                    account: account.to_string(),
                    session: session.to_string(),
                    event,
                    at: now,
                },
                now,
            );
        }
    }

    #[test]
    fn two_accounts_of_one_tool_keep_their_own_usage_events_and_state() {
        let setup = setup();
        let work = setup.account("work");
        let work_folder = setup.answer(&work, Ok(window(10.0)));
        let play = setup.account("play");
        let play_folder = setup.answer(&play, Ok(window(90.0)));
        assert_eq!(work_folder, Some(setup.root.path().join("work")));
        assert_eq!(play_folder, Some(setup.root.path().join("play")));
        assert_eq!(setup.dto(&work).usage.windows, window(10.0));
        assert_eq!(setup.dto(&play).usage.windows, window(90.0));

        let now = now_ms();
        setup.hear(&work, "s", AgentEvent::NeedsYou, now);
        setup.hear(&play, "s", AgentEvent::Started, now);
        let sessions = setup.service.snapshot().sessions;
        let state = |id: &str| sessions.iter().find(|s| s.account_id == id).unwrap().state;
        assert_eq!(state(&work), SessionState::NeedsYou);
        assert_eq!(state(&play), SessionState::Working);
        assert!(setup.dto(&work).last_event_at.is_some());
    }

    #[test]
    fn events_for_no_account_another_tool_or_alerts_off_are_dropped() {
        let setup = setup();
        let work = setup.account("work");
        let now = now_ms();
        setup.hear("0000000000000000", "s", AgentEvent::Started, now);
        setup.service.report(
            &Report {
                token: String::new(),
                provider: Provider::Codex,
                account: work.clone(),
                session: "s".into(),
                event: AgentEvent::Started,
                at: now,
            },
            now,
        );
        setup.hear(&work, "s", AgentEvent::Started, now);
        assert_eq!(setup.service.snapshot().sessions.len(), 1);
        setup
            .service
            .update(&AccountChange {
                id: work.clone(),
                name: "work".into(),
                usage_enabled: true,
                alerts_enabled: false,
            })
            .unwrap();
        assert!(setup.service.snapshot().sessions.is_empty());
        setup.hear(&work, "s", AgentEvent::Started, now + 1);
        assert!(setup.service.snapshot().sessions.is_empty());
    }

    #[test]
    fn reads_on_time_after_a_finish_and_never_two_at_once() {
        let setup = setup();
        let work = setup.account("work");
        let now = now_ms();
        // The first read, started by adding, is still running.
        let (_, first) = setup.asked.recv_timeout(WAIT).expect("a read");
        setup.service.tick(now + POLL_EVERY * 2);
        setup.service.refresh(&work).unwrap();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
        first.send(Ok(window(1.0))).unwrap();
        setup.wait_until_read(&work);

        setup.service.tick(now + 1_000);
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1, "not due yet");
        setup.service.tick(now + POLL_EVERY + 1_000);
        setup.answer(&work, Ok(window(2.0)));
        assert_eq!(setup.reads.load(Ordering::SeqCst), 2);

        // A finish brings the next one forward, but not to within the gap.
        let last = now + POLL_EVERY + 1_000;
        setup.hear(&work, "s", AgentEvent::Started, last);
        setup.hear(&work, "s", AgentEvent::Finished, last + 1);
        setup.service.tick(last + 1_000);
        assert_eq!(setup.reads.load(Ordering::SeqCst), 2);
        setup.service.tick(last + AFTER_FINISH_GAP);
        setup.answer(&work, Ok(window(3.0)));
        assert_eq!(setup.reads.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn turning_reading_off_and_on_during_a_read_starts_no_second_one() {
        let setup = setup();
        let work = setup.account("work");
        let (_, first) = setup.asked.recv_timeout(WAIT).expect("a read");
        for usage_enabled in [false, true] {
            setup
                .service
                .update(&AccountChange {
                    id: work.clone(),
                    name: "work".into(),
                    usage_enabled,
                    alerts_enabled: false,
                })
                .unwrap();
        }
        assert!(
            setup
                .asked
                .recv_timeout(Duration::from_millis(300))
                .is_err(),
            "two reads of one account at once"
        );
        first.send(Ok(window(4.0))).unwrap();
        setup.wait_until_read(&work);
        assert_eq!(setup.dto(&work).usage.windows, window(4.0));
    }

    #[test]
    fn a_stream_of_events_that_changes_nothing_still_moves_last_event_on() {
        let setup = setup();
        let work = setup.account("work");
        let start = now_ms();
        setup.hear(&work, "s", AgentEvent::Started, start);
        let mut last = start;
        for n in 1..=30 {
            last = start + n * 10_000;
            setup.hear(&work, "s", AgentEvent::Resumed, last);
        }
        let told = lock(&setup.told).last().unwrap().accounts[0]
            .last_event_at
            .unwrap();
        assert!(last - told < HEARD_EVERY, "{} ms behind", last - told);
        // Not once per event either.
        assert!(lock(&setup.told).len() < 15);
    }

    #[test]
    fn a_failed_read_keeps_the_last_numbers_unless_the_sign_in_is_gone() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Ok(window(25.0)));
        for problem in [
            UsageProblem::Timeout,
            UsageProblem::BadFormat,
            UsageProblem::NotInstalled,
            UsageProblem::Failed,
        ] {
            setup.service.refresh(&work).unwrap();
            setup.answer(&work, Err(problem));
            let usage = setup.dto(&work).usage;
            assert_eq!(usage.problem, Some(problem));
            assert_eq!(usage.windows, window(25.0));
        }
        setup.service.refresh(&work).unwrap();
        setup.answer(&work, Err(UsageProblem::SignedOut));
        let usage = setup.dto(&work).usage;
        assert_eq!(usage.problem, Some(UsageProblem::SignedOut));
        assert!(usage.windows.is_empty() && usage.read_at.is_none());
    }

    #[test]
    fn a_billed_read_stops_reading_across_restarts_until_the_person_turns_it_on_again() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Err(UsageProblem::CostReported));
        let now = now_ms();
        setup.service.tick(now + POLL_EVERY * 3);
        setup.service.refresh(&work).unwrap();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);

        let setup = service(setup.root);
        setup.service.tick(now + POLL_EVERY * 9);
        assert_eq!(setup.reads.load(Ordering::SeqCst), 0);
        assert_eq!(
            setup.dto(&work).usage.problem,
            Some(UsageProblem::CostReported)
        );
        for usage_enabled in [false, true] {
            setup
                .service
                .update(&AccountChange {
                    id: work.clone(),
                    name: "work".into(),
                    usage_enabled,
                    alerts_enabled: false,
                })
                .unwrap();
        }
        setup.answer(&work, Ok(window(5.0)));
        assert_eq!(setup.dto(&work).usage.problem, None);
    }

    #[test]
    fn hooks_are_previewed_added_and_removed_with_the_account() {
        let setup = setup();
        let work = setup.account("work");
        setup
            .service
            .update(&AccountChange {
                id: work.clone(),
                name: "work".into(),
                usage_enabled: false,
                alerts_enabled: false,
            })
            .unwrap();
        let file = setup.root.path().join("work").join("settings.json");
        let preview = setup.service.preview_hooks(&work).unwrap();
        assert!(!file.exists());
        let added = setup
            .service
            .install_hooks(&work, &preview.fingerprint)
            .unwrap();
        assert_eq!(added.accounts[0].hooks, HookState::Installed);
        assert!(added.accounts[0].alerts_enabled);

        let off = setup.service.remove_hooks(&work).unwrap();
        assert_eq!(off.accounts[0].hooks, HookState::NotInstalled);
        assert!(!off.accounts[0].alerts_enabled);

        let preview = setup.service.preview_hooks(&work).unwrap();
        setup
            .service
            .install_hooks(&work, &preview.fingerprint)
            .unwrap();
        assert!(setup.service.remove(&work).unwrap().accounts.is_empty());
        assert!(!std::fs::read_to_string(&file)
            .unwrap()
            .contains(hooks::SUBCOMMAND));
    }
}
