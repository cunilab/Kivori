//! The hook's side of the link: `solmarin-desktop solmarin-agent-hook <tool> <account> <endpoint file>`.
//!
//! One of the two files the offline guards let use a socket (ADR-0020). It reads the event name and
//! session id from the hook's input, drops everything else, tells the running app and leaves. It
//! prints nothing, decides nothing and gives up at once if Solmarin is not running.

use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::model::Provider;
use super::providers::{tool, READ_MARKER};
use super::receiver::loopback;
use super::sessions::AgentEvent;
use super::wire::{valid_session, AgentOrigin, Endpoint, QuestionCall, Report};

/// The longest wait for the app, to connect and again to send.
const WAIT: Duration = Duration::from_millis(250);
const ANTIGRAVITY_DEADLINE: Duration = Duration::from_millis(700);
const MAX_ENDPOINT: u64 = 1024;
const BOM: &[u8] = b"\xef\xbb\xbf";

/// Runs one hook. Every failure is silent: a hook must never disturb the agent.
pub fn run(args: impl Iterator<Item = OsString>) {
    std::panic::set_hook(Box::new(|_| {}));
    let mut args = args.peekable();
    let antigravity = args.peek().is_some_and(|arg| arg == "antigravity");
    let finished = antigravity.then(|| {
        let finished = Arc::new(AtomicBool::new(false));
        let exit = Arc::clone(&finished);
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(ANTIGRAVITY_DEADLINE);
            if !exit.swap(true, Ordering::AcqRel) {
                // The native shell handler returns empty JSON even when this process times out.
                std::process::exit(1);
            }
        });
        finished
    });
    let at = super::clock::up_ms();
    let mut input = io::stdin().lock();
    if std::env::var_os(READ_MARKER).is_none() {
        let _ = forward(args, &mut input, at);
    }
    // Read to the end, so the tool never finds the pipe closed while still writing.
    let _ = io::copy(&mut input, &mut io::sink());
    if let Some(finished) = finished {
        if finished.swap(true, Ordering::AcqRel) {
            std::process::exit(1);
        }
        let _ = io::stdout().write_all(b"{}\n");
    }
}

fn forward(args: impl Iterator<Item = OsString>, input: &mut impl BufRead, at: u64) -> Option<()> {
    forward_with(args, input, at, TcpStream::connect_timeout)
}

fn forward_with(
    mut args: impl Iterator<Item = OsString>,
    input: &mut impl BufRead,
    at: u64,
    connect: impl FnOnce(&SocketAddr, Duration) -> io::Result<TcpStream>,
) -> Option<()> {
    let provider = Provider::from_token(args.next()?.to_str()?)?;
    let account = args.next()?.into_string().ok()?;
    let mut endpoint = Vec::new();
    std::fs::File::open(args.next()?)
        .ok()?
        .take(MAX_ENDPOINT)
        .read_to_end(&mut endpoint)
        .ok()?;
    let endpoint: Endpoint = serde_json::from_slice(&endpoint).ok()?;

    if input.fill_buf().ok()?.starts_with(BOM) {
        input.consume(BOM.len());
    }
    // Fields that are not named in `HookInput` are skipped without being stored.
    let mut hook = tool(provider).read_hook(input)?;
    let mut event = tool(provider).event(&hook)?;
    if event == AgentEvent::AsyncQuestionShown && !endpoint.async_questions {
        return None;
    }
    if !endpoint.question_ids {
        event = match event {
            AgentEvent::QuestionPermission => AgentEvent::NeedsYou,
            AgentEvent::QuestionShown if hook.hook_event_name == "PermissionRequest" => {
                AgentEvent::NeedsYou
            }
            AgentEvent::QuestionAnswered => AgentEvent::Resumed,
            AgentEvent::QuestionShown => return None,
            event => event,
        };
    }
    let question_call = match event {
        AgentEvent::AsyncQuestionShown => hook.tool_use_id.take().and_then(QuestionCall::new),
        AgentEvent::QuestionShown | AgentEvent::QuestionAnswered if endpoint.question_ids => {
            hook.tool_use_id.take().and_then(QuestionCall::new)
        }
        _ => None,
    };
    if endpoint.question_ids
        && event == AgentEvent::QuestionShown
        && question_call.is_none()
        && hook.hook_event_name == "PermissionRequest"
    {
        event = AgentEvent::QuestionPermission;
    }
    if !valid_session(&hook.session_id) || !hook.agent_id.as_deref().is_none_or(valid_session) {
        return None;
    }
    let wait = if provider == Provider::Antigravity {
        Duration::from_millis(20)
    } else {
        WAIT
    };
    let mut stream = connect(&loopback(endpoint.port), wait).ok()?;
    stream.set_write_timeout(Some(wait)).ok()?;
    let origin = origin_for(&endpoint, crate::platform::bobber::capture_agent_origin);
    let mut message = serde_json::to_vec(&Report {
        token: endpoint.token,
        provider,
        account,
        agent: tool(provider).agent(&hook).map(str::to_string),
        session: hook.session_id,
        event,
        question_call,
        source_event: None,
        at,
        origin,
    })
    .ok()?;
    message.push(b'\n');
    stream.write_all(&message).ok()
}

/// Where the hook runs, as far as the app asks for it.
fn origin_for(
    endpoint: &Endpoint,
    capture: impl FnOnce() -> Option<AgentOrigin>,
) -> Option<AgentOrigin> {
    let mut origin = endpoint.capture_origin.then(capture).flatten()?;
    if !endpoint.capture_parent {
        origin.parent = None;
    }
    Some(origin)
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;
    use std::net::TcpListener;
    use std::path::Path;

    use super::*;

    const PROMPT: &str = "PROMPT-TEXT-THAT-MUST-NOT-LEAVE";

    fn endpoint_file(dir: &Path, port: u16) -> std::path::PathBuf {
        let path = dir.join("endpoint.json");
        std::fs::write(&path, format!(r#"{{"port":{port},"token":"t"}}"#)).unwrap();
        path
    }

    fn args(provider: &str, file: &Path) -> impl Iterator<Item = OsString> {
        [
            OsString::from(provider),
            OsString::from("0123456789abcdef"),
            file.into(),
        ]
        .into_iter()
    }

    fn input(text: &str) -> BufReader<&[u8]> {
        BufReader::new(text.as_bytes())
    }

    #[test]
    fn an_app_that_does_not_take_a_parent_is_not_sent_one() {
        for (capture_origin, capture_parent, sent) in [
            (true, true, Some(Some(7))),
            (true, false, Some(None)),
            (false, true, None),
        ] {
            let endpoint = Endpoint {
                port: 1,
                token: String::new(),
                capture_origin,
                capture_parent,
                question_ids: true,
                async_questions: true,
            };
            let captured = || {
                Some(AgentOrigin {
                    ancestry: Vec::new(),
                    console: None,
                    parent: Some(7),
                })
            };
            let origin = origin_for(&endpoint, captured);
            assert_eq!(origin.map(|origin| origin.parent), sent);
        }
    }

    #[test]
    fn sends_the_event_and_session_and_no_text() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        let hook = format!(
            "\u{feff}{{\"hook_event_name\":\"Stop\",\"session_id\":\"s1\",\"agent_id\":\"a1\",\"prompt\":\"{PROMPT}\",\
             \"last_assistant_message\":\"{PROMPT}\",\"transcript_path\":\"/{PROMPT}\",\
             \"cwd\":\"/{PROMPT}\",\"background_tasks\":[{{\"type\":\"shell\",\"command\":\"{PROMPT}\"}}]}}"
        );
        assert!(forward(args("claude", &file), &mut input(&hook), 42).is_some());
        let (mut stream, _) = listener.accept().unwrap();
        let mut sent = String::new();
        stream.read_to_string(&mut sent).unwrap();
        assert!(!sent.contains(PROMPT), "{sent}");
        let report: Report = serde_json::from_str(&sent).unwrap();
        assert_eq!(report.session, "s1");
        assert_eq!(report.agent.as_deref(), Some("a1"));
        assert_eq!(report.event, crate::ai::sessions::AgentEvent::Finished);
        assert_eq!((report.token.as_str(), report.at), ("t", 42));
    }

    #[test]
    fn antigravity_child_stop_does_not_finish_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        let mut sessions = crate::ai::sessions::Sessions::default();
        for (i, (name, conversation, idle, state)) in [
            ("PreInvocation", "root", true, "working"),
            ("PreInvocation", "child", true, "working"),
            ("Stop", "child", true, "working"),
            ("Stop", "root", false, "working"),
            ("Stop", "root", true, "finished"),
        ]
        .into_iter()
        .enumerate()
        {
            let hook = serde_json::json!({
                "hookEventName": name, "conversationId": conversation,
                "rootConversationId": "root", "invocationNum": 0,
                "fullyIdle": idle, "terminationReason": "COMPLETED",
                "lastUserInput": PROMPT,
            });
            let at = i as u64 + 1;
            assert!(forward(
                args("antigravity", &file),
                &mut input(&hook.to_string()),
                at
            )
            .is_some());
            let (mut stream, _) = listener.accept().unwrap();
            let mut sent = String::new();
            stream.read_to_string(&mut sent).unwrap();
            assert!(!sent.contains(PROMPT));
            let report: Report = serde_json::from_str(&sent).unwrap();
            sessions.apply_event(
                &report.account,
                &report.session,
                report.agent.as_deref().unwrap_or(""),
                (report.event, report.question_call.as_ref()),
                at,
                at,
            );
            assert_eq!(sessions.list()[0].state.token(), state);
        }
    }

    #[test]
    fn an_old_endpoint_gets_only_events_it_understands() {
        // Frozen from the receiver before question events were introduced (8c2d208).
        #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum OldEvent {
            AgentEnded,
            Resumed,
            Recovered,
            FormAnswered,
            Failed,
            Interrupted,
            StillWorking,
            Started,
            Finished,
            NeedsYou,
            FormShown,
            StillNeedsYou,
            Ended,
        }

        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        for (provider, tool, end) in [
            ("claude", "AskUserQuestion", "PostToolUse"),
            ("claude", "ExitPlanMode", "PostToolUseFailure"),
            ("codex", "request_user_input", "PostToolUse"),
        ] {
            for (name, expected) in [
                ("PermissionRequest", OldEvent::NeedsYou),
                (end, OldEvent::Resumed),
                ("Stop", OldEvent::Finished),
            ] {
                let hook = serde_json::json!({
                    "hook_event_name": name, "session_id": "s", "tool_name": tool,
                    "tool_use_id": "call",
                });
                assert!(
                    forward(args(provider, &file), &mut input(&hook.to_string()), 42).is_some()
                );
                let (mut stream, _) = listener.accept().unwrap();
                let mut sent = String::new();
                stream.read_to_string(&mut sent).unwrap();
                assert!(!sent.contains("question_call"), "{sent}");
                let report: serde_json::Value = serde_json::from_str(&sent).unwrap();
                assert_eq!(
                    serde_json::from_value::<OldEvent>(report["event"].clone()).unwrap(),
                    expected
                );
            }
            let pre = serde_json::json!({
                "hook_event_name": "PreToolUse", "session_id": "s", "tool_name": tool,
                "tool_use_id": "call",
            });
            assert!(forward_with(
                args(provider, &file),
                &mut input(&pre.to_string()),
                42,
                |_, _| { panic!("the old receiver has no event for a question starting") }
            )
            .is_none());
        }

        // Both endpoint versions without async support skip this question's hooks.
        for question_ids in [false, true] {
            std::fs::write(
                &file,
                serde_json::json!({"port": 9, "token": "t", "question_ids": question_ids})
                    .to_string(),
            )
            .unwrap();
            for name in ["PreToolUse", "PostToolUse"] {
                let hook = serde_json::json!({
                    "hook_event_name": name, "session_id": "s",
                    "tool_name": "request_user_input_async", "tool_use_id": "call",
                });
                assert!(forward_with(
                    args("codex", &file),
                    &mut input(&hook.to_string()),
                    42,
                    |_, _| panic!("this receiver cannot track async questions"),
                )
                .is_none());
            }
        }
    }

    #[test]
    fn question_hooks_forward_only_a_bounded_call_id() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        let mut endpoint: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        endpoint["question_ids"] = true.into();
        std::fs::write(&file, endpoint.to_string()).unwrap();
        for (provider, tool, end) in [
            ("claude", "AskUserQuestion", "PostToolUseFailure"),
            ("codex", "request_user_input", "PostToolUse"),
        ] {
            for (name, event) in [
                ("PreToolUse", AgentEvent::QuestionShown),
                ("PermissionRequest", AgentEvent::QuestionShown),
                (end, AgentEvent::QuestionAnswered),
            ] {
                for id in ["42 / call".to_string(), "x".repeat(129)] {
                    let hook = serde_json::json!({
                        "hook_event_name": name, "session_id": "s", "tool_name": tool,
                        "agent_id": "child",
                        "tool_use_id": id, "tool_input": PROMPT, "tool_response": PROMPT,
                    })
                    .to_string();
                    assert!(forward(args(provider, &file), &mut input(&hook), 42).is_some());
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut sent = String::new();
                    stream.read_to_string(&mut sent).unwrap();
                    assert!(!sent.contains(PROMPT));
                    let report: Report = serde_json::from_str(&sent).unwrap();
                    let call = QuestionCall::new(id);
                    let expected = if name == "PermissionRequest" && call.is_none() {
                        AgentEvent::QuestionPermission
                    } else {
                        event
                    };
                    assert_eq!(report.event, expected);
                    assert_eq!(report.agent.as_deref(), Some("child"));
                    assert_eq!(report.question_call, call);
                    assert!(!format!("{report:?}").contains("42 / call"));
                }
            }
        }
    }

    #[test]
    fn codex_async_question_at_turn_end_waits_for_the_next_prompt() {
        use crate::ai::model::SessionState as S;
        use crate::ai::sessions::Sessions;

        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        std::fs::write(
            &file,
            serde_json::json!({
                "port": listener.local_addr().unwrap().port(), "token": "t",
                "question_ids": true, "async_questions": true,
            })
            .to_string(),
        )
        .unwrap();

        let mut sessions = Sessions::default();
        for (at, name, tool, forward_it, state, changed) in [
            (0, "UserPromptSubmit", None, true, S::Working, true),
            (
                2400,
                "PreToolUse",
                Some("request_user_input_async"),
                true,
                S::NeedsYou,
                true,
            ),
            (
                2900,
                "PostToolUse",
                Some("request_user_input_async"),
                false,
                S::NeedsYou,
                false,
            ),
            (4800, "Stop", None, true, S::NeedsYou, false),
            (6000, "UserPromptSubmit", None, true, S::Working, true),
        ] {
            let hook = serde_json::json!({
                "hook_event_name": name, "session_id": "s", "tool_name": tool,
                "tool_use_id": "opaque-call", "tool_response": "{\"accepted\":true}",
                "tool_input": {"questions":[{"title":"tea or coffee?","options":["Tea","Coffee"]}]},
                "prompt": "Tea",
            });
            let sent = forward(args("codex", &file), &mut input(&hook.to_string()), at);
            assert_eq!(sent.is_some(), forward_it, "{name}");
            if forward_it {
                let (mut stream, _) = listener.accept().unwrap();
                let mut sent = String::new();
                stream.read_to_string(&mut sent).unwrap();
                assert!(!sent.contains("Tea"));
                let report: Report = serde_json::from_str(&sent).unwrap();
                assert_eq!(
                    sessions.apply_event(
                        &report.account,
                        &report.session,
                        "",
                        (report.event, report.question_call.as_ref()),
                        report.at,
                        at,
                    ),
                    changed,
                    "{name}"
                );
            }
            assert_eq!(sessions.list()[0].state, state, "{name}");
        }
    }

    #[test]
    fn does_nothing_and_does_not_wait_when_solmarin_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let hook = r#"{"hook_event_name":"Stop","session_id":"s"}"#;
        let missing = dir.path().join("none.json");
        assert!(
            forward_with(args("claude", &missing), &mut input(hook), 0, |_, _| {
                panic!("no connection for a missing endpoint")
            })
            .is_none()
        );

        // Exercise both a stale endpoint and a connection that never answers.
        let file = endpoint_file(dir.path(), 12345);
        for error in [io::ErrorKind::ConnectionRefused, io::ErrorKind::TimedOut] {
            let mut attempts = 0;
            let started = std::time::Instant::now();
            assert!(
                forward_with(args("claude", &file), &mut input(hook), 0, |addr, wait| {
                    assert_eq!(*addr, loopback(12345));
                    assert!(wait <= Duration::from_millis(250));
                    attempts += 1;
                    Err(error.into())
                })
                .is_none()
            );
            assert_eq!(attempts, 1);
            assert!(started.elapsed() < Duration::from_secs(1));
        }
    }

    #[test]
    fn ignores_what_it_does_not_understand() {
        let dir = tempfile::tempdir().unwrap();
        let file = endpoint_file(dir.path(), 9);
        for (provider, hook) in [
            ("other", r#"{"hook_event_name":"Stop","session_id":"s"}"#),
            ("claude", "not json"),
            (
                "claude",
                r#"{"hook_event_name":"PreToolUse","session_id":"s"}"#,
            ),
            ("claude", r#"{"hook_event_name":"Stop","session_id":""}"#),
        ] {
            assert!(forward(args(provider, &file), &mut input(hook), 0).is_none());
        }
        assert!(forward(std::iter::empty(), &mut input("{}"), 0).is_none());
    }

    /// Copilot CLI 1.0.129 events recorded on Windows, with every text, path and ID replaced.
    const COPILOT: &str = include_str!("../../tests/fixtures/copilot-hooks.jsonl");

    /// What one Copilot hook sends, if anything.
    fn copilot(listener: &TcpListener, file: &Path, hook: &str) -> Option<Report> {
        forward(args("copilot", file), &mut input(hook), 42)?;
        let (mut stream, _) = listener.accept().unwrap();
        let mut sent = String::new();
        stream.read_to_string(&mut sent).unwrap();
        assert!(!sent.contains(PROMPT), "{sent}");
        Some(serde_json::from_str(&sent).unwrap())
    }

    #[test]
    fn copilot_recorded_events_become_states_and_no_text_leaves() {
        use crate::ai::sessions::AgentEvent as E;

        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        let sent: Vec<_> = COPILOT
            .lines()
            .enumerate()
            .filter_map(|(at, line)| {
                let report = copilot(&listener, &file, &line.replace("<text>", PROMPT))?;
                assert_eq!(report.agent, None, "line {}", at + 1);
                Some((at + 1, report.session, report.event))
            })
            .collect();
        let main = || "<id-1>".to_string();
        assert_eq!(
            sent,
            [
                (2, main(), E::Started),
                (5, main(), E::Resumed),
                (6, main(), E::Finished),
                (11, main(), E::Resumed),
                // A question to the person, and their answer.
                (13, main(), E::FormShown),
                (14, main(), E::FormAnswered),
                (15, main(), E::Ended),
                (17, "<id-6>".to_string(), E::NeedsYou),
            ]
        );
    }

    #[test]
    fn a_copilot_subagent_is_filed_under_the_agent_that_started_it() {
        use crate::ai::sessions::AgentEvent as E;
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let file = endpoint_file(dir.path(), listener.local_addr().unwrap().port());
        // A sub-agent's hooks name its own ID as the session.
        let child = |mut hook: serde_json::Value| {
            hook["session_id"] = json!("child");
            hook["agent_id"] = json!("child");
            hook["parent_agent_id"] = json!("root");
            hook
        };
        let cases = [
            (
                child(json!({"hook_event_name": "PostToolUse", "tool_name": "Read"})),
                Some(("root", Some("child"), E::Resumed)),
            ),
            (
                child(json!({"hook_event_name": "Notification",
                    "notification_type": "permission_prompt"})),
                Some(("root", Some("child"), E::NeedsYou)),
            ),
            (
                json!({"hook_event_name": "SubagentStop", "session_id": "root",
                    "agent_id": "child"}),
                Some(("root", Some("child"), E::AgentEnded)),
            ),
            (child(json!({"hook_event_name": "UserPromptSubmit"})), None),
            (
                child(json!({"hook_event_name": "ErrorOccurred", "recoverable": false})),
                None,
            ),
            (
                json!({"hook_event_name": "ErrorOccurred", "session_id": "root",
                    "recoverable": false}),
                Some(("root", None, E::Failed)),
            ),
            (
                json!({"hook_event_name": "ErrorOccurred", "session_id": "root",
                    "recoverable": true}),
                None,
            ),
        ];
        for (hook, expected) in cases {
            let report = copilot(&listener, &file, &hook.to_string());
            assert_eq!(
                report
                    .as_ref()
                    .map(|r| (r.session.as_str(), r.agent.as_deref(), r.event)),
                expected,
                "{hook}"
            );
        }
    }
}
