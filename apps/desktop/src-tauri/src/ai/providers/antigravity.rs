//! Antigravity CLI's quota report and named, synchronous hooks.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{command_json, HookInput, HookSpec, ReadContext, Tool, Version, READ_MARKER};
use crate::ai::hooks::{HookError, Target, SUBCOMMAND};
use crate::ai::model::{UsageProblem, UsageWindow, WindowKind};
use crate::ai::sessions::AgentEvent as Event;

pub struct Antigravity;
pub const DISABLE_AUTO_UPDATE: &str = "AGY_CLI_DISABLE_AUTO_UPDATE";

impl Tool for Antigravity {
    fn program(&self) -> &'static str {
        "agy"
    }

    fn hook_file(&self, config_dir: &Path) -> PathBuf {
        config_dir.join("config/hooks.json")
    }

    fn hooks(&self) -> &'static [HookSpec] {
        &[]
    }

    fn read_hook(&self, input: &mut dyn BufRead) -> Option<HookInput> {
        let input: Input = serde_json::from_reader(input).ok()?;
        let child = input
            .root
            .as_ref()
            .filter(|root| !root.is_empty() && **root != input.conversation);
        let event = match input.event.as_str() {
            "PreInvocation" if input.invocation == Some(0) => Event::Started,
            "PreInvocation" => Event::StillWorking,
            "Stop" if input.termination.as_deref() == Some("USER_CANCELED") => {
                if child.is_some() {
                    Event::AgentEnded
                } else {
                    Event::Interrupted
                }
            }
            "Stop" if !input.idle => Event::StillWorking,
            "Stop" if child.is_some() => Event::AgentEnded,
            "Stop" => Event::Finished,
            "PreToolUse" if input.question() => Event::QuestionShown,
            "PostToolUse" if input.question() => Event::QuestionAnswered,
            _ => return None,
        };
        Some(HookInput {
            hook_event_name: input.event,
            session_id: child.cloned().unwrap_or_else(|| input.conversation.clone()),
            agent_id: child.map(|_| input.conversation),
            tool_use_id: input.call.and_then(|call| call.id),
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

    fn minimum_version(&self) -> Option<Version> {
        Some((1, 6, 7))
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        let mut command = Command::new(context.program);
        command
            .args(["usage", "--json"])
            .current_dir(context.work_dir)
            .env(READ_MARKER, "1")
            .env(DISABLE_AUTO_UPDATE, "1")
            .env_remove("GEMINI_API_KEY")
            .env_remove("GOOGLE_API_KEY");
        let report: Report = command_json(command, context, context.timeout)?;
        report.windows()
    }

    fn signed_in(&self, _: &ReadContext<'_>) -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{model::SessionState, sessions::Sessions, wire::QuestionCall};

    #[test]
    fn question_and_denied_tool_follow_the_recorded_hook_order() {
        let mut sessions = Sessions::default();
        for (at, event, tool, expected) in [
            (1, "PreInvocation", "", SessionState::Working),
            (2, "PreToolUse", "ask_question", SessionState::NeedsYou),
            (3, "PostToolUse", "ask_question", SessionState::Working),
            (4, "PreInvocation", "", SessionState::Working),
            (5, "PreToolUse", "run_command", SessionState::Working),
        ] {
            let data = json!({
                "hookEventName": event, "conversationId": "root", "rootConversationId": "root",
                "invocationNum": 0, "toolCall": {"name": tool, "id": "call-01", "args": "private"},
            })
            .to_string();
            if let Some(input) = Antigravity.read_hook(&mut data.as_bytes()) {
                let call = input.tool_use_id.and_then(QuestionCall::new);
                sessions.apply_event(
                    "account",
                    &input.session_id,
                    "",
                    (input.normalized_event.unwrap(), call.as_ref()),
                    at,
                    at,
                );
            }
            assert_eq!(sessions.list()[0].state, expected);
        }
        // The denied ordinary tool emitted no PostToolUse or Stop.
        assert!(sessions.expire(4 + 60 * 60 * 1000));
        assert!(sessions.list().is_empty());
    }

    #[test]
    fn keeps_model_groups_distinct_and_orders_the_tightest_limit_first() {
        let report: Report = serde_json::from_value(json!({"command":{"name":"usage","data":{"groups":[
            {"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":0.8,"reset_time":"2027-01-02T01:13:28Z"}]},
            {"name":"Claude and GPT","buckets":[{"window":"5-hour","remaining_fraction":0.25,"reset_time":"2027-01-02T01:13:28Z"}]}
        ]}}})).unwrap();
        let windows = report.windows().unwrap();
        assert_eq!(windows[0].label.as_deref(), Some("Claude and GPT"));
        assert_eq!(windows[0].used_percent, 75.0);
        assert_eq!(windows[0].window_minutes, Some(300));
        assert_eq!(windows[1].label.as_deref(), Some("Gemini Models"));
        assert_eq!(windows[1].resets_at, Some(1_798_852_408_000));
    }
}

#[derive(Deserialize)]
struct Input {
    #[serde(rename = "hookEventName")]
    event: String,
    #[serde(rename = "conversationId")]
    conversation: String,
    #[serde(rename = "rootConversationId")]
    root: Option<String>,
    #[serde(rename = "invocationNum")]
    invocation: Option<u64>,
    #[serde(rename = "fullyIdle", default)]
    idle: bool,
    #[serde(rename = "terminationReason")]
    termination: Option<String>,
    #[serde(rename = "toolCall")]
    call: Option<Call>,
}

#[derive(Deserialize)]
struct Call {
    name: String,
    id: Option<String>,
}

impl Input {
    fn question(&self) -> bool {
        self.call
            .as_ref()
            .is_some_and(|call| call.name == "ask_question")
    }
}

#[derive(Deserialize)]
struct Report {
    command: Option<UsageCommand>,
}

#[derive(Deserialize)]
struct UsageCommand {
    name: String,
    data: Option<UsageData>,
}

#[derive(Deserialize)]
struct UsageData {
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    name: String,
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    window: String,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

impl Report {
    fn windows(self) -> Result<Vec<UsageWindow>, UsageProblem> {
        let Some(data) = self
            .command
            .filter(|command| command.name == "usage")
            .and_then(|command| command.data)
        else {
            return Err(UsageProblem::NoLimits);
        };
        let mut windows = Vec::new();
        for group in data.groups {
            for bucket in group.buckets {
                let (kind, minutes) = match bucket.window.as_str() {
                    "weekly" => (WindowKind::Weekly, 7 * 24 * 60),
                    "5-hour" | "5_hour" | "five-hour" | "five_hour" | "fiveHour" | "5h" => {
                        (WindowKind::FiveHour, 300)
                    }
                    _ => continue,
                };
                let Some(left) = bucket
                    .remaining_fraction
                    .filter(|left| (0.0..=1.0).contains(left))
                else {
                    continue;
                };
                let resets_at = bucket
                    .reset_time
                    .as_deref()
                    .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
                    .and_then(|time| u64::try_from(time.timestamp_millis()).ok());
                windows.push(UsageWindow {
                    kind,
                    label: Some(group.name.clone()),
                    used_percent: (1.0 - left) * 100.0,
                    resets_at,
                    window_minutes: Some(minutes),
                });
            }
        }
        if windows.is_empty() {
            return Err(UsageProblem::NoLimits);
        }
        windows.sort_by(|a, b| b.used_percent.total_cmp(&a.used_percent));
        Ok(windows)
    }
}

/// A single native shell launch and a tiny executable path that precedes all desktop startup.
pub fn hook_entry(target: &Target, windows: bool) -> Result<Value, HookError> {
    let program = target.program.to_str().ok_or(HookError::Failed)?;
    let endpoint = target.endpoint.to_str().ok_or(HookError::Failed)?;
    let account = &target.account_id;
    let provider = target.provider.token();
    let command = if windows {
        // Expansion by cmd.exe can happen inside quotes. Refuse unrepresentable paths.
        if [program, endpoint]
            .iter()
            .any(|path| path.contains(['%', '!', '"', '\r', '\n']))
        {
            return Err(HookError::Failed);
        }
        // The release EXE has the Windows subsystem. Explicitly wait for it and let cmd
        // return the empty response, including when the forwarder could not start.
        format!(
            r#"if exist "{program}" (start "" /b /wait "{program}" {SUBCOMMAND} {provider} {account} "{endpoint}" >nul 2>nul & echo {{}} & exit /b 0) else (echo {{}} & exit /b 0)"#
        )
    } else {
        let program = super::super::hooks::sh_quote(program);
        let endpoint = super::super::hooks::sh_quote(endpoint);
        format!("if [ -x {program} ]; then {program} {SUBCOMMAND} {provider} {account} {endpoint} 2>/dev/null || printf '%s\\n' '{{}}'; else printf '%s\\n' '{{}}'; fi")
    };
    let handler = json!({"type": "command", "command": command, "timeout": 1});
    let mut entry = Map::new();
    entry.insert("PreInvocation".into(), json!([handler]));
    entry.insert("Stop".into(), json!([handler]));
    for event in ["PreToolUse", "PostToolUse"] {
        entry.insert(
            event.into(),
            json!([{"matcher": "ask_question", "hooks": [handler]}]),
        );
    }
    Ok(Value::Object(entry))
}
