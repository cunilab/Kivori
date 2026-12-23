//! Claude Code. Usage comes from `/usage` in print mode, which costs nothing; the structured report
//! is documented as experimental, so anything unexpected is reported rather than guessed.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;

use super::{percent, HookInput, HookSpec, ReadContext, Tool};
use crate::ai::model::{UsageProblem, UsageWindow, WindowKind};
use crate::ai::process::Run;
use crate::ai::sessions::AgentEvent;

/// Variables that would make the read use a credential or server other than the folder's own
/// sign-in (code.claude.com/docs/en/authentication).
const CREDENTIALS: [&str; 13] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
];
/// The only settings a read uses: no hooks or status line, and no skill or command in place of
/// `/usage`, which would be a paid turn.
const SETTINGS_FILE: &str = "read-settings.json";
const SETTINGS: &str = "{\"disableAllHooks\": true, \"skillOverrides\": {\"usage\": \"off\"}}\n";
/// How `/usage` is run. The person's, a project's and any parent folder's settings, skills and
/// commands are not loaded. Should a model turn start all the same, it has no tools and ends after
/// one answer.
const READ_ARGS: [&str; 13] = [
    "-p",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--setting-sources=",
    "--tools=",
    "--max-turns",
    "1",
    "--max-budget-usd",
    "0.01",
    "--settings",
];
/// Background tasks that are agents still working. A left-running shell or monitor is not.
const WORKING_TASKS: [&str; 2] = ["subagent", "workflow"];

const fn hook(event: &'static str, background: bool, timeout_s: u32) -> HookSpec {
    HookSpec {
        event,
        matcher: None,
        background,
        timeout_s,
        since: None,
    }
}

/// Permission prompts, and the forms and pages an MCP server asks for. The last two say that one was
/// answered.
const NOTIFICATIONS: &str = "permission_prompt|elicitation_dialog|elicitation_url_dialog|\
    elicitation_response|elicitation_complete";

const HOOKS: [HookSpec; 10] = [
    hook("UserPromptSubmit", true, 10),
    hook("PermissionRequest", true, 10),
    HookSpec {
        matcher: Some(NOTIFICATIONS),
        ..hook("Notification", true, 10)
    },
    hook("PostToolUse", true, 10),
    hook("PostToolUseFailure", true, 10),
    hook("SubagentStop", true, 10),
    hook("Stop", true, 10),
    HookSpec {
        since: Some((2, 1, 78)),
        ..hook("StopFailure", true, 10)
    },
    // Claude Code ignores `async` here, and a session that is closing does not wait for one.
    HookSpec {
        since: Some((2, 1, 335)),
        ..hook("Interrupt", false, 3)
    },
    hook("SessionEnd", false, 3),
];

pub struct Claude;

impl Tool for Claude {
    fn program(&self) -> &'static str {
        "claude"
    }

    fn hook_file(&self, config_dir: &Path) -> PathBuf {
        config_dir.join("settings.json")
    }

    fn hooks(&self) -> &'static [HookSpec] {
        &HOOKS
    }

    fn event(&self, input: &HookInput) -> Option<AgentEvent> {
        Some(match input.hook_event_name.as_str() {
            "UserPromptSubmit" => AgentEvent::Started,
            "PermissionRequest" => AgentEvent::NeedsYou,
            "Notification" => match input.notification_type.as_deref()? {
                "permission_prompt" => AgentEvent::StillNeedsYou,
                "elicitation_dialog" | "elicitation_url_dialog" => AgentEvent::NeedsYou,
                "elicitation_response" | "elicitation_complete" => AgentEvent::Resumed,
                _ => return None,
            },
            "SubagentStop" => AgentEvent::AgentEnded,
            "PostToolUse" | "PostToolUseFailure" => AgentEvent::Resumed,
            "Stop" => {
                let busy = input.background_tasks.iter().flatten().any(|task| {
                    WORKING_TASKS
                        .iter()
                        .any(|kind| task.kind.eq_ignore_ascii_case(kind))
                });
                if busy {
                    AgentEvent::StillWorking
                } else {
                    AgentEvent::Finished
                }
            }
            "StopFailure" => AgentEvent::Failed,
            "Interrupt" => AgentEvent::Interrupted,
            "SessionEnd" => AgentEvent::Ended,
            _ => return None,
        })
    }

    fn agent<'a>(&self, input: &'a HookInput) -> Option<&'a str> {
        input.agent_id.as_deref()
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        let settings = context.work_dir.join(SETTINGS_FILE);
        std::fs::write(&settings, SETTINGS).map_err(|_| UsageProblem::Failed)?;
        let mut command = context.command("CLAUDE_CONFIG_DIR", &CREDENTIALS);
        command.args(READ_ARGS).arg(&settings);
        let mut run = Run::start(command, context.timeout)?;
        // On standard input, never as an argument: a shell that rewrote `/usage` into a path would
        // turn the read into a paid turn.
        run.send("/usage")?;
        run.close_input();
        let mut lines = Vec::new();
        loop {
            match run.line() {
                Ok(Some(line)) => lines.push(line),
                Ok(None) => break,
                // The tool describes the session before any model turn, so silence means none began.
                Err(problem) if lines.is_empty() => return Err(problem),
                Err(_) => return Err(UsageProblem::CostReported),
            }
        }
        match parse(&lines) {
            // Signing out and a sign-in without plan limits print the same thing.
            Err(UsageProblem::NoLimits) => Err(if signed_out(context) == Some(true) {
                UsageProblem::SignedOut
            } else {
                UsageProblem::NoLimits
            }),
            other => other,
        }
    }
}

/// Asks `claude auth status`. Only the yes or no is read; the rest is dropped.
fn signed_out(context: &ReadContext<'_>) -> Option<bool> {
    let mut command: Command = context.command("CLAUDE_CONFIG_DIR", &CREDENTIALS);
    command.args(["auth", "status", "--json"]);
    let mut run = Run::start(command, context.timeout).ok()?;
    run.close_input();
    let mut text = String::new();
    while let Ok(Some(line)) = run.line() {
        text.push_str(&line);
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
    }
    serde_json::from_str::<Status>(&text)
        .ok()
        .map(|status| !status.logged_in)
}

#[derive(Deserialize)]
struct Limit {
    kind: String,
    percent: f64,
    resets_at: Option<String>,
    #[serde(default)]
    scope: Option<Scope>,
}

#[derive(Deserialize)]
struct Scope {
    #[serde(default)]
    model: Option<Named>,
    #[serde(default)]
    surface: Option<Named>,
}

#[derive(Deserialize)]
struct Named {
    display_name: String,
}

fn window(limit: Limit) -> Option<UsageWindow> {
    let (kind, window_minutes) = match limit.kind.as_str() {
        "session" => (WindowKind::FiveHour, Some(5 * 60)),
        "weekly_all" => (WindowKind::Weekly, Some(7 * 24 * 60)),
        "weekly_scoped" => (WindowKind::Scoped, Some(7 * 24 * 60)),
        _ => (WindowKind::Other, None),
    };
    let label = match kind {
        WindowKind::Scoped => limit
            .scope
            .and_then(|scope| scope.model.or(scope.surface))
            .map(|named| named.display_name),
        WindowKind::Other => Some(limit.kind),
        _ => None,
    }
    .map(|text| text.chars().take(64).collect());
    let resets_at = match limit.resets_at {
        None => None,
        Some(text) => Some(unix_ms(&text)?),
    };
    Some(UsageWindow {
        kind,
        label,
        used_percent: percent(limit.percent)?,
        resets_at,
        window_minutes,
    })
}

/// Reads the stream of JSON lines. `NoLimits` means the run worked but gave no plan limits. A run
/// that printed anything has to end by saying that it cost nothing.
fn parse(lines: &[String]) -> Result<Vec<UsageWindow>, UsageProblem> {
    let mut report = None;
    let mut free = false;
    let mut cost = 0.0_f64;
    for line in lines {
        let Ok(mut value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if value["type"] == "result" {
            let total = value["total_cost_usd"].as_f64();
            free = total.is_some();
            cost = cost.max(total.unwrap_or(0.0));
        }
        if let Some(found) = value.get_mut("usage_report") {
            cost = cost.max(found["session"]["total_cost_usd"].as_f64().unwrap_or(0.0));
            report = Some(found.take());
        }
    }
    if lines.is_empty() {
        return Err(UsageProblem::BadFormat);
    }
    if !free || cost > 0.0 {
        return Err(UsageProblem::CostReported);
    }
    let Some(mut report) = report else {
        return Err(UsageProblem::NoLimits);
    };
    let limits = match report.get_mut("rate_limits") {
        None => return Err(UsageProblem::BadFormat),
        Some(Value::Null) => return Err(UsageProblem::NoLimits),
        Some(rate_limits) => rate_limits
            .get_mut("limits")
            .ok_or(UsageProblem::BadFormat)?
            .take(),
    };
    if limits.is_null() {
        return Err(UsageProblem::NoLimits);
    }
    let limits: Vec<Limit> = serde_json::from_value(limits).map_err(|_| UsageProblem::BadFormat)?;
    if limits.is_empty() {
        return Err(UsageProblem::NoLimits);
    }
    limits
        .into_iter()
        .map(|limit| window(limit).ok_or(UsageProblem::BadFormat))
        .collect()
}

/// Unix milliseconds of an RFC 3339 time such as `2026-12-23T14:00:00.5+07:00`.
fn unix_ms(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let number = |from: usize, len: usize| -> Option<i64> {
        let part = text.get(from..from + len)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let separators = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if separators.iter().any(|&(at, c)| bytes.get(at) != Some(&c))
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
    {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = text.get(19..)?;
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        millis = format!("{:0<3}", &fraction[..digits.min(3)])
            .parse::<i64>()
            .ok()?;
        rest = &fraction[digits..];
    }
    let offset_minutes = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            if rest.len() != 6 || rest.as_bytes()[3] != b':' {
                return None;
            }
            let part = |from: usize| rest.get(from..from + 2)?.parse::<i64>().ok();
            sign * (part(1)? * 60 + part(4)?)
        }
    };
    // Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60;
    u64::try_from(seconds * 1_000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of a real run, with made-up numbers.
    fn run(report: &str, cost: &str) -> Vec<String> {
        vec![
            r#"{"type":"system","subtype":"init"}"#.to_string(),
            format!(r#"{{"type":"assistant","message":{{}}{report}}}"#),
            format!(r#"{{"type":"result","subtype":"success","total_cost_usd":{cost}}}"#),
        ]
    }

    fn report(limits: &str) -> String {
        format!(
            r#","usage_report":{{"session":{{"total_cost_usd":0}},"rate_limits":{{"limits":{limits}}}}}"#
        )
    }

    const LIMITS: &str = r#"[
        {"kind":"session","group":"session","percent":44,"resets_at":"2026-12-23T14:00:00Z","severity":"normal","is_active":true},
        {"kind":"weekly_all","group":"weekly","percent":80.5,"resets_at":"2026-12-27T00:00:00.250+07:00","severity":"warning","is_active":false},
        {"kind":"weekly_scoped","group":"weekly","percent":2,"resets_at":null,"scope":{"model":{"display_name":"Opus"}},"severity":"normal","is_active":false}
    ]"#;

    #[test]
    fn reads_percent_used_and_reset_time_per_window() {
        let windows = parse(&run(&report(&LIMITS.replace('\n', " ")), "0")).unwrap();
        assert_eq!(
            windows,
            [
                UsageWindow {
                    kind: WindowKind::FiveHour,
                    label: None,
                    used_percent: 44.0,
                    resets_at: Some(1_798_034_400_000),
                    window_minutes: Some(300),
                },
                UsageWindow {
                    kind: WindowKind::Weekly,
                    label: None,
                    used_percent: 80.5,
                    resets_at: Some(1_798_304_400_250),
                    window_minutes: Some(10_080),
                },
                UsageWindow {
                    kind: WindowKind::Scoped,
                    label: Some("Opus".to_string()),
                    used_percent: 2.0,
                    resets_at: None,
                    window_minutes: Some(10_080),
                },
            ]
        );
    }

    #[test]
    fn anything_billed_is_reported_whatever_else_it_says() {
        let good = report(&LIMITS.replace('\n', " "));
        assert_eq!(parse(&run(&good, "0.02")), Err(UsageProblem::CostReported));
        let billed = good.replace(r#""total_cost_usd":0"#, r#""total_cost_usd":0.5"#);
        assert_eq!(parse(&run(&billed, "0")), Err(UsageProblem::CostReported));
        assert_eq!(parse(&run("", "0.02")), Err(UsageProblem::CostReported));
    }

    #[test]
    fn a_run_that_does_not_say_it_was_free_counts_as_billed() {
        let good = run(&report(&LIMITS.replace('\n', " ")), "0");
        assert!(parse(&good).is_ok());
        let renamed = good[2].replace("total_cost_usd", "cost");
        let text = good[2].replace(r#""total_cost_usd":0"#, r#""total_cost_usd":"0""#);
        for unsure in [
            vec![good[0].clone(), good[1].clone(), renamed],
            vec![good[0].clone(), good[1].clone(), text],
            // Ended before the result.
            good[..2].to_vec(),
            good[..1].to_vec(),
            vec!["Usage: 44%".to_string()],
        ] {
            assert_eq!(
                parse(&unsure),
                Err(UsageProblem::CostReported),
                "{unsure:?}"
            );
        }
    }

    #[test]
    fn tells_no_limits_from_a_changed_format() {
        for no_limits in [
            String::new(),
            report("null"),
            report("[]"),
            r#","usage_report":{"session":{},"rate_limits":null}"#.to_string(),
        ] {
            assert_eq!(
                parse(&run(&no_limits, "0")),
                Err(UsageProblem::NoLimits),
                "{no_limits}"
            );
        }
        for changed in [
            report(r#"[{"kind":"session","used":4}]"#),
            report(r#"[{"kind":"session","percent":4,"resets_at":"tomorrow"}]"#),
            r#","usage_report":{"session":{}}"#.to_string(),
        ] {
            assert_eq!(
                parse(&run(&changed, "0")),
                Err(UsageProblem::BadFormat),
                "{changed}"
            );
        }
        assert_eq!(parse(&[]), Err(UsageProblem::BadFormat));
    }

    #[test]
    fn reads_times() {
        assert_eq!(unix_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
        assert_eq!(
            unix_ms("2026-12-23T07:00:00-07:00"),
            Some(1_798_034_400_000)
        );
        for bad in [
            "",
            "2026-12-23",
            "2026-13-01T00:00:00Z",
            "2026-12-23T14:00:00",
            "2026-12-23T14:00:00.Z",
            "2026-12-23T14:00:00+0700",
            "２０２６-12-23T14:00:00Z",
        ] {
            assert_eq!(unix_ms(bad), None, "{bad:?}");
        }
    }

    fn input(json: &str) -> HookInput {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn maps_hook_events_and_ignores_prompt_text() {
        let event = |json: &str| Claude.event(&input(json));
        let with = |name: &str, extra: &str| {
            event(&format!(
                r#"{{"hook_event_name":"{name}","session_id":"s"{extra}}}"#
            ))
        };
        use AgentEvent as E;
        assert_eq!(
            with("UserPromptSubmit", r#","prompt":"secret""#),
            Some(E::Started)
        );
        assert_eq!(with("PermissionRequest", ""), Some(E::NeedsYou));
        for (kind, meaning) in [
            ("permission_prompt", Some(E::StillNeedsYou)),
            ("elicitation_dialog", Some(E::NeedsYou)),
            ("elicitation_url_dialog", Some(E::NeedsYou)),
            ("elicitation_response", Some(E::Resumed)),
            ("elicitation_complete", Some(E::Resumed)),
            ("idle_prompt", None),
        ] {
            let extra = format!(r#","notification_type":"{kind}""#);
            assert_eq!(with("Notification", &extra), meaning, "{kind}");
            assert_eq!(
                NOTIFICATIONS.split('|').any(|k| k == kind),
                meaning.is_some()
            );
        }
        assert_eq!(
            with("SubagentStop", r#","agent_id":"a""#),
            Some(E::AgentEnded)
        );
        assert_eq!(with("PostToolUse", ""), Some(E::Resumed));
        assert_eq!(with("PostToolUseFailure", ""), Some(E::Resumed));
        assert_eq!(with("Stop", r#","background_tasks":[]"#), Some(E::Finished));
        assert_eq!(
            with("Stop", r#","background_tasks":null"#),
            Some(E::Finished)
        );
        assert_eq!(
            with("Stop", r#","background_tasks":[{"type":"shell"}]"#),
            Some(E::Finished)
        );
        for kind in ["subagent", "workflow"] {
            assert_eq!(
                with(
                    "Stop",
                    &format!(r#","background_tasks":[{{"type":"{kind}"}}]"#)
                ),
                Some(E::StillWorking)
            );
        }
        assert_eq!(with("StopFailure", ""), Some(E::Failed));
        assert_eq!(with("Interrupt", ""), Some(E::Interrupted));
        assert_eq!(with("SessionEnd", ""), Some(E::Ended));
        assert_eq!(with("PreToolUse", ""), None);
    }

    #[test]
    fn every_hook_added_has_a_meaning() {
        for spec in Claude.hooks() {
            let input = input(&format!(
                r#"{{"hook_event_name":"{}","session_id":"s","notification_type":"permission_prompt"}}"#,
                spec.event
            ));
            assert!(Claude.event(&input).is_some(), "{}", spec.event);
        }
    }

    /// Every way to choose another provider or sign-in that ranks above the folder's own one
    /// (code.claude.com/docs/en/authentication and /env-vars, read for version 2.1.357).
    #[test]
    fn a_read_uses_no_other_provider_or_sign_in() {
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_FEDERATION_RULE_ID",
            "ANTHROPIC_PROFILE",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_ANTHROPIC_AWS",
            "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_MANTLE",
            "CLAUDE_CODE_USE_VERTEX",
        ] {
            assert!(CREDENTIALS.contains(&name), "{name}");
        }
    }
}
