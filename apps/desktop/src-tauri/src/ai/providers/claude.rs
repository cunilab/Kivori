//! Claude Code. Usage comes from `/usage` in print mode, which normally costs nothing. Print mode can
//! also call the model, so every run is capped at 0.01 USD, by Claude Code's own estimate, and checked
//! afterwards. The structured report is documented as experimental, so anything unexpected is reported
//! rather than guessed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::{percent, HookInput, HookSpec, ReadContext, Tool, Version};
use crate::ai::model::{UsageProblem, UsageWindow, WindowKind};
use crate::ai::process::Run;
use crate::ai::sessions::AgentEvent;

/// Variables that would make the read use a credential or server other than the folder's own
/// sign-in (code.claude.com/docs/en/authentication).
pub(super) const CREDENTIALS: [&str; 14] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    // Another folder of sign-in profiles, one of which would outrank the account's own sign-in.
    "ANTHROPIC_CONFIG_DIR",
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
const SETTINGS: &str = "{\"disableAllHooks\": true, \"skillOverrides\": {\"usage\": \"off\"}}\n";
/// How `/usage` is run. The person's, a project's and any parent folder's settings, skills and
/// commands are not loaded. Should a model turn start all the same, it has no tools and ends after
/// one answer.
pub(super) const READ_ARGS: [&str; 13] = [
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
/// Makes Claude Code print lines about the session's state, also before `init`, so a read does not
/// pass it on.
const SESSION_EVENTS: &str = "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS";
/// The `system` lines Claude Code can print before `init`, while it is still starting.
const STARTUP_LINES: [&str; 5] = [
    "session_state_changed",
    "hook_started",
    "hook_progress",
    "hook_response",
    "plugin_install",
];
/// Part of the note Claude Code prints when it cannot get new numbers and shows ones it saved up to
/// an hour before. The report itself says nothing about their age, so this depends on the tool's
/// wording.
const SAVED_NUMBERS: &str = "last-known usage";
/// Background tasks that are agents still working. A left-running shell or monitor is not.
const WORKING_TASKS: [&str; 2] = ["subagent", "workflow"];

/// The oldest Claude Code alerts are made for.
const OLDEST: Version = (2, 1, 78);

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

/// Permission prompts, and the forms and pages an MCP server asks for. The last two say that one was
/// answered.
const NOTIFICATIONS: &str = "permission_prompt|elicitation_dialog|elicitation_url_dialog|\
    elicitation_response|elicitation_complete";
const QUESTIONS: &str = "^(AskUserQuestion|ExitPlanMode)$";

const HOOKS: [HookSpec; 11] = [
    hook("UserPromptSubmit", true, 10),
    HookSpec {
        matcher: Some(QUESTIONS),
        ..hook("PreToolUse", true, 10)
    },
    hook("PermissionRequest", true, 10),
    HookSpec {
        matcher: Some(NOTIFICATIONS),
        ..hook("Notification", true, 10)
    },
    hook("PostToolUse", true, 10),
    hook("PostToolUseFailure", true, 10),
    hook("SubagentStop", true, 10),
    hook("Stop", true, 10),
    // Left out only for a version known to be older.
    HookSpec {
        since: Some(OLDEST),
        kept_when_unknown: true,
        ..hook("StopFailure", true, 10)
    },
    // Claude Code ignores `async` here, and a session that is closing does not wait for one.
    HookSpec {
        since: Some((2, 1, 335)),
        ..hook("Interrupt", false, 3)
    },
    hook("SessionEnd", false, 3),
];

/// The settings file of one read. No other read writes it, so none sees it half-written, and it is
/// removed when the read ends.
struct ReadSettings(PathBuf);

impl ReadSettings {
    fn write(folder: &Path) -> std::io::Result<Self> {
        static READS: AtomicU64 = AtomicU64::new(0);
        let read = READS.fetch_add(1, Ordering::Relaxed);
        let file = Self(folder.join(format!("read-settings-{}-{read}.json", std::process::id())));
        std::fs::write(&file.0, SETTINGS)?;
        Ok(file)
    }
}

impl Drop for ReadSettings {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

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

    fn minimum_version(&self) -> Option<Version> {
        Some(OLDEST)
    }

    fn event(&self, input: &HookInput) -> Option<AgentEvent> {
        let question = matches!(
            input.tool_name.as_deref(),
            Some("AskUserQuestion" | "ExitPlanMode")
        );
        Some(match input.hook_event_name.as_str() {
            "UserPromptSubmit" => AgentEvent::Started,
            "PreToolUse" | "PermissionRequest" if question => AgentEvent::QuestionShown,
            "PermissionRequest" => AgentEvent::NeedsYou,
            "Notification" => match input.notification_type.as_deref()? {
                "permission_prompt" => AgentEvent::StillNeedsYou,
                "elicitation_dialog" | "elicitation_url_dialog" => AgentEvent::FormShown,
                "elicitation_response" | "elicitation_complete" => AgentEvent::FormAnswered,
                _ => return None,
            },
            "SubagentStop" => AgentEvent::AgentEnded,
            "PostToolUse" | "PostToolUseFailure" if question => AgentEvent::QuestionAnswered,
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

    fn signed_in(&self, context: &ReadContext<'_>) -> Option<bool> {
        signed_out(context, context.timeout).map(|signed_out| !signed_out)
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        let settings = ReadSettings::write(context.work_dir).map_err(|_| UsageProblem::Failed)?;
        let mut command = command(context);
        command.args(READ_ARGS).arg(&settings.0);
        let started = Instant::now();
        let mut run = Run::start(command, context.home, context.timeout)?;
        // On standard input, never as an argument: a shell that rewrote `/usage` into a path would
        // turn the read into a paid turn.
        run.send("/usage")?;
        run.close_input();
        let mut lines = Vec::new();
        let cut = loop {
            match run.line() {
                Ok(Some(line)) => lines.push(line),
                Ok(None) => break None,
                Err(problem) => break Some(problem),
            }
        };
        match parse(&lines, cut) {
            // Signing out and a sign-in without plan limits print the same thing. Asking which it
            // is shares the read's time.
            Err(UsageProblem::NoLimits) => {
                let left = context.timeout.saturating_sub(started.elapsed());
                Err(
                    if !left.is_zero() && signed_out(context, left) == Some(true) {
                        UsageProblem::SignedOut
                    } else {
                        UsageProblem::NoLimits
                    },
                )
            }
            other => other,
        }
    }
}

/// Claude Code set up to read this account.
fn command(context: &ReadContext<'_>) -> Command {
    let mut command = context.command("CLAUDE_CONFIG_DIR", &CREDENTIALS);
    command.env_remove(SESSION_EVENTS);
    command
}

/// Asks `claude auth status`. Only the yes or no is read; the rest is dropped.
fn signed_out(context: &ReadContext<'_>, timeout: Duration) -> Option<bool> {
    let mut command = command(context);
    command.args(["auth", "status", "--json"]);
    let mut run = Run::start(command, context.home, timeout).ok()?;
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

/// What the lines of one run show. The fields that tell one `/usage` from another are not in the
/// public docs, so a missing one proves nothing.
#[derive(Default)]
struct Shown {
    /// The result line came.
    ended: bool,
    /// Something says money was spent, or a result does not say that none was.
    billed: bool,
    /// A result does not say that no model turn ran.
    turned: bool,
    /// The run says that the built-in `/usage` ran.
    built_in: bool,
    /// The first line lists `usage` as a command and no skill of that name. A command file in its
    /// place would look the same; the read's settings keep the person's and any folder's out.
    not_replaced: bool,
    /// The run says that its numbers are saved ones.
    saved: bool,
    report: Option<Value>,
}

fn look(lines: &[String]) -> Shown {
    let mut shown = Shown::default();
    for line in lines {
        shown.saved |= line.contains(SAVED_NUMBERS);
        let Ok(mut value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if value["type"] == "result" {
            shown.ended = true;
            shown.billed |= value["total_cost_usd"].as_f64() != Some(0.0);
            shown.turned |= value["num_turns"].as_u64() != Some(0);
        }
        if value["type"] == "system" && value["subtype"] == "init" {
            let lists = |key: &str| {
                let names = value[key].as_array()?;
                Some(names.iter().any(|name| name == "usage"))
            };
            shown.not_replaced =
                lists("slash_commands") == Some(true) && lists("skills") == Some(false);
        }
        shown.built_in |= value["local_command_run"]["command"] == "usage";
        if let Some(found) = value.get_mut("usage_report") {
            let cost = found["session"]["total_cost_usd"].as_f64();
            shown.billed |= cost.is_some_and(|cost| cost != 0.0);
            shown.report = Some(found.take());
        }
    }
    shown
}

/// Whether this line only says that Claude Code is still starting.
fn starting(line: &str) -> bool {
    serde_json::from_str::<Value>(line.trim()).is_ok_and(|value| {
        value["type"] == "system"
            && value["subtype"]
                .as_str()
                .is_some_and(|subtype| STARTUP_LINES.contains(&subtype))
    })
}

/// Judges a run by what it printed. `cut` says why reading stopped before the tool closed its
/// output. `NoLimits` means the run worked but gave no plan limits.
///
/// A run counts as free only when its result states a cost of exactly zero and either states no model
/// turn or says that the built-in command ran.
fn parse(lines: &[String], cut: Option<UsageProblem>) -> Result<Vec<UsageWindow>, UsageProblem> {
    if lines.iter().all(|line| line.trim().is_empty()) {
        return Err(UsageProblem::NoAnswer);
    }
    let shown = look(lines);
    // Cut while still starting: no turn had begun, so this tells no more than silence.
    let started_only = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .all(|line| starting(line));
    if cut.is_some() && started_only && !shown.billed {
        return Err(UsageProblem::NoAnswer);
    }
    if !shown.ended {
        // A slow or offline computer gets this far. Anything else may be a turn under way.
        return Err(if !shown.billed && (shown.built_in || shown.not_replaced) {
            cut.unwrap_or(UsageProblem::Failed)
        } else {
            UsageProblem::CostReported
        });
    }
    if shown.billed || (shown.turned && !shown.built_in) {
        return Err(UsageProblem::CostReported);
    }
    // Not a new reading: the one before stays, with its own time.
    if shown.saved {
        return Err(UsageProblem::Failed);
    }
    let Some(mut report) = shown.report else {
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

    /// The first line of a run, naming its commands and skills.
    fn init(commands: &str, skills: &str) -> String {
        format!(
            r#"{{"type":"system","subtype":"init","slash_commands":[{commands}],"skills":[{skills}]}}"#
        )
    }

    /// The line the built-in command prints, with or without its report.
    fn answer(report: &str) -> String {
        format!(
            r#"{{"type":"assistant","message":{{}},"local_command_run":{{"command":"usage","args":""}}{report}}}"#
        )
    }

    fn result(cost: &str, turns: &str) -> String {
        format!(
            r#"{{"type":"result","subtype":"success","total_cost_usd":{cost},"num_turns":{turns}}}"#
        )
    }

    /// The shape of a real run, with made-up numbers.
    fn run(report: &str, cost: &str) -> Vec<String> {
        vec![init(r#""usage""#, ""), answer(report), result(cost, "0")]
    }

    fn judged(lines: &[String]) -> Result<Vec<UsageWindow>, UsageProblem> {
        parse(lines, None)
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
        let windows = judged(&run(&report(&LIMITS.replace('\n', " ")), "0")).unwrap();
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
        for cost in ["0.02", "-0.02"] {
            assert_eq!(
                judged(&run(&good, cost)),
                Err(UsageProblem::CostReported),
                "{cost}"
            );
        }
        let billed = good.replace(r#""total_cost_usd":0"#, r#""total_cost_usd":0.5"#);
        assert_eq!(judged(&run(&billed, "0")), Err(UsageProblem::CostReported));
        // Before any result, too.
        assert_eq!(
            judged(&run(&billed, "0")[..2]),
            Err(UsageProblem::CostReported)
        );
        assert_eq!(judged(&run("", "0.02")), Err(UsageProblem::CostReported));
    }

    #[test]
    fn a_result_that_does_not_say_it_was_free_counts_as_billed() {
        let good = run(&report(&LIMITS.replace('\n', " ")), "0");
        assert!(judged(&good).is_ok());
        let renamed = good[2].replace("total_cost_usd", "cost");
        let text = good[2].replace(r#""total_cost_usd":0"#, r#""total_cost_usd":"0""#);
        for result in [renamed, text] {
            let unsure = vec![good[0].clone(), good[1].clone(), result];
            assert_eq!(
                judged(&unsure),
                Err(UsageProblem::CostReported),
                "{unsure:?}"
            );
        }
    }

    #[test]
    fn a_result_is_free_only_for_the_built_in_command() {
        let good = run(&report(&LIMITS.replace('\n', " ")), "0");
        // The same line without the run saying so itself, or saying it of another command.
        let unmarked = good[1].replace("local_command_run", "other");
        let another = good[1].replace(r#":"usage","#, r#":"other","#);
        for (answer, turns, free) in [
            (&good[1], "0", true),
            (&good[1], "1", true),
            (&unmarked, "0", true),
            (&unmarked, "1", false),
            (&unmarked, "null", false),
            (&another, "1", false),
        ] {
            let lines = vec![good[0].clone(), answer.clone(), result("0", turns)];
            assert_eq!(judged(&lines).is_ok(), free, "{lines:?}");
            if !free {
                assert_eq!(judged(&lines), Err(UsageProblem::CostReported));
            }
        }
    }

    #[test]
    fn saved_numbers_are_not_a_new_reading() {
        let good = run(&report(&LIMITS.replace('\n', " ")), "0");
        let note = "Showing last-known usage (12 minutes old)";
        let in_answer = good[1].replace(
            r#""message":{}"#,
            &format!(r#""message":{{"content":[{{"type":"text","text":"{note}"}}]}}"#),
        );
        let in_result = good[2].replace(r#"{"type""#, &format!(r#"{{"result":"{note}","type""#));
        for (at, line) in [(1, in_answer), (2, in_result)] {
            let mut lines = good.clone();
            lines[at] = line;
            assert_eq!(judged(&lines), Err(UsageProblem::Failed), "{lines:?}");
        }
    }

    #[test]
    fn without_a_result_only_the_built_in_command_is_tried_again() {
        let cut = Some(UsageProblem::Timeout);
        // It ran, or nothing took its place: a slow or offline computer.
        for lines in [
            vec![init(r#""usage""#, "")],
            vec![init(r#""usage""#, r#""other""#)],
            vec![answer("")],
            vec![init("", ""), answer("")],
        ] {
            assert_eq!(parse(&lines, cut), Err(UsageProblem::Timeout), "{lines:?}");
            assert_eq!(parse(&lines, None), Err(UsageProblem::Failed), "{lines:?}");
        }
        // Something took its place, or there is no telling.
        for line in [
            init(r#""usage""#, r#""usage""#),
            init("", ""),
            r#"{"type":"system","subtype":"init"}"#.to_string(),
            r#"{"type":"system","subtype":"init","slash_commands":["usage"]}"#.to_string(),
            "Usage: 44%".to_string(),
        ] {
            assert_eq!(
                parse(std::slice::from_ref(&line), cut),
                Err(UsageProblem::CostReported),
                "{line}"
            );
        }
    }

    /// What Claude Code can print before `init`, while it is still starting.
    const STARTUP: [&str; 5] = [
        "session_state_changed",
        "hook_started",
        "hook_progress",
        "hook_response",
        "plugin_install",
    ];

    #[test]
    fn a_run_cut_while_claude_code_was_still_starting_gave_no_answer() {
        let line = |subtype: &str| format!(r#"{{"type":"system","subtype":"{subtype}"}}"#);
        let cut = Some(UsageProblem::Timeout);
        let all: Vec<String> = STARTUP.into_iter().map(line).collect();
        let mut runs: Vec<Vec<String>> = all.iter().map(|one| vec![one.clone()]).collect();
        runs.push(all.clone());
        runs.push([vec!["\r\n".to_string()], all].concat());
        for started in &runs {
            assert_eq!(
                parse(started, cut),
                Err(UsageProblem::NoAnswer),
                "{started:?}"
            );
            // Not cut: the tool ended by itself without a result.
            assert_eq!(
                parse(started, None),
                Err(UsageProblem::CostReported),
                "{started:?}"
            );
            for more in [
                line("something_new"),
                r#"{"type":"assistant","message":{}}"#.to_string(),
                r#"{"type":"stream_event","subtype":"hook_started"}"#.to_string(),
                init(r#""usage""#, r#""usage""#),
                init("", ""),
                "Usage: 44%".to_string(),
                r#"{"type":"system","subtype":"hook_resp"#.to_string(),
                r#"{"type":"system","subtype":"hook_response","usage_report":{"session":{"total_cost_usd":0.5}}}"#
                    .to_string(),
            ] {
                let lines = [started.clone(), vec![more]].concat();
                assert_eq!(
                    parse(&lines, cut),
                    Err(UsageProblem::CostReported),
                    "{lines:?}"
                );
            }
            // The run went on as usual.
            let lines = [started.clone(), vec![init(r#""usage""#, "")]].concat();
            assert_eq!(parse(&lines, cut), Err(UsageProblem::Timeout), "{lines:?}");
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
                judged(&run(&no_limits, "0")),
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
                judged(&run(&changed, "0")),
                Err(UsageProblem::BadFormat),
                "{changed}"
            );
        }
        assert_eq!(judged(&[]), Err(UsageProblem::NoAnswer));
        assert_eq!(
            parse(&["\r\n".to_string()], Some(UsageProblem::Timeout)),
            Err(UsageProblem::NoAnswer)
        );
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
    fn a_question_waits_without_a_permission_prompt() {
        let question = input(
            r#"{"hook_event_name":"PreToolUse","session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":["private"]}}"#,
        );
        assert_eq!(Claude.event(&question), Some(AgentEvent::QuestionShown));
        assert_eq!(
            Claude.event(&input(
                r#"{"hook_event_name":"PreToolUse","session_id":"s","tool_name":"Bash"}"#
            )),
            None
        );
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
            ("elicitation_dialog", Some(E::FormShown)),
            ("elicitation_url_dialog", Some(E::FormShown)),
            ("elicitation_response", Some(E::FormAnswered)),
            ("elicitation_complete", Some(E::FormAnswered)),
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
                r#"{{"hook_event_name":"{}","session_id":"s","notification_type":"permission_prompt","tool_name":"AskUserQuestion"}}"#,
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
            "ANTHROPIC_CONFIG_DIR",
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
