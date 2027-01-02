//! The running whole: the account list, each account's latest usage, the agent sessions, when to read
//! again, and the snapshot the webview shows.

use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::clock::{LocalDay, Now};
use super::discovery::{self, Around, Candidate};
use super::hooks::{self, HookError, Target};

use super::model::{
    Account, CopilotSignIn, HookState, HookTrust, LimitsStatus, Provider, SessionState,
    TokensToday, UsageProblem, UsageRead, UsageWindow,
};
use super::process::find_program;
use super::providers::{self, tool, Alerts, ReadContext, Tool, TrustGuard, TrustRead, Version};
use super::receiver::Receiver;
use super::sessions::{AgentEvent, Sessions};
use super::store::{default_folder, identity, AccountError, AccountStore};
use super::wire::Report;

const ENDPOINT_FILE: &str = "ai-endpoint.json";
const WORK_DIR: &str = "ai-read";
/// How often an account is read.
const POLL_EVERY: u64 = 5 * 60_000;
/// The longest wait for an account whose tool keeps printing nothing.
const LONGEST_GAP: u64 = 60 * 60_000;
/// The soonest an account is read again because an agent finished.
const AFTER_FINISH_GAP: u64 = 30_000;
/// Numbers older than this are marked as old.
const STALE_AFTER: u64 = 3 * POLL_EVERY;
/// The longest one tool may take to answer.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(5);
const AUTO_READ_GAP: u64 = TICK.as_millis() as u64;
/// How long "last event" may lag behind before the webview is told again.
const HEARD_EVERY: u64 = 60_000;
/// The timer runs every few seconds, so a longer silence means the computer slept.
const SLEPT_AFTER: u64 = 60_000;
/// How often the installed tools' versions are looked at.
const VERSIONS_EVERY: u64 = 60 * 60_000;
/// The time of day was set when it moves this much against the running clock.
const CLOCK_SET: u64 = 1_000;
/// How many folders a search asks about at the same time.
const ASKED_AT_ONCE: usize = 4;
const DISCOVERY_READ_GAP: Duration = Duration::from_millis(250);
const TEST_ALERT_MS: u64 = 5_000;
const TEST_ALERT_RECEIPT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TestAlertResult {
    Received,
    Disconnected,
    AlertsOff,
    AlreadyRunning,
    NotReceived,
}

#[derive(Debug)]
struct PendingTestAlert {
    request: super::bobber::TestAlert,
    until: u64,
    receipt: Option<mpsc::Sender<TestAlertResult>>,
}

/// Reads one account's usage and, given its alert lines, looks at how they stand. Replaced in tests.
pub type Reader = dyn Fn(Provider, Option<&Path>, Option<&Alerts>) -> Result<UsageRead, UsageProblem>
    + Send
    + Sync;
/// Has the tool trust Solmarin's own alert lines and says how they stand. Replaced in tests.
pub type Truster = dyn Fn(Provider, Option<&Path>, &Alerts) -> HookTrust + Send + Sync;
/// Told about every new snapshot.
pub type Notify = dyn Fn(&Snapshot) + Send + Sync;

/// Asks a tool whether it confirms a sign-in in a folder; `None` = no clear answer. Replaced in tests.
pub type SignIn = dyn Fn(Provider, Option<&Path>) -> Option<bool> + Send + Sync;

/// Asks an installed tool for its version. Replaced in tests.
pub type VersionReader = dyn Fn(Provider) -> Option<Version> + Send + Sync;
/// Tells the time. Replaced in tests.
pub type Clock = dyn Fn() -> Now + Send + Sync;

/// Where things are on this computer.
#[derive(Debug, Clone)]
pub struct Places {
    /// The person's home folder, where the tools keep their default folders.
    pub home: PathBuf,
    /// Solmarin's own data folder. `None` when there is none: nothing is then saved.
    pub data: Option<PathBuf>,
    /// Solmarin's own program, which the hook lines run.
    pub program: PathBuf,
    /// Where a search for sign-ins looks besides the home folder.
    pub around: Around,
}

/// How the search for sign-ins stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchState {
    /// No search has run yet.
    #[default]
    Never,
    Running,
    Done,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SearchDto {
    pub state: SearchState,
    /// Folders for which the last search got no clear answer about a sign-in.
    pub unchecked: Vec<String>,
    /// Folders without a confirmed sign-in where asking may have cost something. No search asks
    /// about them again.
    pub costly: Vec<String>,
    /// The list was full, so the last search did not ask about every folder.
    pub full: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDto {
    pub windows: Vec<UsageWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copilot_sign_in: Option<CopilotSignIn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_today: Option<TokensToday>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_read_at: Option<u64>,
    pub unlimited: bool,
    pub limits_unavailable: bool,
    pub tokens_stale: bool,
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
    /// Whether the tool will run the lines, for a tool that asks for them to be trusted. `None`: it
    /// does not ask, or has not been asked since Solmarin started.
    pub hook_trust: Option<HookTrust>,
    /// The oldest version alerts are made for, when the installed one is known to be older.
    pub alerts_need_version: Option<String>,
    pub hook_file: String,
    /// An enabled account has older lines and this version supports question alerts.
    pub question_update: bool,
    pub question_version_unknown: bool,
    pub last_event_at: Option<u64>,
    /// A search found it and alerts were never turned on: the one question covers it, once no search
    /// is running.
    pub asks_alerts: bool,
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
    pub search: SearchDto,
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

/// Times here and in [`State`] are on the running clock; a snapshot turns them into the time of day.
#[derive(Debug, Default)]
struct Usage {
    windows: Vec<UsageWindow>,
    copilot_sign_in: Option<CopilotSignIn>,
    tokens_today: Option<TokensToday>,
    tokens_day: Option<LocalDay>,
    tokens_at: Option<u64>,
    tokens_unavailable: bool,
    limits: LimitsStatus,
    /// When the read that gave these numbers began.
    read_at: Option<u64>,
    problem: Option<UsageProblem>,
    reading: bool,
    /// When the newest read began.
    started: Option<u64>,
    started_day: Option<LocalDay>,
    /// An agent finished since then.
    wanted: bool,
    /// How many reads in a row printed nothing.
    unanswered: u32,
}

impl Usage {
    fn due(&self, now: u64, day: Option<LocalDay>) -> bool {
        let wait = match self.unanswered {
            0 if self.wanted => AFTER_FINISH_GAP,
            0 => POLL_EVERY,
            times => (POLL_EVERY << (times - 1).min(4)).min(LONGEST_GAP),
        };
        !self.reading
            && (day.is_some() && day != self.started_day
                || self
                    .started
                    .is_none_or(|started| now.saturating_sub(started) >= wait))
    }
}

/// One folder of one tool, however it is spelled.
type Key = (Provider, String);

/// A folder that is being read now. The search and the account reads share these, so there are never
/// two reads of one folder.
#[derive(Debug)]
struct Reading {
    /// When the read began, on the running clock.
    started: u64,
    day: Option<LocalDay>,
    generation: u32,
    device_epoch: u64,
    /// The accounts that take the answer. None while a search asks about a folder that is no account.
    accounts: Vec<String>,
}

/// What reserving an account's read left to do.
enum Reserved {
    /// Ask the tool about this folder.
    Ask(Key, Option<PathBuf>, u64),
    /// A read of the folder is running, and its answer is this account's too.
    Joined,
}

#[derive(Debug)]
struct State {
    generation: Option<u32>,
    device_epoch: u64,
    next_auto_read: u64,
    stopping: bool,
    reading: HashMap<Key, Reading>,
    store: AccountStore,
    sessions: Sessions,
    test_alert: Option<PendingTestAlert>,
    next_test_alert: u64,
    usage: HashMap<String, Usage>,
    heard: HashMap<String, u64>,
    versions: HashMap<Provider, Version>,
    versions_at: Option<u64>,
    /// The tools whose version is being asked for now.
    versions_checking: HashSet<Provider>,
    /// How each account's alert lines stand with its tool, for a tool that asks for trust.
    trust: HashMap<String, HookTrust>,
    /// Moves when lines are trusted or taken out, so an answer from before is not taken.
    trust_turn: HashMap<String, u64>,
    /// When the timer or a hook last ran.
    seen: u64,
    /// Turns the running clock into the time of day.
    wall_offset: i64,
    day: Option<LocalDay>,
    search: Search,
}

/// The search for sign-ins, since Solmarin started.
#[derive(Debug, Default)]
struct Search {
    running: Option<u32>,
    /// The current session asked to search while the previous session's search was still ending.
    requested: bool,
    done: bool,
    /// Saved when the search is over.
    unchecked: Vec<(Provider, Option<PathBuf>)>,
    /// The tools whose default folder this search heard is signed out.
    signed_out: HashSet<Provider>,
    full: bool,
}

impl State {
    fn cancel_test_alert(&mut self, result: TestAlertResult) {
        if let Some(receipt) = self.test_alert.take().and_then(|test| test.receipt) {
            let _ = receipt.send(result);
        }
    }

    fn clear_account_alerts(&mut self, id: &str) {
        self.sessions.remove_account(id);
        if self
            .test_alert
            .as_ref()
            .is_some_and(|test| test.request.account == id)
        {
            self.cancel_test_alert(TestAlertResult::AlertsOff);
        }
    }

    /// The accounts and sessions as the device link reads them, without a test alert.
    fn device_data(&self, now: Now) -> super::bobber::Snapshot {
        use super::bobber::{AgentKey, AgentReading, Reading, Snapshot};

        let day = LocalDay::at(now.wall);
        let accounts = self
            .store
            .accounts()
            .iter()
            .map(|account| Reading {
                id: account.id.clone(),
                name: account.name.clone(),
                provider: account.provider,
                enabled: account.usage_enabled,
                usage: self.usage_dto(account, now.up, day),
            })
            .collect();
        let sessions = self
            .sessions
            .list()
            .iter()
            .filter(|session| {
                self.store
                    .get(&session.account_id)
                    .is_some_and(|account| account.alerts_enabled)
            })
            .map(|session| AgentReading {
                key: AgentKey {
                    account: session.account_id.clone(),
                    session: session.id.clone(),
                },
                state: session.state,
                since: session.since,
                started_at: session.started_at,
            })
            .collect();
        Snapshot {
            accounts,
            sessions,
            test: None,
        }
    }

    fn usage_dto(&self, account: &Account, now: u64, day: Option<LocalDay>) -> UsageDto {
        let usage = self.usage.get(&account.id);
        let billed = account.usage_billed.then_some(UsageProblem::CostReported);
        let read_at = usage.and_then(|usage| usage.read_at);
        let daily = usage.filter(|usage| day.is_some() && usage.tokens_day == day);
        let tokens_at = daily.and_then(|usage| usage.tokens_at);
        UsageDto {
            windows: usage.map(|usage| usage.windows.clone()).unwrap_or_default(),
            copilot_sign_in: usage.and_then(|usage| usage.copilot_sign_in),
            tokens_today: daily.and_then(|usage| usage.tokens_today),
            tokens_read_at: tokens_at.map(|at| self.wall(at)),
            unlimited: usage.is_some_and(|usage| usage.limits == LimitsStatus::Unlimited),
            limits_unavailable: usage
                .is_some_and(|usage| usage.limits == LimitsStatus::Unavailable),
            tokens_stale: tokens_at.is_some_and(|at| {
                daily.is_some_and(|usage| usage.tokens_unavailable)
                    || now.saturating_sub(at) > STALE_AFTER
            }),
            read_at: read_at.map(|at| self.wall(at)),
            problem: billed.or_else(|| usage.and_then(|usage| usage.problem)),
            stale: read_at.is_some_and(|at| now.saturating_sub(at) > STALE_AFTER),
            reading: usage.is_some_and(|usage| usage.reading),
        }
    }

    /// Call before the sessions are looked at, so a sleep never makes one expire. Returns whether
    /// there was one: numbers may have grown old in it.
    fn wake(&mut self, now: u64) -> bool {
        let silence = now.saturating_sub(self.seen);
        self.seen = self.seen.max(now);
        let slept = silence > SLEPT_AFTER;
        if slept {
            self.sessions.slept(silence);
        }
        slept
    }

    fn wall(&self, up: u64) -> u64 {
        up.saturating_add_signed(self.wall_offset)
    }

    fn trust_turn(&self, id: &str) -> u64 {
        self.trust_turn.get(id).copied().unwrap_or_default()
    }

    /// What was known of an account's lines no longer holds.
    fn forget_trust(&mut self, id: &str) {
        *self.trust_turn.entry(id.to_string()).or_default() += 1;
        self.trust.remove(id);
    }

    fn take_trust(&mut self, id: &str, stands: HookTrust) {
        if self.store.get(id).is_some_and(|a| a.alerts_enabled) {
            self.trust.insert(id.to_string(), stands);
        }
    }

    fn reconcile_alerts(&mut self, target: &Target) {
        let enabled = match hooks::state(target) {
            HookState::Installed | HookState::Outdated => true,
            HookState::NotInstalled => false,
            HookState::Unreadable => return,
        };
        let id = &target.account_id;
        if self.store.set_alerts(id, enabled).is_err() {
            tracing::warn!("the current alerts switch could not be saved");
        }
        self.forget_trust(id);
        if !enabled {
            self.clear_account_alerts(id);
        } else if tool(target.provider).needs_trust() {
            self.take_trust(id, HookTrust::Needed);
        }
    }

    /// Takes one read's answer into one account.
    fn apply(&mut self, id: &str, result: Result<UsageRead, UsageProblem>) {
        let opencode = self
            .store
            .get(id)
            .is_some_and(|account| account.provider == Provider::OpenCode);
        // Removed while it was being read.
        let Some(usage) = self.usage.get_mut(id) else {
            return;
        };
        let result = result.and_then(|read| {
            usage.copilot_sign_in = read.copilot_sign_in;
            read.copilot_quota_problem.map_or(Ok(read), Err)
        });
        usage.reading = false;
        usage.unanswered = match result {
            Err(UsageProblem::NoAnswer) => usage.unanswered.saturating_add(1),
            _ => 0,
        };
        match result {
            Ok(read) => {
                usage.limits = read.limits;
                if read.limits != LimitsStatus::Unavailable {
                    usage.windows = read.windows;
                    // Not the end: the computer can sleep between the answer and here.
                    usage.read_at = usage.started;
                }
                if let Some(tokens) = read.tokens_today {
                    usage.tokens_today = Some(tokens);
                    usage.tokens_day = usage.started_day;
                    usage.tokens_at = usage.started;
                }
                usage.tokens_unavailable = opencode && read.tokens_today.is_none();
                usage.problem = None;
            }
            Err(problem) => {
                if problem == UsageProblem::SignedOut {
                    usage.copilot_sign_in = None;
                }
                usage.problem = Some(problem);
                if opencode {
                    usage.limits = LimitsStatus::Unavailable;
                    usage.tokens_unavailable = true;
                }
                // These say the old numbers belong to a sign-in that no longer has them.
                if matches!(problem, UsageProblem::SignedOut | UsageProblem::NoLimits) {
                    usage.windows.clear();
                    usage.tokens_today = None;
                    usage.tokens_at = None;
                    usage.read_at = None;
                }
                if problem == UsageProblem::CostReported && self.store.set_billed(id, true).is_err()
                {
                    tracing::warn!("a paused usage read could not be saved yet");
                }
            }
        }
    }
}

struct Shared {
    state: Mutex<State>,
    demand_changed: Condvar,
    places: Places,
    reader: Box<Reader>,
    sign_in: Box<SignIn>,
    truster: Box<Truster>,
    version: Box<VersionReader>,
    notify: Box<Notify>,
    bobber_revision: std::sync::atomic::AtomicU64,
    /// Held while a snapshot is taken and sent, so that an older one never arrives last.
    publishing: Mutex<()>,
    /// Serializes edits to AI settings, including Codex recording its trust.
    hook_writes: Arc<Mutex<()>>,
    clock: Box<Clock>,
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

/// What a tool check said, or `failed` when it panicked: a check must never leave its folder
/// reserved, or lose what an earlier check said.
fn or_if_panicked<T>(failed: T, check: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(failed)
}

/// Asks the installed tool about one folder.
fn with_tool<T>(
    places: &Places,
    provider: Provider,
    folder: Option<&Path>,
    alerts: Option<&Alerts>,
    ask: impl FnOnce(&dyn Tool, &ReadContext<'_>) -> T,
) -> Result<T, UsageProblem> {
    let tool = tool(provider);
    let program = find_program(tool.program(), &places.home).ok_or(UsageProblem::NotInstalled)?;
    let work_dir = places
        .data
        .as_ref()
        .ok_or(UsageProblem::Failed)?
        .join(WORK_DIR);
    std::fs::create_dir_all(&work_dir).map_err(|_| UsageProblem::Failed)?;
    Ok(ask(
        tool,
        &ReadContext {
            program: &program,
            home: &places.home,
            folder,
            work_dir: &work_dir,
            timeout: READ_TIMEOUT,
            alerts,
        },
    ))
}

/// Reads through the installed tool.
fn read_with_tool(
    places: &Places,
    provider: Provider,
    folder: Option<&Path>,
    alerts: Option<&Alerts>,
) -> Result<UsageRead, UsageProblem> {
    with_tool(places, provider, folder, alerts, |tool, context| {
        tool.read_report(context)
    })?
}

fn trust_with_tool(
    places: &Places,
    provider: Provider,
    folder: Option<&Path>,
    alerts: &Alerts,
) -> HookTrust {
    with_tool(places, provider, folder, Some(alerts), |tool, context| {
        tool.trust_hooks(context)
    })
    .unwrap_or(HookTrust::Needed)
}

fn sign_in_with_tool(places: &Places, provider: Provider, folder: Option<&Path>) -> Option<bool> {
    with_tool(places, provider, folder, None, |tool, context| {
        tool.signed_in(context)
    })
    .ok()
    .flatten()
}

/// Whether an account may be forgotten after trying to take its lines out.
fn may_forget(
    removed: Result<(), HookError>,
    alerts_enabled: bool,
    keep_lines: bool,
) -> Result<(), HookError> {
    match removed {
        Ok(()) => Ok(()),
        // The person has something to do with the file; this must not pass unseen.
        Err(
            error @ (HookError::NotRestored { .. }
            | HookError::ReplacedNewer { .. }
            | HookError::SharedPosition(_)),
        ) => Err(error),
        // With alerts never on there is nothing of Solmarin's in a file it cannot read.
        Err(_) if !alerts_enabled => Ok(()),
        Err(HookError::SettingsUnreadable | HookError::SettingsLinkBroken) if keep_lines => Ok(()),
        Err(error) => Err(error),
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl AiService {
    /// The service without its listener and timer.
    #[must_use]
    pub fn new(
        places: Places,
        reader: Box<Reader>,
        sign_in: Box<SignIn>,
        truster: Box<Truster>,
        version: Box<VersionReader>,
        notify: Box<Notify>,
        clock: Box<Clock>,
    ) -> Self {
        let store = AccountStore::open(places.data.as_deref(), &places.home);
        let now = clock();
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    generation: Some(0),
                    device_epoch: 0,
                    next_auto_read: 0,
                    stopping: false,
                    reading: HashMap::new(),
                    store,
                    sessions: Sessions::default(),
                    test_alert: None,
                    next_test_alert: 0,
                    usage: HashMap::new(),
                    heard: HashMap::new(),
                    versions: HashMap::new(),
                    versions_at: None,
                    versions_checking: HashSet::new(),
                    trust: HashMap::new(),
                    trust_turn: HashMap::new(),
                    seen: now.up,
                    wall_offset: now.wall_offset(),
                    day: LocalDay::at(now.wall),
                    search: Search::default(),
                }),
                demand_changed: Condvar::new(),
                places,
                reader,
                sign_in,
                truster,
                version,
                notify,
                bobber_revision: std::sync::atomic::AtomicU64::default(),
                publishing: Mutex::new(()),
                hook_writes: Arc::default(),
                clock,
            }),
            receiver: Arc::default(),
        }
    }

    /// The service the app runs: listening for hooks and reading usage on a timer.
    #[must_use]
    pub fn start(places: Places, notify: Box<Notify>) -> Self {
        let tools = places.clone();
        let reader = Box::new(
            move |provider, folder: Option<&Path>, alerts: Option<&Alerts>| {
                read_with_tool(&tools, provider, folder, alerts)
            },
        );
        let tools = places.clone();
        let truster = Box::new(move |provider, folder: Option<&Path>, alerts: &Alerts| {
            trust_with_tool(&tools, provider, folder, alerts)
        });
        let home = places.home.clone();
        let version = Box::new(move |provider| {
            providers::version(&find_program(tool(provider).program(), &home)?, &home)
        });
        let tools = places.clone();
        let sign_in = Box::new(move |provider, folder: Option<&Path>| {
            sign_in_with_tool(&tools, provider, folder)
        });
        let service = Self::new(
            places,
            reader,
            sign_in,
            truster,
            version,
            notify,
            Box::new(Now::read),
        );
        service.set_demand(None);
        service.carry_over_alerts();
        if let Some(data) = &service.shared.places.data {
            let _ = std::fs::remove_file(data.join(ENDPOINT_FILE));
        }
        let timer = service.clone();
        let spawned = std::thread::Builder::new()
            .name("ai-poll".into())
            .spawn(move || timer.work());
        if spawned.is_err() {
            tracing::warn!("AI usage cannot be read on a timer");
        }
        service
    }

    /// Renews the alert lines written under the app's earlier name: they run a program that is
    /// gone, so the alerts the person had switched on would stay silent.
    fn carry_over_alerts(&self) {
        let places = &self.shared.places;
        if places.data.is_none() || places.program.as_os_str().is_empty() {
            return;
        }
        let mut state = lock(&self.shared.state);
        let targets: Vec<Target> = state
            .store
            .accounts()
            .iter()
            .filter(|account| account.alerts_enabled)
            .map(|account| self.target(&state, account))
            .collect();
        for target in targets {
            // No error detail: it names the person's folders (ADR-0005).
            match hooks::legacy_names::carry_over(&target) {
                Ok(carried) => {
                    if let Some(plugin) = carried.plugin {
                        if state.store.set_opencode_plugin(Some(&plugin)).is_err() {
                            tracing::warn!("the OpenCode plugin's new place was not saved");
                        }
                    }
                }
                Err(_) => tracing::warn!("alert lines of the earlier name were not renewed"),
            }
        }
    }

    /// Active demand comes from an identified, negotiated device session, never a saved product.
    pub(crate) fn set_demand(&self, demand: Option<(u32, u64)>) {
        let mut state = lock(&self.shared.state);
        let generation = demand.map(|(generation, _)| generation);
        if state.stopping || state.generation == generation {
            return;
        }
        if let Some((_, device_epoch)) = demand {
            if state.device_epoch != device_epoch {
                state.device_epoch = device_epoch;
                state.usage.clear();
                state.versions.clear();
                state.versions_at = None;
                // Trust belongs to the tool on this computer: the same device keeps it.
                state.trust.clear();
                state.trust_turn.clear();
            }
        }
        state.generation = generation;
        state.cancel_test_alert(TestAlertResult::Disconnected);
        state.sessions = Sessions::default();
        state.heard.clear();
        state.search = Search {
            running: state.search.running,
            ..Search::default()
        };
        self.shared.demand_changed.notify_one();
    }

    fn work(&self) {
        let mut listening = None;
        loop {
            let generation = {
                let state = lock(&self.shared.state);
                if state.stopping {
                    return;
                }
                state.generation
            };
            if generation != listening {
                self.sync_listener(generation);
                listening = generation;
                self.publish();
            }
            if generation.is_some() {
                self.tick();
            }
            let state = lock(&self.shared.state);
            let unchanged = |s: &mut State| !s.stopping && s.generation == generation;
            if generation.is_some() {
                drop(
                    self.shared
                        .demand_changed
                        .wait_timeout_while(state, TICK, unchanged),
                );
            } else {
                drop(self.shared.demand_changed.wait_while(state, unchanged));
            }
        }
    }

    fn sync_listener(&self, generation: Option<u32>) {
        let mut receiver = lock(&self.receiver);
        if lock(&self.shared.state).generation != generation {
            return;
        }
        receiver.take();
        let (Some(generation), Some(data)) = (generation, &self.shared.places.data) else {
            return;
        };
        let service = self.clone();
        match Receiver::start(&data.join(ENDPOINT_FILE), move |report| {
            service.report_in(generation, &report);
        }) {
            Ok(active) => *receiver = Some(active),
            Err(error) => tracing::warn!(kind = ?error.kind(), "agent events cannot be received"),
        }
    }

    /// Stops listening, removes the address file and saves what still has to be saved.
    pub fn shutdown(&self) {
        {
            let mut state = lock(&self.shared.state);
            state.generation = None;
            state.stopping = true;
            state.cancel_test_alert(TestAlertResult::Disconnected);
            state.store.retry_save();
            self.shared.demand_changed.notify_one();
        }
        lock(&self.receiver).take();
    }

    fn publish(&self) -> Snapshot {
        // Wake the native reader as soon as in-memory state changes. The webview snapshot
        // also checks hook files and can take longer.
        self.update_device_revision();
        let _turn = lock(&self.shared.publishing);
        let snapshot = self.snapshot();
        (self.shared.notify)(&snapshot);
        snapshot
    }

    fn update_device_revision(&self) {
        self.shared
            .bobber_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn target(&self, state: &State, account: &Account) -> Target {
        let places = &self.shared.places;
        let config = if account.provider == Provider::OpenCode && account.folder.is_none() {
            places
                .around
                .opencode_folder()
                .unwrap_or_else(|| state.store.config_dir(account))
        } else {
            state.store.config_dir(account)
        };
        let file = if account.provider == Provider::OpenCode {
            state.store.opencode_plugin().map(Path::to_path_buf)
        } else {
            None
        };
        Target {
            provider: account.provider,
            account_id: account.id.clone(),
            file: file.unwrap_or_else(|| tool(account.provider).hook_file(&config)),
            program: places.program.clone(),
            endpoint: places.data.clone().unwrap_or_default().join(ENDPOINT_FILE),
            version: state.versions.get(&account.provider).copied(),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let now = (self.shared.clock)();
        let day = LocalDay::at(now.wall);
        let state = lock(&self.shared.state);
        let accounts = state
            .store
            .accounts()
            .iter()
            .map(|account| {
                let target = self.target(&state, account);
                let hooks = if state.generation.is_some() {
                    hooks::state(&target)
                } else {
                    HookState::NotInstalled
                };
                AccountDto {
                    id: account.id.clone(),
                    provider: account.provider,
                    name: account.name.clone(),
                    folder: account.folder.as_deref().map(text),
                    usage_enabled: account.usage_enabled,
                    alerts_enabled: account.alerts_enabled,
                    usage: state.usage_dto(account, now.up, day),
                    hooks,
                    hook_trust: state.trust.get(&account.id).copied(),
                    alerts_need_version: tool(account.provider)
                        .minimum_version()
                        .filter(|oldest| target.version.is_some_and(|found| found < *oldest))
                        .map(|(major, minor, patch)| format!("{major}.{minor}.{patch}")),
                    hook_file: text(&target.file),
                    question_update: account.alerts_enabled
                        && hooks == HookState::Outdated
                        && hooks::supports_question_alerts(&target),
                    question_version_unknown: hooks::question_version_unknown(&target),
                    last_event_at: state.heard.get(&account.id).map(|at| state.wall(*at)),
                    // Not while a search runs: one question for all that it finds.
                    asks_alerts: state.search.running.is_none()
                        && account.found
                        && !account.alerts_enabled
                        && !account.alerts_asked,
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
                since: state.wall(session.since),
                started_at: session.started_at.map(|at| state.wall(at)),
            })
            .collect();
        let search = SearchDto {
            state: if state.search.running.is_some() {
                SearchState::Running
            } else if state.search.done || state.store.searched() {
                SearchState::Done
            } else {
                SearchState::Never
            },
            unchecked: state.store.unchecked().iter().map(|at| text(at)).collect(),
            costly: state.store.costly().iter().map(|at| text(at)).collect(),
            full: state.search.full,
        };
        Snapshot {
            accounts,
            sessions,
            search,
        }
    }

    /// The native device only needs in-memory data. This read never looks up hook files or tools.
    #[must_use]
    pub fn bobber_revision(&self) -> u64 {
        self.shared
            .bobber_revision
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The native device only needs in-memory data. This read never looks up hook files or tools.
    pub fn bobber_snapshot(&self) -> super::bobber::Snapshot {
        let now = (self.shared.clock)();
        let mut state = lock(&self.shared.state);
        if state
            .test_alert
            .as_ref()
            .is_some_and(|test| now.up >= test.until)
        {
            state.cancel_test_alert(TestAlertResult::NotReceived);
        }
        let test = state.test_alert.as_ref().map(|test| test.request.clone());
        super::bobber::Snapshot {
            test,
            ..state.device_data(now)
        }
    }

    /// The data the device is sent, for the window's preview of its screens. It changes nothing.
    pub fn preview_data(&self) -> (super::bobber::Snapshot, Now) {
        let now = (self.shared.clock)();
        let data = lock(&self.shared.state).device_data(now);
        (data, now)
    }

    pub fn test_alert(&self, account: &str) -> TestAlertResult {
        let (id, receipt) = match self.begin_test_alert(account) {
            Ok(test) => test,
            Err(result) => return result,
        };
        match receipt.recv_timeout(TEST_ALERT_RECEIPT) {
            Ok(result) => result,
            Err(_) => {
                self.cancel_unconfirmed_test_alert(id);
                receipt.try_recv().unwrap_or(TestAlertResult::NotReceived)
            }
        }
    }

    fn begin_test_alert(
        &self,
        account: &str,
    ) -> Result<(u64, mpsc::Receiver<TestAlertResult>), TestAlertResult> {
        let now = (self.shared.clock)().up;
        let mut state = lock(&self.shared.state);
        if state.generation.is_none() {
            return Err(TestAlertResult::Disconnected);
        }
        if !state
            .store
            .get(account)
            .is_some_and(|account| account.alerts_enabled)
        {
            return Err(TestAlertResult::AlertsOff);
        }
        if let Some(test) = &state.test_alert {
            if now < test.until {
                return Err(TestAlertResult::AlreadyRunning);
            }
            state.cancel_test_alert(TestAlertResult::NotReceived);
        }
        let (sender, receipt) = mpsc::channel();
        state.next_test_alert = state.next_test_alert.wrapping_add(1);
        let id = state.next_test_alert;
        state.test_alert = Some(PendingTestAlert {
            request: super::bobber::TestAlert {
                id,
                account: account.to_string(),
            },
            until: now + TEST_ALERT_MS,
            receipt: Some(sender),
        });
        self.update_device_revision();
        Ok((id, receipt))
    }

    fn cancel_unconfirmed_test_alert(&self, id: u64) {
        let mut state = lock(&self.shared.state);
        if state
            .test_alert
            .as_ref()
            .is_some_and(|test| test.request.id == id && test.receipt.is_some())
        {
            state.cancel_test_alert(TestAlertResult::NotReceived);
            self.update_device_revision();
        }
    }

    /// A receipt confirms delivery of the frame to the device.
    pub fn finish_test_alert(&self, id: u64, received: bool) {
        let now = (self.shared.clock)().up;
        let mut state = lock(&self.shared.state);
        let Some(test) = state
            .test_alert
            .as_mut()
            .filter(|test| test.request.id == id)
        else {
            return;
        };
        if received && now < test.until {
            if let Some(receipt) = test.receipt.take() {
                let _ = receipt.send(TestAlertResult::Received);
            }
        } else if !received {
            state.cancel_test_alert(TestAlertResult::NotReceived);
            self.update_device_revision();
        }
    }

    /// Looks up local process metadata only for an action targeting this agent.
    pub fn bobber_agent_origin(
        &self,
        key: &super::bobber::AgentKey,
    ) -> Option<super::wire::AgentOrigin> {
        lock(&self.shared.state).sessions.origin(key).cloned()
    }

    /// Looks for sign-ins of the installed tools and adds those it finds. Without `again` only the
    /// very first search runs. It answers at once; the tools are asked in the background.
    pub fn search(&self, again: bool) -> Snapshot {
        let generation = {
            let mut state = lock(&self.shared.state);
            let Some(generation) = state.generation else {
                drop(state);
                return self.snapshot();
            };
            let wanted = again || !state.store.searched();
            // With nowhere to save, nothing could be added.
            if !wanted || self.shared.places.data.is_none() {
                drop(state);
                return self.snapshot();
            }
            if let Some(running) = state.search.running {
                state.search.requested |= running != generation;
                drop(state);
                return self.snapshot();
            }
            state.search = Search {
                running: Some(generation),
                ..Search::default()
            };
            generation
        };
        let snapshot = self.publish();
        let service = self.clone();
        std::thread::spawn(move || service.look(generation));
        snapshot
    }

    fn is_current(&self, generation: u32) -> bool {
        lock(&self.shared.state).generation == Some(generation)
    }

    fn serves_device(&self, device_epoch: u64) -> bool {
        let state = lock(&self.shared.state);
        !state.stopping && state.device_epoch == device_epoch
    }

    pub(crate) fn serves_session(&self, generation: u32) -> bool {
        self.is_current(generation)
    }

    fn look(&self, mut generation: u32) {
        loop {
            if self.is_current(generation) {
                self.discover(generation);
            }
            let mut state = lock(&self.shared.state);
            let current = state.generation;
            if current == Some(generation) {
                let unchecked = std::mem::take(&mut state.search.unchecked);
                if state.store.finish_search(unchecked).is_err() {
                    tracing::warn!("the search could not be remembered yet");
                }
                state.search.done = true;
            }
            if let Some(next) = current.filter(|_| std::mem::take(&mut state.search.requested)) {
                state.search.running = Some(next);
                generation = next;
            } else {
                state.search.running = None;
                break;
            }
        }
        self.check_versions();
        self.publish();
    }

    fn discover(&self, generation: u32) {
        let places = &self.shared.places;
        let mut candidates = discovery::candidates(&places.home, &places.around);
        {
            let state = lock(&self.shared.state);
            candidates.retain(|c| state.store.is_new(c.provider, c.folder.as_deref()));
        }
        // Two paths to one folder are one account. The default folder comes first, so it wins.
        let mut seen = HashSet::new();
        candidates.retain(|c| seen.insert((c.provider, identity(&self.folder_of(c)))));
        let (copies, own): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|c| c.copy);
        let mut last_launch = None;
        self.ask(&own, generation, &mut last_launch);
        if !self.is_current(generation) {
            return;
        }
        let copies: Vec<_> = copies
            .into_iter()
            .filter(|copy| self.may_ask_copy(copy.provider))
            .collect();
        self.ask(&copies, generation, &mut last_launch);
    }

    fn folder_of(&self, candidate: &Candidate) -> PathBuf {
        candidate
            .folder
            .clone()
            .unwrap_or_else(|| default_folder(candidate.provider, &self.shared.places.home))
    }

    /// Whether to ask about a copy of the default folder: only when that folder is not there, or its
    /// tool said just now that it is signed out. Never when the person removed its account.
    fn may_ask_copy(&self, provider: Provider) -> bool {
        let now = (self.shared.clock)().up;
        let state = lock(&self.shared.state);
        if state.store.was_removed(provider, None) {
            return false;
        }
        // Not there only when the system says so: after any other error nobody knows.
        let default = default_folder(provider, &self.shared.places.home);
        if matches!(default.try_exists(), Ok(false)) {
            return true;
        }
        // No account: what this search heard counts.
        let Some(account) = state.store.account_for(provider, None) else {
            return state.search.signed_out.contains(&provider);
        };
        // An account, also one added during this search: its latest read counts while it is fresh.
        state.usage.get(&account.id).is_some_and(|usage| {
            !usage.reading
                && usage.problem == Some(UsageProblem::SignedOut)
                && usage
                    .started
                    .is_some_and(|at| now.saturating_sub(at) <= STALE_AFTER)
        })
    }

    /// Asks the tools about these folders, a few at a time, and adds what is signed in.
    fn ask(&self, candidates: &[Candidate], generation: u32, last_launch: &mut Option<Instant>) {
        for some in candidates.chunks(ASKED_AT_ONCE) {
            {
                let mut state = lock(&self.shared.state);
                if state.generation != Some(generation) {
                    return;
                }
                if state.store.full() {
                    state.search.full = true;
                    return;
                }
            }
            let answers: Vec<_> = std::thread::scope(|scope| {
                let asking: Vec<_> = some
                    .iter()
                    .filter_map(|candidate| {
                        if let Some(last) = *last_launch {
                            std::thread::sleep(DISCOVERY_READ_GAP.saturating_sub(last.elapsed()));
                        }
                        let (key, started) = self.reserve(candidate, generation)?;
                        *last_launch = Some(Instant::now());
                        let one = scope.spawn(move || {
                            if !self.is_current(generation) {
                                return (Err(UsageProblem::Failed), None);
                            }
                            let folder = candidate.folder.as_deref();
                            let answer = or_if_panicked(Err(UsageProblem::Failed), || {
                                (self.shared.reader)(candidate.provider, folder, None)
                            });
                            // Neither of these says by itself that there is a sign-in.
                            let unproven = matches!(
                                answer,
                                Err(UsageProblem::NoLimits | UsageProblem::CostReported)
                            );
                            let signed_in = (unproven && self.is_current(generation))
                                .then(|| {
                                    or_if_panicked(None, || {
                                        (self.shared.sign_in)(candidate.provider, folder)
                                    })
                                })
                                .flatten();
                            (answer, signed_in)
                        });
                        Some((candidate, key, started, one))
                    })
                    .collect();
                asking
                    .into_iter()
                    .map(|(candidate, key, started, one)| {
                        let failed = (Err(UsageProblem::Failed), None);
                        (candidate, key, started, one.join().unwrap_or(failed))
                    })
                    .collect()
            });
            for (candidate, key, started, (answer, signed_in)) in answers {
                self.take(candidate, &key, started, answer, signed_in);
            }
            self.publish();
        }
    }

    /// Reserves a folder, just before the search asks about it. `None`: it became an account or was
    /// removed since the search began, or it is being read.
    fn reserve(&self, candidate: &Candidate, generation: u32) -> Option<(Key, u64)> {
        let now = (self.shared.clock)();
        let started = now.up;
        let (provider, folder) = (candidate.provider, candidate.folder.as_deref());
        let mut state = lock(&self.shared.state);
        if state.generation != Some(generation) || !state.store.is_new(provider, folder) {
            return None;
        }
        let key = (provider, state.store.folder_identity(provider, folder));
        let device_epoch = state.device_epoch;
        match state.reading.entry(key.clone()) {
            Entry::Occupied(_) => None,
            Entry::Vacant(free) => {
                free.insert(Reading {
                    started,
                    day: (provider == Provider::OpenCode)
                        .then(|| LocalDay::at(now.wall))
                        .flatten(),
                    generation,
                    device_epoch,
                    accounts: Vec::new(),
                });
                Some((key, started))
            }
        }
    }

    /// Takes in one tool's answer about one folder. It counts as that account's first read.
    fn take(
        &self,
        candidate: &Candidate,
        key: &Key,
        started: u64,
        answer: Result<UsageRead, UsageProblem>,
        signed_in: Option<bool>,
    ) {
        let (provider, folder) = (candidate.provider, candidate.folder.as_deref());
        let mut state = lock(&self.shared.state);
        let Some(read) = state.reading.remove(key) else {
            return;
        };
        let current = state.generation == Some(read.generation);
        if current && folder.is_none() && answer == Err(UsageProblem::SignedOut) {
            state.search.signed_out.insert(provider);
        }
        if state.device_epoch == read.device_epoch && !state.stopping && !read.accounts.is_empty() {
            // A saved account joined the read while the search was asking about its folder.
            for id in read.accounts {
                state.apply(&id, answer.clone());
            }
            return;
        }
        if !current {
            if answer == Err(UsageProblem::CostReported) {
                if read.accounts.is_empty() {
                    let _ = state.store.set_costly(provider, folder);
                }
                for id in read.accounts {
                    let _ = state.store.set_billed(&id, true);
                }
            }
            return;
        }
        // The person may have removed it while it was being asked about.
        if !state.store.is_new(provider, folder) {
            return;
        }
        let billed = answer == Err(UsageProblem::CostReported);
        // Asked again only by the person's hand, whether or not this can be saved now.
        let remember_cost = |state: &mut State| {
            if billed && state.store.set_costly(provider, folder).is_err() {
                tracing::warn!("a possible charge could not be saved yet");
            }
        };
        let answer = match answer {
            Ok(_) => answer,
            // A sign-in without plan limits, or one that asking may have cost something.
            Err(problem @ (UsageProblem::NoLimits | UsageProblem::CostReported))
                if signed_in == Some(true) =>
            {
                Err(problem)
            }
            // A cost warning proves no sign-in.
            Err(UsageProblem::CostReported) => return remember_cost(&mut state),
            // Not a sign-in, or no tool to ask.
            Err(UsageProblem::SignedOut | UsageProblem::NotInstalled) => return,
            Err(UsageProblem::NoLimits) if signed_in == Some(false) => return,
            Err(problem) if provider.single_account() => Err(problem),
            Err(_) => {
                let unclear = (provider, candidate.folder.clone());
                state.search.unchecked.push(unclear);
                return;
            }
        };
        if state.store.full() {
            state.search.full = true;
            return remember_cost(&mut state);
        }
        let Ok(account) = state.store.add_found(provider, folder, billed) else {
            tracing::warn!("a found account could not be saved");
            // With a possible charge it is listed as costly instead.
            if !billed {
                let unclear = (provider, candidate.folder.clone());
                state.search.unchecked.push(unclear);
            }
            return remember_cost(&mut state);
        };
        let usage = Usage {
            started: Some(started),
            started_day: read.day,
            ..Usage::default()
        };
        state.usage.insert(account.id.clone(), usage);
        state.apply(&account.id, answer);
    }

    /// Drops expired sessions, follows a change of the computer's time and starts the reads that are
    /// due.
    pub fn tick(&self) {
        let now = (self.shared.clock)();
        let day = LocalDay::at(now.wall);
        let (changed, reserved) = {
            let mut state = lock(&self.shared.state);
            if state.generation.is_none() {
                return;
            }
            state.store.retry_save();
            let mut changed = state.wake(now.up);
            changed |= state.sessions.expire_exited(
                now.up,
                crate::platform::agent_process::awake_ms,
                crate::platform::agent_process::exited,
            );
            changed |= state.sessions.expire(now.up);
            if state.day != day {
                state.day = day;
                changed |= state
                    .store
                    .accounts()
                    .iter()
                    .any(|account| account.provider == Provider::OpenCode);
            }
            if state.wall_offset.abs_diff(now.wall_offset()) >= CLOCK_SET {
                state.wall_offset = now.wall_offset();
                changed = true;
            }
            let due: Vec<String> = state
                .store
                .accounts()
                .iter()
                .filter(|_| now.up >= state.next_auto_read && state.search.running.is_none())
                .filter(|account| account.usage_enabled && !account.usage_billed)
                .filter(|account| {
                    let day = day.filter(|_| account.provider == Provider::OpenCode);
                    state
                        .usage
                        .get(&account.id)
                        .is_none_or(|u| u.due(now.up, day))
                })
                .map(|account| account.id.clone())
                .collect();
            let reserved = due
                .into_iter()
                .find_map(|id| self.reserve_read(&mut state, &id));
            if matches!(reserved, Some(Reserved::Ask(..))) {
                state.next_auto_read = now.up.saturating_add(AUTO_READ_GAP);
            }
            (changed, reserved)
        };
        if changed {
            self.publish();
        }
        if let Some(reserved) = reserved {
            self.start_read(reserved);
        }
        let versions_at = lock(&self.shared.state).versions_at;
        if versions_at.is_none_or(|at| now.up.saturating_sub(at) >= VERSIONS_EVERY) {
            self.check_versions();
        }
    }

    /// Looks in the background which versions are installed, for the tools where hook lines depend
    /// on it. No tool is touched without an account, and a tool is asked once at a time, so an
    /// older answer never takes the place of a newer one.
    fn check_versions(&self) {
        let now = (self.shared.clock)().up;
        let (device_epoch, wanted) = {
            let mut state = lock(&self.shared.state);
            if state.generation.is_none() {
                return;
            }
            state.versions_at = Some(now);
            let accounts = state.store.accounts();
            let used: Vec<Provider> = Provider::ALL
                .iter()
                .copied()
                .filter(|provider| accounts.iter().any(|a| a.provider == *provider))
                .filter(|provider| tool(*provider).hooks().iter().any(|h| h.since.is_some()))
                .collect();
            let wanted: Vec<Provider> = used
                .into_iter()
                .filter(|provider| state.versions_checking.insert(*provider))
                .collect();
            (state.device_epoch, wanted)
        };
        if wanted.is_empty() {
            return;
        }
        let service = self.clone();
        std::thread::spawn(move || {
            let mut changed = false;
            for provider in wanted {
                let found = service
                    .serves_device(device_epoch)
                    .then(|| (service.shared.version)(provider))
                    .flatten();
                let mut state = lock(&service.shared.state);
                state.versions_checking.remove(&provider);
                if state.device_epoch != device_epoch || state.stopping {
                    state.versions_at = None;
                    continue;
                }
                // A check that fails leaves the version unknown: what was found before may be gone.
                let before = match found {
                    Some(version) => state.versions.insert(provider, version),
                    None => state.versions.remove(&provider),
                };
                changed |= before != found;
            }
            if changed {
                service.publish();
            }
        });
    }

    /// Reads one account in the background, unless it is already being read.
    fn read(&self, id: &str) {
        let reserved = self.reserve_read(&mut lock(&self.shared.state), id);
        if let Some(reserved) = reserved {
            self.start_read(reserved);
        }
    }

    /// Marks an account as being read and reserves its folder. `None`: there is nothing to read.
    fn reserve_read(&self, state: &mut State, id: &str) -> Option<Reserved> {
        let generation = state.generation?;
        let device_epoch = state.device_epoch;
        let account = state.store.get(id)?;
        if !account.usage_enabled || account.usage_billed {
            return None;
        }
        let (provider, folder) = (account.provider, account.folder.clone());
        let key = (
            provider,
            state.store.folder_identity(provider, folder.as_deref()),
        );
        if state
            .reading
            .get(&key)
            .is_some_and(|read| read.device_epoch != device_epoch)
        {
            return None;
        }
        let usage = state.usage.entry(id.to_string()).or_default();
        if usage.reading {
            return None;
        }
        usage.reading = true;
        usage.wanted = false;
        let now = (self.shared.clock)();
        Some(match state.reading.entry(key.clone()) {
            // The search asks about it, or an account removed since is being read: that answer is
            // this account's.
            Entry::Occupied(mut running) => {
                usage.started = Some(running.get().started);
                usage.started_day = running.get().day;
                running.get_mut().accounts.push(id.to_string());
                Reserved::Joined
            }
            Entry::Vacant(free) => {
                usage.started = Some(now.up);
                usage.started_day = (provider == Provider::OpenCode)
                    .then(|| LocalDay::at(now.wall))
                    .flatten();
                free.insert(Reading {
                    started: now.up,
                    day: usage.started_day,
                    generation,
                    device_epoch,
                    accounts: vec![id.to_string()],
                });
                Reserved::Ask(key, folder, device_epoch)
            }
        })
    }

    /// Tells about a reservation and asks the tool, unless a running read answers it. Never under
    /// the lock: the tool takes its time.
    fn start_read(&self, reserved: Reserved) {
        self.publish();
        let Reserved::Ask(key, folder, device_epoch) = reserved else {
            return;
        };
        let service = self.clone();
        std::thread::spawn(move || {
            if !service.serves_device(device_epoch) {
                service.finish_read(&key, &Err(UsageProblem::Failed), None);
                return;
            }
            let lines = service.lines_to_check(&key);
            let alerts = lines.as_ref().map(|(_, _, alerts)| alerts);
            let result = or_if_panicked(Err(UsageProblem::Failed), || {
                if service.serves_device(device_epoch) {
                    tracing::trace!(target: "solmarin_link", device_epoch, provider = ?key.0,
                        "usage read started");
                    let result = (service.shared.reader)(key.0, folder.as_deref(), alerts);
                    tracing::trace!(target: "solmarin_link", device_epoch, provider = ?key.0,
                        "usage read finished");
                    result
                } else {
                    Err(UsageProblem::Failed)
                }
            });
            let stands = lines.and_then(|(id, turn, alerts)| Some((id, turn, alerts.seen.get()?)));
            service.finish_read(&key, &result, stands);
        });
    }

    /// The lines a read of this folder can also look at: those of an account there with alerts on,
    /// for a tool that asks for trust. With the account and the turn they were taken at.
    fn lines_to_check(&self, key: &Key) -> Option<(String, u64, Alerts)> {
        if !tool(key.0).needs_trust() {
            return None;
        }
        let state = lock(&self.shared.state);
        let read = state.reading.get(key)?;
        if state.generation != Some(read.generation) {
            return None;
        }
        let account = read
            .accounts
            .iter()
            .find_map(|id| state.store.get(id).filter(|a| a.alerts_enabled))?;
        let target = self.target(&state, account);
        let approved = hooks::approval(&target)?;
        let turn = state.trust_turn(&account.id);
        Some((
            account.id.clone(),
            turn,
            self.guarded_alerts(target, approved, read.generation, turn),
        ))
    }

    fn finish_read(
        &self,
        key: &Key,
        result: &Result<UsageRead, UsageProblem>,
        stands: Option<(String, u64, TrustRead)>,
    ) {
        {
            let mut state = lock(&self.shared.state);
            let Some(read) = state.reading.remove(key) else {
                return;
            };
            if state.device_epoch != read.device_epoch || state.stopping {
                if result == &Err(UsageProblem::CostReported) {
                    for id in read.accounts {
                        let _ = state.store.set_billed(&id, true);
                    }
                }
                return;
            }
            for id in read.accounts {
                state.apply(&id, result.clone());
            }
            if let Some((id, turn, stands)) = stands {
                if state.generation == Some(read.generation) && turn == state.trust_turn(&id) {
                    match stands {
                        TrustRead::Known(known) => state.take_trust(&id, known),
                        TrustRead::TimedOut => state.take_trust(&id, HookTrust::Needed),
                    }
                }
            }
        }
        self.publish();
    }

    /// Applies one report from a hook.
    #[cfg(test)]
    pub fn report(&self, report: &Report) {
        let generation = lock(&self.shared.state).generation;
        if let Some(generation) = generation {
            self.report_in(generation, report);
        }
    }

    fn report_in(&self, generation: u32, report: &Report) {
        let now = (self.shared.clock)().up;
        let changed = {
            let mut state = lock(&self.shared.state);
            if state.generation != Some(generation) {
                return;
            }
            let slept = state.wake(now);
            let known = state.store.get(&report.account).is_some_and(|account| {
                account.provider == report.provider && account.alerts_enabled
            });
            if !known {
                return;
            }
            let heard = state.heard.insert(report.account.clone(), now);
            let changed = state.sessions.apply_report(report, now);
            state.sessions.observe_process(
                report,
                crate::platform::agent_process::identify,
                crate::platform::agent_process::relayed_by,
            );
            if let Some(origin) = report.origin.as_ref().filter(|origin| origin.valid()) {
                state.sessions.observe_origin(
                    super::bobber::AgentKey {
                        account: report.account.clone(),
                        session: report.session.clone(),
                    },
                    report.at.min(now),
                    origin.clone(),
                );
            }
            if changed && report.event == AgentEvent::Finished {
                state
                    .usage
                    .entry(report.account.clone())
                    .or_default()
                    .wanted = true;
            }
            // Once a minute even when nothing else changes, so "last event" stays right.
            changed || slept || heard.is_none_or(|at| at / HEARD_EVERY != now / HEARD_EVERY)
        };
        if changed {
            self.publish();
        }
    }

    pub fn add(&self, new: &NewAccount) -> Result<Snapshot, AccountError> {
        // Saved and reserved under one lock, so that no answer about the folder comes between.
        let reserved = {
            let mut state = lock(&self.shared.state);
            if state.generation.is_none() {
                return Err(AccountError::DeviceDisconnected);
            }
            let account = state
                .store
                .add(new.provider, &new.name, new.folder.as_deref())?;
            self.reserve_read(&mut state, &account.id)
        };
        if let Some(reserved) = reserved {
            self.start_read(reserved);
        }
        self.check_versions();
        Ok(self.publish())
    }

    pub fn update(&self, change: &AccountChange) -> Result<Snapshot, AccountError> {
        let read = {
            let _writer = lock(&self.shared.hook_writes);
            let mut state = lock(&self.shared.state);
            let account = state.store.get(&change.id).ok_or(AccountError::Unknown)?;
            let before = account.usage_enabled;
            let changed_alerts = account.alerts_enabled != change.alerts_enabled;
            state.store.update(
                &change.id,
                &change.name,
                change.usage_enabled,
                change.alerts_enabled,
            )?;
            if changed_alerts {
                state.forget_trust(&change.id);
            }
            if !change.alerts_enabled {
                state.clear_account_alerts(&change.id);
            }
            let turned_on = change.usage_enabled && !before;
            if turned_on {
                // Turning reading on again is the person's choice to try after a billed read.
                state.store.set_billed(&change.id, false)?;
                // Start over, but remember a read that is still running: never two at once.
                if let Some(usage) = state.usage.get_mut(&change.id) {
                    *usage = Usage {
                        reading: usage.reading,
                        // Without one the account is due at once, also if no read can start now.
                        started: usage.started.filter(|_| usage.reading),
                        started_day: usage.started_day.filter(|_| usage.reading),
                        ..Usage::default()
                    };
                }
            }
            turned_on
        };
        if read {
            self.read(&change.id);
        }
        Ok(self.publish())
    }

    /// Forgets an account and takes its own hook lines out. `keep_lines`: the person agreed to leave
    /// them in a settings file that cannot be read. Their events are then ignored.
    pub fn remove(&self, id: &str, keep_lines: bool) -> Result<Snapshot, String> {
        {
            let _writer = lock(&self.shared.hook_writes);
            let mut state = lock(&self.shared.state);
            if state.generation.is_none() {
                return Err(AccountError::DeviceDisconnected.code().into());
            }
            let account = state
                .store
                .get(id)
                .ok_or_else(|| AccountError::Unknown.code().to_string())?
                .clone();
            let target = self.target(&state, &account);
            let removed = hooks::remove(&target);
            if let Err(error) = &removed {
                if error.backup_elsewhere() {
                    state.reconcile_alerts(&target);
                    drop(state);
                    drop(_writer);
                    self.publish();
                    return Err(error.report());
                }
            }
            may_forget(removed, account.alerts_enabled, keep_lines)
                .map_err(|error| error.report())?;
            state.store.remove(id).map_err(|error| error.code())?;
            state.clear_account_alerts(id);
            state.usage.remove(id);
            state.heard.remove(id);
            state.trust.remove(id);
            state.trust_turn.remove(id);
        }
        Ok(self.publish())
    }

    /// Reads now, for the usage refresh button.
    pub fn refresh(&self, id: &str) -> Result<Snapshot, AccountError> {
        {
            let state = lock(&self.shared.state);
            if state.generation.is_none() {
                return Err(AccountError::DeviceDisconnected);
            }
            if state.store.get(id).is_none() {
                return Err(AccountError::Unknown);
            }
        }
        self.read(id);
        Ok(self.publish())
    }

    fn account_target(&self, state: &State, id: &str) -> Result<Target, String> {
        if state.generation.is_none() {
            return Err(AccountError::DeviceDisconnected.code().into());
        }
        let account = state
            .store
            .get(id)
            .ok_or_else(|| AccountError::Unknown.code().to_string())?;
        if self.shared.places.data.is_none() || self.shared.places.program.as_os_str().is_empty() {
            // The lines would have nothing to run, or the forwarder nowhere to look for Solmarin.
            return Err(HookError::Failed.report());
        }
        Ok(self.target(state, account))
    }

    pub fn preview_hooks(&self, id: &str) -> Result<HookPreviewDto, String> {
        let state = lock(&self.shared.state);
        let target = self.account_target(&state, id)?;
        let preview = hooks::preview(&target).map_err(|error| error.report())?;
        Ok(HookPreviewDto {
            account_id: id.to_string(),
            file: text(&preview.file),
            backup: preview.backup.as_deref().map(text),
            lines: preview.lines,
            fingerprint: preview.fingerprint,
        })
    }

    fn guarded_alerts(
        &self,
        target: Target,
        approved: hooks::Approval,
        generation: u32,
        turn: u64,
    ) -> Alerts {
        let shared = Arc::clone(&self.shared);
        let id = target.account_id.clone();
        Alerts {
            target,
            approved,
            seen: Cell::default(),
            guard: Some(TrustGuard {
                current: Box::new(move || {
                    let state = lock(&shared.state);
                    state.generation == Some(generation)
                        && state.trust_turn(&id) == turn
                        && state
                            .store
                            .get(&id)
                            .is_some_and(|account| account.alerts_enabled)
                }),
                writer: Arc::clone(&self.shared.hook_writes),
            }),
        }
    }

    /// Adds the lines the person saw and, when needed, asks the tool to trust them.
    pub fn install_hooks(
        &self,
        id: &str,
        fingerprint: &str,
        updating: bool,
    ) -> Result<Snapshot, String> {
        let to_trust = {
            let _writer = lock(&self.shared.hook_writes);
            let mut state = lock(&self.shared.state);
            let mut target = self.account_target(&state, id)?;
            if updating {
                if !state
                    .store
                    .get(id)
                    .is_some_and(|account| account.alerts_enabled)
                {
                    return Err("alertsDisabled".into());
                }
                if !hooks::supports_question_alerts(&target) {
                    return Err(HookError::SettingsChanged.report());
                }
            }
            let recording_plugin =
                target.provider == Provider::OpenCode && state.store.opencode_plugin().is_none();
            if recording_plugin {
                let preview = hooks::preview(&target).map_err(|error| error.report())?;
                if preview.fingerprint != fingerprint && !preview.lines.is_empty() {
                    return Err(HookError::SettingsChanged.report());
                }
                state
                    .store
                    .set_opencode_plugin(Some(&preview.file))
                    .map_err(|error| error.code())?;
                target.file = preview.file;
            }
            let approved = match hooks::install(&target, fingerprint) {
                Ok(approved) => approved,
                Err(error) => {
                    if recording_plugin
                        && hooks::owns_opencode_plugin(&target) == Some(false)
                        && state.store.set_opencode_plugin(None).is_err()
                    {
                        tracing::warn!("the unused OpenCode plugin path could not be cleared");
                    }
                    if error.backup_elsewhere() {
                        state.reconcile_alerts(&target);
                        drop(state);
                        drop(_writer);
                        self.publish();
                    } else if matches!(
                        error,
                        HookError::ReplacedNewer { .. } | HookError::NotRestored { .. }
                    ) {
                        state.forget_trust(id);
                        if tool(target.provider).needs_trust() {
                            state.take_trust(id, HookTrust::Needed);
                        }
                        drop(state);
                        drop(_writer);
                        self.publish();
                    }
                    return Err(error.report());
                }
            };
            state
                .store
                .set_alerts(id, true)
                .map_err(|error| error.code())?;
            state.forget_trust(id);
            self.prepare_trust(&mut state, target, approved)
        };
        if let Some((folder, alerts, generation, turn)) = to_trust {
            self.run_trust(folder.as_deref(), &alerts, generation, turn);
        }
        Ok(self.publish())
    }

    pub fn retry_hook_trust(&self, id: &str) -> Result<Snapshot, String> {
        let to_trust = {
            let mut state = lock(&self.shared.state);
            let target = self.account_target(&state, id)?;
            if !state
                .store
                .get(id)
                .is_some_and(|account| account.alerts_enabled)
            {
                return Err("alertsDisabled".into());
            }
            let approved = hooks::approval(&target);
            state.forget_trust(id);
            self.prepare_trust(&mut state, target, approved)
        };
        if let Some((folder, alerts, generation, turn)) = to_trust {
            self.run_trust(folder.as_deref(), &alerts, generation, turn);
        }
        Ok(self.publish())
    }

    fn prepare_trust(
        &self,
        state: &mut State,
        target: Target,
        approved: Option<hooks::Approval>,
    ) -> Option<(Option<PathBuf>, Alerts, u32, u64)> {
        if !tool(target.provider).needs_trust() {
            return None;
        }
        let id = &target.account_id;
        let Some(approved) = approved else {
            state.take_trust(id, HookTrust::Needed);
            return None;
        };
        let folder = state
            .store
            .get(id)
            .and_then(|account| account.folder.clone());
        let generation = state.generation?;
        let turn = state.trust_turn(id);
        let alerts = self.guarded_alerts(target, approved, generation, turn);
        Some((folder, alerts, generation, turn))
    }

    fn run_trust(&self, folder: Option<&Path>, alerts: &Alerts, generation: u32, turn: u64) {
        if !alerts.active() {
            return;
        }
        let stands = or_if_panicked(HookTrust::Needed, || {
            (self.shared.truster)(alerts.target.provider, folder, alerts)
        });
        let mut state = lock(&self.shared.state);
        let id = &alerts.target.account_id;
        if state.generation == Some(generation) && state.trust_turn(id) == turn {
            // A listing from before this result must not replace it.
            state.forget_trust(id);
            state.take_trust(id, stands);
        }
    }

    pub fn remove_hooks(&self, id: &str) -> Result<Snapshot, String> {
        {
            let _writer = lock(&self.shared.hook_writes);
            let mut state = lock(&self.shared.state);
            let target = self.account_target(&state, id)?;
            if let Err(error) = hooks::remove(&target) {
                if error.backup_elsewhere() {
                    state.reconcile_alerts(&target);
                    drop(state);
                    drop(_writer);
                    self.publish();
                }
                return Err(error.report());
            }
            state
                .store
                .set_alerts(id, false)
                .map_err(|error| error.code())?;
            state.clear_account_alerts(id);
            state.forget_trust(id);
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
    use crate::ai::store::default_folder;

    #[test]
    fn an_account_is_not_forgotten_while_its_old_settings_are_only_in_the_copy() {
        let lost = HookError::NotRestored {
            file: PathBuf::from("settings"),
            backup: PathBuf::from("copy"),
        };
        for (alerts, keep) in [(false, false), (false, true), (true, true)] {
            assert_eq!(
                may_forget(Err(lost.clone()), alerts, keep),
                Err(lost.clone())
            );
        }
        assert_eq!(may_forget(Ok(()), true, false), Ok(()));
        assert_eq!(may_forget(Err(HookError::Failed), false, false), Ok(()));
        let blocked = HookError::SharedPosition(PathBuf::from("hooks.json"));
        for alerts in [false, true] {
            assert_eq!(
                may_forget(Err(blocked.clone()), alerts, true),
                Err(blocked.clone())
            );
        }
        let unreadable = || Err(HookError::SettingsUnreadable);
        assert_eq!(may_forget(unreadable(), true, true), Ok(()));
        assert_eq!(may_forget(unreadable(), true, false), unreadable());
        assert_eq!(
            may_forget(Err(HookError::SettingsChanged), true, true),
            Err(HookError::SettingsChanged)
        );
    }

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
        /// Each time the tool was asked to trust lines: the folder, and the lines.
        trusted: Trusted,
        /// The folders whose lines the tool will not trust.
        refused: Arc<Mutex<Vec<PathBuf>>>,
        trust_gate: Arc<Mutex<()>>,
        trust_started: Arc<AtomicUsize>,
        /// What the next usage reads see of the lines they are given.
        read_sees: Arc<Mutex<Option<TrustRead>>>,
        reads: Arc<AtomicUsize>,
        /// Every snapshot the webview was told about.
        told: Arc<Mutex<Vec<Snapshot>>>,
        time: Arc<Mutex<Now>>,
        /// The installed version of every tool.
        version: Arc<Mutex<Option<Version>>>,
        /// Held, it keeps every version check from answering.
        version_gate: Arc<Mutex<()>>,
        version_asks: Arc<AtomicUsize>,
        /// Makes the next snapshot with an account of this name take this long to send, and says here
        /// when it began. A read that just ended sends a snapshot of its own at any moment.
        slow: Arc<Mutex<Slow>>,
        /// Run at each reading of the clock until it says it is done.
        on_clock: OnClock,
    }

    type OnClock = Arc<Mutex<Option<Box<dyn FnMut() -> bool + Send>>>>;
    type Trusted = Arc<Mutex<Vec<(Option<PathBuf>, Vec<(&'static str, String)>)>>>;
    type Slow = Option<(&'static str, Duration, mpsc::Sender<()>)>;
    type Answer = Result<Vec<UsageWindow>, UsageProblem>;

    fn places(root: &Path) -> Places {
        Places {
            home: root.join("home"),
            data: Some(root.join("data")),
            program: root.join("solmarin-desktop"),
            around: Around::default(),
        }
    }

    fn service(root: tempfile::TempDir) -> Setup {
        service_with(root, Around::default())
    }

    fn service_with(root: tempfile::TempDir, around: Around) -> Setup {
        let (ask, asked) = mpsc::channel::<(Option<PathBuf>, mpsc::Sender<Answer>)>();
        let ask = Mutex::new(ask);
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&reads);
        let read_sees = Arc::new(Mutex::new(None));
        let sees = Arc::clone(&read_sees);
        let trusted = Arc::new(Mutex::new(Vec::new()));
        let trusting = Arc::clone(&trusted);
        let refused = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let refusing = Arc::clone(&refused);
        let trust_gate = Arc::new(Mutex::new(()));
        let trust_held = Arc::clone(&trust_gate);
        let trust_started = Arc::new(AtomicUsize::new(0));
        let started = Arc::clone(&trust_started);
        let truster: Box<Truster> = Box::new(move |_, folder, alerts| {
            started.fetch_add(1, Ordering::SeqCst);
            let _held = lock(&trust_held);
            if !alerts.active() {
                return HookTrust::Needed;
            }
            let folder = folder.map(Path::to_path_buf);
            let no = folder.as_ref().is_some_and(|f| lock(&refusing).contains(f));
            let lines = alerts
                .approved
                .lines
                .iter()
                .map(|line| (line.event, line.command.clone()))
                .collect();
            lock(&trusting).push((folder, lines));
            if no {
                HookTrust::Needed
            } else {
                HookTrust::Trusted
            }
        });
        let reader: Box<Reader> = Box::new(move |_, folder, alerts| {
            counted.fetch_add(1, Ordering::SeqCst);
            if let Some(alerts) = alerts {
                alerts.seen.set(*lock(&sees));
            }
            let (answer, wait) = mpsc::channel();
            let _ = lock(&ask).send((folder.map(Path::to_path_buf), answer));
            wait.recv()
                .unwrap_or(Err(UsageProblem::Failed))
                .map(|windows| UsageRead {
                    windows,
                    ..UsageRead::default()
                })
        });
        let told = Arc::new(Mutex::new(Vec::new()));
        let telling = Arc::clone(&told);
        let time = Arc::new(Mutex::new(Now {
            up: 90_000,
            wall: 1_800_000_000_000,
        }));
        let telling_time = Arc::clone(&time);
        let version = Arc::new(Mutex::new(None));
        let installed = Arc::clone(&version);
        let version_gate = Arc::new(Mutex::new(()));
        let gate = Arc::clone(&version_gate);
        let version_asks = Arc::new(AtomicUsize::new(0));
        let asks = Arc::clone(&version_asks);
        let slow = Arc::new(Mutex::new(Slow::None));
        let slowed = Arc::clone(&slow);
        let on_clock = OnClock::default();
        let hooked = Arc::clone(&on_clock);
        let service = AiService::new(
            Places {
                around,
                ..places(root.path())
            },
            reader,
            Box::new(|_, _| Some(true)),
            truster,
            Box::new(move |_| {
                asks.fetch_add(1, Ordering::SeqCst);
                let _held = lock(&gate);
                *lock(&installed)
            }),
            Box::new(move |snapshot| {
                let slow = lock(&slowed)
                    .take_if(|(name, ..)| snapshot.accounts.iter().any(|a| a.name == *name));
                if let Some((_, time, begun)) = slow {
                    begun.send(()).unwrap();
                    std::thread::sleep(time);
                }
                lock(&telling).push(snapshot.clone());
            }),
            Box::new(move || {
                // Taken out while it runs: it may read the clock itself.
                let hook = lock(&hooked).take();
                if let Some(mut hook) = hook {
                    if !hook() {
                        *lock(&hooked) = Some(hook);
                    }
                }
                *lock(&telling_time)
            }),
        );
        Setup {
            root,
            service,
            asked,
            trusted,
            refused,
            trust_gate,
            trust_started,
            read_sees,
            reads,
            told,
            time,
            version,
            version_gate,
            version_asks,
            slow,
            on_clock,
        }
    }

    fn setup() -> Setup {
        let root = tempfile::tempdir().unwrap();
        for name in ["home", "work", "play"] {
            std::fs::create_dir_all(root.path().join(name)).unwrap();
        }
        service(root)
    }

    #[test]
    fn copilot_sign_in_source_follows_stored_usage_state() {
        let setup = setup();
        let id = {
            let mut state = lock(&setup.service.shared.state);
            let id = state
                .store
                .add(Provider::Copilot, "Copilot", None)
                .unwrap()
                .id;
            state.usage.insert(id.clone(), Usage::default());
            id
        };

        let apply = |result| {
            lock(&setup.service.shared.state).apply(&id, result);
        };
        let source = || setup.dto(&id).usage.copilot_sign_in;

        apply(Ok(UsageRead {
            copilot_sign_in: Some(CopilotSignIn::GhCli),
            ..UsageRead::default()
        }));
        assert_eq!(source(), Some(CopilotSignIn::GhCli));

        apply(Ok(UsageRead::default()));
        assert_eq!(source(), None);

        apply(Ok(UsageRead {
            copilot_sign_in: Some(CopilotSignIn::GhCli),
            ..UsageRead::default()
        }));
        apply(Err(UsageProblem::SignedOut));
        assert_eq!(source(), None);

        apply(Ok(UsageRead {
            copilot_sign_in: Some(CopilotSignIn::GhCli),
            ..UsageRead::default()
        }));
        apply(Err(UsageProblem::Timeout));
        assert_eq!(source(), Some(CopilotSignIn::GhCli));

        for source_from_auth in [None, Some(CopilotSignIn::GhCli)] {
            apply(Ok(UsageRead {
                copilot_sign_in: source_from_auth,
                copilot_quota_problem: Some(UsageProblem::Timeout),
                ..UsageRead::default()
            }));
            let usage = setup.dto(&id).usage;
            assert_eq!(usage.copilot_sign_in, source_from_auth);
            assert_eq!(usage.problem, Some(UsageProblem::Timeout));
        }
    }

    #[test]
    fn failed_first_install_forgets_an_empty_plugin_path() {
        let setup = setup();
        let service = &setup.service;
        let id = {
            let mut state = lock(&service.shared.state);
            state.generation = Some(1);
            state
                .store
                .add(Provider::OpenCode, "OpenCode", None)
                .unwrap()
                .id
        };
        let preview = service.preview_hooks(&id).unwrap();
        hooks::FAIL_SETTINGS_STAGE.with(|fail| fail.set(true));
        assert_eq!(
            service
                .install_hooks(&id, &preview.fingerprint, false)
                .unwrap_err(),
            "failed"
        );
        assert!(!Path::new(&preview.file).exists());
        assert_eq!(lock(&service.shared.state).store.opencode_plugin(), None);
    }

    #[cfg(windows)]
    #[test]
    fn alerts_follow_the_file_if_the_backup_must_stay_elsewhere() {
        let setup = setup();
        let service = &setup.service;
        let id = {
            let mut state = lock(&service.shared.state);
            state.generation = Some(1);
            state
                .store
                .add(Provider::Antigravity, "Antigravity", None)
                .unwrap()
                .id
        };
        let preview = service.preview_hooks(&id).unwrap();
        let file = Path::new(&preview.file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{}").unwrap();
        let preview = service.preview_hooks(&id).unwrap();
        hooks::BLOCK_BACKUP_PUBLICATION.with(|block| block.set(true));
        let error = service
            .install_hooks(&id, &preview.fingerprint, false)
            .unwrap_err();
        let backup = error
            .strip_prefix("settingsBackupElsewhere:")
            .unwrap()
            .lines()
            .next()
            .unwrap();
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "{}");
        let enabled = setup.dto(&id).alerts_enabled;

        hooks::BLOCK_BACKUP_PUBLICATION.with(|block| block.set(true));
        let error = service.remove_hooks(&id).unwrap_err();
        let backup = error
            .strip_prefix("settingsBackupElsewhere:")
            .unwrap()
            .lines()
            .next()
            .unwrap();
        assert!(std::fs::read_to_string(backup)
            .unwrap()
            .contains("\"solmarin\""));
        assert!(enabled, "the settings already contained Solmarin's hooks");
        assert!(
            !setup.dto(&id).alerts_enabled,
            "the settings no longer contain Solmarin's hooks"
        );
    }

    #[test]
    fn disabling_opencode_cleans_up_where_alerts_were_installed_before_a_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut places = places(root.path());
        let original = root.path().join("original-config");
        let replacement = root.path().join("replacement-config");
        places.around.opencode_config = Some(original.clone());
        let make = |places| {
            AiService::new(
                places,
                Box::new(|_, _, _| Err(UsageProblem::NotInstalled)),
                Box::new(|_, _| None),
                Box::new(|_, _, _| HookTrust::Needed),
                Box::new(|_| None),
                Box::new(|_| {}),
                Box::new(Now::read),
            )
        };
        let first = make(places.clone());
        let id = {
            let mut state = lock(&first.shared.state);
            state.generation = Some(1);
            state
                .store
                .add(Provider::OpenCode, "OpenCode", None)
                .unwrap()
                .id
        };
        let preview = first.preview_hooks(&id).unwrap();
        first
            .install_hooks(&id, &preview.fingerprint, false)
            .unwrap();
        let plugin = tool(Provider::OpenCode).hook_file(&original);
        assert!(plugin.is_file());
        drop(first);

        places.around.opencode_config = Some(replacement.clone());
        let other = tool(Provider::OpenCode).hook_file(&replacement);
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "// personal").unwrap();
        let second = make(places);
        lock(&second.shared.state).generation = Some(1);
        second.remove_hooks(&id).unwrap();
        assert!(!plugin.exists());
        assert_eq!(std::fs::read_to_string(other).unwrap(), "// personal");
    }

    #[test]
    fn opencode_tokens_from_a_read_that_crosses_a_date_are_hidden_and_read_again() {
        let setup = setup();
        let service = &setup.service;
        let id = {
            let mut state = lock(&service.shared.state);
            state.generation = Some(1);
            let id = state
                .store
                .add(Provider::OpenCode, "OpenCode", None)
                .unwrap()
                .id;
            assert!(matches!(
                service.reserve_read(&mut state, &id),
                Some(Reserved::Ask(..))
            ));
            id
        };
        setup.set_time(86_400_000);
        let key = (Provider::OpenCode, Provider::OpenCode.token().into());
        service.finish_read(
            &key,
            &Ok(UsageRead {
                windows: Vec::new(),
                tokens_today: Some(TokensToday {
                    total: 27,
                    cache_read: 0,
                    cache_write: 0,
                }),
                limits: LimitsStatus::Unlimited,
                ..UsageRead::default()
            }),
            None,
        );
        assert!(setup.dto(&id).usage.tokens_today.is_none());
        assert!(service.bobber_snapshot().accounts[0]
            .usage
            .tokens_today
            .is_none());
        service.tick();
        assert_eq!(setup.answer(&id, Ok(Vec::new())), None);
    }

    #[test]
    fn new_opencode_tokens_do_not_refresh_old_limits_and_disappear_after_sleep() {
        let setup = setup();
        let service = &setup.service;
        let id = {
            let mut state = lock(&service.shared.state);
            state.generation = Some(1);
            state
                .store
                .add(Provider::OpenCode, "OpenCode", None)
                .unwrap()
                .id
        };
        let key = (Provider::OpenCode, Provider::OpenCode.token().into());
        let answer = |report| {
            assert!(matches!(
                service.reserve_read(&mut lock(&service.shared.state), &id),
                Some(Reserved::Ask(..))
            ));
            service.finish_read(&key, &Ok(report), None);
        };
        answer(UsageRead {
            windows: window(25.0),
            ..UsageRead::default()
        });
        let before = setup.dto(&id).usage.read_at;
        setup.pass(STALE_AFTER + 1);
        answer(UsageRead {
            tokens_today: Some(TokensToday {
                total: 27,
                cache_read: 0,
                cache_write: 0,
            }),
            limits: LimitsStatus::Unavailable,
            ..UsageRead::default()
        });
        let usage = setup.dto(&id).usage;
        assert_eq!(usage.read_at, before);
        assert!(usage.stale && usage.limits_unavailable && !usage.unlimited);
        assert_eq!(usage.windows[0].used_percent, 25.0);
        assert_eq!(usage.tokens_today.unwrap().total, 27);
        assert!(!usage.tokens_stale);

        setup.pass(86_400_000);
        assert!(setup.dto(&id).usage.tokens_today.is_none());
        assert!(service.bobber_snapshot().accounts[0]
            .usage
            .tokens_today
            .is_none());
    }

    #[test]
    fn missing_opencode_tokens_keep_their_own_time_and_no_answers_back_off() {
        let setup = setup();
        let service = &setup.service;
        let id = {
            let mut state = lock(&service.shared.state);
            state.generation = Some(1);
            state
                .store
                .add(Provider::OpenCode, "OpenCode", None)
                .unwrap()
                .id
        };
        let key = (Provider::OpenCode, Provider::OpenCode.token().into());
        let answer = |result| {
            assert!(matches!(
                service.reserve_read(&mut lock(&service.shared.state), &id),
                Some(Reserved::Ask(..))
            ));
            service.finish_read(&key, &result, None);
        };
        answer(Ok(UsageRead {
            tokens_today: Some(TokensToday {
                total: 27,
                cache_read: 0,
                cache_write: 0,
            }),
            limits: LimitsStatus::Unlimited,
            ..UsageRead::default()
        }));
        let tokens_at = setup.dto(&id).usage.tokens_read_at;
        assert!(tokens_at.is_some());
        setup.pass(1_000);
        answer(Ok(UsageRead {
            limits: LimitsStatus::Unlimited,
            ..UsageRead::default()
        }));
        let usage = setup.dto(&id).usage;
        assert_ne!(usage.read_at, tokens_at);
        assert_eq!(usage.tokens_read_at, tokens_at);
        assert_eq!(usage.tokens_today.unwrap().total, 27);
        assert!(usage.tokens_stale);
        assert!(service.bobber_snapshot().accounts[0].usage.tokens_stale);

        for tries in [1, 2] {
            setup.pass(1_000);
            answer(Err(UsageProblem::NoAnswer));
            let state = lock(&service.shared.state);
            let usage = &state.usage[&id];
            let day = usage.started_day;
            let ready = usage.started.unwrap() + POLL_EVERY * tries;
            assert!(!usage.due(ready - 1, day));
            assert!(usage.due(ready, day));
        }
    }

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn unplugging_stops_ai_and_removes_the_address_used_by_hooks() {
        let setup = setup();
        let id = setup.account("work");
        let (_, waiting) = setup.next_ask();
        let endpoint = setup.root.path().join("data").join(ENDPOINT_FILE);
        setup.service.sync_listener(Some(0));
        assert!(endpoint.is_file());

        setup.service.set_demand(None);
        setup.service.sync_listener(None);
        assert!(!endpoint.exists());
        assert_eq!(setup.service.search(false).search.state, SearchState::Never);
        setup.service.tick();
        setup.no_ask();
        waiting.send(Ok(window(25.0))).unwrap();
        let end = Instant::now() + WAIT;
        while !lock(&setup.service.shared.state).reading.is_empty() {
            assert!(Instant::now() < end, "the old read did not return");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(setup.dto(&id).usage.windows, window(25.0));

        setup.service.set_demand(Some((1, 0)));
        setup.service.sync_listener(Some(1));
        assert!(endpoint.is_file());
        setup.service.tick();
        setup.no_ask();
        setup.service.shutdown();
        assert!(!endpoint.exists());
    }

    #[test]
    fn the_same_bobber_keeps_its_usage_and_read_schedule_across_reconnect() {
        let setup = setup();
        setup.service.set_demand(Some((1, 1)));
        let id = setup.account("work");
        setup.answer(&id, Ok(window(10.0)));
        let first_at = setup.dto(&id).usage.read_at;
        setup.hear(&id, "agent", AgentEvent::NeedsYou);

        setup.pass(POLL_EVERY);
        setup.service.tick();
        let (_, reading) = setup.next_ask();
        let second_started = setup.now().wall;
        setup.service.set_demand(None);
        assert!(setup.service.bobber_snapshot().sessions.is_empty());
        assert_eq!(setup.dto(&id).usage.read_at, first_at);
        assert_eq!(setup.dto(&id).usage.windows, window(10.0));

        setup.pass(2_000);
        reading.send(Ok(window(20.0))).unwrap();
        setup.wait_until_read(&id);
        setup.service.set_demand(Some((2, 1)));
        assert_eq!(setup.dto(&id).usage.read_at, Some(second_started));
        assert_eq!(
            setup.service.bobber_snapshot().accounts[0].usage.windows,
            window(20.0)
        );
        setup.service.tick();
        setup.no_ask();

        setup.pass(POLL_EVERY - 2_001);
        setup.service.tick();
        setup.no_ask();
        setup.pass(1);
        setup.service.tick();
        setup.answer(&id, Ok(window(30.0)));
    }

    #[test]
    fn usage_turned_off_and_on_while_the_bobber_is_identified_is_read_soon() {
        let setup = setup();
        setup.service.set_demand(Some((1, 1)));
        let id = setup.account("work");
        setup.answer(&id, Ok(window(10.0)));
        // Unplugged and plugged in again: no demand until the Bobber has said who it is.
        setup.service.set_demand(None);
        for usage_enabled in [false, true] {
            let account = setup.dto(&id);
            setup
                .service
                .update(&AccountChange {
                    id: id.clone(),
                    name: account.name,
                    usage_enabled,
                    alerts_enabled: account.alerts_enabled,
                })
                .unwrap();
        }
        setup.no_ask();
        setup.service.set_demand(Some((2, 1)));
        setup.pass(5_000);
        setup.service.tick();
        setup.answer(&id, Ok(window(20.0)));
    }

    #[test]
    fn a_different_bobber_cannot_use_the_old_device_readings_or_its_pending_answer() {
        let setup = setup();
        setup.service.set_demand(Some((1, 1)));
        let id = setup.account("work");
        setup.answer(&id, Ok(window(10.0)));
        setup.service.refresh(&id).unwrap();
        let (_, old) = setup.next_ask();

        setup.service.set_demand(None);
        setup.service.set_demand(Some((2, 2)));
        assert!(setup.dto(&id).usage.windows.is_empty());
        setup.service.tick();
        setup.no_ask();
        old.send(Ok(window(20.0))).unwrap();
        let end = Instant::now() + WAIT;
        while !lock(&setup.service.shared.state).reading.is_empty() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(setup.service.bobber_snapshot().accounts[0]
            .usage
            .windows
            .is_empty());
        setup.service.tick();
        setup.answer(&id, Ok(window(30.0)));
    }

    #[test]
    fn saved_accounts_start_one_at_a_time_at_startup_and_at_the_next_poll() {
        let setup = setup();
        let accounts: Vec<_> = {
            let mut state = lock(&setup.service.shared.state);
            Provider::ALL
                .iter()
                .map(|&provider| {
                    state
                        .store
                        .add(provider, provider.token(), None)
                        .unwrap()
                        .id
                })
                .collect()
        };
        let advance_round = |percent| {
            for (index, id) in accounts.iter().enumerate() {
                if index > 0 {
                    setup.pass(AUTO_READ_GAP - 1);
                    setup.service.tick();
                    setup.no_ask();
                    setup.pass(1);
                }
                setup.service.tick();
                setup.answer(id, Ok(window(percent)));
                assert_eq!(setup.dto(id).usage.read_at, Some(setup.now().wall));
            }
        };
        advance_round(10.0);
        setup.pass(POLL_EVERY - AUTO_READ_GAP * (accounts.len() as u64 - 1));
        advance_round(20.0);
    }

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

        fn now(&self) -> Now {
            *lock(&self.time)
        }

        /// Time goes by without the timer running, as during sleep.
        fn pass(&self, milliseconds: u64) {
            let mut time = lock(&self.time);
            time.up += milliseconds;
            time.wall += milliseconds;
        }

        /// Time goes by with the timer running.
        fn run(&self, milliseconds: u64) {
            let step = 5_000;
            for _ in 0..milliseconds / step {
                self.pass(step);
                self.service.tick();
            }
        }

        /// Someone, or a time server, sets the computer's time.
        fn set_time(&self, by: i64) {
            let mut time = lock(&self.time);
            time.wall = time.wall.checked_add_signed(by).unwrap();
        }

        fn hear(&self, account: &str, session: &str, event: AgentEvent) {
            self.hear_late(account, session, event, 0);
        }

        /// An event whose hook started `late` milliseconds ago.
        fn hear_late(&self, account: &str, session: &str, event: AgentEvent, late: u64) {
            self.service.report(&Report {
                token: String::new(),
                provider: Provider::Claude,
                account: account.to_string(),
                session: session.to_string(),
                agent: None,
                event,
                question_call: None,
                source_event: None,
                at: self.now().up - late,
                origin: None,
            });
        }

        /// The state of the only session.
        fn state(&self) -> SessionState {
            let sessions = self.service.snapshot().sessions;
            assert_eq!(sessions.len(), 1);
            sessions[0].state
        }
    }

    /// A read that was started and waits for its answer: its folder, and where the answer goes.
    type Ask = (Option<PathBuf>, mpsc::Sender<Answer>);

    impl Setup {
        fn next_ask(&self) -> Ask {
            self.asked.recv_timeout(WAIT).expect("a read")
        }

        /// Gives a read that should not start the time to show up.
        fn no_ask(&self) {
            let started = self.asked.recv_timeout(Duration::from_millis(200));
            assert!(started.is_err(), "a second read");
        }

        /// Adds a Claude account by hand and leaves its first read alone.
        fn by_hand(&self, folder: Option<&Path>) -> String {
            let added = self
                .service
                .add(&NewAccount {
                    provider: Provider::Claude,
                    name: "Mine".into(),
                    folder: folder.map(text),
                })
                .unwrap();
            added.accounts.last().unwrap().id.clone()
        }

        fn search_ends(&self) -> Snapshot {
            let started = Instant::now();
            loop {
                let snapshot = self.service.snapshot();
                if snapshot.search.state != SearchState::Running {
                    return snapshot;
                }
                assert!(started.elapsed() < WAIT, "the search did not end");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// A computer to search with the default Claude folder and these profiles, whose reads wait for
    /// their answers.
    fn gated(ids: &[&str]) -> (Setup, Vec<PathBuf>) {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let profiles: Vec<PathBuf> = ids.iter().map(|id| profile(root.path(), id)).collect();
        for folder in &profiles {
            make(&[folder]);
        }
        let around = with_apps(root.path());
        (service_with(root, around), profiles)
    }

    #[test]
    fn a_search_never_starts_the_tools_it_asks_in_the_same_moment() {
        let (setup, _) = gated(&["a", "b"]);
        setup.service.search(false);
        let asks: Vec<_> = (0..3)
            .map(|_| {
                let ask = setup.next_ask();
                (Instant::now(), ask)
            })
            .collect();
        for pair in asks.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            // A little under the gap itself, as the test may hear of a start late.
            assert!(gap >= DISCOVERY_READ_GAP * 4 / 5, "{gap:?} apart");
        }
        for (_, (_, answer)) in asks {
            answer.send(Ok(window(10.0))).unwrap();
        }
        assert_eq!(setup.search_ends().search.state, SearchState::Done);
    }

    #[test]
    fn a_search_requested_after_reconnect_waits_for_the_old_search_then_runs_once() {
        let (setup, _) = gated(&[]);
        setup.service.search(false);
        let (_, old) = setup.next_ask();
        setup.service.set_demand(None);
        setup.service.set_demand(Some((1, 0)));
        setup.service.search(false);
        setup.service.search(false);
        setup.no_ask();

        old.send(Ok(window(10.0))).unwrap();
        let (_, current) = setup.next_ask();
        current.send(Ok(window(20.0))).unwrap();
        let snapshot = setup.search_ends();
        assert_eq!(snapshot.search.state, SearchState::Done);
        assert_eq!(snapshot.accounts.len(), 1);
        assert_eq!(snapshot.accounts[0].usage.windows[0].used_percent, 20.0);
        setup.no_ask();
    }

    #[test]
    fn a_folder_added_while_the_search_asks_about_it_is_read_once() {
        let (setup, _) = gated(&[]);
        setup.service.search(false);
        let (folder, send) = setup.next_ask();
        assert_eq!(folder, None);

        let id = setup.by_hand(None);
        setup.no_ask();
        assert!(setup.dto(&id).usage.reading, "it waits for the answer");
        send.send(Err(UsageProblem::CostReported)).unwrap();

        // The search's answer is the account's first read, and a possible charge pauses it.
        assert_eq!(names(&setup.search_ends()), ["Mine"]);
        let usage = setup.dto(&id).usage;
        assert!(!usage.reading);
        assert_eq!(usage.problem, Some(UsageProblem::CostReported));
        setup.pass(POLL_EVERY * 3);
        setup.service.tick();
        setup.no_ask();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn no_answer_comes_between_saving_a_folder_added_by_hand_and_reserving_it() {
        let (setup, _) = gated(&[]);
        setup.service.search(false);
        let (_, send) = setup.next_ask();
        // The search's answer arrives as soon as adding by hand has saved the account.
        let shared = Arc::clone(&setup.service.shared);
        let service = setup.service.clone();
        let mut send = Some(send);
        *lock(&setup.on_clock) = Some(Box::new(move || {
            // Locked, the answer has to wait. Free, it gets in at once.
            let free = shared.state.try_lock().ok();
            if free
                .as_ref()
                .is_some_and(|state| state.store.accounts().is_empty())
            {
                return false;
            }
            let gets_in = free.is_some();
            drop(free);
            let answer = Err(UsageProblem::CostReported);
            send.take().unwrap().send(answer).unwrap();
            let end = Instant::now() + WAIT;
            while gets_in && service.snapshot().search.state == SearchState::Running {
                assert!(Instant::now() < end, "the search did not end");
                std::thread::sleep(Duration::from_millis(5));
            }
            true
        }));

        let id = setup.by_hand(None);
        assert_eq!(names(&setup.search_ends()), ["Mine"]);
        setup.no_ask();
        let usage = setup.dto(&id).usage;
        assert!(!usage.reading);
        assert_eq!(usage.problem, Some(UsageProblem::CostReported));
        setup.pass(POLL_EVERY * 3);
        setup.service.tick();
        setup.no_ask();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_folder_removed_while_the_search_asks_about_it_stays_removed() {
        let (setup, _) = gated(&[]);
        setup.service.search(false);
        let (_, send) = setup.next_ask();
        let id = setup.by_hand(None);
        setup.service.remove(&id, false).unwrap();
        setup.no_ask();
        send.send(Ok(window(10.0))).unwrap();
        assert!(setup.search_ends().accounts.is_empty());
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_folder_added_or_removed_before_its_turn_is_not_asked_about_by_the_search() {
        for remove in [false, true] {
            // One more folder than is asked about at once: the last one waits its turn.
            let (setup, profiles) = gated(&["a", "b", "c", "d"]);
            let waiting = &profiles[3];
            setup.service.search(false);
            let first: Vec<Ask> = (0..ASKED_AT_ONCE).map(|_| setup.next_ask()).collect();
            assert!(first.iter().all(|(f, _)| f.as_ref() != Some(waiting)));

            let id = setup.by_hand(Some(waiting));
            let (folder, by_hand) = setup.next_ask();
            assert_eq!(folder.as_ref(), Some(waiting));
            if remove {
                setup.service.remove(&id, false).unwrap();
            }
            for (_, send) in first {
                send.send(Err(UsageProblem::SignedOut)).unwrap();
            }
            setup.search_ends();
            setup.no_ask();
            assert_eq!(setup.reads.load(Ordering::SeqCst), ASKED_AT_ONCE + 1);
            by_hand.send(Ok(window(1.0))).unwrap();
        }
    }

    #[test]
    fn the_alerts_question_waits_until_the_whole_search_is_done() {
        // Four Claude folders fill the first round, so Codex is asked after them.
        let (setup, _) = gated(&["a", "b", "c"]);
        make(&[&setup.root.path().join("home/.codex")]);
        setup.service.search(false);
        for _ in 0..ASKED_AT_ONCE {
            setup.next_ask().1.send(Ok(window(10.0))).unwrap();
        }
        let (_, slow) = setup.next_ask();
        let during = setup.service.snapshot();
        assert_eq!(during.search.state, SearchState::Running);
        assert_eq!(during.accounts.len(), ASKED_AT_ONCE);
        assert!(during.accounts.iter().all(|a| !a.asks_alerts));

        slow.send(Ok(window(10.0))).unwrap();
        let after = setup.search_ends();
        assert_eq!(after.accounts.len(), ASKED_AT_ONCE + 1);
        assert!(after.accounts.iter().all(|a| a.asks_alerts));
    }

    #[test]
    fn a_folder_added_again_while_its_old_account_is_read_takes_that_answer() {
        let setup = setup();
        let old = setup.account("work");
        let (_, send) = setup.next_ask();
        setup.service.remove(&old, false).unwrap();

        let new = setup.account("work");
        setup.no_ask();
        send.send(Err(UsageProblem::CostReported)).unwrap();
        setup.wait_until_read(&new);
        assert_eq!(
            setup.dto(&new).usage.problem,
            Some(UsageProblem::CostReported)
        );
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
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

        setup.hear(&work, "s", AgentEvent::NeedsYou);
        setup.hear(&play, "s", AgentEvent::Started);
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
        setup.hear("0000000000000000", "s", AgentEvent::Started);
        setup.service.report(&Report {
            token: String::new(),
            provider: Provider::Codex,
            account: work.clone(),
            session: "s".into(),
            agent: None,
            event: AgentEvent::Started,
            question_call: None,
            source_event: None,
            at: setup.now().up,
            origin: None,
        });
        setup.hear(&work, "s", AgentEvent::Started);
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
        setup.hear(&work, "s", AgentEvent::Started);
        assert!(setup.service.snapshot().sessions.is_empty());
    }

    #[test]
    fn reads_on_time_after_a_finish_and_never_two_at_once() {
        let setup = setup();
        let work = setup.account("work");
        // The first read, started by adding, is still running.
        let (_, first) = setup.asked.recv_timeout(WAIT).expect("a read");
        setup.pass(POLL_EVERY * 2);
        setup.service.tick();
        setup.service.refresh(&work).unwrap();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);
        first.send(Ok(window(1.0))).unwrap();
        setup.wait_until_read(&work);

        setup.service.tick();
        setup.answer(&work, Ok(window(2.0)));
        assert_eq!(setup.reads.load(Ordering::SeqCst), 2, "long due");

        setup.pass(POLL_EVERY - 1);
        setup.service.tick();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 2, "not due yet");
        setup.pass(1);
        setup.service.tick();
        setup.answer(&work, Ok(window(2.0)));
        assert_eq!(setup.reads.load(Ordering::SeqCst), 3);

        // A finish brings the next one forward, but not to within the gap.
        setup.hear(&work, "s", AgentEvent::Started);
        setup.hear(&work, "s", AgentEvent::Finished);
        setup.pass(AFTER_FINISH_GAP - 1);
        setup.service.tick();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 3);
        setup.pass(1);
        setup.service.tick();
        setup.answer(&work, Ok(window(3.0)));
        assert_eq!(setup.reads.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn a_read_that_printed_nothing_is_tried_again_with_growing_gaps() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Err(UsageProblem::NoAnswer));
        let gaps = [1, 2, 4, 8].map(|times| times * POLL_EVERY);
        for gap in gaps.into_iter().chain([LONGEST_GAP, LONGEST_GAP]) {
            // A finished agent does not bring it forward.
            setup.hear(&work, "s", AgentEvent::Started);
            setup.hear(&work, "s", AgentEvent::Finished);
            setup.pass(gap - 1);
            setup.service.tick();
            assert!(!setup.dto(&work).usage.reading, "{gap}: too soon");
            setup.pass(1);
            setup.service.tick();
            setup.answer(&work, Err(UsageProblem::NoAnswer));
        }
        // Any answer goes back to the usual pace.
        for answer in [Err(UsageProblem::Timeout), Ok(window(1.0))] {
            setup.service.refresh(&work).unwrap();
            setup.answer(&work, answer);
            setup.pass(POLL_EVERY);
            setup.service.tick();
            setup.answer(&work, Err(UsageProblem::NoAnswer));
        }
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
        setup.hear(&work, "s", AgentEvent::Started);
        for _ in 0..30 {
            setup.pass(10_000);
            setup.hear(&work, "s", AgentEvent::Resumed);
        }
        let last = setup.now().wall;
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
        let read_at = setup.dto(&work).usage.read_at;
        for problem in [
            UsageProblem::Timeout,
            UsageProblem::BadFormat,
            UsageProblem::NotInstalled,
            UsageProblem::Failed,
        ] {
            setup.pass(1_000);
            setup.service.refresh(&work).unwrap();
            setup.answer(&work, Err(problem));
            let usage = setup.dto(&work).usage;
            assert_eq!(usage.problem, Some(problem));
            assert_eq!(usage.windows, window(25.0));
            assert_eq!(usage.read_at, read_at, "with its own time");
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
        setup.pass(POLL_EVERY * 3);
        setup.service.tick();
        setup.service.refresh(&work).unwrap();
        assert_eq!(setup.reads.load(Ordering::SeqCst), 1);

        let setup = service(setup.root);
        setup.pass(POLL_EVERY * 9);
        setup.service.tick();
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
            .install_hooks(&work, &preview.fingerprint, false)
            .unwrap();
        assert_eq!(added.accounts[0].hooks, HookState::Installed);
        assert!(added.accounts[0].alerts_enabled);

        let off = setup.service.remove_hooks(&work).unwrap();
        assert_eq!(off.accounts[0].hooks, HookState::NotInstalled);
        assert!(!off.accounts[0].alerts_enabled);

        let preview = setup.service.preview_hooks(&work).unwrap();
        setup
            .service
            .install_hooks(&work, &preview.fingerprint, false)
            .unwrap();
        assert!(setup
            .service
            .remove(&work, false)
            .unwrap()
            .accounts
            .is_empty());
        assert!(!std::fs::read_to_string(&file)
            .unwrap()
            .contains(hooks::SUBCOMMAND));
    }

    #[test]
    fn looking_for_a_new_codex_version_offers_questions_without_touching_old_lines() {
        let setup = setup();
        let id = setup.codex("work", false);
        let target = setup.legacy_codex_hooks(&id);
        let old = std::fs::read(&target.file).unwrap();
        let state = &setup.service.shared.state;
        assert_eq!(setup.dto(&id).hooks, HookState::Installed);
        assert!(setup.dto(&id).question_version_unknown);
        assert!(!setup.dto(&id).question_update);
        wait_for(|| lock(state).versions_checking.is_empty());
        *lock(&setup.version) = Some((0, 179, 0));
        setup.service.check_versions();
        wait_for(|| lock(state).versions.get(&Provider::Codex) == Some(&(0, 179, 0)));
        assert!(!setup.dto(&id).question_version_unknown);
        assert!(!setup.dto(&id).question_update);

        *lock(&setup.version) = Some((0, 180, 0));
        setup.service.check_versions();
        wait_for(|| setup.dto(&id).question_update);
        let preview = setup.service.preview_hooks(&id).unwrap();
        assert!(preview.lines.contains("request_user_input"));
        let backup = PathBuf::from(preview.backup.unwrap());
        assert_eq!(std::fs::read(&target.file).unwrap(), old);
        assert!(!backup.exists());
        assert!(lock(&setup.trusted).is_empty());

        setup
            .service
            .install_hooks(&id, &preview.fingerprint, true)
            .unwrap();
        assert!(!setup.dto(&id).question_update);
        assert_eq!(setup.dto(&id).hooks, HookState::Installed);
        assert_eq!(std::fs::read(backup).unwrap(), old);
        assert_eq!(setup.trust_of(&id), Some(HookTrust::Trusted));
    }

    #[test]
    fn update_alerts_reviews_an_installed_sync_only_codex_matcher() {
        let setup = setup();
        let id = setup.codex("work", false);
        let target = setup.legacy_codex_hooks(&id);
        let preview = hooks::preview(&target).unwrap();
        hooks::install(&target, &preview.fingerprint).unwrap();
        let mut old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&target.file).unwrap()).unwrap();
        old["hooks"]["PreToolUse"][0]["matcher"] = "^request_user_input$".into();
        let old = serde_json::to_vec(&old).unwrap();
        std::fs::write(&target.file, &old).unwrap();
        lock(&setup.service.shared.state)
            .versions
            .insert(Provider::Codex, (0, 180, 0));

        assert!(setup.dto(&id).question_update);
        let preview = setup.service.preview_hooks(&id).unwrap();
        assert!(preview.lines.contains("request_user_input_async"));
        assert_eq!(std::fs::read(&target.file).unwrap(), old);
        let backup = PathBuf::from(preview.backup.unwrap());
        assert!(!backup.exists());
        assert!(lock(&setup.trusted).is_empty());

        setup
            .service
            .install_hooks(&id, &preview.fingerprint, true)
            .unwrap();
        assert!(!setup.dto(&id).question_update);
        assert_eq!(setup.dto(&id).hooks, HookState::Installed);
        assert_eq!(std::fs::read(backup).unwrap(), old);
        assert_eq!(setup.trust_of(&id), Some(HookTrust::Trusted));
    }

    #[test]
    fn both_codex_question_tools_use_the_normal_bobber_alert_once() {
        use solmarin_protocol::{bobber::AlertKind, Message};

        for (question, clear) in [
            (AgentEvent::QuestionShown, AgentEvent::QuestionAnswered),
            (AgentEvent::AsyncQuestionShown, AgentEvent::Started),
        ] {
            let setup = setup();
            let id = setup.codex("work", false);
            setup.turn_on(&id);
            let mut host = super::super::bobber::Host::default();
            let mut send = |event| {
                setup.pass(1_000);
                setup.service.report(&Report {
                    token: String::new(),
                    provider: Provider::Codex,
                    account: id.clone(),
                    session: "s".into(),
                    agent: None,
                    event,
                    question_call: super::super::wire::QuestionCall::new("call".into()),
                    source_event: None,
                    at: setup.now().up,
                    origin: None,
                });
                host.refresh(1, &setup.service.bobber_snapshot(), setup.now(), None)
                    .into_iter()
                    .find_map(|message| match message {
                        Message::BobberAlert(alert) => Some(alert),
                        _ => None,
                    })
            };

            assert!(send(AgentEvent::Started).is_none());
            let alert = send(question).unwrap();
            assert_eq!(alert.kind, AlertKind::NeedsYou);
            assert_eq!(send(question), Some(alert));
            if question == AgentEvent::AsyncQuestionShown {
                assert_eq!(send(AgentEvent::Finished), Some(alert));
            }
            let cleared = send(clear).unwrap();
            assert_eq!(cleared.kind, AlertKind::Cleared);
            assert_eq!(cleared.id, alert.id);
        }
    }

    #[test]
    fn an_acknowledged_test_alert_expires_without_creating_agent_work() {
        use solmarin_protocol::bobber::{Action, ActionKind, AlertKind};
        use solmarin_protocol::Message;

        let setup = setup();
        let id = setup.account("work");
        setup.answer(&id, Ok(window(10.0)));
        let other = setup.account("play");
        setup.answer(&other, Ok(window(10.0)));
        let initial = setup.dto(&id);
        let mut host = super::super::bobber::Host::default();
        let refresh = |host: &mut super::super::bobber::Host| {
            let messages = host.refresh(1, &setup.service.bobber_snapshot(), setup.now(), None);
            assert!(messages.iter().any(|message| {
                matches!(message, Message::BobberAgents(agents) if agents.total == 0)
            }));
            messages.into_iter().find_map(|message| match message {
                Message::BobberAlert(alert) => Some(alert),
                _ => None,
            })
        };
        let (test, receipt) = setup.service.begin_test_alert(&id).unwrap();
        assert_eq!(
            setup.service.begin_test_alert(&id).unwrap_err(),
            TestAlertResult::AlreadyRunning
        );
        let alert = refresh(&mut host).unwrap();
        assert_eq!(alert.kind, AlertKind::NeedsYou);
        assert_eq!(alert.name.text(), "Claude work");
        assert!(receipt.try_recv().is_err());
        let mut action = Action {
            session: 2,
            id: 0,
            kind: ActionKind::Seen(alert.id),
        };
        assert_eq!(host.test_receipt(action), None);
        action.session = 1;
        assert_eq!(host.test_receipt(action), Some(test));
        setup.service.finish_test_alert(test, true);
        host.action(action, setup.now().up, || None);
        assert_eq!(receipt.try_recv().unwrap(), TestAlertResult::Received);
        setup.service.cancel_unconfirmed_test_alert(test);
        setup.pass(TEST_ALERT_MS - 1);
        assert_eq!(refresh(&mut host), Some(alert));
        setup.pass(1);
        let cleared = refresh(&mut host).unwrap();
        assert_eq!((cleared.kind, cleared.id), (AlertKind::Cleared, alert.id));
        assert!(refresh(&mut host).is_none());
        assert!(setup.service.snapshot().sessions.is_empty());
        assert_eq!(setup.dto(&id).last_event_at, initial.last_event_at);
        assert_eq!(setup.dto(&id).usage.read_at, initial.usage.read_at);
    }

    #[test]
    fn disabling_alerts_or_disconnect_cancels_the_test_and_its_receipt() {
        let setup = setup();
        let id = setup.account("work");
        setup.answer(&id, Ok(window(10.0)));
        let (first, receipt) = setup.service.begin_test_alert(&id).unwrap();
        setup.service.remove_hooks(&id).unwrap();
        assert_eq!(receipt.try_recv().unwrap(), TestAlertResult::AlertsOff);
        assert_eq!(setup.service.test_alert(&id), TestAlertResult::AlertsOff);
        assert!(setup.service.bobber_snapshot().test.is_none());
        setup
            .service
            .update(&AccountChange {
                id: id.clone(),
                name: "work".into(),
                usage_enabled: true,
                alerts_enabled: true,
            })
            .unwrap();
        let (second, receipt) = setup.service.begin_test_alert(&id).unwrap();
        setup.service.finish_test_alert(first, true);
        assert!(receipt.try_recv().is_err());
        setup.service.finish_test_alert(second, false);
        assert_eq!(receipt.try_recv().unwrap(), TestAlertResult::NotReceived);
        assert!(setup.service.bobber_snapshot().test.is_none());
        let (_, receipt) = setup.service.begin_test_alert(&id).unwrap();
        setup.service.finish_test_alert(second, true);
        assert!(receipt.try_recv().is_err());
        setup.service.set_demand(None);
        assert_eq!(receipt.try_recv().unwrap(), TestAlertResult::Disconnected);
        assert_eq!(setup.service.test_alert(&id), TestAlertResult::Disconnected);
        assert!(setup.service.bobber_snapshot().test.is_none());
    }

    #[test]
    fn an_update_reviewed_before_alerts_were_disabled_cannot_turn_them_back_on() {
        let setup = setup();
        let id = setup.codex("work", false);
        let target = setup.legacy_codex_hooks(&id);
        lock(&setup.service.shared.state)
            .versions
            .insert(Provider::Codex, (0, 180, 0));
        let shown = setup.service.preview_hooks(&id).unwrap();
        setup.service.remove_hooks(&id).unwrap();
        assert_eq!(
            setup
                .service
                .install_hooks(&id, &shown.fingerprint, true)
                .unwrap_err(),
            "alertsDisabled"
        );
        assert!(!setup.dto(&id).alerts_enabled);
        assert!(!std::fs::read_to_string(target.file)
            .unwrap()
            .contains(hooks::SUBCOMMAND));
        assert!(lock(&setup.trusted).is_empty());
    }

    #[test]
    fn an_unconfirmed_codex_check_can_retry_with_usage_off_and_never_holds_the_hook_writer() {
        let setup = setup();
        std::fs::create_dir(setup.root.path().join("other")).unwrap();
        let (work, play, other) = (
            setup.codex("work", false),
            setup.codex("play", false),
            setup.codex("other", false),
        );
        setup.turn_on(&play);
        setup.turn_on(&other);
        lock(&setup.refused).push(setup.root.path().join("work"));
        setup.turn_on(&work);
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Needed));
        assert!(!setup.dto(&work).usage_enabled);
        lock(&setup.refused).clear();

        let blocked = lock(&setup.trust_gate);
        let start = setup.trust_started.load(Ordering::SeqCst);
        let service = setup.service.clone();
        let id = work.clone();
        let retry = std::thread::spawn(move || service.retry_hook_trust(&id).unwrap());
        wait_for(|| setup.trust_started.load(Ordering::SeqCst) > start);
        let service = setup.service.clone();
        let (finished, done) = mpsc::channel();
        let removal = std::thread::spawn(move || {
            service.remove_hooks(&play).unwrap();
            service.remove(&other, false).unwrap();
            finished.send(()).unwrap();
        });
        let removed_while_waiting = done.recv_timeout(WAIT);
        drop(blocked);
        removal.join().unwrap();
        retry.join().unwrap();
        removed_while_waiting.unwrap();
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Trusted));

        let blocked = lock(&setup.trust_gate);
        let start = setup.trust_started.load(Ordering::SeqCst);
        let service = setup.service.clone();
        let id = work.clone();
        let retry = std::thread::spawn(move || service.retry_hook_trust(&id).unwrap());
        wait_for(|| setup.trust_started.load(Ordering::SeqCst) > start);
        assert!(setup.service.shared.hook_writes.try_lock().is_ok());
        setup.service.remove_hooks(&work).unwrap();
        let trusted_before = lock(&setup.trusted).len();
        drop(blocked);
        retry.join().unwrap();
        assert_eq!(lock(&setup.trusted).len(), trusted_before);
        assert_eq!(setup.trust_of(&work), None);
        assert_eq!(
            setup.service.retry_hook_trust(&work).unwrap_err(),
            "alertsDisabled"
        );
    }

    fn wait_for(condition: impl Fn() -> bool) {
        let deadline = Instant::now() + WAIT;
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "fixture did not reach the expected state"
            );
            std::thread::yield_now();
        }
    }

    impl Setup {
        fn legacy_codex_hooks(&self, id: &str) -> Target {
            let mut state = lock(&self.service.shared.state);
            let account = state.store.get(id).unwrap();
            let mut target = self.service.target(&state, account);
            target.version = Some((0, 179, 0));
            let preview = hooks::preview(&target).unwrap();
            hooks::install(&target, &preview.fingerprint).unwrap();
            state.store.set_alerts(id, true).unwrap();
            target.version = Some((0, 180, 0));
            target
        }

        /// Adds a Codex account with its own folder, with alerts off.
        fn codex(&self, name: &str, usage: bool) -> String {
            let added = self
                .service
                .add(&NewAccount {
                    provider: Provider::Codex,
                    name: name.to_string(),
                    folder: Some(text(&self.root.path().join(name))),
                })
                .unwrap();
            let id = added.accounts.last().unwrap().id.clone();
            self.service
                .update(&AccountChange {
                    id: id.clone(),
                    name: name.to_string(),
                    usage_enabled: usage,
                    alerts_enabled: false,
                })
                .unwrap();
            id
        }

        fn turn_on(&self, id: &str) -> Snapshot {
            let preview = self.service.preview_hooks(id).unwrap();
            self.service
                .install_hooks(id, &preview.fingerprint, false)
                .unwrap()
        }

        fn trust_of(&self, id: &str) -> Option<HookTrust> {
            let snapshot = self.service.snapshot();
            let account = snapshot.accounts.iter().find(|a| a.id == id).unwrap();
            account.hook_trust
        }
    }

    #[test]
    fn the_same_bobber_keeps_what_codex_trusts_and_another_does_not() {
        let setup = setup();
        setup.service.set_demand(Some((1, 1)));
        let id = setup.codex("work", false);
        setup.turn_on(&id);
        assert_eq!(setup.trust_of(&id), Some(HookTrust::Trusted));

        setup.service.set_demand(None);
        setup.service.set_demand(Some((2, 1)));
        assert_eq!(setup.trust_of(&id), Some(HookTrust::Trusted));
        assert_eq!(lock(&setup.trusted).len(), 1, "no tool is asked again");

        setup.service.set_demand(None);
        setup.service.set_demand(Some((3, 2)));
        assert_eq!(setup.trust_of(&id), None);
    }

    #[test]
    fn codex_keeps_alerts_and_the_account_when_removal_would_move_another_hook() {
        let setup = setup();
        let id = setup.codex("work", false);
        setup.turn_on(&id);
        let file = setup.root.path().join("work").join("hooks.json");
        let mut document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        document["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"type": "command", "command": "echo theirs"}));
        let before = document.to_string();
        std::fs::write(&file, &before).unwrap();
        let refused = setup.service.remove_hooks(&id).unwrap_err();
        assert!(refused.starts_with("settingsSharedPosition:"));
        for keep_lines in [false, true] {
            assert_eq!(setup.service.remove(&id, keep_lines).unwrap_err(), refused);
        }
        assert!(setup.dto(&id).alerts_enabled);
        assert_eq!(setup.trust_of(&id), Some(HookTrust::Trusted));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn turning_codex_alerts_on_trusts_the_lines_and_says_how_each_account_stands() {
        let setup = setup();
        let claude = setup.account("home");
        let (work, play) = (setup.codex("work", false), setup.codex("play", false));
        lock(&setup.refused).push(setup.root.path().join("play"));
        setup.turn_on(&claude);
        assert!(lock(&setup.trusted).is_empty());
        setup.turn_on(&work);
        let after = setup.turn_on(&play);

        let of = |id: &str| {
            let account = after.accounts.iter().find(|a| a.id == id).unwrap();
            (account.hooks, account.alerts_enabled, account.hook_trust)
        };
        let installed = |trust| (HookState::Installed, true, trust);
        assert_eq!(of(&claude), installed(None));
        assert_eq!(of(&work), installed(Some(HookTrust::Trusted)));
        assert_eq!(of(&play), installed(Some(HookTrust::Needed)));

        // It was given each account's own folder and the very lines in its file.
        let asked = lock(&setup.trusted).clone();
        assert_eq!(asked.len(), 2);
        for ((folder, lines), name) in asked.iter().zip(["work", "play"]) {
            let folder = folder.clone().unwrap();
            assert_eq!(folder, setup.root.path().join(name));
            let file: serde_json::Value =
                serde_json::from_slice(&std::fs::read(folder.join("hooks.json")).unwrap()).unwrap();
            assert_eq!(lines.len(), 7);
            for (event, command) in lines {
                assert_eq!(file["hooks"][*event][0]["hooks"][0]["command"], **command);
            }
        }

        setup.service.remove_hooks(&work).unwrap();
        assert_eq!(setup.trust_of(&work), None);
    }

    #[test]
    fn a_codex_usage_read_keeps_the_alerts_answer_current() {
        let setup = setup();
        let work = setup.codex("work", true);
        setup.answer(&work, Ok(window(1.0)));
        lock(&setup.refused).push(setup.root.path().join("work"));
        setup.turn_on(&work);
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Needed));
        // Trusted in Codex since, and the next read sees it.
        *lock(&setup.read_sees) = Some(TrustRead::Known(HookTrust::Trusted));
        setup.service.refresh(&work).unwrap();
        setup.answer(&work, Ok(window(2.0)));
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Trusted));
        // A read that could not tell leaves it.
        *lock(&setup.read_sees) = None;
        setup.service.refresh(&work).unwrap();
        setup.answer(&work, Ok(window(3.0)));
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Trusted));
        *lock(&setup.read_sees) = Some(TrustRead::TimedOut);
        setup.service.refresh(&work).unwrap();
        setup.answer(&work, Ok(window(4.0)));
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Needed));
    }

    #[test]
    fn a_read_from_before_the_lines_were_trusted_again_changes_nothing() {
        let setup = setup();
        let work = setup.codex("work", true);
        setup.answer(&work, Ok(window(1.0)));
        setup.turn_on(&work);
        *lock(&setup.read_sees) = Some(TrustRead::Known(HookTrust::Needed));
        setup.service.refresh(&work).unwrap();
        let (_, send) = setup.asked.recv_timeout(WAIT).expect("a read");
        setup.turn_on(&work);
        send.send(Ok(window(2.0))).unwrap();
        setup.wait_until_read(&work);
        assert_eq!(setup.trust_of(&work), Some(HookTrust::Trusted));
    }

    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    /// The computer's time is put back, or forward, by this much.
    const STEPS: [i64; 2] = [-8 * 3_600_000, 8 * 3_600_000];

    #[test]
    fn reads_go_on_when_the_time_is_set() {
        for step in STEPS {
            let setup = setup();
            let work = setup.account("work");
            setup.answer(&work, Ok(window(1.0)));

            setup.set_time(step);
            setup.pass(POLL_EVERY - 1);
            setup.service.tick();
            assert!(!setup.dto(&work).usage.reading, "{step}: too soon");
            setup.pass(1);
            setup.service.tick();
            assert!(setup.dto(&work).usage.reading, "{step}: on the timer");
            setup.answer(&work, Ok(window(2.0)));

            setup.set_time(step);
            setup.hear(&work, "s", AgentEvent::Finished);
            setup.pass(AFTER_FINISH_GAP);
            setup.service.tick();
            assert!(setup.dto(&work).usage.reading, "{step}: after a finish");
            setup.answer(&work, Ok(window(3.0)));
        }
    }

    #[test]
    fn numbers_grow_old_when_the_time_is_set_and_not_because_of_it() {
        for step in STEPS {
            let setup = setup();
            let work = setup.account("work");
            setup.answer(&work, Ok(window(1.0)));
            setup.set_time(step);
            setup.service.tick();
            assert!(!setup.dto(&work).usage.stale, "{step}: just read");
            setup.pass(STALE_AFTER + 1);
            let usage = setup.dto(&work).usage;
            assert!(usage.stale, "{step}: past the limit");
            assert_eq!(usage.read_at, Some(setup.now().wall - STALE_AFTER - 1));
        }
    }

    #[test]
    fn an_open_session_still_hears_new_events_when_the_time_is_set() {
        for step in STEPS {
            for (event, state) in [
                (AgentEvent::NeedsYou, SessionState::NeedsYou),
                (AgentEvent::Finished, SessionState::Finished),
                (AgentEvent::Failed, SessionState::Failed),
            ] {
                let setup = setup();
                let work = setup.account("work");
                setup.hear(&work, "s", AgentEvent::Started);
                setup.set_time(step);
                setup.pass(1_000);
                setup.hear(&work, "s", event);
                assert_eq!(setup.state(), state, "{step}");
            }
        }
    }

    #[test]
    fn late_events_never_undo_newer_ones_when_the_time_is_set() {
        for step in STEPS {
            let setup = setup();
            let work = setup.account("work");
            setup.hear(&work, "s", AgentEvent::Finished);
            setup.set_time(step);
            setup.pass(100);
            setup.hear_late(&work, "s", AgentEvent::Started, 150);
            assert_eq!(setup.state(), SessionState::Finished, "{step}");

            // Nor does one of a session that has closed, until it is forgotten.
            setup.hear(&work, "s", AgentEvent::Ended);
            setup.set_time(step);
            setup.pass(1_000);
            setup.hear_late(&work, "s", AgentEvent::Resumed, 1_100);
            assert!(setup.service.snapshot().sessions.is_empty(), "{step}");
            setup.pass(MINUTE);
            setup.hear(&work, "s", AgentEvent::Started);
            assert_eq!(setup.state(), SessionState::Working, "{step}");
        }
    }

    #[test]
    fn sessions_expire_on_time_when_the_time_is_set() {
        for step in STEPS {
            let setup = setup();
            let work = setup.account("work");
            setup.hear(&work, "waiting", AgentEvent::NeedsYou);
            setup.hear(&work, "done", AgentEvent::Finished);
            setup.set_time(step);
            setup.run(4 * MINUTE);
            assert_eq!(setup.service.snapshot().sessions.len(), 2, "{step}");
            setup.run(2 * MINUTE);
            assert_eq!(setup.state(), SessionState::NeedsYou, "{step}");
        }
    }

    #[test]
    fn shown_times_follow_the_computers_time() {
        for step in STEPS {
            let setup = setup();
            let work = setup.account("work");
            setup.answer(&work, Ok(window(1.0)));
            setup.hear(&work, "s", AgentEvent::Started);
            setup.run(MINUTE);
            let told = lock(&setup.told).len();
            setup.set_time(step);
            setup.service.tick();
            setup.service.tick();
            assert_eq!(lock(&setup.told).len(), told + 1, "{step}: told once");

            let snapshot = lock(&setup.told).last().unwrap().clone();
            let ago = Some(setup.now().wall - MINUTE);
            assert_eq!(snapshot.accounts[0].usage.read_at, ago, "{step}");
            assert_eq!(snapshot.accounts[0].last_event_at, ago, "{step}");
            assert_eq!(Some(snapshot.sessions[0].since), ago, "{step}");
            assert_eq!(snapshot.sessions[0].started_at, ago, "{step}");
        }
    }

    #[test]
    fn a_long_sleep_keeps_alerts_and_shows_no_old_number_as_current() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Ok(window(1.0)));
        setup.hear(&work, "waiting", AgentEvent::NeedsYou);
        setup.hear(&work, "done", AgentEvent::Failed);
        setup.run(MINUTE);

        setup.pass(60 * HOUR);
        assert!(setup.dto(&work).usage.stale, "before the timer runs again");
        setup.service.tick();
        let awake = lock(&setup.told).last().unwrap().clone();
        assert!(awake.accounts[0].usage.stale && awake.accounts[0].usage.reading);
        assert_eq!(awake.sessions.len(), 2, "both alerts are still there");
        // The waiting time does count the sleep.
        let since = setup.now().wall - 60 * HOUR - MINUTE;
        assert_eq!(awake.sessions[0].since, since);
        setup.answer(&work, Ok(window(2.0)));
        assert!(!setup.dto(&work).usage.stale);

        // What was left of each limit before the sleep still applies after it.
        setup.run(5 * MINUTE);
        assert_eq!(setup.state(), SessionState::NeedsYou);
        setup.run(12 * HOUR);
        assert!(setup.service.snapshot().sessions.is_empty());
    }

    #[test]
    fn an_event_that_arrives_before_the_timer_after_a_sleep_does_not_stretch_a_limit() {
        let setup = setup();
        let work = setup.account("work");
        setup.hear(&work, "s", AgentEvent::Started);
        setup.pass(8 * HOUR);
        setup.hear(&work, "s", AgentEvent::Finished);
        assert_eq!(setup.state(), SessionState::Finished);
        setup.run(5 * MINUTE);
        assert!(setup.service.snapshot().sessions.is_empty());
    }

    #[test]
    fn a_read_that_spans_a_sleep_gives_old_numbers_and_is_done_again() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Ok(window(1.0)));
        setup.run(POLL_EVERY);
        let (_, spanning) = setup.asked.recv_timeout(WAIT).expect("a read");
        setup.pass(8 * HOUR);
        setup.service.tick();
        let awake = lock(&setup.told).last().unwrap().clone();
        assert!(awake.accounts[0].usage.stale, "told at once");
        spanning.send(Ok(window(1.0))).unwrap();
        setup.wait_until_read(&work);
        assert!(setup.dto(&work).usage.stale);
        setup.service.tick();
        setup.answer(&work, Ok(window(2.0)));
        assert!(!setup.dto(&work).usage.stale);
    }

    /// Prevent the final rename without depending on the staging file's name.
    fn block_account_saves(root: &Path) -> impl FnOnce() {
        let live = root.join("data/ai-accounts.json");
        let held = live.with_extension("held.json");
        let existed = live.is_file();
        if existed {
            std::fs::rename(&live, &held).unwrap();
        }
        std::fs::create_dir_all(&live).unwrap();
        move || {
            std::fs::remove_dir(&live).unwrap();
            if existed {
                std::fs::rename(held, live).unwrap();
            }
        }
    }

    #[test]
    fn a_billed_read_stops_reading_even_when_that_cannot_be_saved() {
        let setup = setup();
        let work = setup.account("work");
        let resume = block_account_saves(setup.root.path());
        setup.answer(&work, Err(UsageProblem::CostReported));
        setup.pass(POLL_EVERY * 3);
        setup.service.tick();
        setup.service.refresh(&work).unwrap();
        let usage = setup.dto(&work).usage;
        assert!(!usage.reading, "read again");
        assert_eq!(usage.problem, Some(UsageProblem::CostReported));
        resume();
    }

    #[test]
    fn a_pause_that_could_not_be_saved_is_saved_as_soon_as_it_can() {
        for retry in [AiService::tick as fn(&AiService), AiService::shutdown] {
            let setup = setup();
            let work = setup.account("work");
            let resume = block_account_saves(setup.root.path());
            setup.answer(&work, Err(UsageProblem::CostReported));
            retry(&setup.service);
            resume();
            retry(&setup.service);

            let setup = service(setup.root);
            assert_eq!(
                setup.dto(&work).usage.problem,
                Some(UsageProblem::CostReported)
            );
        }
    }

    /// Waits until the page was last told something that passes.
    fn told_until(setup: &Setup, what: &str, passes: impl Fn(&AccountDto) -> bool) {
        let end = Instant::now() + WAIT;
        while lock(&setup.told)
            .last()
            .is_none_or(|told| !passes(&told.accounts[0]))
        {
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_tool_is_asked_for_its_version_once_at_a_time() {
        let setup = setup();
        let asked = |times: usize| {
            let end = Instant::now() + WAIT;
            while setup.version_asks.load(Ordering::SeqCst) < times {
                assert!(Instant::now() < end, "never asked {times} times");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        *lock(&setup.version) = Some((2, 1, 357));
        let held = lock(&setup.version_gate);
        let work = setup.account("work");
        asked(1);
        // Neither another account nor the hourly look starts a second check beside the first.
        setup.account("play");
        setup.pass(VERSIONS_EVERY);
        setup.service.tick();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(setup.version_asks.load(Ordering::SeqCst), 1);
        drop(held);
        let end = Instant::now() + WAIT;
        while !setup
            .service
            .preview_hooks(&work)
            .unwrap()
            .lines
            .contains("Interrupt")
        {
            assert!(Instant::now() < end, "the version never arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Once it has answered, the tool is asked again.
        setup.pass(VERSIONS_EVERY);
        setup.service.tick();
        asked(2);
    }

    #[test]
    fn a_failed_version_check_leaves_the_version_unknown() {
        let setup = setup();
        *lock(&setup.version) = Some((2, 1, 50));
        let work = setup.account("work");
        told_until(&setup, "an old version", |account| {
            account.alerts_need_version.as_deref() == Some("2.1.78")
        });
        let lines = || setup.service.preview_hooks(&work).unwrap().lines;
        assert!(!lines().contains("StopFailure"));

        *lock(&setup.version) = None;
        setup.pass(VERSIONS_EVERY);
        setup.service.tick();
        told_until(&setup, "an unknown version", |account| {
            account.alerts_need_version.is_none()
        });
        assert!(lines().contains("StopFailure") && !lines().contains("Interrupt"));

        *lock(&setup.version) = Some((2, 1, 357));
        setup.pass(VERSIONS_EVERY);
        setup.service.tick();
        let end = Instant::now() + WAIT;
        while !lines().contains("Interrupt") {
            assert!(Instant::now() < end, "the version never came back");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(setup.dto(&work).alerts_need_version, None);

        // The oldest version itself is not too old.
        *lock(&setup.version) = Some((2, 1, 78));
        setup.pass(VERSIONS_EVERY);
        setup.service.tick();
        while lines().contains("Interrupt") {
            assert!(Instant::now() < end + WAIT, "2.1.78 never arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(setup.dto(&work).alerts_need_version, None);
        assert!(lines().contains("StopFailure"));
    }

    #[test]
    fn an_upgrade_or_downgrade_of_the_tool_offers_new_lines() {
        let setup = setup();
        *lock(&setup.version) = Some((2, 1, 334));
        let work = setup.account("work");
        // What the page was told: the service knows a new version a moment before the page does.
        let until = |wanted: HookState| {
            let end = Instant::now() + WAIT;
            while lock(&setup.told)
                .last()
                .is_none_or(|told| told.accounts[0].hooks != wanted)
            {
                assert!(Instant::now() < end, "never {wanted:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // A pass skips a tool whose version is still being asked for, so that has to be over first.
        let next_check = |version| {
            let end = Instant::now() + WAIT;
            while !lock(&setup.service.shared.state)
                .versions_checking
                .is_empty()
            {
                assert!(Instant::now() < end, "the version check did not end");
                std::thread::sleep(Duration::from_millis(5));
            }
            *lock(&setup.version) = Some(version);
            setup.pass(VERSIONS_EVERY);
            setup.service.tick();
        };
        let preview = setup.service.preview_hooks(&work).unwrap();
        assert!(!preview.lines.contains("Interrupt"));
        setup
            .service
            .install_hooks(&work, &preview.fingerprint, false)
            .unwrap();
        until(HookState::Installed);

        next_check((2, 1, 357));
        until(HookState::Outdated);
        let preview = setup.service.preview_hooks(&work).unwrap();
        assert!(preview.lines.contains("Interrupt"));
        setup
            .service
            .install_hooks(&work, &preview.fingerprint, false)
            .unwrap();
        until(HookState::Installed);

        // An older tool again: the line it would warn about is offered for removal.
        next_check((2, 1, 334));
        until(HookState::Outdated);
        let preview = setup.service.preview_hooks(&work).unwrap();
        setup
            .service
            .install_hooks(&work, &preview.fingerprint, false)
            .unwrap();
        until(HookState::Installed);
        let file = setup.root.path().join("work").join("settings.json");
        assert!(!std::fs::read_to_string(file).unwrap().contains("Interrupt"));
    }

    #[test]
    fn an_account_with_an_unreadable_settings_file_can_go_when_the_person_agrees() {
        let setup = setup();
        let work = setup.account("work");
        let file = setup.root.path().join("work").join("settings.json");
        std::fs::write(&file, "{ broken").unwrap();
        assert_eq!(
            setup.service.remove(&work, false).unwrap_err(),
            "settingsUnreadable"
        );
        assert!(setup
            .service
            .remove(&work, true)
            .unwrap()
            .accounts
            .is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ broken");
    }

    #[test]
    fn an_older_snapshot_never_arrives_after_a_newer_one() {
        let setup = setup();
        let work = setup.account("work");
        setup.answer(&work, Ok(window(10.0)));
        let rename = |name: &str| {
            let change = AccountChange {
                id: work.clone(),
                name: name.to_string(),
                usage_enabled: true,
                alerts_enabled: true,
            };
            setup.service.update(&change).unwrap();
        };
        let (begun, wait) = mpsc::channel();
        *lock(&setup.slow) = Some(("first", Duration::from_millis(500), begun));
        std::thread::scope(|scope| {
            scope.spawn(|| rename("first"));
            wait.recv_timeout(WAIT).unwrap();
            rename("second");
        });
        let told = lock(&setup.told).last().unwrap().accounts[0].name.clone();
        assert_eq!(told, "second");
    }

    type Asked = Arc<Mutex<Vec<(Provider, Option<PathBuf>)>>>;

    /// A computer to search, whose tools answer by folder. Only `answer` stands in for them.
    struct Computer {
        service: AiService,
        asked: Asked,
        time: Arc<Mutex<Now>>,
    }

    fn computer(
        root: &Path,
        around: Around,
        answer: impl Fn(Provider, Option<&Path>) -> Answer + Send + Sync + 'static,
    ) -> Computer {
        computer_told(root, around, answer, Some(true))
    }

    /// `signed_in`: what every tool says when asked whether a folder is signed in.
    fn computer_told(
        root: &Path,
        around: Around,
        answer: impl Fn(Provider, Option<&Path>) -> Answer + Send + Sync + 'static,
        signed_in: Option<bool>,
    ) -> Computer {
        let places = Places {
            around,
            ..places(root)
        };
        computer_at(places, answer, move |_, _| signed_in)
    }

    fn computer_at(
        places: Places,
        answer: impl Fn(Provider, Option<&Path>) -> Answer + Send + Sync + 'static,
        sign_in: impl Fn(Provider, Option<&Path>) -> Option<bool> + Send + Sync + 'static,
    ) -> Computer {
        let asked = Asked::default();
        let noted = Arc::clone(&asked);
        let time = Arc::new(Mutex::new(Now {
            up: 90_000,
            wall: 1_800_000_000_000,
        }));
        let clock = Arc::clone(&time);
        let service = AiService::new(
            places,
            Box::new(move |provider, folder: Option<&Path>, _: Option<&Alerts>| {
                lock(&noted).push((provider, folder.map(Path::to_path_buf)));
                answer(provider, folder).map(|windows| UsageRead {
                    windows,
                    ..UsageRead::default()
                })
            }),
            Box::new(sign_in),
            Box::new(|_, _, _| HookTrust::Needed),
            Box::new(|_| None),
            Box::new(|_| {}),
            Box::new(move || *lock(&clock)),
        );
        Computer {
            service,
            asked,
            time,
        }
    }

    impl Computer {
        /// Searches and waits until it is over.
        fn search(&self, again: bool) -> Snapshot {
            self.service.search(again);
            let started = Instant::now();
            loop {
                let snapshot = self.service.snapshot();
                if snapshot.search.state != SearchState::Running {
                    return snapshot;
                }
                assert!(started.elapsed() < WAIT, "the search did not end");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// What was asked since the last call.
        fn asked(&self) -> Vec<(Provider, Option<PathBuf>)> {
            std::mem::take(&mut lock(&self.asked))
        }
    }

    fn make(folders: &[&Path]) {
        for folder in folders {
            std::fs::create_dir_all(folder).unwrap();
        }
    }

    fn names(snapshot: &Snapshot) -> Vec<&str> {
        snapshot.accounts.iter().map(|a| a.name.as_str()).collect()
    }

    fn signed_in() -> Answer {
        Ok(window(10.0))
    }

    /// The folder Orca keeps for one Claude sign-in.
    fn profile(root: &Path, id: &str) -> PathBuf {
        ["apps", "orca", "claude-profiles", id, "home"]
            .iter()
            .fold(root.to_path_buf(), |path, part| path.join(part))
    }

    fn with_apps(root: &Path) -> Around {
        Around {
            app_data: Some(root.join("apps")),
            ..Around::default()
        }
    }

    #[test]
    fn nothing_is_asked_until_a_search_is_asked_for() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let computer = computer(root.path(), Around::default(), |_, _| signed_in());
        for _ in 0..3 {
            computer.service.tick();
        }
        let snapshot = computer.service.snapshot();
        assert_eq!(snapshot.search.state, SearchState::Never);
        assert!(snapshot.accounts.is_empty() && computer.asked().is_empty());
    }

    #[test]
    fn a_search_with_nothing_installed_finds_nothing() {
        let root = tempfile::tempdir().unwrap();
        make(&[
            &root.path().join("home/.claude"),
            &root.path().join("home/.codex"),
        ]);
        let computer = computer(root.path(), Around::default(), |_, _| {
            Err(UsageProblem::NotInstalled)
        });
        let snapshot = computer.search(false);
        assert_eq!(snapshot.search.state, SearchState::Done);
        assert!(snapshot.accounts.is_empty() && snapshot.search.unchecked.is_empty());
    }

    #[test]
    fn finds_the_signed_in_folders_and_numbers_two_of_one_tool() {
        let root = tempfile::tempdir().unwrap();
        let (a, b) = (profile(root.path(), "a"), profile(root.path(), "b"));
        make(&[&root.path().join("home/.claude"), &a, &b]);
        let computer = computer(root.path(), with_apps(root.path()), |_, folder| {
            match folder {
                None => Err(UsageProblem::SignedOut),
                Some(folder) if folder.ends_with("a/home") => signed_in(),
                // Signed in with a key: no plan limits.
                Some(_) => Err(UsageProblem::NoLimits),
            }
        });
        let snapshot = computer.search(false);
        assert_eq!(names(&snapshot), ["Claude", "Claude 2"]);
        let [first, second] = &snapshot.accounts[..] else {
            panic!("two accounts");
        };
        assert_eq!(first.folder, Some(text(&a)));
        assert_eq!(second.folder, Some(text(&b)));
        assert!(first.usage_enabled && !first.alerts_enabled && first.asks_alerts);
        assert_eq!(first.usage.windows, window(10.0));
        assert_eq!(second.usage.problem, Some(UsageProblem::NoLimits));
        assert_eq!(computer.asked().len(), 3);
        // What the search read counts as the first read.
        computer.service.tick();
        assert!(computer.asked().is_empty());
    }

    #[test]
    fn two_paths_to_one_folder_are_one_account() {
        let root = tempfile::tempdir().unwrap();
        let normal = root.path().join("home").join(".claude");
        make(&[&normal]);
        #[cfg(unix)]
        let other = {
            let link = root.path().join("link");
            std::os::unix::fs::symlink(&normal, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let other = normal.join(".");
        let around = Around {
            claude_env: Some(other),
            ..Around::default()
        };
        let computer = computer(root.path(), around, |_, _| signed_in());
        let snapshot = computer.search(false);
        assert_eq!(names(&snapshot), ["Claude"]);
        assert_eq!(snapshot.accounts[0].folder, None);
        assert_eq!(computer.asked(), [(Provider::Claude, None)]);
    }

    /// Windows spellings of one folder: found by both, it is one account, and no second one can be
    /// added by hand.
    #[cfg(windows)]
    fn one_account_by_both(spell: impl Fn(&Path, &Path) -> PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let normal = root.path().join("home").join(".claude");
        make(&[&normal]);
        let other = spell(root.path(), &normal);
        let around = Around {
            claude_env: Some(other.clone()),
            ..Around::default()
        };
        let computer = computer(root.path(), around, |_, _| signed_in());
        assert_eq!(names(&computer.search(false)), ["Claude"]);
        assert_eq!(computer.asked(), [(Provider::Claude, None)]);
        let again = computer.service.add(&NewAccount {
            provider: Provider::Claude,
            name: "Again".into(),
            folder: Some(text(&other)),
        });
        assert_eq!(again.unwrap_err(), AccountError::FolderUsed);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_in_another_letter_case_is_one_account() {
        one_account_by_both(|_, normal| PathBuf::from(text(normal).to_uppercase()));
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_to_a_folder_is_one_account() {
        one_account_by_both(|root, normal| {
            let link = root.join("link");
            // A junction needs no rights, unlike a symbolic link, and std cannot make one.
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, &normal.to_path_buf()])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
            link
        });
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_with_a_trailing_separator_is_one_account() {
        one_account_by_both(|_, normal| PathBuf::from(format!("{}\\", text(normal))));
    }

    #[test]
    fn an_unclear_answer_adds_nothing_and_a_billed_one_a_paused_account() {
        let root = tempfile::tempdir().unwrap();
        let codex = root.path().join("home/.codex");
        make(&[&root.path().join("home/.claude"), &codex]);
        let computer = computer(root.path(), Around::default(), |provider, _| {
            Err(match provider {
                Provider::Claude => UsageProblem::CostReported,
                Provider::Codex => UsageProblem::Timeout,
                Provider::Antigravity | Provider::OpenCode | Provider::Copilot => {
                    UsageProblem::NotInstalled
                }
            })
        });
        let snapshot = computer.search(false);
        assert_eq!(names(&snapshot), ["Claude"]);
        assert_eq!(
            snapshot.accounts[0].usage.problem,
            Some(UsageProblem::CostReported)
        );
        assert_eq!(
            snapshot.search.unchecked,
            [text(&default_folder(
                Provider::Codex,
                &root.path().join("home")
            ))]
        );
        computer.asked();
        // Never read again without the person's consent.
        lock(&computer.time).up += 3_600_000;
        computer.service.tick();
        computer.search(true);
        assert!(computer.asked().iter().all(|(p, _)| *p == Provider::Codex));
    }

    #[test]
    fn a_cost_warning_alone_adds_no_account_and_the_folder_is_never_asked_again() {
        for said in [Some(false), None] {
            let root = tempfile::tempdir().unwrap();
            let normal = root.path().join("home/.claude");
            make(&[&normal]);
            let listed = [text(&default_folder(
                Provider::Claude,
                &root.path().join("home"),
            ))];
            let open = || {
                computer_told(
                    root.path(),
                    Around::default(),
                    |_, _| Err(UsageProblem::CostReported),
                    said,
                )
            };
            let first = open();
            let snapshot = first.search(false);
            assert!(snapshot.accounts.is_empty() && snapshot.search.unchecked.is_empty());
            assert_eq!(snapshot.search.costly, listed);
            assert_eq!(first.asked().len(), 1);
            first.search(true);
            assert!(first.asked().is_empty(), "asked again");

            let next = open();
            assert_eq!(next.search(false).search.costly, listed);
            next.search(true);
            assert!(next.asked().is_empty(), "asked again after a restart");

            // Adding it by hand is the person's choice to have it read.
            let added = next
                .service
                .add(&NewAccount {
                    provider: Provider::Claude,
                    name: "Mine".into(),
                    folder: None,
                })
                .unwrap();
            assert_eq!(names(&added), ["Mine"]);
            assert!(added.search.costly.is_empty());
        }
    }

    #[test]
    fn a_cost_warning_is_remembered_when_the_found_account_cannot_be_saved() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let open = || {
            computer(root.path(), Around::default(), |_, _| {
                Err(UsageProblem::CostReported)
            })
        };
        let first = open();
        let resume = block_account_saves(root.path());
        let snapshot = first.search(false);
        assert!(snapshot.accounts.is_empty() && snapshot.search.unchecked.is_empty());
        assert_eq!(snapshot.search.costly.len(), 1);
        assert_eq!(first.asked().len(), 1);
        first.search(true);
        assert!(first.asked().is_empty(), "asked again");

        resume();
        first.service.tick();
        let next = open();
        next.search(false);
        next.search(true);
        assert!(next.asked().is_empty(), "asked again after a restart");
    }

    #[test]
    fn no_plan_limits_without_a_confirmed_sign_in_adds_nothing_and_may_be_asked_again() {
        let root = tempfile::tempdir().unwrap();
        let a = profile(root.path(), "a");
        make(&[&root.path().join("home/.claude"), &a]);
        let computer = computer_told(
            root.path(),
            with_apps(root.path()),
            |_, _| Err(UsageProblem::NoLimits),
            None,
        );
        // A saved account is none of this rule's business.
        let saved = computer
            .service
            .add(&NewAccount {
                provider: Provider::Claude,
                name: "Mine".into(),
                folder: None,
            })
            .unwrap();
        let snapshot = computer.search(false);
        assert_eq!(names(&snapshot), ["Mine"]);
        assert_eq!(snapshot.accounts[0].id, saved.accounts[0].id);
        assert_eq!(snapshot.search.unchecked, [text(&a)]);
        assert!(snapshot.search.costly.is_empty());
        // The saved account's own first read runs on another thread.
        wait_for(|| lock(&computer.asked).contains(&(Provider::Claude, None)));
        computer.asked();
        computer.search(true);
        assert_eq!(computer.asked(), [(Provider::Claude, Some(a))]);
    }

    #[test]
    fn a_folder_where_the_tool_says_there_is_no_sign_in_is_not_shown() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.codex")]);
        // Codex with a local model: no account, and it says none is needed.
        let computer = computer_told(
            root.path(),
            Around::default(),
            |_, _| Err(UsageProblem::NoLimits),
            Some(false),
        );
        let snapshot = computer.search(false);
        assert!(snapshot.accounts.is_empty());
        assert!(snapshot.search.unchecked.is_empty() && snapshot.search.costly.is_empty());
        let by_hand = computer
            .service
            .add(&NewAccount {
                provider: Provider::Codex,
                name: "Local".into(),
                folder: None,
            })
            .unwrap();
        assert_eq!(names(&by_hand), ["Local"]);
    }

    #[test]
    fn folders_that_could_not_be_checked_are_still_listed_after_a_restart() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let open = || {
            computer(root.path(), Around::default(), |_, _| {
                Err(UsageProblem::Timeout)
            })
        };
        let listed = open().search(false).search.unchecked;
        assert_eq!(listed.len(), 1);

        let next = open();
        let snapshot = next.search(false);
        assert_eq!(snapshot.search.state, SearchState::Done);
        assert_eq!(snapshot.search.unchecked, listed);
        assert!(next.asked().is_empty(), "the search repeats by itself");
        // Added by hand, it is no longer on the list.
        let added = next
            .service
            .add(&NewAccount {
                provider: Provider::Claude,
                name: "Mine".into(),
                folder: None,
            })
            .unwrap();
        assert!(added.search.unchecked.is_empty());
    }

    #[test]
    fn a_removed_account_is_added_again_only_by_hand() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let first = computer(root.path(), Around::default(), |_, _| signed_in());
        let id = first.search(false).accounts[0].id.clone();
        first.service.remove(&id, false).unwrap();
        first.asked();
        assert!(first.search(true).accounts.is_empty());
        assert!(
            first.asked().is_empty(),
            "a removed folder is not asked about"
        );

        // After a restart the first search does not run by itself again.
        let next = computer(root.path(), Around::default(), |_, _| signed_in());
        assert_eq!(next.search(false).search.state, SearchState::Done);
        assert!(next.search(true).accounts.is_empty() && next.asked().is_empty());
        let by_hand = next
            .service
            .add(&NewAccount {
                provider: Provider::Claude,
                name: "Mine".into(),
                folder: None,
            })
            .unwrap();
        assert_eq!(names(&by_hand), ["Mine"]);
        assert!(!by_hand.accounts[0].asks_alerts);
    }

    #[test]
    fn hand_added_accounts_stay_as_they_were() {
        let root = tempfile::tempdir().unwrap();
        let a = profile(root.path(), "a");
        make(&[&root.path().join("home/.claude"), &a]);
        let computer = computer(root.path(), with_apps(root.path()), |_, _| signed_in());
        let before = computer
            .service
            .add(&NewAccount {
                provider: Provider::Claude,
                name: "Claude".into(),
                folder: None,
            })
            .unwrap();
        let old = &before.accounts[0];
        computer
            .service
            .update(&AccountChange {
                id: old.id.clone(),
                name: old.name.clone(),
                usage_enabled: false,
                alerts_enabled: false,
            })
            .unwrap();
        let snapshot = computer.search(false);
        assert_eq!(names(&snapshot), ["Claude", "Claude 2"]);
        let kept = &snapshot.accounts[0];
        assert_eq!((&kept.id, &kept.folder), (&old.id, &None));
        assert!(!kept.usage_enabled && !kept.alerts_enabled && !kept.asks_alerts);
    }

    #[test]
    fn the_copied_codex_folder_is_asked_about_only_when_the_default_one_is_not_signed_in() {
        for (normal_exists, normal_signed_in) in [(true, true), (true, false), (false, false)] {
            let root = tempfile::tempdir().unwrap();
            let normal = root.path().join("home/.codex");
            let copy = root.path().join("apps/orca/codex-runtime-home/home");
            make(&[&copy]);
            if normal_exists {
                make(&[&normal]);
            }
            let around = Around {
                codex_env: Some(copy.clone()),
                ..with_apps(root.path())
            };
            let computer = computer(root.path(), around, move |_, folder| {
                if folder.is_none() && !normal_signed_in {
                    Err(UsageProblem::SignedOut)
                } else {
                    signed_in()
                }
            });
            let snapshot = computer.search(false);
            assert_eq!(names(&snapshot), ["Codex"]);
            let wanted = (!normal_signed_in).then(|| text(&copy));
            assert_eq!(snapshot.accounts[0].folder, wanted);
            let asked_copy = |asked: Vec<(Provider, Option<PathBuf>)>| {
                asked.iter().any(|(_, f)| f.as_ref() == Some(&copy))
            };
            assert_eq!(asked_copy(computer.asked()), !normal_signed_in);
            // Looking again, the normal folder is an account already or still signed out.
            assert_eq!(names(&computer.search(true)), ["Codex"]);
            assert!(!asked_copy(computer.asked()));
        }
    }

    /// A computer with the default Codex folder and Orca's shared copy of it, named by `CODEX_HOME`.
    fn with_copy() -> (tempfile::TempDir, PathBuf, Around) {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("apps/orca/codex-runtime-home/home");
        make(&[&root.path().join("home/.codex"), &copy]);
        let around = Around {
            codex_env: Some(copy.clone()),
            ..with_apps(root.path())
        };
        (root, copy, around)
    }

    fn by_hand_codex(service: &AiService) -> String {
        let added = service
            .add(&NewAccount {
                provider: Provider::Codex,
                name: "Mine".into(),
                folder: None,
            })
            .unwrap();
        added.accounts.last().unwrap().id.clone()
    }

    #[test]
    fn the_copied_codex_folder_is_left_alone_when_the_default_one_gave_no_clear_answer() {
        for problem in [
            UsageProblem::Timeout,
            UsageProblem::Failed,
            UsageProblem::NoLimits,
            UsageProblem::CostReported,
        ] {
            let (root, copy, around) = with_copy();
            let computer = computer_told(
                root.path(),
                around,
                move |_, folder| match folder {
                    None => Err(problem),
                    Some(_) => signed_in(),
                },
                None,
            );
            assert!(computer.search(false).accounts.is_empty(), "{problem:?}");
            assert!(
                computer
                    .asked()
                    .iter()
                    .all(|(_, f)| f.as_ref() != Some(&copy)),
                "{problem:?}"
            );
        }
    }

    #[test]
    fn only_a_fresh_signed_out_answer_of_a_saved_account_lets_the_copy_be_asked_about() {
        for (later, asked) in [(0, true), (STALE_AFTER + 1, false)] {
            let (root, copy, around) = with_copy();
            let computer = computer(root.path(), around, |_, folder| match folder {
                None => Err(UsageProblem::SignedOut),
                Some(_) => signed_in(),
            });
            let id = by_hand_codex(&computer.service);
            let started = Instant::now();
            while computer.service.snapshot().accounts[0].usage.reading {
                assert!(started.elapsed() < WAIT, "the read did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(computer.asked(), [(Provider::Codex, None)], "{id}");
            lock(&computer.time).up += later;
            computer.search(false);
            let copies = computer.asked();
            assert_eq!(copies.contains(&(Provider::Codex, Some(copy))), asked);
        }
    }

    #[test]
    fn the_copy_is_left_alone_while_the_default_account_is_being_read() {
        let (root, _, around) = with_copy();
        let setup = service_with(root, around);
        let id = by_hand_codex(&setup.service);
        setup.answer(&id, Err(UsageProblem::SignedOut));
        setup.service.refresh(&id).unwrap();
        let (_, running) = setup.next_ask();
        setup.service.search(false);
        setup.search_ends();
        setup.no_ask();
        running.send(Ok(window(1.0))).unwrap();
    }

    #[test]
    fn the_copy_is_left_alone_when_the_default_folder_cannot_be_looked_at() {
        let (root, copy, around) = with_copy();
        // The system refuses this name with an error that is not "not found".
        let places = Places {
            home: root.path().join("home\0"),
            around,
            ..places(root.path())
        };
        let computer = computer_at(places, |_, _| signed_in(), |_, _| Some(true));
        assert!(computer.search(false).accounts.is_empty());
        assert!(!computer.asked().contains(&(Provider::Codex, Some(copy))));
    }

    #[test]
    fn a_default_folder_that_became_an_account_goes_by_its_own_state() {
        let (root, _, around) = with_copy();
        // With the default folder, one more than is asked about at once: the last waits its turn.
        for id in ["a", "b", "c", "d"] {
            let accounts = root.path().join("apps/orca/codex-accounts");
            make(&[&accounts.join(id).join("home")]);
        }
        let setup = service_with(root, around);
        setup.service.search(false);
        let first: Vec<Ask> = (0..ASKED_AT_ONCE).map(|_| setup.next_ask()).collect();
        for (_, send) in first {
            send.send(Err(UsageProblem::SignedOut)).unwrap();
        }
        let (_, last) = setup.next_ask();
        // The search has heard that the default folder is signed out. Then it is signed in and
        // added by hand.
        let id = by_hand_codex(&setup.service);
        setup.answer(&id, Ok(window(1.0)));
        last.send(Err(UsageProblem::SignedOut)).unwrap();
        setup.no_ask();
        assert_eq!(names(&setup.search_ends()), ["Mine"]);
    }

    #[test]
    fn a_read_that_panics_answers_the_account_and_frees_its_folder() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let computer = computer(root.path(), Around::default(), |_, _| {
            panic!("a broken tool check")
        });
        let read_ends = || {
            let started = Instant::now();
            loop {
                let usage = computer.service.snapshot().accounts[0].usage.clone();
                if !usage.reading {
                    return usage.problem;
                }
                assert!(started.elapsed() < WAIT, "the read did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let added = computer
            .service
            .add(&NewAccount {
                provider: Provider::Claude,
                name: "Mine".into(),
                folder: None,
            })
            .unwrap();
        assert_eq!(read_ends(), Some(UsageProblem::Failed));
        computer.service.refresh(&added.accounts[0].id).unwrap();
        assert_eq!(read_ends(), Some(UsageProblem::Failed));
        assert_eq!(computer.asked().len(), 2);
    }

    #[test]
    fn a_sign_in_check_that_panics_keeps_the_possible_charge() {
        let root = tempfile::tempdir().unwrap();
        make(&[&root.path().join("home/.claude")]);
        let computer = computer_at(
            places(root.path()),
            |_, _| Err(UsageProblem::CostReported),
            |_, _| panic!("a broken tool check"),
        );
        let snapshot = computer.search(false);
        assert!(snapshot.accounts.is_empty() && snapshot.search.unchecked.is_empty());
        assert_eq!(snapshot.search.costly.len(), 1);
        computer.asked();
        computer.search(true);
        assert!(computer.asked().is_empty(), "asked again");
    }

    #[test]
    fn one_yes_for_two_files_keeps_the_good_one_and_a_new_account_is_asked_about_alone() {
        let root = tempfile::tempdir().unwrap();
        let a = profile(root.path(), "a");
        make(&[&root.path().join("home/.claude"), &a]);
        let computer = computer(root.path(), with_apps(root.path()), |_, _| signed_in());
        let found = computer.search(false);
        let ids: Vec<&str> = found.accounts.iter().map(|a| a.id.as_str()).collect();
        let seen: Vec<HookPreviewDto> = ids
            .iter()
            .map(|id| computer.service.preview_hooks(id).unwrap())
            .collect();
        // Another program writes the second file after it was looked at.
        std::fs::write(a.join("settings.json"), "not json").unwrap();
        computer
            .service
            .install_hooks(ids[0], &seen[0].fingerprint, false)
            .unwrap();
        assert_eq!(
            computer
                .service
                .install_hooks(ids[1], &seen[1].fingerprint, false)
                .unwrap_err(),
            "settingsUnreadable"
        );
        assert_eq!(
            std::fs::read_to_string(a.join("settings.json")).unwrap(),
            "not json"
        );
        let asks = |snapshot: &Snapshot| -> Vec<bool> {
            snapshot.accounts.iter().map(|a| a.asks_alerts).collect()
        };
        let after = computer.service.snapshot();
        assert_eq!(after.accounts[0].hooks, HookState::Installed);
        assert_eq!(asks(&after), [false, true]);

        make(&[&profile(root.path(), "b")]);
        assert_eq!(asks(&computer.search(true)), [false, true, true]);
    }
}
