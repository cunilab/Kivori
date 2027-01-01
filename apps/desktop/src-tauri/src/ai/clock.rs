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

/// Identifies today's local calendar date for the token total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDay(chrono::NaiveDate);

impl LocalDay {
    pub fn at(wall: u64) -> Option<Self> {
        crate::platform::system::local_date_at(wall).map(Self)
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
        // Each reading sits between two others, so a busy computer can stop this test anywhere.
        let before = Instant::now();
        let from = up_ms();
        let started = Instant::now();
        assert!(from > 0);
        let mut last = from;
        while started.elapsed() < Duration::from_millis(200) {
            let next = up_ms();
            assert!(next >= last, "{next} after {last}");
            last = next;
        }
        let at_least = started.elapsed();
        let counted = Duration::from_millis(up_ms() - from);
        let at_most = before.elapsed();
        let rounding = Duration::from_millis(20);
        assert!(
            counted + rounding >= at_least && counted <= at_most + rounding,
            "{counted:?} is not between {at_least:?} and {at_most:?}"
        );
    }

    #[test]
    fn the_offset_turns_the_running_clock_into_the_time_of_day() {
        for (up, wall) in [(5_000, 1_800_000_000_000), (5_000, 1_000)] {
            let now = Now { up, wall };
            assert_eq!(up.checked_add_signed(now.wall_offset()), Some(wall));
        }
    }

    #[test]
    fn the_same_utc_midnight_can_begin_two_different_local_dates() {
        use chrono::{DateTime, FixedOffset};

        let utc = DateTime::from_timestamp(1_800_057_600, 0).unwrap();
        let local = |hours| utc.with_timezone(&FixedOffset::east_opt(hours * 3600).unwrap());
        assert_eq!(local(14).time(), local(-10).time());
        assert_ne!(
            LocalDay(local(14).date_naive()),
            LocalDay(local(-10).date_naive())
        );
        assert_eq!(
            LocalDay(local(14).date_naive()),
            LocalDay(local(13).date_naive())
        );
    }
}
