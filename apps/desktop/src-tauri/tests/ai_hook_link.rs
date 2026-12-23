//! The hook lines Kivori adds, run the way each tool runs them, against the real program and a real
//! receiver (ADR-0020).

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use kivori_desktop::ai::clock::up_ms;
use kivori_desktop::ai::hooks::{self, Target};
use kivori_desktop::ai::model::Provider;
use kivori_desktop::ai::providers::{tool, READ_MARKER};
use kivori_desktop::ai::receiver::Receiver;
use kivori_desktop::ai::sessions::AgentEvent;
use kivori_desktop::ai::wire::Report;
use serde_json::Value;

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
    }
}

/// Runs a hook with `input`, ending it if it does not leave by itself.
fn run(mut command: Command, input: &str) -> (Output, Duration) {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the hook starts");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("the hook reads its input");
    while child.try_wait().expect("wait").is_none() {
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            panic!("the hook did not leave: it must never start the app");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let elapsed = started.elapsed();
    (child.wait_with_output().expect("output"), elapsed)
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
    let program = Path::new(env!("CARGO_BIN_EXE_kivori-desktop"));
    let input = format!(
        r#"{{"hook_event_name":"UserPromptSubmit","session_id":"s1","prompt":"{PROMPT}"}}"#
    );
    for &provider in Provider::ALL {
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

        // Kivori's own usage reads are not the person's agents.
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
fn installed_lines_are_silent_when_the_program_has_been_removed() {
    for &provider in Provider::ALL {
        let dir = tempfile::tempdir().expect("temp folder");
        let handler = installed_line(provider, dir.path(), &dir.path().join("kivori-gone"));
        let (output, took) = run(as_the_tool_runs_it(provider, &handler), "{}");
        silent_success(&output);
        println!("{provider:?}: program removed, left in {took:?}");
    }
}
