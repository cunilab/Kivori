//! Time for the AI accounts. Every age, wait and order is measured on a clock that only runs
//! forward, so setting the computer's time cannot stop reads or lose an event. The time of day is
//! only for what a person reads and for the reset times the tools report.

/// The two clocks at one moment, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// See [`up_ms`].
    pub up: u64,
    /// The time of day, since the Unix epoch.
    pub wall: u64,
}

impl Now {
    #[must_use]
    pub fn read() -> Self {
        Self {
            up: up_ms(),
            wall: super::now_ms(),
        }
    }

    /// What to add to a time on the running clock to get the time of day.
    #[must_use]
    pub const fn wall_offset(self) -> i64 {
        self.wall.cast_signed() - self.up.cast_signed()
    }
}

/// Identifies today's local token bucket, including the wall clock's current UTC offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDay(i64);

impl LocalDay {
    pub fn at(wall: u64) -> Option<Self> {
        let local = crate::platform::system::local_at(wall)?;
        let seconds = i64::try_from(wall / 1000).ok()?;
        Some(Self::from_clock(seconds, local.time))
    }

    fn from_clock(seconds: i64, time: kivori_model::desk::ClockTime) -> Self {
        Self(
            seconds
                - i64::from(time.hour) * 3600
                - i64::from(time.minute) * 60
                - i64::from(time.second),
        )
    }
}

/// Milliseconds since the computer started, time asleep included. Nobody can set it, and every
/// program on the computer reads the same one, so a hook's time can be compared with the app's.
///
/// `std::time::Instant` is neither: it stands still during sleep on macOS and Linux (not on
/// Windows), and has no value another program could use.
#[cfg(windows)]
#[must_use]
pub fn up_ms() -> u64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

    let (mut ticks, mut per_second) = (0_i64, 0_i64);
    // SAFETY: each call only writes the integer it is given. Neither can fail on Windows XP or later.
    unsafe {
        let _ = QueryPerformanceFrequency(&raw mut per_second);
        let _ = QueryPerformanceCounter(&raw mut ticks);
    }
    u64::try_from(i128::from(ticks) * 1000 / i128::from(per_second.max(1))).unwrap_or(0)
}

#[cfg(not(windows))]
#[must_use]
pub fn up_ms() -> u64 {
    // On macOS this is `mach_continuous_time`. On Linux the clock of that name stops during sleep.
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    #[cfg(not(target_os = "macos"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;

    // SAFETY: all-zero is a valid `timespec` (two integers).
    let mut time: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is valid for the call, which only writes to it. The clock always exists.
    let _ = unsafe { libc::clock_gettime(CLOCK, &raw mut time) };
    let part = |value| u64::try_from(value).unwrap_or(0);
    part(time.tv_sec) * 1000 + part(time.tv_nsec) / 1_000_000
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn the_running_clock_counts_milliseconds_and_never_goes_back() {
        let (from, started) = (up_ms(), Instant::now());
        assert!(from > 0);
        let mut last = from;
        while started.elapsed() < Duration::from_millis(200) {
            let next = up_ms();
            assert!(next >= last, "{next} after {last}");
            last = next;
        }
        let passed = u64::try_from(started.elapsed().as_millis()).unwrap();
        assert!((up_ms() - from).abs_diff(passed) <= 20);
    }

    #[test]
    fn the_offset_turns_the_running_clock_into_the_time_of_day() {
        for (up, wall) in [(5_000, 1_800_000_000_000), (5_000, 1_000)] {
            let now = Now { up, wall };
            assert_eq!(up.checked_add_signed(now.wall_offset()), Some(wall));
        }
    }

    #[test]
    fn the_local_day_changes_after_midnight_and_after_a_time_zone_change() {
        use kivori_model::desk::ClockTime;
        let clock = |hour, minute, second| ClockTime {
            hour,
            minute,
            second,
        };
        let end = LocalDay::from_clock(172_799, clock(23, 59, 59));
        assert_eq!(end, LocalDay::from_clock(86_400, clock(0, 0, 0)));
        assert_ne!(end, LocalDay::from_clock(172_800, clock(0, 0, 0)));
        // The UTC time is unchanged but local midnight moved one hour later in UTC.
        assert_ne!(end, LocalDay::from_clock(172_799, clock(22, 59, 59)));
    }
}
