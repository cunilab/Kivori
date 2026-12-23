//! Running a vendor tool: find it, talk to it over its standard streams and always end it within a
//! time limit. Its standard error is discarded, so nothing it prints there is kept.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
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
    find_in(
        name,
        std::env::split_paths(&path).chain(extra_folders(home)),
    )
}

/// `path` with the program's own folder in front.
fn path_with(program: &Path, path: Option<&OsStr>) -> Option<OsString> {
    let folder = program.parent().filter(|folder| folder.is_absolute())?;
    let others = path.into_iter().flat_map(std::env::split_paths);
    std::env::join_paths(std::iter::once(folder.to_path_buf()).chain(others)).ok()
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

/// A running tool.
pub struct Run {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    deadline: Instant,
}

impl Run {
    pub fn start(mut command: Command, timeout: Duration) -> Result<Self, UsageProblem> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        hide_window(&mut command);
        // An app opened from the macOS or Linux desktop has a short PATH. A tool installed with npm
        // starts through `env node`, and that node is beside it.
        if cfg!(not(windows)) {
            let path = std::env::var_os("PATH");
            if let Some(path) = path_with(Path::new(command.get_program()), path.as_deref()) {
                command.env("PATH", path);
            }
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
        std::thread::spawn(move || {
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
        });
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

    /// Tells the tool there is nothing more to read.
    pub fn close_input(&mut self) {
        self.input = None;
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
        let mut run = Run::start(silent(), Duration::from_millis(300)).unwrap();
        assert_eq!(run.line(), Err(UsageProblem::Timeout));
        drop(run);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let command = Command::new("kivori-no-such-program");
        assert!(matches!(
            Run::start(command, Duration::from_secs(1)),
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
    fn a_tool_finds_the_programs_beside_it_first() {
        let root = tempfile::tempdir().unwrap();
        let (own, other) = (root.path().join("own"), root.path().join("other"));
        let folders =
            |path: Option<OsString>| std::env::split_paths(&path.unwrap()).collect::<Vec<_>>();
        let path = path_with(&own.join("tool"), Some(other.as_os_str()));
        assert_eq!(folders(path), [own.clone(), other]);
        assert_eq!(folders(path_with(&own.join("tool"), None)), [own]);
        assert_eq!(path_with(Path::new("tool"), None), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_script_runs_with_the_interpreter_beside_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("kivori-test-node", "#!/bin/sh\necho ran\n"),
            ("tool", "#!/usr/bin/env kivori-test-node\n"),
        ] {
            let path = root.path().join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let command = Command::new(root.path().join("tool"));
        let mut run = Run::start(command, Duration::from_secs(10)).unwrap();
        assert_eq!(run.line(), Ok(Some("ran".to_string())));
    }
}
