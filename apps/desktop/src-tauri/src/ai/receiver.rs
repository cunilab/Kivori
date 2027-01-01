//! The app's side of the hook link: a listener on this computer only.
//!
//! One of the two files the offline guards let use a socket (ADR-0020). It only listens on
//! 127.0.0.1, wants the token of this run, reads a few kilobytes at most and never answers, so it
//! can neither approve, deny nor slow an agent.

use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::model::Provider;
use super::wire::{valid_session, Endpoint, Report, MAX_MESSAGE};

/// How long one connection may take to deliver its message.
const READ_LIMIT: Duration = Duration::from_secs(1);
/// Connections handled at once. More are closed unread.
const MAX_OPEN: usize = 16;

/// The only address this link ever uses.
pub(super) fn loopback(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// Listening until dropped.
pub struct Receiver {
    port: u16,
    endpoint_file: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Receiver {
    /// Listens and writes `endpoint_file`, which is how forwarders find this run.
    pub fn start(
        endpoint_file: &Path,
        on_report: impl Fn(Report) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(loopback(0))?;
        let port = listener.local_addr()?.port();
        let token = token()?;
        write_private(
            endpoint_file,
            &serde_json::to_vec(&Endpoint {
                capture_origin: cfg!(windows),
                capture_parent: cfg!(windows),
                question_ids: true,
                async_questions: true,
                port,
                token: token.clone(),
            })?,
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let token: Arc<str> = token.into();
        let on_report: Arc<dyn Fn(Report) + Send + Sync> = Arc::new(on_report);
        let open = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(VecDeque::new()));
        let launched = std::thread::Builder::new()
            .name("ai-receiver".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        // Never spin if accepting keeps failing.
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    };
                    if open.fetch_add(1, Ordering::SeqCst) >= MAX_OPEN {
                        open.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let (token, on_report) = (Arc::clone(&token), Arc::clone(&on_report));
                    let open = Arc::clone(&open);
                    let seen = Arc::clone(&seen);
                    std::thread::spawn(move || {
                        if let Some(report) = receive(stream, &token) {
                            if report.source_event.as_ref().is_none_or(|id| {
                                let mut seen = seen
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if seen.contains(id) {
                                    return false;
                                }
                                if seen.len() >= 2048 {
                                    seen.pop_front();
                                }
                                seen.push_back(id.clone());
                                true
                            }) {
                                on_report(report);
                            }
                        }
                        open.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
        if let Err(error) = launched {
            let _ = fs::remove_file(endpoint_file);
            return Err(error);
        }
        Ok(Self {
            port,
            endpoint_file: endpoint_file.to_path_buf(),
            stop,
        })
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.endpoint_file);
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accepting thread so it can end.
        let _ = TcpStream::connect_timeout(&loopback(self.port), Duration::from_millis(200));
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes a file only this user can read. On Windows the app's data folder already is private.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    drop(file);
    fs::rename(&tmp, path)
}

/// Takes the same time for every wrong token of the right length.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |difference, (x, y)| difference | (x ^ y))
            == 0
}

/// One connection's report, if it is small, timely, well formed and carries the token.
fn receive(mut stream: TcpStream, token: &str) -> Option<Report> {
    let deadline = Instant::now() + READ_LIMIT;
    let mut message = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        message.extend_from_slice(&chunk[..read]);
        if message.len() > MAX_MESSAGE {
            return None;
        }
        if chunk[..read].contains(&b'\n') {
            break;
        }
    }
    let mut report: Report = serde_json::from_slice(&message).ok()?;
    let account =
        report.account.len() <= 32 && report.account.bytes().all(|b| b.is_ascii_hexdigit());
    let ids = valid_session(&report.session) && report.agent.as_deref().is_none_or(valid_session);
    let source = if report.provider == Provider::OpenCode {
        let now = super::clock::Now::read();
        report.at = now.up.saturating_sub(now.wall.saturating_sub(report.at));
        report.source_event.as_deref().is_some_and(valid_session)
    } else {
        report.source_event.is_none()
    };
    report.origin = report.origin.filter(|origin| origin.valid());
    (same(&report.token, token) && account && ids && source).then_some(report)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::ai::sessions::AgentEvent;

    fn started() -> (
        tempfile::TempDir,
        Receiver,
        Endpoint,
        mpsc::Receiver<Report>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("endpoint.json");
        let (sender, reports) = mpsc::channel();
        let receiver = Receiver::start(&file, move |report| {
            let _ = sender.send(report);
        })
        .unwrap();
        let endpoint: Endpoint = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(endpoint.capture_parent, cfg!(windows));
        (dir, receiver, endpoint, reports)
    }

    fn report(token: &str, session: &str) -> String {
        serde_json::to_string(&Report {
            token: token.to_string(),
            provider: Provider::Claude,
            account: "0123456789abcdef".to_string(),
            session: session.to_string(),
            agent: None,
            event: AgentEvent::Started,
            question_call: None,
            source_event: None,
            at: 1,
            origin: None,
        })
        .unwrap()
    }

    fn send(port: u16, bytes: &[u8]) {
        let mut stream = TcpStream::connect(loopback(port)).unwrap();
        // The receiver may close first when it refuses.
        let _ = stream.write_all(bytes);
    }

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn listens_on_this_computer_only() {
        let listener = TcpListener::bind(loopback(0)).unwrap();
        assert_eq!(listener.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        assert!(loopback(80).ip().is_loopback());
    }

    #[test]
    fn two_opencode_folders_report_the_same_event_only_once() {
        let (_dir, _receiver, endpoint, reports) = started();
        for (id, event) in [("evt-start", "started"), ("evt-finish", "finished")] {
            let message = serde_json::json!({
                "token": endpoint.token, "provider": "opencode", "account": "0123456789abcdef",
                "session": "root", "event": event, "source_event": id, "at": super::super::now_ms()
            })
            .to_string();
            send(endpoint.port, message.as_bytes());
            send(endpoint.port, message.as_bytes());
            let report = reports.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(report.source_event.as_deref(), Some(id));
            assert!(reports.recv_timeout(Duration::from_millis(100)).is_err());
        }
    }

    #[test]
    fn takes_a_report_with_the_token_and_nothing_else() {
        let (_dir, receiver, endpoint, reports) = started();
        assert_eq!(endpoint.port, receiver.port);
        assert!(endpoint.question_ids);
        assert!(endpoint.async_questions);
        let good = report(&endpoint.token, "good");
        let wrong = report(&"0".repeat(64), "wrong token");
        let empty = report("", "no token");
        let extra = good.replacen('{', r#"{"approve":true,"#, 1);
        let huge = report(&endpoint.token, &"s".repeat(MAX_MESSAGE));
        let long = report(&endpoint.token, &"s".repeat(129));
        let long_agent = good.replacen('{', &format!(r#"{{"agent":"{}","#, "a".repeat(129)), 1);
        for bad in [
            wrong,
            empty,
            extra,
            huge,
            long,
            long_agent,
            "GET / HTTP/1.1".to_string(),
            "not json".to_string(),
        ] {
            send(endpoint.port, format!("{bad}\n").as_bytes());
        }
        send(endpoint.port, format!("{good}\n").as_bytes());
        assert_eq!(reports.recv_timeout(WAIT).unwrap().session, "good");
        assert!(reports.recv_timeout(Duration::from_millis(500)).is_err());
    }

    #[test]
    fn a_silent_connection_is_dropped_and_does_not_hold_up_others() {
        let (_dir, _receiver, endpoint, reports) = started();
        let mut silent = TcpStream::connect(loopback(endpoint.port)).unwrap();
        let started = Instant::now();
        send(
            endpoint.port,
            format!("{}\n", report(&endpoint.token, "quick")).as_bytes(),
        );
        assert_eq!(reports.recv_timeout(WAIT).unwrap().session, "quick");
        assert!(started.elapsed() < READ_LIMIT);
        // The receiver closes it, having said nothing.
        silent.set_read_timeout(Some(WAIT)).unwrap();
        let mut answer = Vec::new();
        let _ = silent.read_to_end(&mut answer);
        assert!(answer.is_empty());
        assert!(started.elapsed() < WAIT);
    }

    #[test]
    fn each_start_has_its_own_token_and_stopping_removes_the_address() {
        let (dir, receiver, endpoint, _reports) = started();
        let file = dir.path().join("endpoint.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(receiver);
        assert!(!file.exists());
        let (_dir, _again, next, _reports) = started();
        assert_ne!(next.token, endpoint.token);
        assert_eq!(next.token.len(), 64);
    }
}
