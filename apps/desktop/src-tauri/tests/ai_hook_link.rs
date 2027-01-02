//! The hook lines Solmarin adds, run the way each tool runs them, against the real program and a real
//! receiver (ADR-0020).

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;
use solmarin_desktop::ai::clock::up_ms;
use solmarin_desktop::ai::hooks::{self, Target};
use solmarin_desktop::ai::model::Provider;
use solmarin_desktop::ai::providers::{tool, READ_MARKER};
use solmarin_desktop::ai::receiver::Receiver;
use solmarin_desktop::ai::sessions::AgentEvent;
use solmarin_desktop::ai::wire::Report;

const ACCOUNT: &str = "0123456789abcdef";
const PROMPT: &str = "PROMPT-TEXT-THAT-MUST-NOT-LEAVE";
const LIMIT: Duration = Duration::from_secs(30);

/// The command a tool would start for this handler.
fn as_the_tool_runs_it(provider: Provider, handler: &Value) -> Command {
    let line = handler["command"].as_str().expect("command");
    match provider {
        // A program and its arguments.
        Provider::Claude => {
            let mut command = Command::new(line);
            command.args(
                handler["args"]
                    .as_array()
                    .expect("args")
                    .iter()
                    .map(|arg| arg.as_str().expect("text")),
            );
            command
        }
        // One line given to the platform's shell.
        Provider::Codex if cfg!(windows) => {
            let mut command = Command::new("powershell.exe");
            command.args(["-NoProfile", "-Command", line]);
            command
        }
        Provider::Codex => {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", line]);
            command
        }
        Provider::Antigravity if cfg!(windows) => {
            // cmd.exe has its own rules for an unparsed /c script.
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut command = Command::new("cmd.exe");
                command.args(["/D", "/S", "/C"]);
                command.raw_arg(format!("\"{line}\""));
                command
            }
            #[cfg(not(windows))]
            unreachable!()
        }
        Provider::Antigravity => {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", line]);
            command
        }
        Provider::OpenCode => unreachable!("OpenCode uses a plugin"),
        Provider::Copilot => unreachable!("Copilot runs a program and its arguments"),
    }
}

/// Runs a hook that must read all of its input.
fn run(command: Command, input: &str) -> (Output, Duration) {
    let (output, elapsed, written) = run_hook(command, input);
    written.expect("the hook reads its input");
    (output, elapsed)
}

/// Runs the line of a removed program. Only a shell is left, and it may end before it gets the
/// input.
fn run_removed(command: Command, input: &str) -> (Output, Duration) {
    let (output, elapsed, written) = run_hook(command, input);
    if let Err(error) = written {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    (output, elapsed)
}

/// Runs a hook with `input`, ending it if it does not leave by itself.
fn run_hook(mut command: Command, input: &str) -> (Output, Duration, std::io::Result<()>) {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the hook starts");
    let written = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes());
    while child.try_wait().expect("wait").is_none() {
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            panic!("the hook did not leave: it must never start the app");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let elapsed = started.elapsed();
    (child.wait_with_output().expect("output"), elapsed, written)
}

fn silent_success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

fn installed_line(provider: Provider, dir: &Path, program: &Path) -> Value {
    let target = Target {
        provider,
        account_id: ACCOUNT.to_string(),
        file: tool(provider).hook_file(dir),
        program: program.to_path_buf(),
        endpoint: dir.join("ai-endpoint.json"),
        version: None,
    };
    let preview = hooks::preview(&target).expect("preview");
    hooks::install(&target, &preview.fingerprint).expect("install");
    let settings: Value =
        serde_json::from_slice(&std::fs::read(&target.file).expect("settings")).expect("json");
    settings["hooks"]["UserPromptSubmit"][0]["hooks"][0].clone()
}

#[test]
fn installed_lines_report_through_the_real_program_and_are_silent_without_the_app() {
    let program = Path::new(env!("CARGO_BIN_EXE_solmarin-desktop"));
    let input = format!(
        r#"{{"hook_event_name":"UserPromptSubmit","session_id":"s1","prompt":"{PROMPT}"}}"#
    );
    for provider in [Provider::Claude, Provider::Codex] {
        let dir = tempfile::tempdir().expect("temp folder");
        // A folder name a person might really have.
        let home = dir.path().join("Zoë's tools (1)");
        std::fs::create_dir_all(&home).expect("folder");
        let handler = installed_line(provider, &home, program);
        let (sender, reports) = mpsc::channel::<Report>();
        let receiver = Receiver::start(&home.join("ai-endpoint.json"), move |report| {
            let _ = sender.send(report);
        })
        .expect("receiver");

        let before = up_ms();
        let (output, took) = run(as_the_tool_runs_it(provider, &handler), &input);
        let after = up_ms();
        silent_success(&output);
        let report = reports.recv_timeout(LIMIT).expect("a report");
        assert_eq!(report.event, AgentEvent::Started);
        assert_eq!(report.provider, provider);
        assert_eq!(
            (report.account.as_str(), report.session.as_str()),
            (ACCOUNT, "s1")
        );
        // Another program's time, on the clock this one reads.
        assert!((before..=after).contains(&report.at), "{}", report.at);
        println!("{provider:?}: reported in {took:?}");

        // Solmarin's own usage reads are not the person's agents.
        let mut own = as_the_tool_runs_it(provider, &handler);
        own.env(READ_MARKER, "1");
        silent_success(&run(own, &input).0);
        assert!(reports.recv_timeout(Duration::from_millis(500)).is_err());

        drop(receiver);
        let (output, took) = run(as_the_tool_runs_it(provider, &handler), &input);
        silent_success(&output);
        println!("{provider:?}: app closed, left in {took:?}");
    }
}

#[test]
fn the_antigravity_shell_hook_always_returns_empty_json() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("Workspace with spaces & parentheses (1)");
    let provider = Provider::Antigravity;
    let mut target = Target {
        provider,
        account_id: ACCOUNT.into(),
        file: tool(provider).hook_file(&home),
        program: Path::new(env!("CARGO_BIN_EXE_solmarin-desktop")).into(),
        endpoint: home.join("endpoint.json"),
        version: None,
    };
    let install = |target: &Target| {
        let preview = hooks::preview(target).unwrap();
        hooks::install(target, &preview.fingerprint).unwrap();
        let file = std::fs::read(&target.file).unwrap();
        serde_json::from_slice::<Value>(&file).unwrap()["solmarin"]["PreInvocation"][0].clone()
    };
    let (sender, reports) = mpsc::channel();
    let receiver = Receiver::start(&target.endpoint, move |report| {
        let _ = sender.send(report);
    })
    .unwrap();
    let input = format!(
        r#"{{"hookEventName":"PreInvocation","conversationId":"s1","rootConversationId":"s1","invocationNum":0,"lastUserInput":"{PROMPT}"}}"#
    );
    let check = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
        assert!(output.stderr.is_empty(), "{output:?}");
    };
    let line = install(&target);
    check(run(as_the_tool_runs_it(provider, &line), &input).0);
    assert_eq!(
        reports.recv_timeout(LIMIT).unwrap().event,
        AgentEvent::Started
    );
    let mut marked = as_the_tool_runs_it(provider, &line);
    marked.env(READ_MARKER, "1");
    check(run(marked, &input).0);
    assert!(reports.recv_timeout(Duration::from_millis(100)).is_err());
    drop(receiver);
    check(run(as_the_tool_runs_it(provider, &line), &input).0);
    target.program = home.join("removed Solmarin.exe");
    check(run_removed(as_the_tool_runs_it(provider, &install(&target)), &input).0);
}

#[test]
fn the_antigravity_forwarder_exits_if_its_input_never_closes() {
    let root = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_solmarin-desktop"))
        .args(["solmarin-agent-hook", "antigravity", ACCOUNT])
        .arg(root.path().join("endpoint.json"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let input = child.stdin.take().unwrap();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if started.elapsed() >= Duration::from_millis(1200) {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    drop(input);
    // A nonzero exit makes the Unix shell handler print its own empty JSON response.
    assert_eq!(status.and_then(|status| status.code()), Some(1));
}

#[test]
fn copilot_lines_run_the_real_program_without_a_shell_and_print_nothing() {
    let dir = tempfile::tempdir().expect("temp folder");
    let home = dir.path().join("Zoë's tools (1)");
    let provider = Provider::Copilot;
    let target = Target {
        provider,
        account_id: ACCOUNT.to_string(),
        file: tool(provider).hook_file(&home),
        program: Path::new(env!("CARGO_BIN_EXE_solmarin-desktop")).into(),
        endpoint: home.join("ai-endpoint.json"),
        version: None,
    };
    let preview = hooks::preview(&target).expect("preview");
    hooks::install(&target, &preview.fingerprint).expect("install");
    let file = std::fs::read(&target.file).expect("hooks file");
    let settings: Value = serde_json::from_slice(&file).expect("json");
    // What Copilot starts for one event: the program and its arguments, with no shell.
    let line = |event: &str| {
        let handler = &settings["hooks"][event][0];
        let mut command = Command::new(handler["exec"].as_str().expect("a program"));
        command.args(
            handler["args"]
                .as_array()
                .expect("args")
                .iter()
                .map(|arg| arg.as_str().expect("text")),
        );
        command
    };
    let (sender, reports) = mpsc::channel::<Report>();
    let receiver = Receiver::start(&target.endpoint, move |report| {
        let _ = sender.send(report);
    })
    .expect("receiver");

    // The shapes Copilot 1.0.129 sends: a notification names its session `sessionId`.
    for (event, fields, expected) in [
        (
            "UserPromptSubmit",
            r#""session_id":"s1""#,
            AgentEvent::Started,
        ),
        (
            "Notification",
            r#""sessionId":"s1","notification_type":"permission_prompt""#,
            AgentEvent::NeedsYou,
        ),
        ("Stop", r#""session_id":"s1""#, AgentEvent::Finished),
    ] {
        let input = format!(r#"{{"hook_event_name":"{event}",{fields},"prompt":"{PROMPT}"}}"#);
        silent_success(&run(line(event), &input).0);
        let report = reports.recv_timeout(LIMIT).expect("a report");
        assert_eq!(
            (report.provider, report.session.as_str(), report.event),
            (provider, "s1", expected),
            "{event}"
        );
    }
    drop(receiver);
    let closed = r#"{"hook_event_name":"Stop","session_id":"s1"}"#;
    silent_success(&run(line("Stop"), closed).0);
}

#[test]
fn installed_lines_are_silent_when_the_program_has_been_removed() {
    for provider in [Provider::Claude, Provider::Codex] {
        let dir = tempfile::tempdir().expect("temp folder");
        let handler = installed_line(provider, dir.path(), &dir.path().join("solmarin-gone"));
        let (output, took) = run_removed(as_the_tool_runs_it(provider, &handler), "{}");
        silent_success(&output);
        println!("{provider:?}: program removed, left in {took:?}");
    }
}
