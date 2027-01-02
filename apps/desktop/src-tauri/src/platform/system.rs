//! CPU and RAM monitoring: OS probes supply raw counters, the math here turns them into the
//! percentages and the high-load cue the device shows.

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerLockSupport {
    #[cfg(any(windows, target_os = "linux"))]
    Available,
    #[cfg(target_os = "linux")]
    Unavailable,
    #[cfg(not(any(windows, target_os = "linux")))]
    Unsupported,
}

pub fn computer_lock_support() -> ComputerLockSupport {
    #[cfg(windows)]
    return ComputerLockSupport::Available;
    #[cfg(target_os = "linux")]
    return if super::linux::host_events::lock_available() {
        ComputerLockSupport::Available
    } else {
        ComputerLockSupport::Unavailable
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    ComputerLockSupport::Unsupported
}

pub fn local_at(unix_ms: u64) -> Option<solmarin_protocol::bobber::LocalTime> {
    #[cfg(windows)]
    return super::windows::system::local_at(unix_ms);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return unix_local_at(unix_ms);
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = unix_ms;
        None
    }
}

pub fn local_date_at(unix_ms: u64) -> Option<chrono::NaiveDate> {
    #[cfg(windows)]
    {
        let local = super::windows::system::local_system_time_at(unix_ms)?;
        chrono::NaiveDate::from_ymd_opt(
            i32::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
        )
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let local = unix_local_tm(unix_ms)?;
        chrono::NaiveDate::from_ymd_opt(
            local.tm_year.checked_add(1900)?,
            u32::try_from(local.tm_mon + 1).ok()?,
            u32::try_from(local.tm_mday).ok()?,
        )
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = unix_ms;
        None
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn unix_local_date_time() -> Option<solmarin_protocol::bobber::LocalTime> {
    unix_local_at(crate::ai::now_ms())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn unix_local_at(unix_ms: u64) -> Option<solmarin_protocol::bobber::LocalTime> {
    use solmarin_model::desk::ClockTime;
    use solmarin_protocol::bobber::LocalTime;

    let tm = unix_local_tm(unix_ms)?;
    Some(LocalTime {
        time: ClockTime {
            hour: tm.tm_hour.try_into().ok()?,
            minute: tm.tm_min.try_into().ok()?,
            second: u8::try_from(tm.tm_sec).ok()?.min(59),
        },
        month: (tm.tm_mon + 1).try_into().ok()?,
        day: tm.tm_mday.try_into().ok()?,
        weekday: if tm.tm_wday == 0 {
            7
        } else {
            tm.tm_wday.try_into().ok()?
        },
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn unix_local_tm(unix_ms: u64) -> Option<libc::tm> {
    let now = libc::time_t::try_from(unix_ms / 1000).ok()?;
    // SAFETY: all-zero is valid for the integers and null pointer in `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: the input and output pointers are valid for the call.
    (!unsafe { libc::localtime_r(&now, &mut tm) }.is_null()).then_some(tm)
}

/// Cumulative CPU time counters since boot, in any unit, as long as both samples use the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    /// Time spent idle.
    pub idle: u64,
    /// Total time (idle included).
    pub total: u64,
}

/// Whole-machine busy percentage between two samples, rounded to the nearest point. `None` when
/// no time passed or a counter went backwards (a reset), so a bad sample is unknown, never 0 %.
#[must_use]
pub fn cpu_percent(prev: CpuTimes, now: CpuTimes) -> Option<u8> {
    let total = now.total.checked_sub(prev.total)?;
    let idle = now.idle.checked_sub(prev.idle)?;
    if total == 0 || idle > total {
        return None;
    }
    let busy = total - idle;
    Some(((busy * 100 + total / 2) / total) as u8)
}

/// Raw OS readings. Each returns `None` when the OS call fails.
pub trait SystemProbe: Send {
    fn cpu_times(&self) -> Option<CpuTimes>;
    /// Physical memory in use, 0..=100.
    fn ram_percent(&self) -> Option<u8>;
}

impl<P: SystemProbe + ?Sized> SystemProbe for Box<P> {
    fn cpu_times(&self) -> Option<CpuTimes> {
        (**self).cpu_times()
    }
    fn ram_percent(&self) -> Option<u8> {
        (**self).ram_percent()
    }
}

/// A probe for targets without an implementation: everything unknown.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSystemProbe;

impl SystemProbe for NoSystemProbe {
    fn cpu_times(&self) -> Option<CpuTimes> {
        None
    }
    fn ram_percent(&self) -> Option<u8> {
        None
    }
}

/// CPU at or above this, for [`HIGH_LOAD_SAMPLES`] samples in a row, turns the load cue on.
pub const HIGH_LOAD_ON_PERCENT: u8 = 85;
/// CPU below this turns it off again. The gap keeps the cue from flickering around one value.
pub const HIGH_LOAD_OFF_PERCENT: u8 = 70;
/// Consecutive high samples (one per second) before the cue shows.
pub const HIGH_LOAD_SAMPLES: u8 = 3;

/// One monitoring sample, as shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemSample {
    pub cpu_percent: Option<u8>,
    pub ram_percent: Option<u8>,
    pub high_load: bool,
}

/// Turns successive probe readings into [`SystemSample`]s. Call [`Self::sample`] about once a
/// second; the first call only primes the CPU counters.
pub struct SystemMonitor<P> {
    probe: P,
    prev: Option<CpuTimes>,
    high_streak: u8,
    high_load: bool,
}

impl<P: SystemProbe> SystemMonitor<P> {
    pub const fn new(probe: P) -> Self {
        Self {
            probe,
            prev: None,
            high_streak: 0,
            high_load: false,
        }
    }

    pub fn sample(&mut self) -> SystemSample {
        let now = self.probe.cpu_times();
        let cpu = match (self.prev, now) {
            (Some(prev), Some(now)) => cpu_percent(prev, now),
            _ => None,
        };
        self.prev = now;
        self.update_high_load(cpu);
        SystemSample {
            cpu_percent: cpu,
            ram_percent: self.probe.ram_percent(),
            high_load: self.high_load,
        }
    }

    pub fn reset(&mut self) {
        self.prev = None;
        self.high_streak = 0;
        self.high_load = false;
    }

    /// Unknown CPU clears the cue: Solmarin never keeps showing load it can no longer observe.
    fn update_high_load(&mut self, cpu: Option<u8>) {
        match cpu {
            Some(cpu) if cpu >= HIGH_LOAD_ON_PERCENT => {
                self.high_streak = self.high_streak.saturating_add(1);
                if self.high_streak >= HIGH_LOAD_SAMPLES {
                    self.high_load = true;
                }
            }
            Some(cpu) if cpu >= HIGH_LOAD_OFF_PERCENT => self.high_streak = 0,
            _ => {
                self.high_streak = 0;
                self.high_load = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn cpu_percent_is_busy_over_total_between_samples() {
        let a = CpuTimes {
            idle: 100,
            total: 200,
        };
        assert_eq!(
            cpu_percent(
                a,
                CpuTimes {
                    idle: 175,
                    total: 300
                }
            ),
            Some(25)
        );
        assert_eq!(cpu_percent(a, a), None, "no time passed");
        assert_eq!(
            cpu_percent(
                a,
                CpuTimes {
                    idle: 50,
                    total: 300
                }
            ),
            None,
            "counter reset"
        );
        assert_eq!(
            cpu_percent(
                a,
                CpuTimes {
                    idle: 100,
                    total: 203
                }
            ),
            Some(100)
        );
        assert_eq!(
            cpu_percent(
                a,
                CpuTimes {
                    idle: 102,
                    total: 203
                }
            ),
            Some(33),
            "rounds to nearest"
        );
    }

    /// Replays a fixed CPU percentage per sample (out of 100 ticks) and 40 % RAM.
    struct Script(RefCell<(u64, u64, Vec<Option<u8>>)>);

    impl SystemProbe for Script {
        fn cpu_times(&self) -> Option<CpuTimes> {
            let mut s = self.0.borrow_mut();
            let busy = s.2.remove(0)?;
            s.0 += 100 - u64::from(busy);
            s.1 += 100;
            Some(CpuTimes {
                idle: s.0,
                total: s.1,
            })
        }
        fn ram_percent(&self) -> Option<u8> {
            Some(40)
        }
    }

    fn run(cpu: &[Option<u8>]) -> Vec<(Option<u8>, bool)> {
        let mut script = vec![Some(0)];
        script.extend_from_slice(cpu);
        let mut monitor = SystemMonitor::new(Script(RefCell::new((0, 0, script))));
        assert_eq!(monitor.sample().cpu_percent, None, "first sample primes");
        cpu.iter()
            .map(|_| {
                let s = monitor.sample();
                (s.cpu_percent, s.high_load)
            })
            .collect()
    }

    #[test]
    fn high_load_needs_a_sustained_streak_and_clears_with_hysteresis() {
        let flags: Vec<bool> = run(&[
            Some(90),
            Some(95),
            Some(80), // streak broken, still not on
            Some(90),
            Some(90),
            Some(90), // third in a row: on
            Some(75), // inside the gap: stays on
            Some(60), // below the off threshold: off
        ])
        .into_iter()
        .map(|(_, high)| high)
        .collect();
        assert_eq!(
            flags,
            [false, false, false, false, false, true, true, false]
        );
    }

    #[test]
    fn an_unknown_sample_clears_the_cue() {
        let samples = run(&[Some(99), Some(99), Some(99), None]);
        assert_eq!(samples[2], (Some(99), true));
        assert_eq!(samples[3], (None, false));
    }
}
