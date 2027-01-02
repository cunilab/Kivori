//! Local-only process identity capture and top-level window activation.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use solmarin_protocol::bobber::displays::AgentHost;
use windows::core::BOOL;
use windows::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Console::{
    AttachConsole, FreeConsole, GetConsoleProcessList, GetConsoleWindow, ATTACH_PARENT_PROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FlashWindowEx, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, ShowWindowAsync, FLASHWINFO,
    FLASHW_TIMERNOFG, FLASHW_TRAY, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, WS_EX_TOOLWINDOW,
};

use super::foreground::{image_path, request_window_foreground, Owned};
use crate::ai::model::Provider;
use crate::ai::wire::{AgentOrigin, ConsoleIdentity, ProcessIdentity, MAX_ANCESTRY};
use crate::platform::bobber::AgentFocus;

#[repr(C)]
struct BasicProcessInfo {
    exit_status: i32,
    peb: *mut c_void,
    affinity: usize,
    priority: i32,
    pid: usize,
    parent: usize,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: u32,
        info: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> i32;
}

fn parent(process: HANDLE) -> Option<u32> {
    // SAFETY: ProcessBasicInformation (0) writes the documented pointer-sized C structure.
    let mut info = std::mem::MaybeUninit::<BasicProcessInfo>::uninit();
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            0,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<BasicProcessInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status >= 0 {
        // SAFETY: successful NTSTATUS means the entire fixed record was written.
        u32::try_from(unsafe { info.assume_init() }.parent)
            .ok()
            .filter(|&pid| pid != 0)
    } else {
        None
    }
}

fn created(process: HANDLE) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the four distinct output records are writable for the entire call.
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

fn open(pid: u32) -> Option<Owned> {
    // SAFETY: the OS validates the PID and limits the rights to querying process metadata.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(Owned)
}

/// Classify only native programs with an observed Windows launch. Shells can relay hooks, but
/// neither they nor terminal/editor hosts represent the session.
pub(crate) fn session_process(provider: Provider, origin: &AgentOrigin) -> Option<ProcessIdentity> {
    let expected = match provider {
        Provider::Claude => "claude.exe",
        Provider::Codex => "codex.exe",
        Provider::Copilot => "copilot.exe",
        Provider::Antigravity | Provider::OpenCode => return None,
    };
    if !origin.valid() {
        return None;
    }
    // The first process is the forwarder.
    choose_session_process(
        expected,
        origin
            .ancestry
            .iter()
            .skip(1)
            .map(|&identity| Some((identity, verified_image(identity)?))),
    )
}

/// The program of a process in a chain, only while its birth time matches. Image paths are never
/// kept or sent.
fn verified_image(identity: ProcessIdentity) -> Option<String> {
    let process = open(identity.pid)?;
    if created(process.0)? != identity.created {
        return None;
    }
    // SAFETY: the handle belongs to this verified process and stays open for the query.
    unsafe { image_path(process.0) }
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Programs that only relay a hook.
fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "cmd.exe" | "powershell.exe" | "pwsh.exe" | "bash.exe" | "sh.exe"
    )
}

fn choose_session_process(
    expected: &str,
    ancestors: impl Iterator<Item = Option<(ProcessIdentity, String)>>,
) -> Option<ProcessIdentity> {
    let mut selected = None;
    for ancestor in ancestors {
        let Some((identity, path)) = ancestor else {
            break;
        };
        let name = file_name(&path);
        match name.as_str() {
            "wsl.exe" | "wslhost.exe" | "wslservice.exe" | "sshd.exe" | "wsmprovhost.exe" => {
                return None;
            }
            name if name == expected => {
                if selected.replace(identity).is_some() {
                    return None;
                }
            }
            name if is_shell(name) => {}
            _ if selected.is_none() => return None,
            _ => {}
        }
    }
    selected
}

/// Whether the hook that captured `origin` was run by `program`: either it has ended and the chain
/// holds only the forwarder and the shells it started, or the chain passes through it.
pub(crate) fn relayed_by(origin: &AgentOrigin, program: ProcessIdentity) -> bool {
    outlived(origin, program, verified_image, process_exited)
        || passed_through(origin, program, verified_image, process_exited)
}

fn outlived(
    origin: &AgentOrigin,
    gone: ProcessIdentity,
    image: impl Fn(ProcessIdentity) -> Option<String>,
    exited: impl Fn(ProcessIdentity) -> Option<bool>,
) -> bool {
    origin.valid()
        && origin.parent == Some(gone.pid)
        && origin
            .ancestry
            .last()
            .is_some_and(|last| gone.created < last.created)
        && origin
            .ancestry
            .iter()
            .skip(1)
            .all(|&identity| image(identity).is_some_and(|path| is_shell(&file_name(&path))))
        && exited(gone) == Some(true)
}

/// Whether origin was captured below program: the chain holds that very process, and only shells
/// and ended processes stand between it and the forwarder.
fn passed_through(
    origin: &AgentOrigin,
    program: ProcessIdentity,
    image: impl Fn(ProcessIdentity) -> Option<String>,
    exited: impl Fn(ProcessIdentity) -> Option<bool>,
) -> bool {
    origin.valid()
        && origin
            .ancestry
            .iter()
            .skip(1)
            .position(|&process| process == program)
            .is_some_and(|between| {
                origin
                    .ancestry
                    .iter()
                    .skip(1)
                    .take(between)
                    .all(|&process| {
                        image(process).is_some_and(|path| is_shell(&file_name(&path)))
                            || exited(process) == Some(true)
                    })
            })
}

/// Follows the parents of `first` for as long as `more` allows and each can be opened and began
/// before its child. Also returns the parent of the last one, which is not in the chain.
fn walk(
    first: ProcessIdentity,
    mut up: Option<u32>,
    look: impl Fn(u32) -> Option<(u64, Option<u32>)>,
    more: impl Fn() -> bool,
) -> (Vec<ProcessIdentity>, Option<u32>) {
    let mut ancestry = vec![first];
    let mut child = first;
    while ancestry.len() < MAX_ANCESTRY && more() {
        let Some(pid) = up else { break };
        let Some((created, next)) = look(pid).filter(|&(created, _)| created < child.created)
        else {
            break;
        };
        child = ProcessIdentity { pid, created };
        ancestry.push(child);
        up = next;
    }
    (ancestry, up)
}

pub(crate) fn process_exited(identity: ProcessIdentity) -> Option<bool> {
    // SAFETY: query and wait rights only. The process was previously identified using this PID
    // and creation time. Windows returns invalid parameter when the PID no longer exists.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            identity.pid,
        )
    };
    let process = match handle {
        Ok(handle) => Owned(handle),
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Some(true),
        Err(_) => return None,
    };
    if created(process.0)? != identity.created {
        return Some(true);
    }
    // SAFETY: the handle remains open and the zero timeout never blocks.
    match unsafe { WaitForSingleObject(process.0, 0) } {
        WAIT_OBJECT_0 => Some(true),
        WAIT_TIMEOUT => Some(false),
        _ => None,
    }
}

pub(crate) fn awake_ms() -> Option<u64> {
    use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
    let mut time = 0;
    // SAFETY: writes a single 64-bit count in 100 ns units. It excludes suspended time.
    unsafe { QueryUnbiasedInterruptTime(&raw mut time) }
        .as_bool()
        .then_some(time / 10_000)
}

pub(crate) fn capture() -> Option<AgentOrigin> {
    let deadline = Instant::now() + Duration::from_millis(50);
    // SAFETY: the pseudo-handle is always valid and must not be closed.
    let current = unsafe { GetCurrentProcess() };
    let first = ProcessIdentity {
        pid: std::process::id(),
        created: created(current)?,
    };
    let (ancestry, next) = walk(
        first,
        parent(current),
        |pid| {
            let process = open(pid)?;
            Some((created(process.0)?, parent(process.0)))
        },
        || Instant::now() < deadline,
    );
    let console = if Instant::now() < deadline {
        current_console(&ancestry)
    } else {
        None
    };
    Some(AgentOrigin {
        ancestry,
        console,
        parent: next,
    })
}

fn current_console(ancestry: &[ProcessIdentity]) -> Option<ConsoleIdentity> {
    // SAFETY: the hook process may inherit a console. A temporary attachment is to that process's
    // own parent; no window is created or activated. The hook has already read its input.
    unsafe {
        let old = GetConsoleWindow();
        let attached = old.0.is_null() && AttachConsole(ATTACH_PARENT_PROCESS).is_ok();
        let hwnd = if attached { GetConsoleWindow() } else { old };
        let result = (|| {
            if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
                return None;
            }
            let mut ids = [0_u32; MAX_ANCESTRY];
            let count = GetConsoleProcessList(&mut ids) as usize;
            if count < 2
                || !ids
                    .get(..count)?
                    .iter()
                    .all(|id| ancestry.iter().any(|p| p.pid == *id))
            {
                return None;
            }
            let pid = owner_of(hwnd)?;
            let owner = ProcessIdentity {
                pid,
                created: created(open(pid)?.0)?,
            };
            Some(ConsoleIdentity {
                owner,
                window: hwnd.0 as usize as u64,
            })
        })();
        if attached {
            let _ = FreeConsole();
        }
        result
    }
}

fn owner_of(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: GetWindowThreadProcessId only writes the PID; the OS checks the HWND.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
}

#[derive(Clone, Copy)]
struct Candidate {
    hwnd: HWND,
    process: ProcessIdentity,
    host: AgentHost,
}

fn valid(candidate: Candidate) -> bool {
    let hwnd = candidate.hwnd;
    owner_of(hwnd) == Some(candidate.process.pid)
        && open(candidate.process.pid).and_then(|process| created(process.0)) == Some(candidate.process.created)
        // SAFETY: the OS validates the current window handle.
        && unsafe { IsWindowVisible(hwnd).as_bool() }
}

fn program(image: &str) -> Option<AgentHost> {
    let basename = image.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    match basename.as_str() {
        "orca.exe" => Some(AgentHost::Orca),
        "windowsterminal.exe" => Some(AgentHost::WindowsTerminal),
        "code.exe" | "code - insiders.exe" => Some(AgentHost::VsCode),
        "claude.exe" => Some(AgentHost::Claude),
        "codex.exe" => Some(AgentHost::Codex),
        // The device has no name of its own for Copilot, so every firmware shows it as an agent.
        "copilot.exe" => Some(AgentHost::Agent),
        _ => None,
    }
}

fn find(origin: &AgentOrigin) -> Option<Candidate> {
    if !origin.valid() {
        return None;
    }
    let processes: Vec<_> = origin
        .ancestry
        .iter()
        .filter_map(|&id| {
            let process = open(id.pid)?;
            if created(process.0)? != id.created {
                return None;
            }
            // SAFETY: the queried process handle remains live. Only the basename is classified.
            let host = program(&unsafe { image_path(process.0) }?)?;
            Some((id, host))
        })
        .collect();
    let mut windows = Vec::new();
    let mut scan = Scan {
        processes: &processes,
        windows: &mut windows,
    };
    // SAFETY: EnumWindows invokes the callback synchronously, before `scan` can go out of scope.
    let _ = unsafe {
        EnumWindows(
            Some(enum_window),
            LPARAM((&mut scan as *mut Scan<'_>) as isize),
        )
    };

    match choose(&processes, &windows, valid) {
        Ok(Some(target)) => return Some(target),
        Err(()) => return None,
        Ok(None) => {}
    }
    let console = origin.console?;
    let host = processes.iter().map(|(_, host)| *host).find(|host| {
        matches!(
            host,
            AgentHost::Agent | AgentHost::Claude | AgentHost::Codex
        )
    })?;
    let candidate = Candidate {
        hwnd: HWND(usize::try_from(console.window).ok()? as *mut c_void),
        process: console.owner,
        host,
    };
    // The console is shared only by captured ancestors and the forwarder. At least one verified
    // agent ancestor must still be alive for a claim that its own console was opened.
    valid(candidate).then_some(candidate)
}

/// An ambiguous nearest program must not fall through to an unrelated outer window.
fn choose(
    processes: &[(ProcessIdentity, AgentHost)],
    windows: &[Candidate],
    valid: impl Fn(Candidate) -> bool,
) -> Result<Option<Candidate>, ()> {
    for &(_, host) in processes {
        let mut matching = windows
            .iter()
            .copied()
            .filter(|window| window.host == host && valid(*window));
        if let Some(candidate) = matching.next() {
            return if matching.next().is_none() {
                Ok(Some(candidate))
            } else {
                Err(())
            };
        }
    }
    Ok(None)
}

struct Scan<'a> {
    processes: &'a [(ProcessIdentity, AgentHost)],
    windows: &'a mut Vec<Candidate>,
}

unsafe extern "system" fn enum_window(hwnd: HWND, state: LPARAM) -> BOOL {
    // SAFETY: the synchronous caller provides a live Scan; callbacks do not overlap.
    let scan = unsafe { &mut *(state.0 as *mut Scan<'_>) };
    let identity = owner_of(hwnd).and_then(|pid| {
        scan.processes
            .iter()
            .find(|(process, _)| process.pid == pid)
    });
    if let Some(&(process, host)) = identity {
        // SAFETY: these are window attributes, with no title, text or control access.
        if unsafe {
            IsWindowVisible(hwnd).as_bool()
                && GetWindow(hwnd, GW_OWNER).is_err()
                && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
        } {
            scan.windows.push(Candidate {
                hwnd,
                process,
                host,
            });
        }
    }
    BOOL(1)
}

pub(crate) fn focus(origin: &AgentOrigin, current: impl Fn() -> bool) -> AgentFocus {
    let Some(candidate) = find(origin).filter(|&candidate| current() && valid(candidate)) else {
        return AgentFocus::Missing;
    };
    let hwnd = candidate.hwnd;
    // SAFETY: the window and the process identity have just been checked.
    if unsafe { IsIconic(hwnd).as_bool() } {
        let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
    }
    if !current() || !valid(candidate) {
        return AgentFocus::Missing;
    }
    request_window_foreground(hwnd);
    let deadline = Instant::now() + Duration::from_millis(750);
    confirm(
        candidate.host,
        || current() && valid(candidate),
        // SAFETY: this reads the foreground handle without taking ownership.
        || unsafe { GetForegroundWindow() == hwnd },
        || {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
            true
        },
        || {
            let flash = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                uCount: 3,
                dwTimeout: 0,
            };
            // SAFETY: asks the shell to flash only this verified window. The return value describes
            // the prior window activation, not failure of the request.
            let _ = unsafe { FlashWindowEx(&flash) };
        },
    )
}

fn confirm(
    host: AgentHost,
    current: impl Fn() -> bool,
    mut focused: impl FnMut() -> bool,
    mut retry: impl FnMut() -> bool,
    attention: impl FnOnce(),
) -> AgentFocus {
    while current() {
        if focused() {
            return AgentFocus::Opened(host);
        }
        if !retry() {
            if current() {
                attention();
                return AgentFocus::Attention;
            }
            break;
        }
    }
    AgentFocus::Missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn native_session_processes_are_distinct_from_shells_and_hosts() {
        let process = |pid| ProcessIdentity {
            pid,
            created: u64::from(10 - pid),
        };
        let choose = |expected: &str, names: &[&str]| {
            choose_session_process(
                expected,
                names.iter().enumerate().map(|(index, name)| {
                    Some((process(u32::try_from(index).unwrap()), (*name).to_string()))
                }),
            )
        };
        for executable in ["Claude.exe", "codex.exe", "Copilot.exe"] {
            assert_eq!(
                choose(
                    &executable.to_ascii_lowercase(),
                    &[
                        "cmd.exe",
                        executable,
                        "powershell.exe",
                        "orca-terminal-host.exe",
                        "Orca.exe"
                    ],
                ),
                Some(process(1))
            );
        }
        assert_eq!(choose("copilot.exe", &["node.exe", "pwsh.exe"]), None);
        assert_eq!(
            choose("codex.exe", &["cmd.exe", "codex.exe", "sshd.exe"]),
            None
        );
        assert_eq!(
            choose("codex.exe", &["cmd.exe", "wsl.exe", "codex.exe"]),
            None
        );
        assert_eq!(choose("claude.exe", &["claude.exe", "claude.exe"]), None);
    }

    #[test]
    fn process_probe_distinguishes_a_real_childs_lifetime_and_creation_time() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::ReadLine() | Out-Null",
            ])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let handle = open(pid).expect("open real child");
        let birth = created(handle.0).expect("child creation time");
        let process = ProcessIdentity {
            pid,
            created: birth,
        };
        let living = process_exited(process);
        let reused = process_exited(ProcessIdentity {
            pid,
            created: birth - 1,
        });
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        let ended = process_exited(process);
        assert_eq!(living, Some(false));
        assert_eq!(reused, Some(true));
        assert_eq!(ended, Some(true));
    }

    #[test]
    fn passed_through_accepts_only_shells_and_ended_processes_before_the_agent() {
        let agent = ProcessIdentity {
            pid: 42,
            created: 100,
        };
        let shell = |pid| ProcessIdentity {
            pid,
            created: u64::from(pid),
        };
        let origin = |between: Vec<(&str, ProcessIdentity)>| {
            let mut ancestry = vec![ProcessIdentity {
                pid: 1,
                created: 200,
            }];
            for (_, process) in &between {
                ancestry.push(ProcessIdentity {
                    pid: process.pid,
                    created: 150,
                });
            }
            ancestry.push(ProcessIdentity {
                pid: agent.pid,
                created: 100,
            });
            ancestry.push(ProcessIdentity {
                pid: 50,
                created: 50,
            });
            ancestry.push(ProcessIdentity {
                pid: 51,
                created: 40,
            });
            AgentOrigin {
                ancestry,
                console: None,
                parent: Some(51),
            }
        };
        let image = |process: ProcessIdentity| match process.pid {
            2 | 3 => Some(format!(
                r"C:\Programs\{}",
                if process.pid == 2 {
                    "powershell.exe"
                } else {
                    "cmd.exe"
                }
            )),
            42 => Some(r"C:\Programs\claude.exe".to_string()),
            _ => Some(r"C:\Programs\node.exe".to_string()),
        };
        let exited = |process: ProcessIdentity| match process.pid {
            3 => Some(true),
            42 => Some(false),
            _ => Some(false),
        };

        assert!(passed_through(
            &origin(vec![("shell", shell(2))]),
            agent,
            image,
            exited,
        ));
        assert!(passed_through(
            &origin(vec![("ended shell", shell(3))]),
            agent,
            image,
            exited,
        ));
        assert!(passed_through(
            &origin(vec![("running shell", shell(2))]),
            agent,
            image,
            |_| Some(false),
        ));

        for running in [
            ProcessIdentity {
                pid: 60,
                created: 60,
            },
            ProcessIdentity {
                pid: 61,
                created: 61,
            },
        ] {
            let chain = origin(vec![("running", running)]);
            assert!(!passed_through(
                &chain,
                agent,
                |_| Some(r"C:\Programs\claude.exe".to_string()),
                |_| Some(false),
            ));
        }
        let unreadable = shell(62);
        assert!(!passed_through(
            &origin(vec![("unreadable", unreadable)]),
            agent,
            |_| None,
            |_| None,
        ));

        let reused = ProcessIdentity {
            pid: agent.pid,
            created: agent.created + 1,
        };
        assert!(!passed_through(
            &origin(vec![("shell", shell(2))]),
            reused,
            image,
            exited,
        ));
    }

    #[test]
    fn only_shells_started_by_the_ended_program_are_a_hook_that_outlived_it() {
        let gone = ProcessIdentity {
            pid: 7,
            created: 10,
        };
        let told = |names: &[&str], parent, ended, gone: ProcessIdentity| {
            let ancestry = (0..=names.len())
                .map(|index| ProcessIdentity {
                    pid: 100 + u32::try_from(index).unwrap(),
                    created: 100 - index as u64,
                })
                .collect();
            let origin = AgentOrigin {
                ancestry,
                console: None,
                parent,
            };
            outlived(
                &origin,
                gone,
                // The first in the chain is the forwarder, whose image is not looked at.
                |identity| {
                    let name = usize::try_from(identity.pid)
                        .ok()
                        .and_then(|pid| pid.checked_sub(101))
                        .and_then(|index| names.get(index))?;
                    if name.is_empty() {
                        None
                    } else {
                        Some(format!(r"C:\Programs\{name}"))
                    }
                },
                |identity| {
                    if identity == gone {
                        return ended;
                    }
                    let name = usize::try_from(identity.pid)
                        .ok()
                        .and_then(|pid| pid.checked_sub(101))
                        .and_then(|index| names.get(index));
                    if name.is_some_and(|name| is_shell(name)) {
                        ended
                    } else {
                        None
                    }
                },
            )
        };
        for shells in [
            &[][..],
            &["powershell.exe"],
            &["PwSh.exe", "cmd.exe", "bash.exe", "sh.exe"],
        ] {
            assert!(told(shells, Some(7), Some(true), gone), "{shells:?}");
        }
        for other in ["node.exe", "claude.exe", "wsl.exe", "explorer.exe", ""] {
            assert!(
                !told(&["powershell.exe", other], Some(7), Some(true), gone),
                "{other:?}"
            );
        }
        let shell = &["powershell.exe"][..];
        assert!(!told(shell, Some(8), Some(true), gone));
        assert!(!told(shell, None, Some(true), gone));
        assert!(!told(shell, Some(7), Some(false), gone));
        assert!(!told(shell, Some(7), None, gone));
        // A process that began after the shell did not start it.
        let later = ProcessIdentity {
            created: 200,
            ..gone
        };
        assert!(!told(shell, Some(7), Some(true), later));
    }

    #[test]
    fn a_chain_names_the_process_it_stops_before() {
        let first = ProcessIdentity {
            pid: 1,
            created: 50,
        };
        // Process 2 is running, 3 cannot be opened, 4 is a newer program with a reused number.
        let look = |pid| match pid {
            2 => Some((40, Some(3))),
            5 => Some((40, Some(4))),
            4 => Some((45, None)),
            6 => Some((40, None)),
            _ => None,
        };
        let chain = |up| {
            let (ancestry, parent) = walk(first, Some(up), look, || true);
            (ancestry.iter().map(|p| p.pid).collect::<Vec<_>>(), parent)
        };
        assert_eq!(chain(2), (vec![1, 2], Some(3)));
        assert_eq!(chain(5), (vec![1, 5], Some(4)));
        assert_eq!(chain(6), (vec![1, 6], None));
        // Out of time.
        assert_eq!(walk(first, Some(2), look, || false), (vec![first], Some(2)));
    }

    #[test]
    fn a_captured_chain_keeps_the_process_it_stops_before() {
        let origin = capture().expect("current process identity");
        let last = origin.ancestry.last().expect("this process at least");
        let process = open(last.pid).expect("a process in the chain is running");
        assert_eq!(origin.parent, parent(process.0));
    }

    #[test]
    fn a_real_shell_of_an_ended_program_is_a_hook_that_outlived_it() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const NO_WINDOW: u32 = 0x0800_0000;
        let identity = |pid| ProcessIdentity {
            pid,
            created: created(open(pid).expect("open real child").0).expect("creation time"),
        };
        let shell = || {
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[Console]::ReadLine() | Out-Null",
                ])
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        };
        // Stands for the agent: it runs first and ends while a younger shell is still there.
        let mut agent = shell();
        let gone = identity(agent.id());
        let mut hook = shell();
        let running = identity(hook.id());
        let origin = AgentOrigin {
            ancestry: vec![
                ProcessIdentity {
                    pid: std::process::id(),
                    created: running.created + 1,
                },
                running,
            ],
            console: None,
            parent: Some(gone.pid),
        };
        let while_running = relayed_by(&origin, gone);
        drop(agent.stdin.take());
        assert!(agent.wait().unwrap().success());
        let once_ended = relayed_by(&origin, gone);
        drop(hook.stdin.take());
        assert!(hook.wait().unwrap().success());
        assert!(!while_running);
        assert!(once_ended);
    }

    #[test]
    fn a_real_running_parent_with_an_ended_shell_below_it_passes_through() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const NO_WINDOW: u32 = 0x0800_0000;
        let mut parent = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "exit 0"])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        assert!(child.wait().unwrap().success());

        let parent_process = ProcessIdentity {
            pid: parent.id(),
            created: 200,
        };
        let ended_child = ProcessIdentity {
            pid: child.id(),
            created: 300,
        };
        let origin = AgentOrigin {
            ancestry: vec![
                ProcessIdentity {
                    pid: std::process::id(),
                    created: 400,
                },
                ended_child,
                parent_process,
                ProcessIdentity {
                    pid: std::process::id() + 1,
                    created: 100,
                },
            ],
            console: None,
            parent: Some(std::process::id() + 2),
        };
        assert!(relayed_by(&origin, parent_process));

        parent.kill().ok();
        parent.wait().ok();
    }

    #[test]
    fn walks_past_windowless_launchers_and_refuses_ambiguous_or_reused_windows() {
        let process = |pid| ProcessIdentity {
            pid,
            created: u64::from(pid) * 100,
        };
        let window = |pid, handle, host| Candidate {
            hwnd: HWND(handle as *mut c_void),
            process: process(pid),
            host,
        };
        let processes = [
            (process(8), AgentHost::Codex),
            (process(4), AgentHost::Orca),
            (process(3), AgentHost::Orca),
        ];
        let target = window(3, 11, AgentHost::Orca);
        assert_eq!(
            choose(&processes, &[target], |_| true)
                .unwrap()
                .unwrap()
                .process
                .pid,
            3
        );
        assert!(choose(&processes, &[target], |_| false).unwrap().is_none());
        assert!(choose(
            &processes,
            &[target, window(4, 12, AgentHost::Orca)],
            |_| true
        )
        .is_err());
        assert_eq!(program("explorer.exe"), None);
        assert_eq!(program("orca-terminal-host.exe"), None);
        assert_eq!(
            program("WindowsTerminal.exe"),
            Some(AgentHost::WindowsTerminal)
        );
    }

    #[test]
    fn reports_focus_only_after_confirmation_and_requests_attention_only_for_a_current_target() {
        let attempts = Cell::new(0);
        let outcome = confirm(
            AgentHost::Orca,
            || true,
            || {
                attempts.set(attempts.get() + 1);
                attempts.get() == 3
            },
            || true,
            || panic!("a confirmed window needs no attention request"),
        );
        assert_eq!(outcome, AgentFocus::Opened(AgentHost::Orca));
        let attention = Cell::new(false);
        assert_eq!(
            confirm(
                AgentHost::Orca,
                || true,
                || false,
                || false,
                || attention.set(true)
            ),
            AgentFocus::Attention
        );
        assert!(attention.get());
        assert_eq!(
            confirm(
                AgentHost::Orca,
                || false,
                || true,
                || false,
                || panic!("stale target")
            ),
            AgentFocus::Missing
        );
    }

    #[test]
    #[ignore = "Observes this test process's live ancestry and windows without activating them"]
    fn dry_run_of_the_current_terminal_window_lookup() {
        let started = Instant::now();
        let origin = capture().expect("current process identity");
        assert!(origin.valid());
        let capture_time = started.elapsed();
        let found = find(&origin).map(|candidate| candidate.host);
        println!(
            "{} process identities in {capture_time:?}; eligible host {found:?}",
            origin.ancestry.len()
        );
    }

    #[test]
    fn a_copilot_window_is_an_agent_window_to_bobber() {
        assert_eq!(
            program(r"C:\Tools\copilot-win32-x64\Copilot.exe"),
            Some(AgentHost::Agent)
        );
    }
}
