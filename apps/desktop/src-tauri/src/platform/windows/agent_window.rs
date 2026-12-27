//! Local-only process identity capture and top-level window activation.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use kivori_protocol::buoy::displays::AgentHost;
use windows::core::BOOL;
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::System::Console::{
    AttachConsole, FreeConsole, GetConsoleProcessList, GetConsoleWindow, ATTACH_PARENT_PROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FlashWindowEx, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, ShowWindowAsync, FLASHWINFO,
    FLASHW_TIMERNOFG, FLASHW_TRAY, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, WS_EX_TOOLWINDOW,
};

use super::foreground::{image_path, request_window_foreground, Owned};
use crate::ai::wire::{AgentOrigin, ConsoleIdentity, ProcessIdentity, MAX_ANCESTRY};
use crate::platform::buoy::AgentFocus;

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

pub(crate) fn capture() -> Option<AgentOrigin> {
    let deadline = Instant::now() + Duration::from_millis(4);
    // SAFETY: the pseudo-handle is always valid and must not be closed.
    let current = unsafe { GetCurrentProcess() };
    let first = ProcessIdentity {
        pid: std::process::id(),
        created: created(current)?,
    };
    let mut ancestry = vec![first];
    let mut up = parent(current);
    let mut child = first;
    while ancestry.len() < MAX_ANCESTRY && Instant::now() < deadline {
        let Some(pid) = up else { break };
        let Some(process) = open(pid) else { break };
        let Some(birth) = created(process.0).filter(|&birth| birth < child.created) else {
            break;
        };
        child = ProcessIdentity {
            pid,
            created: birth,
        };
        ancestry.push(child);
        up = parent(process.0);
    }
    let console = if Instant::now() < deadline {
        current_console(&ancestry)
    } else {
        None
    };
    Some(AgentOrigin { ancestry, console })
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
    let host = processes
        .iter()
        .map(|(_, host)| *host)
        .find(|host| matches!(host, AgentHost::Claude | AgentHost::Codex))?;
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
}
