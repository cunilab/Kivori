//! Windows CPU, RAM and local time via plain Win32 calls. Every failed call is `None`: unknown,
//! never a guessed 0.

use solmarin_model::desk::ClockTime;
use solmarin_protocol::bobber::LocalTime;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::platform::system::{CpuTimes, SystemProbe};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsSystemProbe;

/// `FILETIME` (two 32-bit halves) -> 100 ns ticks.
fn filetime_ticks(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

/// `GetSystemTimes` reports kernel time INCLUDING idle time, so total is kernel + user.
fn compose_cpu_times(idle: u64, kernel: u64, user: u64) -> CpuTimes {
    CpuTimes {
        idle,
        total: kernel.saturating_add(user),
    }
}

impl SystemProbe for WindowsSystemProbe {
    fn cpu_times(&self) -> Option<CpuTimes> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: the three pointers are valid, writable `FILETIME`s that outlive the call.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        Some(compose_cpu_times(
            filetime_ticks(idle),
            filetime_ticks(kernel),
            filetime_ticks(user),
        ))
    }

    fn ram_percent(&self) -> Option<u8> {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: `status` is a valid, writable MEMORYSTATUSEX with `dwLength` set as required.
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status.dwMemoryLoad.min(100) as u8)
    }
}

/// The local wall-clock time of day.
pub fn local_time() -> Option<ClockTime> {
    local_date_time().map(|local| local.time)
}

/// Local date and clock time sampled together.
pub fn local_date_time() -> Option<LocalTime> {
    // SAFETY: `GetLocalTime` takes no arguments and cannot fail.
    let t = unsafe { GetLocalTime() };
    local_from_system_time(t)
}

pub fn local_at(unix_ms: u64) -> Option<LocalTime> {
    local_from_system_time(local_system_time_at(unix_ms)?)
}

pub fn local_system_time_at(unix_ms: u64) -> Option<SYSTEMTIME> {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = unix_ms
        .checked_mul(10_000)?
        .checked_add(116_444_736_000_000_000)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: outputs are writable; None selects the current system time zone.
    unsafe {
        FileTimeToSystemTime(&file_time, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

pub fn twelve_hour() -> Option<bool> {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
    let mut format = [0_u16; 2];
    // SAFETY: null selects the user's locale and the supplied buffer is writable.
    let count = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_ITIME, Some(&mut format)) };
    match (count, format[0]) {
        (2, 48) => Some(true),
        (2, 49) => Some(false),
        _ => None,
    }
}

pub fn idle_ms() -> Option<u64> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure has the size required by GetLastInputInfo.
    unsafe {
        GetLastInputInfo(&mut info)
            .as_bool()
            .then(|| u64::from(GetTickCount().wrapping_sub(info.dwTime)))
    }
}

fn local_from_system_time(t: SYSTEMTIME) -> Option<LocalTime> {
    Some(LocalTime {
        time: clock_from_parts(t.wHour, t.wMinute, t.wSecond)?,
        month: t.wMonth.try_into().ok()?,
        day: t.wDay.try_into().ok()?,
        weekday: if t.wDayOfWeek == 0 {
            7
        } else {
            t.wDayOfWeek.try_into().ok()?
        },
    })
}

fn clock_from_parts(hour: u16, minute: u16, second: u16) -> Option<ClockTime> {
    // A leap second can report 60; clamp so the wire contract (0..=59) holds.
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(ClockTime {
        hour: hour as u8,
        minute: minute as u8,
        second: second.min(59) as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Times read-only Windows observations without launching the desktop app"]
    fn bobber_observation_cost() {
        use std::hint::black_box;
        use std::time::{Duration, Instant};
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let probe = WindowsSystemProbe;
        let measure = |name, sample: &dyn Fn()| {
            let started = Instant::now();
            for _ in 0..2000 {
                sample();
            }
            println!(
                "{name}: {:.2} us/observation",
                started.elapsed().as_secs_f64() * 1e6 / 2000.0
            );
        };
        measure("CPU and RAM", &|| {
            black_box(probe.cpu_times().expect("CPU sample"));
            black_box(probe.ram_percent().expect("memory sample"));
        });
        measure("last input", &|| {
            black_box(idle_ms());
        });
        measure("local clock", &|| {
            black_box(local_date_time());
        });
        let media = super::super::WindowsMediaObserver::new();
        std::thread::sleep(Duration::from_secs(1));
        let own_cpu = || {
            let [mut birth, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: the process pseudo-handle and all four writable outputs are valid.
            unsafe {
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut birth,
                    &mut exit,
                    &mut kernel,
                    &mut user,
                )
            }
            .expect("process CPU time");
            filetime_ticks(kernel) + filetime_ticks(user)
        };
        let mut monitor = crate::platform::system::SystemMonitor::new(probe);
        let started = Instant::now();
        let cpu = own_cpu();
        for tick in 1..=6 {
            black_box(monitor.sample());
            black_box(crate::ai::bobber::displays::media(1, &media));
            black_box(local_date_time());
            if tick == 1 {
                black_box(idle_ms());
            }
            std::thread::sleep(Duration::from_secs(tick).saturating_sub(started.elapsed()));
        }
        let cpu_ms = (own_cpu() - cpu) as f64 / 10_000.0;
        println!("six seconds with the native observers: {cpu_ms:.2} ms process CPU");
    }

    #[test]
    fn filetime_joins_high_and_low_halves() {
        let ft = FILETIME {
            dwLowDateTime: 0x0000_0002,
            dwHighDateTime: 0x0000_0001,
        };
        assert_eq!(filetime_ticks(ft), 0x1_0000_0002);
        assert_eq!(filetime_ticks(FILETIME::default()), 0);
        let max = FILETIME {
            dwLowDateTime: u32::MAX,
            dwHighDateTime: u32::MAX,
        };
        assert_eq!(filetime_ticks(max), u64::MAX);
    }

    #[test]
    fn kernel_time_includes_idle_so_total_is_kernel_plus_user() {
        let t = compose_cpu_times(300, 500, 200);
        assert_eq!(t.idle, 300);
        assert_eq!(t.total, 700, "idle must not be added a second time");
    }

    #[test]
    fn clock_parts_are_validated_and_leap_second_clamped() {
        let t = clock_from_parts(23, 59, 60).expect("leap second");
        assert_eq!((t.hour, t.minute, t.second), (23, 59, 59));
        assert!(clock_from_parts(24, 0, 0).is_none());
        assert!(clock_from_parts(0, 60, 0).is_none());
    }
}
