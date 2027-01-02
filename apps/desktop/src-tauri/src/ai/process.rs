//! Running a vendor tool: find it, talk to it over its standard streams and always end it within a
//! time limit. Its standard error is discarded, so nothing it prints there is kept.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use super::model::UsageProblem;

/// The longest line accepted from a tool.
const MAX_LINE: u64 = 1024 * 1024;
/// The most lines accepted from one run.
const MAX_LINES: usize = 10_000;

/// The folders searched after `PATH`. A desktop app often gets a shorter `PATH` than a terminal.
fn extra_folders(home: &Path) -> Vec<PathBuf> {
    let mut folders = vec![
        home.join(".local").join("bin"),
        home.join(".claude").join("local"),
        home.join(".npm-global").join("bin"),
        home.join(".bun").join("bin"),
    ];
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            folders.push(PathBuf::from(local).join("Programs/OpenAI/Codex/bin"));
        }
        if let Some(roaming) = std::env::var_os("APPDATA") {
            folders.push(PathBuf::from(roaming).join("npm"));
        }
    } else {
        folders.push(PathBuf::from("/usr/local/bin"));
        folders.push(PathBuf::from("/opt/homebrew/bin"));
    }
    folders
}

fn find_in(name: &str, folders: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    folders
        .into_iter()
        // A relative entry would let the working folder choose the program.
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| {
            suffixes
                .iter()
                .map(move |suffix| folder.join(format!("{name}{suffix}")))
        })
        .find(|candidate| candidate.is_file())
}

/// Where the program `name` is installed, if it is.
#[must_use]
pub fn find_program(name: &str, home: &Path) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let vendor_folder = match name {
        "agy" if cfg!(windows) => {
            std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("agy/bin"))
        }
        "opencode" => Some(home.join(".opencode/bin")),
        _ => None,
    };
    find_in(
        name,
        std::env::split_paths(&path)
            .chain(extra_folders(home))
            .chain(vendor_folder),
    )
}

/// The `PATH` a tool runs with: the one the app has, then the folders searched for programs. A tool
/// installed with npm starts through `node`, which may be in another folder than the tool and not on
/// the short `PATH` of a desktop app. Outside Windows the tool's own folder comes first; on Windows
/// its shim looks there by itself.
fn child_path(program: &Path, home: &Path, path: Option<&OsStr>) -> Option<OsString> {
    let own = program
        .parent()
        .filter(|_| cfg!(not(windows)))
        .map(Path::to_path_buf);
    let others = path.into_iter().flat_map(std::env::split_paths);
    let folders = own
        .into_iter()
        .filter(|folder| folder.is_absolute())
        .chain(others)
        .chain(
            extra_folders(home)
                .into_iter()
                .filter(|folder| folder.is_absolute()),
        );
    std::env::join_paths(folders).ok()
}

/// Keeps a console program from opening a window beside the app.
fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn read_lines(output: ChildStdout, sender: Sender<String>) {
    let mut reader = BufReader::new(output);
    for _ in 0..MAX_LINES {
        let mut line = Vec::new();
        match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&line).into_owned();
                if sender.send(line).is_err() {
                    break;
                }
            }
        }
    }
}

fn read_frames(output: ChildStdout, sender: Sender<String>) {
    let mut reader = BufReader::new(output);
    for _ in 0..MAX_LINES {
        let Some(message) = frame(&mut reader) else {
            break;
        };
        if sender.send(message).is_err() {
            break;
        }
    }
}

/// One message behind its `Content-Length` header; `None` at the end or at anything else.
fn frame(reader: &mut impl BufRead) -> Option<String> {
    let mut length = None;
    loop {
        let mut header = String::new();
        if (&mut *reader).take(1024).read_line(&mut header).ok()? == 0 {
            return None;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse::<u64>().ok();
        }
    }
    let length = length.filter(|length| *length <= MAX_LINE)?;
    let mut message = vec![0; usize::try_from(length).ok()?];
    reader.read_exact(&mut message).ok()?;
    Some(String::from_utf8_lossy(&message).into_owned())
}

/// A running tool.
pub struct Run {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    deadline: Instant,
}

impl Run {
    pub fn start(command: Command, home: &Path, timeout: Duration) -> Result<Self, UsageProblem> {
        Self::start_with(command, home, timeout, read_lines)
    }

    /// Like [`Self::start`], for a tool that frames each message by its length instead of ending
    /// it with a new line. [`Self::line`] then gives one whole message.
    pub fn start_framed(
        command: Command,
        home: &Path,
        timeout: Duration,
    ) -> Result<Self, UsageProblem> {
        Self::start_with(command, home, timeout, read_frames)
    }

    fn start_with(
        mut command: Command,
        home: &Path,
        timeout: Duration,
        read: fn(ChildStdout, Sender<String>),
    ) -> Result<Self, UsageProblem> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        hide_window(&mut command);
        let path = std::env::var_os("PATH");
        if let Some(path) = child_path(Path::new(command.get_program()), home, path.as_deref()) {
            command.env("PATH", path);
        }
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                UsageProblem::NotInstalled
            } else {
                UsageProblem::Failed
            }
        })?;
        let input = child.stdin.take();
        let output = child.stdout.take().ok_or(UsageProblem::Failed)?;
        let (sender, lines) = mpsc::channel();
        // Not joined: it ends when the tool's output closes.
        std::thread::spawn(move || read(output, sender));
        Ok(Self {
            child,
            input,
            lines,
            deadline: Instant::now() + timeout,
        })
    }

    /// Writes one line to the tool.
    pub fn send(&mut self, line: &str) -> Result<(), UsageProblem> {
        let input = self.input.as_mut().ok_or(UsageProblem::Failed)?;
        writeln!(input, "{line}")
            .and_then(|()| input.flush())
            .map_err(|_| UsageProblem::Failed)
    }

    /// Writes one message to the tool, framed by its length.
    pub fn send_framed(&mut self, message: &str) -> Result<(), UsageProblem> {
        let input = self.input.as_mut().ok_or(UsageProblem::Failed)?;
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len())
            .and_then(|()| input.flush())
            .map_err(|_| UsageProblem::Failed)
    }

    /// Tells the tool there is nothing more to read.
    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Gives the remaining exchange a smaller budget without extending the overall deadline.
    pub fn limit_remaining(&mut self, timeout: Duration) {
        self.deadline = self.deadline.min(Instant::now() + timeout);
    }

    /// The next line the tool prints, or `None` once it has closed its output.
    pub fn line(&mut self) -> Result<Option<String>, UsageProblem> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
            Err(RecvTimeoutError::Timeout) => Err(UsageProblem::Timeout),
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.input = None;
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        // A `.cmd` shim leaves the real program running unless the whole tree is ended.
        #[cfg(windows)]
        {
            let mut command = Command::new("taskkill");
            command
                .args(["/T", "/F", "/PID", &self.child.id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            hide_window(&mut command);
            let _ = command.status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that stays silent for far longer than any limit used here.
    fn silent() -> Command {
        if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 30 127.0.0.1 >nul"]);
            command
        } else {
            let mut command = Command::new("sleep");
            command.arg("30");
            command
        }
    }

    #[test]
    fn a_silent_tool_is_ended_at_the_time_limit() {
        let started = Instant::now();
        let home = Path::new("home");
        let mut run = Run::start(silent(), home, Duration::from_millis(300)).unwrap();
        assert_eq!(run.line(), Err(UsageProblem::Timeout));
        drop(run);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_later_exchange_cannot_extend_the_original_deadline() {
        let home = Path::new("home");
        let mut run = Run::start(silent(), home, Duration::from_secs(2)).unwrap();
        let original = run.deadline;
        run.limit_remaining(Duration::from_secs(5));
        assert_eq!(run.deadline, original);
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let command = Command::new("solmarin-no-such-program");
        assert!(matches!(
            Run::start(command, Path::new("home"), Duration::from_secs(1)),
            Err(UsageProblem::NotInstalled)
        ));
    }

    #[test]
    fn finds_a_program_only_in_absolute_folders() {
        let root = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.cmd" } else { "tool" };
        std::fs::write(root.path().join(name), "").unwrap();
        assert_eq!(
            find_in("tool", [root.path().to_path_buf()]),
            Some(root.path().join(name))
        );
        assert_eq!(find_in("tool", [PathBuf::from(".")]), None);
        assert_eq!(find_in("other", [root.path().to_path_buf()]), None);
    }

    #[test]
    fn a_tool_runs_with_the_app_s_path_and_the_folders_searched_for_programs() {
        let root = tempfile::tempdir().unwrap();
        let [own, first, second, home] =
            ["own", "first", "second", "home"].map(|name| root.path().join(name));
        let given = std::env::join_paths([&first, &second]).unwrap();
        let folders =
            |path: Option<OsString>| std::env::split_paths(&path.unwrap()).collect::<Vec<_>>();
        let path = folders(child_path(&own.join("tool"), &home, Some(&given)));
        let mut wanted = vec![first, second];
        if cfg!(not(windows)) {
            wanted.insert(0, own.clone());
        }
        wanted.extend(extra_folders(&home));
        assert_eq!(path, wanted);
        assert!(path.contains(&home.join(".npm-global").join("bin")));
        // With no PATH at all, and a program named without a folder.
        let bare = folders(child_path(Path::new("tool"), &home, None));
        assert_eq!(bare, extra_folders(&home));
    }

    /// A tool in one folder that starts a runtime by its name, installed in another folder that is
    /// searched for programs and is not on the `PATH`.
    #[test]
    fn a_tool_finds_a_runtime_installed_apart_from_it() {
        let root = tempfile::tempdir().unwrap();
        let (home, apart) = (root.path().join("home"), root.path().join("tools"));
        let searched = home.join(".bun").join("bin");
        for folder in [&searched, &apart] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (runtime, tool) = if cfg!(windows) {
            (
                (searched.join("solmarin-test-runtime.cmd"), "@echo ran\r\n"),
                (apart.join("tool.cmd"), "@call solmarin-test-runtime\r\n"),
            )
        } else {
            (
                (
                    searched.join("solmarin-test-runtime"),
                    "#!/bin/sh\necho ran\n",
                ),
                (apart.join("tool"), "#!/usr/bin/env solmarin-test-runtime\n"),
            )
        };
        for (path, text) in [&runtime, &tool] {
            std::fs::write(path, text).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let mut run = Run::start(Command::new(&tool.0), &home, Duration::from_secs(10)).unwrap();
        let said = run.line().unwrap().unwrap_or_default();
        assert_eq!(said.trim(), "ran");
    }

    #[cfg(unix)]
    #[test]
    fn a_script_runs_with_the_interpreter_beside_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("solmarin-test-node", "#!/bin/sh\necho ran\n"),
            ("tool", "#!/usr/bin/env solmarin-test-node\n"),
        ] {
            let path = root.path().join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let command = Command::new(root.path().join("tool"));
        let mut run = Run::start(command, root.path(), Duration::from_secs(10)).unwrap();
        let said = run.line().unwrap().unwrap_or_default();
        assert_eq!(said.trim(), "ran");
    }
}
