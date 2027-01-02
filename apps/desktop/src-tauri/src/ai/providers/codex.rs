//! Codex. Usage comes from `codex app-server`, a JSON-RPC exchange over its standard streams
//! (developers.openai.com/codex/app-server). Codex runs a hook only once it is trusted, and the same
//! exchange lists the hooks and records that trust; Codex writes its own settings.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{percent, Alerts, HookInput, HookSpec, ReadContext, Tool, TrustRead};
use crate::ai::hooks::{self, ApprovedLine};
use crate::ai::model::{HookTrust, UsageProblem, UsageWindow, WindowKind};
use crate::ai::process::Run;
use crate::ai::sessions::AgentEvent;

/// Variables that would make the read use something other than the folder's own sign-in.
const CREDENTIALS: [&str; 2] = ["OPENAI_API_KEY", "CODEX_API_KEY"];
/// The bucket that limits ordinary Codex use.
const MAIN_LIMIT: &str = "codex";
/// The request numbers of the hook exchange, clear of those of a read.
const LIST: u64 = 10;
const WRITE: u64 = 11;
const LIST_AGAIN: u64 = 12;
const HOOK_TIMEOUT: Duration = Duration::from_secs(5);

const fn hook(event: &'static str, background: bool, timeout_s: u32) -> HookSpec {
    HookSpec {
        event,
        matcher: None,
        background,
        timeout_s,
        since: None,
        kept_when_unknown: false,
    }
}

const QUESTION: &str = "request_user_input";
const ASYNC_QUESTION: &str = "request_user_input_async";

const HOOKS: [HookSpec; 8] = [
    hook("UserPromptSubmit", true, 10),
    HookSpec {
        matcher: Some("^(request_user_input|request_user_input_async)$"),
        // The released source at this version dispatches both built-ins under their bare names.
        since: Some((0, 180, 0)),
        ..hook("PreToolUse", true, 10)
    },
    hook("PermissionRequest", true, 10),
    hook("PostToolUse", true, 10),
    hook("PostModelRequest", true, 10),
    hook("Stop", true, 10),
    // Codex allows these two at most 3 seconds.
    hook("Interrupt", false, 3),
    hook("SessionEnd", false, 3),
];

pub struct Codex;

impl Tool for Codex {
    fn program(&self) -> &'static str {
        "codex"
    }

    fn hook_file(&self, config_dir: &Path) -> PathBuf {
        config_dir.join("hooks.json")
    }

    fn hooks(&self) -> &'static [HookSpec] {
        &HOOKS
    }

    fn event(&self, input: &HookInput) -> Option<AgentEvent> {
        let question = input.tool_name.as_deref() == Some(QUESTION);
        let async_question = input.tool_name.as_deref() == Some(ASYNC_QUESTION);
        Some(match input.hook_event_name.as_str() {
            "UserPromptSubmit" => AgentEvent::Started,
            "PreToolUse" if async_question => AgentEvent::AsyncQuestionShown,
            "PreToolUse" | "PermissionRequest" if question => AgentEvent::QuestionShown,
            "PermissionRequest" => AgentEvent::NeedsYou,
            // The async tool reports that it delivered the question. The reply is a prompt.
            "PostToolUse" if async_question => return None,
            "PostToolUse" if question => AgentEvent::QuestionAnswered,
            "PostToolUse" => AgentEvent::Resumed,
            "PostModelRequest" => match input.status.as_deref() {
                Some("failed") => AgentEvent::Failed,
                Some("completed") => AgentEvent::Recovered,
                _ => return None,
            },
            "Stop" => AgentEvent::Finished,
            "Interrupt" => AgentEvent::Interrupted,
            "SessionEnd" => AgentEvent::Ended,
            _ => return None,
        })
    }

    /// Thread-spawn hooks share the root session ID and carry their own agent ID.
    fn agent<'a>(&self, input: &'a HookInput) -> Option<&'a str> {
        input.agent_id.as_deref()
    }

    fn signed_in(&self, context: &ReadContext<'_>) -> Option<bool> {
        let (_run, account) = start(context).ok()?;
        match account.get("account")? {
            // No account, also where Codex says that it needs none.
            Value::Null => Some(false),
            // Only a kind of sign-in Solmarin knows is proof; any other says nothing clear.
            found => matches!(
                found["type"].as_str(),
                Some("chatgpt" | "apiKey" | "amazonBedrock")
            )
            .then_some(true),
        }
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        let (mut run, account) = start(context)?;
        let usage = sign_in(&account).and_then(|()| {
            match request(&mut run, 3, "account/rateLimits/read", Value::Null)? {
                Ok(result) => parse(result),
                Err(message) if message.contains("authentication required") => {
                    Err(UsageProblem::SignedOut)
                }
                Err(_) => Err(UsageProblem::Failed),
            }
        });
        // After the numbers, so that looking at the lines never costs them.
        if let Some(alerts) = context.alerts {
            run.limit_remaining(HOOK_TIMEOUT);
            alerts.seen.set(
                match check_lines(&mut run, context.work_dir, alerts, false) {
                    Ok(stands) => Some(TrustRead::Known(stands)),
                    Err(UsageProblem::Timeout) => Some(TrustRead::TimedOut),
                    Err(_) => None,
                },
            );
        }
        usage
    }

    fn needs_trust(&self) -> bool {
        true
    }

    fn trust_hooks(&self, context: &ReadContext<'_>) -> HookTrust {
        let Some(alerts) = context.alerts.filter(|alerts| alerts.active()) else {
            return HookTrust::Needed;
        };
        let Ok(mut run) = open(context, HOOK_TIMEOUT.min(context.timeout)) else {
            return HookTrust::Needed;
        };
        check_lines(&mut run, context.work_dir, alerts, true).unwrap_or(HookTrust::Needed)
    }
}

/// Starts the app server and asks which sign-in the folder has. Only the kind of sign-in is read
/// from the answer; it also names the person.
fn start(context: &ReadContext<'_>) -> Result<(Run, Value), UsageProblem> {
    let mut run = open(context, context.timeout)?;
    let account = request(&mut run, 2, "account/read", json!({"refreshToken": false}))?
        .map_err(|_| UsageProblem::Failed)?;
    Ok((run, account))
}

/// Starts the app server for this account's folder.
fn open(context: &ReadContext<'_>, timeout: Duration) -> Result<Run, UsageProblem> {
    let mut command = context.command("CODEX_HOME", &CREDENTIALS);
    command.arg("app-server");
    let mut run = Run::start(command, context.home, timeout)?;
    request(
        &mut run,
        1,
        "initialize",
        json!({"clientInfo": {
            "name": "solmarin",
            "title": "Solmarin",
            "version": env!("CARGO_PKG_VERSION"),
        }}),
    )?
    .map_err(|_| UsageProblem::Failed)?;
    run.send(&json!({"method": "initialized"}).to_string())?;
    Ok(run)
}

/// One of Solmarin's lines as Codex lists it.
struct Listed {
    key: String,
    hash: Option<String>,
    status: Option<String>,
    enabled: bool,
}

impl Listed {
    fn waits(&self) -> bool {
        self.enabled && !matches!(self.status.as_deref(), Some("trusted" | "managed"))
    }
}

/// Solmarin's own entries in Codex's list: those with a command it wrote, from this account's own
/// file. `None` unless they are exactly the lines written, each once and under its event.
fn own_lines(listed: &Value, alerts: &Alerts) -> Option<Vec<Listed>> {
    let file = &alerts.approved.path;
    let mut keys = std::collections::HashSet::new();
    let mut found: Vec<(&str, Listed)> = Vec::new();
    for folder in listed["data"].as_array()? {
        for hook in folder["hooks"].as_array()? {
            let (Some(command), Some(source)) =
                (hook["command"].as_str(), hook["sourcePath"].as_str())
            else {
                continue;
            };
            if !alerts
                .approved
                .lines
                .iter()
                .any(|line| line.command == command)
                || std::fs::canonicalize(source)
                    .ok()
                    .map(hooks::plain)
                    .as_ref()
                    != Some(file)
            {
                continue;
            }
            let key = hook["key"].as_str()?;
            let event = hook["eventName"].as_str()?;
            let expected =
                alerts.approved.lines.iter().find(|line| {
                    line.event.eq_ignore_ascii_case(event) && line.command == command
                })?;
            if !matches_listed(hook, key, file, expected) {
                return None;
            }
            // The same entry is listed again for each folder asked about.
            if !keys.insert(key.to_string()) {
                continue;
            }
            let entry = Listed {
                key: key.to_string(),
                hash: hook["currentHash"].as_str().map(str::to_string),
                status: hook["trustStatus"].as_str().map(str::to_string),
                enabled: hook["enabled"].as_bool()?,
            };
            found.push((event, entry));
        }
    }
    let exact = found.len() == alerts.approved.lines.len()
        && alerts.approved.lines.iter().all(|expected| {
            found
                .iter()
                .filter(|(event, _)| expected.event.eq_ignore_ascii_case(event))
                .count()
                == 1
        });
    exact.then(|| found.into_iter().map(|(_, entry)| entry).collect())
}

fn matches_listed(hook: &Value, key: &str, file: &Path, expected: &ApprovedLine) -> bool {
    let label = match expected.event {
        "UserPromptSubmit" => "user_prompt_submit",
        "PreToolUse" => "pre_tool_use",
        "PermissionRequest" => "permission_request",
        "PostToolUse" => "post_tool_use",
        "PostModelRequest" => "post_model_request",
        "Stop" => "stop",
        "Interrupt" => "interrupt",
        "SessionEnd" => "session_end",
        _ => return false,
    };
    let suffix = format!(
        ":{label}:{}:{}",
        expected.group_index, expected.handler_index
    );
    let source = key
        .strip_suffix(&suffix)
        .and_then(|path| std::fs::canonicalize(path).ok())
        .map(hooks::plain);
    source.as_deref() == Some(file)
        && [
            ("handlerType", json!("command")),
            ("async", json!(expected.background)),
            ("matcher", json!(expected.matcher)),
            ("timeoutSec", json!(expected.timeout_s)),
            ("statusMessage", Value::Null),
            ("additionalContextLimit", Value::Null),
        ]
        .into_iter()
        .all(|(field, value)| hook.get(field).is_none_or(|listed| *listed == value))
}

fn list_hooks(run: &mut Run, id: u64, folder: &Path) -> Result<Value, UsageProblem> {
    request(run, id, "hooks/list", json!({"cwds": [folder]}))?.map_err(|_| UsageProblem::Failed)
}

/// How Solmarin's lines stand, after trusting those that wait for it when `trust` is set. A line the
/// person switched off is left as it is.
fn check_lines(
    run: &mut Run,
    folder: &Path,
    alerts: &Alerts,
    trust: bool,
) -> Result<HookTrust, UsageProblem> {
    if !alerts.active()
        || (trust && hooks::approval(&alerts.target).as_ref() != Some(&alerts.approved))
    {
        return Ok(HookTrust::Needed);
    }
    let Some(mut lines) = own_lines(&list_hooks(run, LIST, folder)?, alerts) else {
        return Ok(HookTrust::Needed);
    };
    if hooks::approval(&alerts.target).as_ref() != Some(&alerts.approved) {
        return Ok(HookTrust::Needed);
    }
    // A version that gives no hash or status cannot be told to trust a line.
    if lines.iter().any(|l| l.hash.is_none() || l.status.is_none()) {
        return Ok(HookTrust::Needed);
    }
    let new: Map<String, Value> = lines
        .iter()
        .filter(|line| trust && line.waits())
        .map(|line| (line.key.clone(), json!({"trusted_hash": line.hash})))
        .collect();
    if !new.is_empty() {
        // Whatever it answers, the list after it is what counts.
        let edit = json!({"keyPath": "hooks.state", "value": new, "mergeStrategy": "upsert"});
        let params = json!({"edits": [edit], "reloadUserConfig": true});
        {
            // Listening for Codex can be slow. Serialize only the actual settings edit.
            let _writer = alerts.guard.as_ref().map(|guard| {
                guard
                    .writer
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            });
            if !alerts.active()
                || hooks::approval(&alerts.target).as_ref() != Some(&alerts.approved)
            {
                return Ok(HookTrust::Needed);
            }
            let _ = request(run, WRITE, "config/batchWrite", params)?;
        }
        if !alerts.active() {
            return Ok(HookTrust::Needed);
        }
        match own_lines(&list_hooks(run, LIST_AGAIN, folder)?, alerts) {
            Some(after) => lines = after,
            None => return Ok(HookTrust::Needed),
        }
        if hooks::approval(&alerts.target).as_ref() != Some(&alerts.approved) {
            return Ok(HookTrust::Needed);
        }
    }
    Ok(if lines.iter().any(Listed::waits) {
        HookTrust::Needed
    } else if lines.iter().any(|line| !line.enabled) {
        HookTrust::Off
    } else {
        HookTrust::Trusted
    })
}

/// Sends one request and waits for its answer: `Err` holds the tool's error message.
fn request(
    run: &mut Run,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Result<Value, String>, UsageProblem> {
    let mut message = json!({"method": method, "id": id});
    if !params.is_null() {
        message["params"] = params;
    }
    run.send(&message.to_string())?;
    let mut answered_something = false;
    loop {
        let Some(line) = run.line()? else {
            return Err(if answered_something {
                UsageProblem::Failed
            } else {
                UsageProblem::BadFormat
            });
        };
        let Ok(mut reply) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        answered_something = true;
        // A request from the server has an id too, and a method; an answer has no method.
        if reply["id"] != id || reply.get("method").is_some() {
            continue;
        }
        if let Some(error) = reply.get("error") {
            return Ok(Err(error["message"]
                .as_str()
                .unwrap_or_default()
                .to_string()));
        }
        return match reply.get_mut("result") {
            Some(result) => Ok(Ok(result.take())),
            None => Err(UsageProblem::BadFormat),
        };
    }
}

/// Whether this sign-in has plan limits to read at all.
fn sign_in(account: &Value) -> Result<(), UsageProblem> {
    let needs_sign_in = account["requiresOpenaiAuth"]
        .as_bool()
        .ok_or(UsageProblem::BadFormat)?;
    match account.get("account").ok_or(UsageProblem::BadFormat)? {
        Value::Null if needs_sign_in => Err(UsageProblem::SignedOut),
        Value::Null => Err(UsageProblem::NoLimits),
        found => match found["type"].as_str() {
            Some("apiKey" | "amazonBedrock") => Err(UsageProblem::NoLimits),
            Some(_) => Ok(()),
            None => Err(UsageProblem::BadFormat),
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    rate_limits: Bucket,
    #[serde(default)]
    rate_limits_by_limit_id: Option<std::collections::BTreeMap<String, Bucket>>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Bucket {
    #[serde(default)]
    limit_name: Option<String>,
    primary: Option<Limit>,
    #[serde(default)]
    secondary: Option<Limit>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Limit {
    used_percent: f64,
    #[serde(default)]
    window_duration_mins: Option<u32>,
    /// Unix seconds.
    #[serde(default)]
    resets_at: Option<u64>,
}

fn window(limit: &Limit, scope: Option<&str>) -> Option<UsageWindow> {
    let kind = match (scope, limit.window_duration_mins) {
        (Some(_), _) => WindowKind::Scoped,
        (None, Some(300)) => WindowKind::FiveHour,
        (None, Some(10_080)) => WindowKind::Weekly,
        (None, _) => WindowKind::Other,
    };
    Some(UsageWindow {
        kind,
        label: scope.map(|name| name.chars().take(64).collect()),
        used_percent: percent(limit.used_percent)?,
        resets_at: limit
            .resets_at
            .and_then(|seconds| seconds.checked_mul(1_000)),
        window_minutes: limit.window_duration_mins,
    })
}

fn parse(result: Value) -> Result<Vec<UsageWindow>, UsageProblem> {
    let response: Response = serde_json::from_value(result).map_err(|_| UsageProblem::BadFormat)?;
    let mut others = response.rate_limits_by_limit_id.unwrap_or_default();
    let main = others.remove(MAIN_LIMIT).unwrap_or(response.rate_limits);
    let mut windows = Vec::new();
    let mut add = |bucket: &Bucket, scope: Option<&str>| {
        for limit in [&bucket.primary, &bucket.secondary].into_iter().flatten() {
            windows.push(window(limit, scope).ok_or(UsageProblem::BadFormat)?);
        }
        Ok::<(), UsageProblem>(())
    };
    add(&main, None)?;
    for (id, bucket) in &others {
        add(bucket, Some(bucket.limit_name.as_deref().unwrap_or(id)))?;
    }
    if windows.is_empty() {
        return Err(UsageProblem::NoLimits);
    }
    Ok(windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_per_limit_view_and_names_narrower_limits() {
        let windows = parse(json!({
            "rateLimits": {"limitId": "codex", "primary": {"usedPercent": 99}},
            "rateLimitsByLimitId": {
                "codex": {
                    "limitName": null,
                    "primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1_730_947_200},
                    "secondary": {"usedPercent": 60, "windowDurationMins": 10_080, "resetsAt": 1_730_950_800},
                },
                "codex_other": {
                    "limitName": "codex_other",
                    "primary": {"usedPercent": 42, "windowDurationMins": 60, "resetsAt": null},
                },
            },
        }))
        .unwrap();
        let seen: Vec<_> = windows
            .iter()
            .map(|w| (w.kind, w.label.as_deref(), w.used_percent, w.resets_at))
            .collect();
        assert_eq!(
            seen,
            [
                (WindowKind::FiveHour, None, 25.0, Some(1_730_947_200_000)),
                (WindowKind::Weekly, None, 60.0, Some(1_730_950_800_000)),
                (WindowKind::Scoped, Some("codex_other"), 42.0, None),
            ]
        );
    }

    #[test]
    fn falls_back_to_the_single_view_and_reports_what_is_missing() {
        let one = parse(json!({"rateLimits": {
            "primary": {"usedPercent": 31, "windowDurationMins": 15}, "secondary": null
        }}))
        .unwrap();
        assert_eq!(
            (one[0].kind, one[0].used_percent),
            (WindowKind::Other, 31.0)
        );
        assert_eq!(
            parse(json!({"rateLimits": {"primary": null}})),
            Err(UsageProblem::NoLimits)
        );
        for changed in [json!({}), json!({"rateLimits": {"primary": {"used": 1}}})] {
            assert_eq!(parse(changed), Err(UsageProblem::BadFormat));
        }
    }

    #[test]
    fn tells_signed_out_from_a_sign_in_without_limits() {
        let read = |account: Value, needs: bool| {
            sign_in(&json!({"account": account, "requiresOpenaiAuth": needs}))
        };
        assert_eq!(read(Value::Null, true), Err(UsageProblem::SignedOut));
        assert_eq!(read(Value::Null, false), Err(UsageProblem::NoLimits));
        assert_eq!(
            read(json!({"type": "apiKey"}), true),
            Err(UsageProblem::NoLimits)
        );
        assert_eq!(read(json!({"type": "chatgpt"}), true), Ok(()));
        assert_eq!(sign_in(&json!({})), Err(UsageProblem::BadFormat));
        // Only an explicit null is "no sign-in"; a reply that leaves it out says nothing.
        for needs in [true, false] {
            let without = json!({"requiresOpenaiAuth": needs});
            assert_eq!(sign_in(&without), Err(UsageProblem::BadFormat), "{needs}");
        }
    }

    #[test]
    fn maps_hook_events() {
        let event = |name: &str, status: Option<&str>| {
            Codex.event(&HookInput {
                hook_event_name: name.to_string(),
                session_id: "s".to_string(),
                agent_id: None,
                notification_type: None,
                tool_use_id: None,
                tool_name: (name == "PreToolUse" && status == Some("question"))
                    .then(|| QUESTION.to_string()),
                status: status.map(str::to_string),
                background_tasks: None,
                normalized_event: None,
            })
        };
        use AgentEvent as E;
        assert_eq!(event("UserPromptSubmit", None), Some(E::Started));
        assert_eq!(event("PermissionRequest", None), Some(E::NeedsYou));
        assert_eq!(event("PostToolUse", None), Some(E::Resumed));
        assert_eq!(event("PostModelRequest", Some("failed")), Some(E::Failed));
        assert_eq!(
            event("PostModelRequest", Some("completed")),
            Some(E::Recovered)
        );
        assert_eq!(event("PostModelRequest", Some("cancelled")), None);
        assert_eq!(event("Stop", None), Some(E::Finished));
        assert_eq!(event("Interrupt", None), Some(E::Interrupted));
        assert_eq!(event("SessionEnd", None), Some(E::Ended));
        assert_eq!(event("PreToolUse", None), None);
        for spec in Codex.hooks() {
            let status = match spec.event {
                "PostModelRequest" => Some("failed"),
                "PreToolUse" => Some("question"),
                _ => None,
            };
            assert!(event(spec.event, status).is_some(), "{}", spec.event);
        }
    }
}
