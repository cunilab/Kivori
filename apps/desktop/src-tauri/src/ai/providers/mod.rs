//! What differs between AI tools: how usage is read, which hooks report events and what they mean.
//! A new provider is one new file here, one [`Provider`] variant and one line in [`tool`].

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod opencode;

use std::cell::Cell;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;

use super::model::{HookTrust, Provider, UsageProblem, UsageRead, UsageWindow};
use super::process::Run;
use super::sessions::AgentEvent;

/// Set on the tools Solmarin starts, so that their hooks are never counted as the person's agents.
pub const READ_MARKER: &str = "SOLMARIN_USAGE_READ";

/// Major, minor and patch number of a tool.
pub type Version = (u64, u64, u64);
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// Asks a program for its version, which reads no account and contacts nobody.
#[must_use]
pub fn version(program: &Path, home: &Path) -> Option<Version> {
    let mut command = Command::new(program);
    command.arg("--version").env(READ_MARKER, "1");
    match program.file_stem().and_then(|name| name.to_str()) {
        Some("agy") => {
            command.env(antigravity::DISABLE_AUTO_UPDATE, "1");
        }
        Some("opencode") => {
            command.arg("--standalone");
        }
        _ => {}
    }
    let mut run = Run::start(command, home, VERSION_TIMEOUT).ok()?;
    run.close_input();
    parse_version(&run.line().ok()??)
}

/// The first complete version in the tool's first output line.
fn parse_version(line: &str) -> Option<Version> {
    let version = line.lines().next()?.split_whitespace().find_map(|word| {
        let word = word.strip_prefix('v').unwrap_or(word);
        let word = word.strip_suffix('.').unwrap_or(word);
        semver::Version::parse(word).ok()
    })?;
    Some((version.major, version.minor, version.patch))
}

/// One hook line Solmarin adds.
#[derive(Debug, Clone, Copy)]
pub struct HookSpec {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    /// The agent does not wait for it.
    pub background: bool,
    pub timeout_s: u32,
    /// The first version of the tool that has this event, where older ones are still in use.
    pub since: Option<Version>,
    /// Whether the line is added while the installed version is not known.
    pub kept_when_unknown: bool,
}

/// The only fields of a hook's input that are ever read. Everything else, prompts and replies
/// included, is skipped by the parser without being kept.
#[derive(Deserialize, Default)]
pub struct HookInput {
    pub hook_event_name: String,
    pub session_id: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub notification_type: Option<String>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_use_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub background_tasks: Option<Vec<BackgroundTask>>,
    #[serde(skip)]
    pub normalized_event: Option<AgentEvent>,
}

#[derive(Debug, Deserialize)]
pub struct BackgroundTask {
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// Solmarin's own alert lines in one account's settings, for a tool that runs a line only once it is
/// trusted.
pub struct Alerts {
    pub target: super::hooks::Target,
    pub approved: super::hooks::Approval,
    /// What a usage read saw. Stays empty if the server did not answer in a known format.
    pub seen: Cell<Option<TrustRead>>,
    pub guard: Option<TrustGuard>,
}

pub struct TrustGuard {
    pub current: Box<dyn Fn() -> bool + Send + Sync>,
    pub writer: Arc<Mutex<()>>,
}

impl Alerts {
    pub fn active(&self) -> bool {
        self.guard.as_ref().is_none_or(|guard| (guard.current)())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustRead {
    Known(HookTrust),
    TimedOut,
}

/// Everything a usage read needs.
pub struct ReadContext<'a> {
    pub program: &'a Path,
    /// The person's home folder, under which programs are also searched for.
    pub home: &'a Path,
    /// `None` = the tool's own default folder.
    pub folder: Option<&'a Path>,
    /// An empty folder of Solmarin's own, so no project's settings take part.
    pub work_dir: &'a Path,
    pub timeout: Duration,
    /// The lines to trust, or to look at during a usage read.
    pub alerts: Option<&'a Alerts>,
}

impl ReadContext<'_> {
    /// The tool, set up to use this account's own sign-in and nothing from the environment.
    fn command(&self, folder_variable: &str, credential_variables: &[&str]) -> Command {
        let mut command = Command::new(self.program);
        command.current_dir(self.work_dir).env(READ_MARKER, "1");
        for name in credential_variables {
            command.env_remove(name);
        }
        match self.folder {
            Some(folder) => command.env(folder_variable, folder),
            None => command.env_remove(folder_variable),
        };
        command
    }
}

pub trait Tool: Sync {
    /// The program's name.
    fn program(&self) -> &'static str;
    /// The settings file in an account's folder that holds hooks.
    fn hook_file(&self, config_dir: &Path) -> PathBuf;
    fn hooks(&self) -> &'static [HookSpec];
    /// The oldest version the alert lines are made for, where Solmarin states one.
    fn minimum_version(&self) -> Option<Version> {
        None
    }
    /// What a hook's input means for the session.
    fn event(&self, input: &HookInput) -> Option<AgentEvent>;
    fn read_hook(&self, input: &mut dyn BufRead) -> Option<HookInput> {
        serde_json::from_reader(input).ok()
    }
    /// The subagent the event is about, if the tool documents that it says so.
    fn agent<'a>(&self, input: &'a HookInput) -> Option<&'a str>;
    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem>;
    fn read_report(&self, context: &ReadContext<'_>) -> Result<UsageRead, UsageProblem> {
        self.read_usage(context).map(|windows| UsageRead {
            windows,
            ..UsageRead::default()
        })
    }
    /// Whether the tool itself says the folder is signed in; `None` = no clear answer. For a read
    /// that does not say so by itself.
    fn signed_in(&self, context: &ReadContext<'_>) -> Option<bool>;
    /// Whether the tool runs a hook only once it is trusted.
    fn needs_trust(&self) -> bool {
        false
    }
    /// Trusts Solmarin's own lines, those in the context, and says how they then stand.
    fn trust_hooks(&self, _context: &ReadContext<'_>) -> HookTrust {
        HookTrust::Trusted
    }
}

#[must_use]
pub fn tool(provider: Provider) -> &'static dyn Tool {
    match provider {
        Provider::Claude => &claude::Claude,
        Provider::Codex => &codex::Codex,
        Provider::Antigravity => &antigravity::Antigravity,
        Provider::OpenCode => &opencode::OpenCode,
        Provider::Copilot => &copilot::Copilot,
    }
}

/// Reads one JSON document from an official CLI, including pretty-printed output.
fn command_json<T: serde::de::DeserializeOwned>(
    command: Command,
    context: &ReadContext<'_>,
    timeout: Duration,
) -> Result<T, UsageProblem> {
    const MAX_JSON: usize = 4 * 1024 * 1024;
    let mut run = Run::start(command, context.home, timeout)?;
    run.close_input();
    let mut json = String::new();
    while let Some(line) = run.line()? {
        if json.len() + line.len() > MAX_JSON {
            return Err(UsageProblem::BadFormat);
        }
        json.push_str(&line);
    }
    if json.trim().is_empty() {
        return Err(UsageProblem::NoAnswer);
    }
    serde_json::from_str(&json).map_err(|_| UsageProblem::BadFormat)
}

/// A percentage as a tool sent it, kept within 0 to 100.
fn percent(value: f64) -> Option<f64> {
    value.is_finite().then(|| value.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    #[test]
    fn opencode_is_a_supported_provider() {
        let provider = Provider::from_token("opencode").expect("OpenCode is supported");
        assert_eq!(tool(provider).program(), "opencode");
    }

    #[test]
    fn reads_a_version_and_nothing_else() {
        for (line, expected) in [
            ("2.1.358 (Claude Code)", (2, 1, 358)),
            ("codex-cli 0.180.0", (0, 180, 0)),
            ("1.6.7", (1, 6, 7)),
            ("opencode v2.7.0", (2, 7, 0)),
            ("GitHub Copilot CLI 1.0.129.", (1, 0, 129)),
            ("tool 2.3.4 library 5.6.7", (2, 3, 4)),
        ] {
            assert_eq!(parse_version(line), Some(expected), "{line:?}");
        }
        for other in [
            "",
            "2.1",
            "latest",
            "tool=2.1.357",
            "latest 2.1.357..",
            "message\n2.1.357",
        ] {
            assert_eq!(parse_version(other), None, "{other:?}");
        }
    }

    #[test]
    fn asks_the_program_for_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let program = fake(
            dir.path(),
            // Answers only when asked for its version and nothing else.
            "@echo off\nif not \"%~1\"==\"--version\" exit /b 1\nif not \"%~2\"==\"\" exit /b 1\n\
             echo codex-cli 0.180.0\n",
            "[ \"$*\" = --version ] || exit 1\necho \"codex-cli 0.180.0\"\n",
        );
        assert_eq!(version(&program, dir.path()), Some((0, 180, 0)));
        assert_eq!(version(&dir.path().join("none"), dir.path()), None);
    }

    #[test]
    fn a_read_never_inherits_another_sign_in() {
        let context = ReadContext {
            program: Path::new("tool"),
            home: Path::new("home"),
            folder: None,
            work_dir: Path::new("work"),
            timeout: Duration::from_secs(1),
            alerts: None,
        };
        let envs = |command: &Command| {
            command
                .get_envs()
                .map(|(key, value)| {
                    (
                        key.to_string_lossy().into_owned(),
                        value.map(|v| v.to_string_lossy().into_owned()),
                    )
                })
                .collect::<Vec<_>>()
        };
        let default = envs(&context.command("TOOL_HOME", &["TOOL_KEY"]));
        assert!(default.contains(&("TOOL_HOME".into(), None)));
        assert!(default.contains(&("TOOL_KEY".into(), None)));
        assert!(default.contains(&(READ_MARKER.into(), Some("1".into()))));
        let own = ReadContext {
            folder: Some(Path::new("second")),
            ..context
        };
        assert!(envs(&own.command("TOOL_HOME", &[]))
            .contains(&("TOOL_HOME".into(), Some("second".into()))));
    }

    /// A stand-in tool: a script that records what it was given and prints prepared answers.
    fn fake(dir: &Path, windows: &str, unix: &str) -> std::path::PathBuf {
        if cfg!(windows) {
            let path = dir.join("tool.cmd");
            std::fs::write(&path, windows.replace('\n', "\r\n")).unwrap();
            path
        } else {
            let path = dir.join("tool.sh");
            std::fs::write(
                &path,
                format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{unix}"),
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path
        }
    }

    fn read(
        provider: Provider,
        program: &Path,
        dir: &Path,
    ) -> Result<Vec<UsageWindow>, UsageProblem> {
        tool(provider).read_usage(&context(program, dir, None))
    }

    fn context<'a>(
        program: &'a Path,
        dir: &'a Path,
        alerts: Option<&'a Alerts>,
    ) -> ReadContext<'a> {
        ReadContext {
            program,
            home: dir,
            folder: Some(dir),
            work_dir: dir,
            timeout: Duration::from_secs(20),
            alerts,
        }
    }

    /// A fake `codex app-server`: it answers each request with the next line of `replies.jsonl` and
    /// keeps what it was sent in `sent.jsonl`.
    fn fake_app_server(dir: &Path) -> PathBuf {
        if cfg!(windows) {
            // The first PowerShell of a fresh machine can take longer to start than the app waits
            // for Codex. That start happens here, outside the time a test measures.
            static WARM: std::sync::Once = std::sync::Once::new();
            WARM.call_once(|| {
                let started = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "exit"])
                    .status();
                assert!(started.is_ok_and(|status| status.success()));
            });
            std::fs::write(
                dir.join("server.ps1"),
                "$replies = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot 'replies.jsonl'))\n\
                 $n = 0\n\
                 while ($null -ne ($line = [Console]::In.ReadLine())) {\n\
                 [IO.File]::AppendAllText((Join-Path $PSScriptRoot 'sent.jsonl'), \"$line`n\")\n\
                 if (($line.Contains('\"hooks/list\"') -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'stall-list'))) -or\n\
                     ($line.Contains('\"initialize\"') -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'stall-init')))) { Start-Sleep -Seconds 10 }\n\
                 $replacement = Join-Path $PSScriptRoot 'replace-hooks.json'\n\
                 if ($line.Contains('\"hooks/list\"') -and (Test-Path -LiteralPath $replacement)) {\n\
                     Copy-Item -LiteralPath $replacement -Destination (Join-Path $PSScriptRoot 'hooks.json') -Force\n\
                 }\n\
                 if ($line.Contains('\"id\":')) { [Console]::Out.WriteLine($replies[$n]); $n++ }\n\
                 }\n",
            )
            .unwrap();
        }
        fake(
            dir,
            "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass \
             -File \"%~dp0server.ps1\"\n",
            "n=0\nwhile IFS= read -r line; do\nprintf '%s\\n' \"$line\" >> sent.jsonl\n\
             case $line in *'\"hooks/list\"'*) if [ -f stall-list ]; then sleep 10; fi;; *'\"initialize\"'*) if [ -f stall-init ]; then sleep 10; fi;; esac\n\
             case $line in *'\"hooks/list\"'*) if [ -f replace-hooks.json ]; then cp replace-hooks.json hooks.json; fi;; esac\n\
             case $line in *'\"id\":'*) n=$((n+1)); printf '%s\\n' \"$(sed -n \"${n}p\" replies.jsonl)\";; esac\ndone\n",
        )
    }

    /// The generated lines in a temporary hooks file.
    fn alerts(dir: &Path) -> Alerts {
        use crate::ai::hooks;
        let target = hooks::Target {
            provider: Provider::Codex,
            account_id: "0123456789abcdef".into(),
            file: dir.join("hooks.json"),
            program: dir.join("solmarin"),
            endpoint: dir.join("endpoint.json"),
            version: None,
        };
        let preview = hooks::preview(&target).unwrap();
        let approved = hooks::install(&target, &preview.fingerprint)
            .unwrap()
            .unwrap();
        Alerts {
            target,
            approved,
            seen: Cell::default(),
            guard: None,
        }
    }

    /// One hook as `hooks/list` gives it.
    fn listed(
        file: &Path,
        key: &str,
        event: &str,
        command: &str,
        status: &str,
        enabled: bool,
    ) -> Value {
        json!({"key": key, "eventName": event, "command": command, "sourcePath": file,
            "currentHash": format!("sha256:{key}"), "trustStatus": status, "enabled": enabled})
    }

    fn list(id: u64, hooks: &[Value]) -> String {
        json!({"id": id, "result": {"data": [{"hooks": hooks}]}}).to_string()
    }

    fn listed_lines(alerts: &Alerts, status: &str) -> Vec<Value> {
        let file = &alerts.approved.path;
        alerts
            .approved
            .lines
            .iter()
            .zip([
                "user_prompt_submit",
                "permission_request",
                "post_tool_use",
                "post_model_request",
                "stop",
                "interrupt",
                "session_end",
            ])
            .map(|(line, label)| {
                let key = format!("{}:{label}:0:0", file.display());
                let mut hook = listed(file, &key, line.event, &line.command, status, true);
                hook["handlerType"] = json!("command");
                hook["async"] = json!(line.background);
                hook["matcher"] = Value::Null;
                hook["timeoutSec"] = json!(line.timeout_s);
                hook
            })
            .collect()
    }

    const GREETING: &str = r#"{"id":1,"result":{}}"#;
    const WRITTEN: &str = r#"{"id":11,"result":{"status":"ok"}}"#;

    fn sent(dir: &Path) -> Vec<Value> {
        std::fs::read_to_string(dir.join("sent.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The parameters of the one write, if there was one.
    fn written(dir: &Path) -> Option<Value> {
        sent(dir)
            .into_iter()
            .find(|message| message["method"] == "config/batchWrite")
            .map(|message| message["params"].clone())
    }

    /// Has Codex trust the lines, the fake answering with `replies` after its greeting.
    fn trust(dir: &Path, alerts: &Alerts, replies: &[String]) -> HookTrust {
        let program = fake_app_server(dir);
        let replies = [&[GREETING.to_string()], replies].concat().join("\n");
        std::fs::write(dir.join("replies.jsonl"), replies).unwrap();
        tool(Provider::Codex).trust_hooks(&context(&program, dir, Some(alerts)))
    }

    fn trusted_hashes(hooks: &[Value]) -> Value {
        let value: serde_json::Map<String, Value> = hooks
            .iter()
            .filter(|hook| hook["enabled"] == true && hook["trustStatus"] == "untrusted")
            .map(|hook| {
                let state = json!({"trusted_hash": hook["currentHash"]});
                (hook["key"].as_str().unwrap().to_string(), state)
            })
            .collect();
        json!({
            "edits": [{"keyPath": "hooks.state", "value": value, "mergeStrategy": "upsert"}],
            "reloadUserConfig": true,
        })
    }

    #[test]
    fn codex_trusts_only_solmarins_own_lines() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let alerts = alerts(root);
        // Another account's file, or a project's, with the very same command.
        let elsewhere = root.join("other.json");
        std::fs::write(&elsewhere, "{}").unwrap();
        let hooks = |status: &str| {
            let mut hooks = listed_lines(&alerts, status);
            hooks.push(listed(
                &alerts.target.file,
                "theirs",
                "stop",
                "echo theirs",
                "untrusted",
                true,
            ));
            hooks.push(listed(
                &elsewhere,
                "away",
                "stop",
                &alerts.approved.lines[0].command,
                "untrusted",
                true,
            ));
            hooks
        };
        let replies = [
            list(10, &hooks("untrusted")),
            WRITTEN.to_string(),
            list(12, &hooks("trusted")),
        ];
        assert_eq!(trust(root, &alerts, &replies), HookTrust::Trusted);
        assert_eq!(
            written(root),
            Some(trusted_hashes(&listed_lines(&alerts, "untrusted")))
        );
        assert_eq!(sent(root)[2]["params"], json!({"cwds": [root]}));
    }

    #[test]
    fn codex_question_upgrade_preserves_both_foreign_hooks_and_their_trust() {
        use crate::ai::{hooks, model::HookState};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut alerts = alerts(root);
        let mut reported = listed_lines(&alerts, "trusted");
        let file = alerts.approved.path.clone();
        let theirs = json!([
            {"matcher": "Bash", "hooks": [{"type": "command", "command": "first foreign hook"}]},
            {"matcher": "Edit", "hooks": [{"type": "command", "command": "second foreign hook"}]}
        ]);
        let mut legacy: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        legacy["hooks"]["PreToolUse"] = theirs.clone();
        std::fs::write(&file, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(hooks::state(&alerts.target), HookState::Installed);

        alerts.target.version = parse_version("codex-cli 0.180.0");
        assert_eq!(hooks::state(&alerts.target), HookState::Outdated);
        let preview = hooks::preview(&alerts.target).unwrap();
        alerts.approved = hooks::install(&alerts.target, &preview.fingerprint)
            .unwrap()
            .unwrap();
        let upgraded: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let groups = upgraded["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(groups.len(), 3);
        assert_eq!(&groups[..2], theirs.as_array().unwrap());
        let question = alerts
            .approved
            .lines
            .iter()
            .find(|line| line.event == "PreToolUse")
            .unwrap();
        assert_eq!((question.group_index, question.handler_index), (2, 0));

        for (index, command) in ["first foreign hook", "second foreign hook"]
            .into_iter()
            .enumerate()
        {
            let key = format!("{}:pre_tool_use:{index}:0", file.display());
            reported.push(listed(&file, &key, "PreToolUse", command, "trusted", true));
        }
        let key = format!("{}:pre_tool_use:2:0", file.display());
        let mut added = listed(
            &file,
            &key,
            "PreToolUse",
            &question.command,
            "untrusted",
            true,
        );
        let expected = trusted_hashes(&[added.clone()]);
        reported.push(added.clone());
        let first = list(10, &reported);
        added["trustStatus"] = json!("trusted");
        *reported.last_mut().unwrap() = added;
        assert_eq!(
            trust(
                root,
                &alerts,
                &[first, WRITTEN.to_string(), list(12, &reported)]
            ),
            HookTrust::Trusted
        );
        assert_eq!(written(root), Some(expected));
    }

    #[test]
    fn a_codex_line_switched_off_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let alerts = alerts(root);
        let hooks = |end: &str| {
            let mut hooks = listed_lines(&alerts, "trusted");
            hooks[4]["trustStatus"] = json!("modified");
            hooks[4]["enabled"] = json!(false);
            hooks[6]["trustStatus"] = json!(end);
            hooks
        };
        let replies = [
            list(10, &hooks("modified")),
            WRITTEN.to_string(),
            list(12, &hooks("trusted")),
        ];
        assert_eq!(trust(root, &alerts, &replies), HookTrust::Off);
        assert_eq!(written(root), Some(trusted_hashes(&hooks("untrusted"))));
    }

    #[test]
    fn codex_lines_already_trusted_are_not_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let alerts = alerts(root);
        let mut hooks = listed_lines(&alerts, "trusted");
        hooks[6]["trustStatus"] = json!("managed");
        assert_eq!(
            trust(root, &alerts, &[list(10, &hooks)]),
            HookTrust::Trusted
        );
        assert_eq!(written(root), None);
    }

    #[test]
    fn codex_that_cannot_trust_leaves_the_step_to_the_person() {
        let refused =
            |id: u64| format!(r#"{{"id":{id},"error":{{"code":-32601,"message":"no"}}}}"#);
        for case in [
            "an old version",
            "an error",
            "a line missing",
            "a line twice",
            "a line under another event",
            "a refused write",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let alerts = alerts(root);
            let mut hooks = listed_lines(&alerts, "untrusted");
            let replies = match case {
                "an old version" => {
                    for hook in &mut hooks {
                        let hook = hook.as_object_mut().unwrap();
                        hook.remove("currentHash");
                        hook.remove("trustStatus");
                    }
                    vec![list(10, &hooks)]
                }
                "an error" => vec![refused(10)],
                "a line missing" => vec![list(10, &hooks[..1])],
                "a line twice" => {
                    hooks.push(listed(
                        &alerts.target.file,
                        "copy",
                        "stop",
                        &alerts.approved.lines[0].command,
                        "untrusted",
                        true,
                    ));
                    vec![list(10, &hooks)]
                }
                "a line under another event" => {
                    let moved = listed(
                        &alerts.target.file,
                        "moved",
                        "postToolUse",
                        &alerts.approved.lines[0].command,
                        "untrusted",
                        true,
                    );
                    hooks.push(moved);
                    vec![list(10, &hooks)]
                }
                _ => vec![list(10, &hooks), refused(11), list(12, &hooks)],
            };
            assert_eq!(trust(root, &alerts, &replies), HookTrust::Needed, "{case}");
            assert_eq!(written(root).is_some(), case == "a refused write", "{case}");
        }
    }

    #[test]
    fn codex_does_not_trust_hooks_changed_while_it_lists_them() {
        for field in [
            "timeout",
            "async",
            "matcher",
            "listed timeout",
            "listed index",
            "shared group",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut alerts = alerts(root);
            if field == "shared group" {
                let mut document: Value =
                    serde_json::from_slice(&std::fs::read(&alerts.target.file).unwrap()).unwrap();
                document["hooks"]["Stop"][0]["hooks"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type": "command", "command": "echo original"}));
                std::fs::write(&alerts.target.file, document.to_string()).unwrap();
                alerts.approved = crate::ai::hooks::approval(&alerts.target).unwrap();
            }
            let mut replies = listed_lines(&alerts, "untrusted");
            if field == "listed timeout" {
                replies[4]["timeoutSec"] = json!(20);
            } else if field == "listed index" {
                replies[4]["key"] = json!(format!("{}:stop:1:0", alerts.approved.path.display()));
            } else {
                let mut changed: Value =
                    serde_json::from_slice(&std::fs::read(&alerts.target.file).unwrap()).unwrap();
                let group = &mut changed["hooks"]["Stop"][0];
                match field {
                    "timeout" => group["hooks"][0]["timeout"] = json!(20),
                    "async" => group["hooks"][0]["async"] = json!(false),
                    "shared group" => group["hooks"][1]["command"] = json!("echo changed"),
                    _ => group["matcher"] = json!("changed"),
                }
                std::fs::write(root.join("replace-hooks.json"), changed.to_string()).unwrap();
            }
            assert_eq!(
                trust(
                    root,
                    &alerts,
                    &[list(10, &replies), WRITTEN.to_string(), list(12, &replies)]
                ),
                HookTrust::Needed
            );
            assert_eq!(written(root), None, "{field}");
        }
    }

    #[test]
    fn codex_skips_the_write_if_the_account_is_disabled_during_listing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut alerts = alerts(root);
        let messages = root.to_path_buf();
        alerts.guard = Some(TrustGuard {
            current: Box::new(move || {
                !sent(&messages)
                    .iter()
                    .any(|message| message["method"] == "hooks/list")
            }),
            writer: Arc::default(),
        });
        let list_untrusted = list(10, &listed_lines(&alerts, "untrusted"));
        assert_eq!(
            trust(root, &alerts, &[list_untrusted, WRITTEN.into()]),
            HookTrust::Needed
        );
        assert!(sent(root)
            .iter()
            .any(|message| message["method"] == "hooks/list"));
        assert_eq!(written(root), None);
    }

    #[test]
    fn a_slow_codex_list_does_not_hold_up_usage_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake_app_server(root);
        let alerts = alerts(root);
        std::fs::write(root.join("stall-list"), "").unwrap();
        let replies = [
            GREETING.to_string(),
            r#"{"id":2,"result":{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}}"#.into(),
            r#"{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":12}}}}"#.into(),
            list(10, &listed_lines(&alerts, "trusted")),
        ];
        std::fs::write(root.join("replies.jsonl"), replies.join("\n")).unwrap();
        // Give startup ample time. The late, valid list reply would mark the hooks trusted if
        // the optional list used the whole read budget.
        let context = ReadContext {
            timeout: Duration::from_secs(60),
            ..context(&program, root, Some(&alerts))
        };
        let usage = tool(Provider::Codex).read_usage(&context).unwrap();
        assert_eq!(usage[0].used_percent, 12.0);
        assert_eq!(alerts.seen.get(), Some(TrustRead::TimedOut));
    }

    #[test]
    fn codex_alert_setup_limits_a_hung_initialization() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake_app_server(root);
        let alerts = alerts(root);
        std::fs::write(root.join("stall-init"), "").unwrap();
        std::fs::write(
            root.join("replies.jsonl"),
            [GREETING, &list(10, &listed_lines(&alerts, "trusted"))].join("\n"),
        )
        .unwrap();
        let before = std::time::Instant::now();
        assert_eq!(
            tool(Provider::Codex).trust_hooks(&context(&program, root, Some(&alerts))),
            HookTrust::Needed
        );
        assert!(before.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn a_codex_usage_read_also_sees_how_the_lines_stand() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake_app_server(root);
        let account =
            r#"{"id":2,"result":{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}}"#;
        let limits = r#"{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":12}}}}"#;
        let lines = alerts(root);
        for (stand, seen) in [
            (
                list(10, &listed_lines(&lines, "modified")),
                Some(TrustRead::Known(HookTrust::Needed)),
            ),
            (
                list(10, &listed_lines(&lines, "trusted")),
                Some(TrustRead::Known(HookTrust::Trusted)),
            ),
            (r#"{"id":10,"error":{"message":"no"}}"#.to_string(), None),
        ] {
            let replies = [GREETING, account, limits, &stand].join("\n");
            std::fs::write(root.join("replies.jsonl"), replies).unwrap();
            let lines = alerts(root);
            let read = tool(Provider::Codex).read_usage(&context(&program, root, Some(&lines)));
            assert_eq!(read.unwrap()[0].used_percent, 12.0, "{stand}");
            assert_eq!(lines.seen.get(), seen, "{stand}");
        }
        assert_eq!(written(root), None);
    }

    fn fake_claude(dir: &Path) -> std::path::PathBuf {
        fake(
            dir,
            "@echo off\ncd /d \"%~dp0\"\nif \"%1\"==\"auth\" goto auth\n\
             if defined SOLMARIN_TEST_PREPARED set > env-read.txt\necho %*> args.txt\n\
             :next\nif \"%~1\"==\"\" goto read\n\
             if \"%~1\"==\"--settings\" copy /y \"%~2\" seen-settings.json >nul\nshift\ngoto next\n\
             :read\nfindstr \"^\" > stdin.txt\ntype run.jsonl\nexit /b 0\n\
             :auth\nif defined SOLMARIN_TEST_PREPARED set > env-auth.txt\ntype auth.json\nexit /b 1\n",
            "if [ \"$1\" = auth ]; then if [ -n \"$SOLMARIN_TEST_PREPARED\" ]; then env > env-auth.txt; fi\n\
             cat auth.json; exit 1; fi\n\
             if [ -n \"$SOLMARIN_TEST_PREPARED\" ]; then env > env-read.txt; fi\n\
             printf '%s\\n' \"$*\" > args.txt\n\
             for a in \"$@\"; do if [ \"$p\" = --settings ]; then cp \"$a\" seen-settings.json; fi; p=$a; done\n\
             cat > stdin.txt\ncat run.jsonl\n",
        )
    }

    #[test]
    fn claude_gets_the_command_on_standard_input_and_nothing_else_to_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("run.jsonl"),
            concat!(
                r#"{"type":"assistant","usage_report":{"session":{"total_cost_usd":0},"rate_limits":{"limits":[{"kind":"session","percent":7,"resets_at":null}]}}}"#,
                "\n",
                r#"{"type":"result","total_cost_usd":0,"num_turns":0}"#,
                "\n"
            ),
        )
        .unwrap();
        let program = fake_claude(root);
        let windows = read(Provider::Claude, &program, root).unwrap();
        assert_eq!(windows[0].used_percent, 7.0);
        let stdin = std::fs::read_to_string(root.join("stdin.txt")).unwrap();
        assert_eq!(stdin.trim(), "/usage");
        // Rust quotes some arguments of a `.cmd` file.
        let args = std::fs::read_to_string(root.join("args.txt"))
            .unwrap()
            .replace('"', "");
        assert!(!args.contains("/usage"), "{args}");
        for wanted in [
            "-p",
            "--no-session-persistence",
            "--strict-mcp-config",
            // Empty: the person's and any folder's settings, skills and commands stay out.
            "--setting-sources= ",
            "--tools= ",
            "--max-turns 1 ",
            "--max-budget-usd 0.01 ",
            "--settings",
        ] {
            assert!(args.contains(wanted), "{wanted} in {args}");
        }
        let settings = std::fs::read_to_string(root.join("seen-settings.json")).unwrap();
        let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
        assert_eq!(settings["disableAllHooks"], true);
        assert_eq!(settings["skillOverrides"]["usage"], "off");
        // Each read has a settings file of its own, gone when the read is over.
        let used = || {
            let args = std::fs::read_to_string(root.join("args.txt")).unwrap();
            let path = args.split("--settings").nth(1).unwrap().replace('"', "");
            std::path::PathBuf::from(path.trim())
        };
        let first = used();
        read(Provider::Claude, &program, root).unwrap();
        assert_ne!(used(), first);
        for path in [first, used()] {
            assert_eq!(path.parent(), Some(root));
            assert!(!path.exists(), "{}", path.display());
        }
    }

    #[test]
    fn a_claude_read_that_runs_out_of_time_is_judged_by_what_it_printed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake(
            root,
            "@echo off\ncd /d \"%~dp0\"\ntype run.jsonl\nping -n 30 127.0.0.1 >nul\n",
            "cat run.jsonl\nsleep 30\n",
        );
        let init = |skills: &str| {
            format!(
                r#"{{"type":"system","subtype":"init","slash_commands":["usage"],"skills":[{skills}]}}"#
            ) + "\n"
        };
        let finished = concat!(
            r#"{"type":"assistant","usage_report":{"rate_limits":{"limits":[{"kind":"session","percent":7,"resets_at":null}]}}}"#,
            "\n",
            r#"{"type":"result","total_cost_usd":0,"num_turns":0}"#,
            "\n"
        );
        for (said, problem) in [
            (String::new(), Some(UsageProblem::NoAnswer)),
            // Cut while Claude Code was still starting.
            (
                "{\"type\":\"system\",\"subtype\":\"session_state_changed\"}\n".to_string(),
                Some(UsageProblem::NoAnswer),
            ),
            // Nothing took the place of `/usage`: a slow or offline computer.
            (init(""), Some(UsageProblem::Timeout)),
            (init(r#""usage""#), Some(UsageProblem::CostReported)),
            // A good read although the tool never closes its output.
            (finished.to_string(), None),
        ] {
            std::fs::write(root.join("run.jsonl"), &said).unwrap();
            let result = tool(Provider::Claude).read_usage(&ReadContext {
                program: &program,
                home: root,
                folder: Some(root),
                work_dir: root,
                timeout: Duration::from_secs(3),
                alerts: None,
            });
            assert_eq!(result.err(), problem, "{said}");
        }
    }

    const SESSION_EVENTS: &str = "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS";

    /// The path of a test in this module, as the test program takes it.
    fn named(test: &str) -> String {
        let module = module_path!().split_once("::").map_or("", |(_, rest)| rest);
        format!("{module}::{test}")
    }

    /// What the read and the sign-in check really hand to the tool. The test runs itself again with
    /// an environment that names other sign-ins and holds nothing else of the person's, which is
    /// what the stand-in tool then writes down.
    #[test]
    fn a_claude_tool_really_gets_no_other_sign_in_and_a_longer_path() {
        if std::env::var_os("SOLMARIN_TEST_PREPARED").is_none() {
            let mut again = Command::new(std::env::current_exe().unwrap());
            let test = named("a_claude_tool_really_gets_no_other_sign_in_and_a_longer_path");
            again.args(["--exact", &test]).env_clear();
            for kept in [
                "PATH",
                "PATHEXT",
                "ComSpec",
                "SystemRoot",
                "TEMP",
                "TMP",
                "TMPDIR",
            ] {
                if let Some(value) = std::env::var_os(kept) {
                    again.env(kept, value);
                }
            }
            for name in claude::CREDENTIALS {
                again.env(name, "from-outside");
            }
            again.env("CLAUDE_CONFIG_DIR", "from-outside");
            again.env(SESSION_EVENTS, "1");
            let output = again.env("SOLMARIN_TEST_PREPARED", "1").output().unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // A free run without plan limits, so that the sign-in is asked about too.
        std::fs::write(
            root.join("run.jsonl"),
            "{\"type\":\"assistant\"}\n{\"type\":\"result\",\"total_cost_usd\":0,\"num_turns\":0}\n",
        )
        .unwrap();
        std::fs::write(root.join("auth.json"), r#"{"loggedIn": false}"#).unwrap();
        let program = fake_claude(root);
        assert_eq!(
            read(Provider::Claude, &program, root),
            Err(UsageProblem::SignedOut)
        );
        let given: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap()).collect();
        let searched = root.join(".npm-global").join("bin");
        for seen in ["env-read.txt", "env-auth.txt"] {
            let text = std::fs::read_to_string(root.join(seen)).unwrap();
            let value = |wanted: &str| {
                text.lines()
                    .filter_map(|line| line.split_once('='))
                    .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
                    .map(|(_, value)| value)
            };
            for name in claude::CREDENTIALS {
                assert_eq!(value(name), None, "{name} in {seen}");
            }
            assert_eq!(value("CLAUDE_CONFIG_DIR"), root.to_str(), "{seen}");
            assert_eq!(value(SESSION_EVENTS), None, "{seen}");
            let path: Vec<_> = std::env::split_paths(value("PATH").unwrap()).collect();
            // The app's own folders stay together and come before the ones searched besides.
            let kept = path
                .windows(given.len())
                .position(|part| part == given.as_slice())
                .unwrap_or_else(|| panic!("{seen}: {path:?}"));
            assert!(
                path[kept + given.len()..].contains(&searched),
                "{seen}: {path:?}"
            );
        }
    }

    /// The program behind the shim in `a_real_shim_hands_the_arguments_through`. In an ordinary
    /// test run it does nothing.
    #[cfg(windows)]
    #[test]
    fn argument_observer() {
        if let Some(out) = std::env::var_os("SOLMARIN_TEST_OBSERVE") {
            let given: Vec<String> = std::env::args()
                .skip_while(|arg| arg != "--")
                .skip(1)
                .collect();
            std::fs::write(out, given.join("\n")).unwrap();
        }
    }

    /// A `.cmd` file that forwards `%*` to a program, as a package manager's shim does. The program
    /// must receive each argument as it was meant, the empty values included.
    #[cfg(windows)]
    #[test]
    fn a_real_shim_hands_the_arguments_through() {
        let dir = tempfile::tempdir().unwrap();
        // A space in the path, as in many home folders.
        let root = dir.path().join("work dir");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("run.jsonl"),
            "{\"type\":\"assistant\",\"usage_report\":{\"rate_limits\":{\"limits\":\
             [{\"kind\":\"session\",\"percent\":7,\"resets_at\":null}]}}}\n\
             {\"type\":\"result\",\"total_cost_usd\":0,\"num_turns\":0}\n",
        )
        .unwrap();
        let shim = format!(
            "@ECHO off\nSETLOCAL\nSET \"_prog={}\"\nSET \"SOLMARIN_TEST_OBSERVE=%~dp0argv.txt\"\n\
             \"%_prog%\" --exact {} -- %* >nul\ntype \"%~dp0run.jsonl\"\n",
            std::env::current_exe().unwrap().display(),
            named("argument_observer"),
        );
        let program = fake(&root, &shim, "");
        read(Provider::Claude, &program, &root).unwrap();
        let given = std::fs::read_to_string(root.join("argv.txt")).unwrap();
        let given: Vec<&str> = given.lines().collect();
        let (settings, rest) = given.split_last().unwrap();
        assert_eq!(rest, claude::READ_ARGS);
        assert_eq!(Path::new(settings).parent(), Some(root.as_path()));
        assert!(settings.ends_with(".json"), "{settings}");
    }

    #[test]
    fn claude_without_a_report_is_signed_out_or_without_limits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("run.jsonl"),
            "{\"type\":\"assistant\"}\n{\"type\":\"result\",\"total_cost_usd\":0,\"num_turns\":0}\n",
        )
        .unwrap();
        let program = fake_claude(root);
        for (status, problem) in [
            (
                "{\"loggedIn\": false, \"authMethod\": \"none\"}\n",
                UsageProblem::SignedOut,
            ),
            ("{\"loggedIn\": true}\n", UsageProblem::NoLimits),
        ] {
            std::fs::write(root.join("auth.json"), status).unwrap();
            assert_eq!(read(Provider::Claude, &program, root), Err(problem));
        }
    }

    #[test]
    fn the_sign_in_check_has_only_the_time_the_read_left() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // The read takes half of the time. The check then needs more than what is left, although
        // less than the whole.
        let program = fake(
            root,
            "@echo off\ncd /d \"%~dp0\"\nif \"%1\"==\"auth\" goto auth\n\
             ping -n 6 127.0.0.1 >nul\ntype run.jsonl\nexit /b 0\n\
             :auth\nping -n 8 127.0.0.1 >nul\ntype auth.json\n",
            "if [ \"$1\" = auth ]; then sleep 7; cat auth.json; exit; fi\nsleep 5\ncat run.jsonl\n",
        );
        std::fs::write(
            root.join("run.jsonl"),
            "{\"type\":\"result\",\"total_cost_usd\":0,\"num_turns\":0}\n",
        )
        .unwrap();
        std::fs::write(root.join("auth.json"), "{\"loggedIn\": false}\n").unwrap();
        let result = tool(Provider::Claude).read_usage(&ReadContext {
            program: &program,
            home: root,
            folder: Some(root),
            work_dir: root,
            timeout: Duration::from_secs(10),
            alerts: None,
        });
        assert_eq!(result, Err(UsageProblem::NoLimits));
    }

    fn signed_in(provider: Provider, program: &Path, dir: &Path) -> Option<bool> {
        tool(provider).signed_in(&context(program, dir, None))
    }

    #[test]
    fn claude_confirms_a_sign_in_only_with_its_status() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake_claude(root);
        for (status, said) in [
            ("{\"loggedIn\": true}\n", Some(true)),
            ("{\"loggedIn\": false}\n", Some(false)),
            ("Not logged in\n", None),
        ] {
            std::fs::write(root.join("auth.json"), status).unwrap();
            assert_eq!(
                signed_in(Provider::Claude, &program, root),
                said,
                "{status}"
            );
        }
    }

    #[test]
    fn codex_confirms_a_sign_in_only_with_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake(
            root,
            "@echo off\ncd /d \"%~dp0\"\ntype replies.jsonl\nfindstr \"^\" > stdin.txt\n",
            "cat replies.jsonl\ncat > stdin.txt\n",
        );
        for (account, said) in [
            (
                r#""result":{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}"#,
                Some(true),
            ),
            (
                r#""result":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}"#,
                Some(true),
            ),
            (
                r#""result":{"account":null,"requiresOpenaiAuth":false}"#,
                Some(false),
            ),
            (
                r#""result":{"account":null,"requiresOpenaiAuth":true}"#,
                Some(false),
            ),
            (r#""result":{"requiresOpenaiAuth":false}"#, None),
            (
                r#""result":{"account":{"type":"amazonBedrock"},"requiresOpenaiAuth":false}"#,
                Some(true),
            ),
            // A type Solmarin does not know proves nothing.
            (
                r#""result":{"account":{"type":""},"requiresOpenaiAuth":true}"#,
                None,
            ),
            (
                r#""result":{"account":{"type":"other"},"requiresOpenaiAuth":true}"#,
                None,
            ),
            (r#""error":{"code":-32600,"message":"no"}"#, None),
        ] {
            let replies = format!("{}\n{{\"id\":2,{account}}}\n", r#"{"id":1,"result":{}}"#);
            std::fs::write(root.join("replies.jsonl"), replies).unwrap();
            assert_eq!(
                signed_in(Provider::Codex, &program, root),
                said,
                "{account}"
            );
        }
    }

    #[test]
    fn codex_is_asked_over_its_app_server() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = fake(
            root,
            "@echo off\ncd /d \"%~dp0\"\ntype replies.jsonl\nfindstr \"^\" > stdin.txt\n",
            "cat replies.jsonl\ncat > stdin.txt\n",
        );
        let replies = |third: &str| {
            format!(
                "{}\n{}\n{}\n{third}\n",
                r#"{"id":1,"result":{}}"#,
                r#"{"method":"remoteControl/status/changed","params":{}}"#,
                r#"{"id":2,"result":{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}}"#,
            )
        };
        let limits = r#"{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":12,"windowDurationMins":300,"resetsAt":1730947200}}}}"#;
        std::fs::write(root.join("replies.jsonl"), replies(limits)).unwrap();
        let windows = read(Provider::Codex, &program, root).unwrap();
        assert_eq!(windows[0].used_percent, 12.0);

        let signed_out = r#"{"id":3,"error":{"code":-32600,"message":"codex account authentication required to read rate limits"}}"#;
        std::fs::write(root.join("replies.jsonl"), replies(signed_out)).unwrap();
        assert_eq!(
            read(Provider::Codex, &program, root),
            Err(UsageProblem::SignedOut)
        );
    }
}
