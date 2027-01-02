//! GitHub Copilot CLI's hooks (docs.github.com/en/copilot/reference/hooks-reference) and its
//! quota. The shapes below were recorded from version 1.0.129.
//!
//! The quota comes from the server mode the official SDK uses, `account.getQuota`, which asks
//! nothing of a model.
//!
//! Only events Copilot lets fail are hooked: a `preToolUse` line that cannot run would block the
//! tool, and `permissionRequest` fires whether or not the person is asked.

use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{percent, HookInput, HookSpec, ReadContext, Tool};
use crate::ai::hooks::{HookError, Target, SUBCOMMAND};
use crate::ai::model::{
    CopilotSignIn, LimitsStatus, UsageProblem, UsageRead, UsageWindow, WindowKind,
};
use crate::ai::process::Run;
use crate::ai::sessions::AgentEvent as Event;

pub struct Copilot;

/// What is read of a hook's input. A notification names its session `sessionId`.
#[derive(Deserialize)]
struct Input {
    hook_event_name: String,
    #[serde(alias = "sessionId")]
    session_id: String,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    parent_agent_id: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    notification_type: Option<String>,
    #[serde(default)]
    recoverable: Option<bool>,
}

impl Input {
    fn event(&self) -> Option<Event> {
        let child = self.agent_id.is_some();
        let question = self.tool_name.as_deref() == Some("AskUserQuestion");
        Some(match self.hook_event_name.as_str() {
            "UserPromptSubmit" if !child => Event::Started,
            "Notification" => match self.notification_type.as_deref()? {
                "permission_prompt" => Event::NeedsYou,
                "elicitation_dialog" => Event::FormShown,
                _ => return None,
            },
            "PostToolUse" | "PostToolUseFailure" if question => Event::FormAnswered,
            "PostToolUse" | "PostToolUseFailure" => Event::Resumed,
            "Stop" if !child => Event::Finished,
            "SubagentStop" => Event::AgentEnded,
            // A recoverable error is tried again, and a sub-agent's goes to the agent that asked.
            "ErrorOccurred" if !child && self.recoverable == Some(false) => Event::Failed,
            "SessionEnd" if !child => Event::Ended,
            _ => return None,
        })
    }
}

/// The events of Solmarin's hooks file. Copilot goes on when a line on one of them fails.
const EVENTS: [&str; 8] = [
    "UserPromptSubmit",
    "Notification",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "SubagentStop",
    "ErrorOccurred",
    "SessionEnd",
];
/// Seconds after which Copilot ends a line and goes on.
const TIMEOUT_S: u32 = 5;

/// The whole of `hooks/solmarin.json`: Solmarin's program, run without a shell, on each event.
pub fn hook_document(target: &Target) -> Result<Value, HookError> {
    let program = target.program.to_str().ok_or(HookError::Failed)?;
    let endpoint = target.endpoint.to_str().ok_or(HookError::Failed)?;
    let line = json!({
        "type": "command",
        "exec": program,
        "args": [SUBCOMMAND, target.provider.token(), target.account_id, endpoint],
        "timeoutSec": TIMEOUT_S,
    });
    let hooks: Map<String, Value> = EVENTS
        .iter()
        .map(|event| ((*event).to_string(), json!([line])))
        .collect();
    Ok(json!({"version": 1, "hooks": hooks}))
}

/// Whether the document is a hooks file Solmarin wrote for this account, whatever program and
/// endpoint it names.
pub fn own_document(document: &Value, target: &Target) -> bool {
    let line = &document["hooks"]["Stop"][0];
    let (Some(program), Some(endpoint)) = (line["exec"].as_str(), line["args"][3].as_str()) else {
        return false;
    };
    let old = Target {
        program: program.into(),
        endpoint: endpoint.into(),
        ..target.clone()
    };
    hook_document(&old).is_ok_and(|made| made == *document)
}

/// Variables that would make the read use something other than the folder's own sign-in.
const CREDENTIALS: [&str; 3] = ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"];
/// Where the runs of the server write their logs, inside Solmarin's own work folder.
const LOGS: &str = "copilot-logs";

/// A log folder for one run, so that a read never removes the log of another one.
fn log_dir(work_dir: &Path) -> PathBuf {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    work_dir
        .join(LOGS)
        .join(format!("{}-{run}", std::process::id()))
}

fn server(context: &ReadContext<'_>, logs: &Path) -> Command {
    let mut command = context.command("COPILOT_HOME", &CREDENTIALS);
    command
        .args(["--headless", "--stdio", "--no-auto-update"])
        .args(["--log-level", "none", "--log-dir"])
        .arg(logs)
        .env("COPILOT_AUTO_UPDATE", "false");
    command
}

/// Removes the logs once the server that wrote them has ended.
struct Logs(PathBuf);

impl Drop for Logs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One run of the server. The fields are dropped in this order.
struct Server {
    run: Run,
    _logs: Logs,
}

impl Server {
    fn start(context: &ReadContext<'_>) -> Result<Self, UsageProblem> {
        let logs = Logs(log_dir(context.work_dir));
        let run = Run::start_framed(server(context, &logs.0), context.home, context.timeout)?;
        Ok(Self { run, _logs: logs })
    }

    /// The result of one request. Replies are used and dropped: one can hold a login or a token.
    fn ask(&mut self, id: u32, method: &str) -> Result<Value, UsageProblem> {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {}});
        self.run.send_framed(&request.to_string())?;
        loop {
            let Some(message) = self.run.line()? else {
                return Err(UsageProblem::NoAnswer);
            };
            let mut message: Value =
                serde_json::from_str(&message).map_err(|_| UsageProblem::BadFormat)?;
            // The server's own requests and notices name a method.
            if message["id"] != id || message.get("method").is_some() {
                continue;
            }
            if let Some(result) = message.get_mut("result") {
                return Ok(result.take());
            }
            // A version without this method.
            return Err(if message["error"]["code"] == -32601 {
                UsageProblem::BadFormat
            } else {
                UsageProblem::Failed
            });
        }
    }

    /// Whether there is a sign-in and, for an external sign-in, its source.
    fn auth(&mut self) -> Result<Option<(bool, Option<CopilotSignIn>)>, UsageProblem> {
        let auth = self.ask(1, "account.getCurrentAuth")?;
        let failed = auth["authErrors"]
            .as_array()
            .is_some_and(|errors| !errors.is_empty());
        Ok(match auth.get("authInfo") {
            Some(info) => info["type"]
                .as_str()
                .filter(|kind| !kind.trim().is_empty())
                .map(|kind| {
                    (
                        true,
                        match kind {
                            "gh-cli" => Some(CopilotSignIn::GhCli),
                            // "user" owns the folder. Unknown values are deliberately not guessed.
                            _ => None,
                        },
                    )
                }),
            None if auth.is_object() && !failed => Some((false, None)),
            _ => None,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quota {
    quota_snapshots: HashMap<String, Snapshot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    is_unlimited_entitlement: bool,
    entitlement_requests: f64,
    remaining_percentage: f64,
    #[serde(default)]
    token_based_billing: bool,
    #[serde(default)]
    reset_date: Option<String>,
}

impl Quota {
    fn report(self) -> Result<UsageRead, UsageProblem> {
        let mut unlimited = false;
        let mut windows = Vec::new();
        // `completions` is the editor's; the CLI spends the other two.
        for key in ["premium_interactions", "chat"] {
            let Some(snapshot) = self.quota_snapshots.get(key) else {
                continue;
            };
            if snapshot.is_unlimited_entitlement {
                unlimited = true;
                continue;
            }
            // Where nothing is granted there is no share of it left to show.
            if snapshot.entitlement_requests <= 0.0 {
                continue;
            }
            let Some(left) = percent(snapshot.remaining_percentage) else {
                continue;
            };
            let label = match key {
                "chat" => "Chat",
                _ if snapshot.token_based_billing => "AI credits",
                _ => "Premium requests",
            };
            windows.push(UsageWindow {
                kind: WindowKind::Monthly,
                label: Some(label.to_string()),
                used_percent: 100.0 - left,
                resets_at: snapshot
                    .reset_date
                    .as_deref()
                    .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
                    .and_then(|time| u64::try_from(time.timestamp_millis()).ok()),
                window_minutes: None,
            });
        }
        let limits = match (windows.is_empty(), unlimited) {
            (false, _) => LimitsStatus::Reported,
            (true, true) => LimitsStatus::Unlimited,
            (true, false) => return Err(UsageProblem::NoLimits),
        };
        Ok(UsageRead {
            windows,
            limits,
            ..UsageRead::default()
        })
    }
}

impl Tool for Copilot {
    fn program(&self) -> &'static str {
        "copilot"
    }

    fn hook_file(&self, config_dir: &Path) -> PathBuf {
        config_dir.join("hooks/solmarin.json")
    }

    fn hooks(&self) -> &'static [HookSpec] {
        &[]
    }

    fn read_hook(&self, input: &mut dyn BufRead) -> Option<HookInput> {
        let input: Input = serde_json::from_reader(input).ok()?;
        let event = input.event()?;
        // A sub-agent names its own ID as the session, so it is filed under the one that started it.
        let session_id = input
            .parent_agent_id
            .filter(|_| input.agent_id.is_some())
            .unwrap_or(input.session_id);
        Some(HookInput {
            hook_event_name: input.hook_event_name,
            session_id,
            agent_id: input.agent_id,
            normalized_event: Some(event),
            ..HookInput::default()
        })
    }

    fn event(&self, input: &HookInput) -> Option<Event> {
        input.normalized_event
    }

    fn agent<'a>(&self, input: &'a HookInput) -> Option<&'a str> {
        input.agent_id.as_deref()
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        let report = self.read_report(context)?;
        report.copilot_quota_problem.map_or(Ok(report.windows), Err)
    }

    fn read_report(&self, context: &ReadContext<'_>) -> Result<UsageRead, UsageProblem> {
        let mut server = Server::start(context)?;
        let copilot_sign_in = match server.auth()? {
            Some((true, source)) => source,
            Some((false, _)) => return Err(UsageProblem::SignedOut),
            None => return Err(UsageProblem::Failed),
        };
        let quota = server
            .ask(2, "account.getQuota")
            .and_then(|quota| {
                serde_json::from_value::<Quota>(quota).map_err(|_| UsageProblem::BadFormat)
            })
            .and_then(Quota::report);
        let mut report = quota.unwrap_or_else(|problem| UsageRead {
            copilot_quota_problem: Some(problem),
            ..UsageRead::default()
        });
        report.copilot_sign_in = copilot_sign_in;
        Ok(report)
    }

    fn signed_in(&self, context: &ReadContext<'_>) -> Option<bool> {
        Server::start(context)
            .ok()?
            .auth()
            .ok()?
            .map(|(signed_in, _)| signed_in)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::*;
    use crate::ai::model::{LimitsStatus, UsageRead, WindowKind};

    /// The stand-in, compiled once. No test writes it, so none can hold it open for writing while
    /// another starts it. It finds its files through `COPILOT_HOME`.
    fn fake_server() -> &'static Path {
        static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
        PROGRAM.get_or_init(|| {
            let build = Path::new(env!("OUT_DIR"));
            let output = Command::new(option_env!("RUSTC").unwrap_or("rustc"))
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/copilot-server.rs"))
                .arg("--out-dir")
                .arg(build)
                .arg("--crate-name")
                .arg("copilot_stand_in")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            build.join(format!("copilot_stand_in{}", std::env::consts::EXE_SUFFIX))
        })
    }

    #[test]
    fn every_test_starts_the_one_compiled_stand_in() {
        assert_eq!(fake_server(), fake_server());
        assert!(fake_server().is_file());
    }

    fn signed_in_reply() -> Value {
        // Never to be kept: a sign-in can carry the login and, by its type, a token.
        json!({"jsonrpc": "2.0", "id": 1, "result": {"authInfo":
            {"type": "gh-cli", "host": "https://github.com", "login": "someone", "token": "secret"}}})
    }

    fn signed_in_reply_type(sign_in_type: &str) -> Value {
        json!({"jsonrpc":"2.0","id":1,"result":{"authInfo":{
            "type": sign_in_type, "host":"https://github.com",
            "login":"private-login","token":"private-token"
        }}})
    }

    fn quota_reply(snapshots: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 2, "result": {"quotaSnapshots": snapshots}})
    }

    fn snapshot(unlimited: bool, granted: i64, left: f64) -> Value {
        json!({"isUnlimitedEntitlement": unlimited, "entitlementRequests": granted,
            "usedRequests": 3, "remainingPercentage": left, "tokenBasedBilling": true,
            "resetDate": "2027-02-01T00:00:00.000Z"})
    }

    fn with_server<T>(messages: &[Value], ask: impl FnOnce(&ReadContext<'_>) -> T) -> T {
        let dir = tempfile::tempdir().unwrap();
        let program = fake_server();
        let frame = |body: &str| format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let mut frames = String::new();
        let mut count = 0;
        for message in messages {
            frames.push_str(&frame(&message.to_string()));
            if let Some(id) = message["id"].as_u64() {
                count += 1;
                assert_eq!(id, count);
                let method = ["account.getCurrentAuth", "account.getQuota"][(count - 1) as usize];
                let expected = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {}});
                std::fs::write(
                    dir.path().join(format!("request-{id}")),
                    expected.to_string(),
                )
                .unwrap();
                std::fs::write(
                    dir.path().join(format!("reply-{id}")),
                    std::mem::take(&mut frames),
                )
                .unwrap();
            }
        }
        assert!(frames.is_empty());
        let result = ask(&ReadContext {
            program,
            home: dir.path(),
            folder: Some(dir.path()),
            work_dir: dir.path(),
            timeout: Duration::from_secs(20),
            alerts: None,
        });
        for id in 1..=count {
            assert!(
                dir.path().join(format!("validated-{id}")).exists(),
                "request {id} was not validated"
            );
        }
        result
    }

    fn read(messages: &[Value]) -> Result<UsageRead, UsageProblem> {
        with_server(messages, |context| Copilot.read_report(context))
    }

    #[test]
    fn reads_what_is_left_of_the_month_in_ai_credits() {
        // A message of the server's own comes first, and is not an answer.
        let read = read(&[
            json!({"jsonrpc": "2.0", "method": "session.lifecycle", "params": {"type": "x"}}),
            signed_in_reply(),
            quota_reply(json!({
                "chat": snapshot(true, 0, 100.0),
                "completions": snapshot(true, 0, 100.0),
                "premium_interactions": snapshot(false, 200, 98.4),
            })),
        ])
        .unwrap();
        assert_eq!(read.limits, LimitsStatus::Reported);
        assert_eq!(read.windows.len(), 1);
        let window = &read.windows[0];
        assert_eq!(window.kind, WindowKind::Monthly);
        assert_eq!(window.label.as_deref(), Some("AI credits"));
        assert!((window.used_percent - 1.6).abs() < 1e-9);
        assert_eq!(window.resets_at, Some(1_801_440_000_000));
        assert_eq!(read.copilot_sign_in, Some(CopilotSignIn::GhCli));
    }

    #[test]
    fn names_only_the_github_cli_sign_in_and_drops_other_auth_details() {
        let gh_cli = read(&[
            signed_in_reply_type("gh-cli"),
            quota_reply(json!({"premium_interactions": snapshot(false, 200, 98.4)})),
        ])
        .unwrap();
        assert_eq!(gh_cli.copilot_sign_in, Some(CopilotSignIn::GhCli));

        let folder = read(&[
            signed_in_reply_type("user"),
            quota_reply(json!({"premium_interactions": snapshot(false, 200, 98.4)})),
        ])
        .unwrap();
        assert_eq!(folder.copilot_sign_in, None);

        let unknown = read(&[
            signed_in_reply_type("future-type"),
            quota_reply(json!({"premium_interactions": snapshot(false, 200, 98.4)})),
        ])
        .unwrap();
        assert_eq!(unknown.copilot_sign_in, None);
    }

    #[test]
    fn a_limited_chat_is_shown_and_completions_are_not() {
        let read = read(&[
            signed_in_reply(),
            quota_reply(json!({
                "completions": snapshot(false, 2000, 10.0),
                "chat": snapshot(false, 50, 40.0),
                // Nothing granted, so there is no share of it to show.
                "premium_interactions": snapshot(false, 0, 0.0),
            })),
        ])
        .unwrap();
        let labels: Vec<_> = read.windows.iter().map(|w| w.label.as_deref()).collect();
        assert_eq!(labels, [Some("Chat")]);
        assert_eq!(read.windows[0].used_percent, 60.0);
    }

    #[test]
    fn a_plan_without_a_limit_says_so_and_one_that_reports_nothing_is_not_unlimited() {
        let unlimited = read(&[
            signed_in_reply(),
            quota_reply(json!({"premium_interactions": snapshot(true, -1, 100.0)})),
        ])
        .unwrap();
        assert_eq!(unlimited.limits, LimitsStatus::Unlimited);
        assert!(unlimited.windows.is_empty());
        assert_eq!(
            read(&[signed_in_reply(), quota_reply(json!({}))])
                .unwrap()
                .copilot_quota_problem,
            Some(UsageProblem::NoLimits)
        );
    }

    #[test]
    fn each_run_logs_into_a_folder_of_its_own() {
        let work = Path::new("work");
        let (first, second) = (log_dir(work), log_dir(work));
        assert_ne!(first, second);
        assert!(first.starts_with(work) && second.starts_with(work));
    }

    #[test]
    fn the_read_asks_the_folders_own_sign_in_and_downloads_nothing() {
        let context = ReadContext {
            program: Path::new("copilot"),
            home: Path::new("home"),
            folder: Some(Path::new("second")),
            work_dir: Path::new("work"),
            timeout: Duration::from_secs(1),
            alerts: None,
        };
        let command = server(&context, Path::new("logs"));
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert!(args.starts_with(&[
            "--headless".into(),
            "--stdio".into(),
            "--no-auto-update".into()
        ]));
        let envs: HashMap<_, _> = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(envs["COPILOT_HOME"], Some("second".into()));
        assert_eq!(envs["COPILOT_AUTO_UPDATE"], Some("false".into()));
        for token in ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
            assert_eq!(envs.get(token), Some(&None), "{token}");
        }
    }

    #[test]
    fn signed_out_unclear_and_unknown_answers_are_told_apart() {
        let signed_out = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
        let refused = json!({"jsonrpc": "2.0", "id": 1, "result": {"authErrors": ["expired"]}});
        let no_method = json!({"jsonrpc": "2.0", "id": 2,
            "error": {"code": -32601, "message": "Unhandled method"}});
        let sign_in =
            |messages: &[Value]| with_server(messages, |context| Copilot.signed_in(context));
        assert_eq!(sign_in(&[signed_in_reply()]), Some(true));
        assert_eq!(sign_in(std::slice::from_ref(&signed_out)), Some(false));
        assert_eq!(sign_in(std::slice::from_ref(&refused)), None);
        assert_eq!(read(&[signed_out]), Err(UsageProblem::SignedOut));
        assert_eq!(read(&[refused]), Err(UsageProblem::Failed));
        assert_eq!(
            read(&[signed_in_reply(), no_method])
                .unwrap()
                .copilot_quota_problem,
            Some(UsageProblem::BadFormat)
        );
    }

    #[test]
    fn malformed_auth_info_never_confirms_a_sign_in() {
        for auth_info in [
            json!({}),
            json!({"type": ""}),
            json!({"type": " "}),
            json!({"type": 42}),
            json!(null),
            json!("gh-cli"),
            json!([]),
        ] {
            let reply = json!({"jsonrpc":"2.0","id":1,"result":{"authInfo":auth_info}});
            assert_eq!(
                with_server(std::slice::from_ref(&reply), |context| Copilot
                    .signed_in(context)),
                None,
                "{auth_info}",
            );
            assert_eq!(read(&[reply]), Err(UsageProblem::Failed), "{auth_info}");
        }
        let reply = json!({"jsonrpc":"2.0","id":1,"result":{
            "authInfo":{"type":"gh-cli"},"authErrors":["expired"]
        }});
        assert_eq!(
            with_server(&[reply], |context| Copilot.signed_in(context)),
            Some(true)
        );
    }

    #[test]
    fn confirmed_sign_in_is_reported_even_when_quota_fails() {
        for (kind, source) in [("gh-cli", Some(CopilotSignIn::GhCli)), ("user", None)] {
            let result = read(&[signed_in_reply_type(kind), quota_reply(json!({}))]).unwrap();
            assert_eq!(result.copilot_sign_in, source);
            assert_eq!(result.copilot_quota_problem, Some(UsageProblem::NoLimits));
        }
    }
}
