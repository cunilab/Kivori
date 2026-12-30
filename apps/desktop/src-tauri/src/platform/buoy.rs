//! OS observations and requests used by the extra displays.

use kivori_protocol::buoy::LocalTime;

#[cfg(windows)]
use std::time::{Duration, Instant};

use super::system::SystemProbe;

use crate::ai::wire::AgentOrigin;
use kivori_protocol::buoy::displays::AgentHost;

#[cfg(windows)]
use super::windows::peak_meter::PeakMeter;

/// Empty on platforms whose audio integration does not expose a passive output meter.
#[derive(Default)]
pub struct OutputMeter {
    #[cfg(windows)]
    meter: Option<PeakMeter>,
    #[cfg(windows)]
    retry_at: Option<Instant>,
    #[cfg(windows)]
    retry_delay: Duration,
}

impl OutputMeter {
    pub const AVAILABLE: bool = cfg!(windows);

    pub fn peak(&mut self, wanted: bool) -> Option<u8> {
        #[cfg(windows)]
        return self.peak_at(wanted, Instant::now(), PeakMeter::start);
        #[cfg(not(windows))]
        {
            let _ = wanted;
            None
        }
    }

    #[cfg(windows)]
    fn peak_at(
        &mut self,
        wanted: bool,
        now: Instant,
        start: impl FnOnce() -> Option<PeakMeter>,
    ) -> Option<u8> {
        if self.meter.as_ref().is_some_and(PeakMeter::is_finished) {
            self.meter = None;
            self.defer_retry(now);
        }
        if wanted && self.meter.is_none() && self.retry_at.is_none_or(|at| now >= at) {
            self.meter = start();
            if self.meter.is_none() {
                self.defer_retry(now);
            }
        }
        let meter = self.meter.as_mut()?;
        meter.set_active(wanted);
        let peak = meter.latest()?;
        self.retry_at = None;
        self.retry_delay = Duration::ZERO;
        Some(peak)
    }

    #[cfg(windows)]
    fn defer_retry(&mut self, now: Instant) {
        self.retry_delay =
            (self.retry_delay * 2).clamp(Duration::from_secs(1), Duration::from_secs(30));
        self.retry_at = Some(now + self.retry_delay);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn an_exited_meter_restarts_with_backoff_for_repeated_failures() {
        let mut output = OutputMeter::default();
        let now = Instant::now();
        let second = Duration::from_secs(1);
        output.peak_at(true, now, || Some(PeakMeter::finished_for_test()));
        output.peak_at(true, now, || panic!("wait after the worker exits"));
        assert!(output.meter.is_none());
        output.peak_at(false, now + second, || panic!("no playback demand"));
        let mut tried = false;
        output.peak_at(true, now + second, || {
            tried = true;
            None
        });
        assert!(tried);
        output.peak_at(true, now + 2 * second, || panic!("second pause is longer"));
        output.peak_at(true, now + 3 * second, || {
            Some(PeakMeter::finished_for_test())
        });
        assert!(output.meter.is_some());
    }
}

/// Platforms with passive session notifications have no lock polling loop to park.
pub fn set_lock_observing(enabled: bool) {
    #[cfg(target_os = "macos")]
    super::macos::host_events::set_lock_observing(enabled);
    #[cfg(not(target_os = "macos"))]
    let _ = enabled;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentFocus {
    Opened(AgentHost),
    Attention,
    Missing,
}

pub fn capture_agent_origin() -> Option<AgentOrigin> {
    #[cfg(windows)]
    return super::windows::agent_window::capture();
    #[cfg(not(windows))]
    None
}

pub fn focus_agent(origin: &AgentOrigin, current: impl Fn() -> bool) -> AgentFocus {
    #[cfg(windows)]
    return super::windows::agent_window::focus(origin, current);
    #[cfg(not(windows))]
    {
        let _ = (origin, current);
        AgentFocus::Missing
    }
}

pub fn local_at(unix_ms: u64) -> Option<LocalTime> {
    #[cfg(windows)]
    return super::windows::system::local_at(unix_ms);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return super::system::unix_local_at(unix_ms);
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = unix_ms;
        None
    }
}

pub fn system_probe() -> Box<dyn SystemProbe> {
    #[cfg(windows)]
    return Box::new(super::windows::WindowsSystemProbe);
    #[cfg(target_os = "macos")]
    return Box::new(super::macos::MacSystemProbe);
    #[cfg(target_os = "linux")]
    return Box::new(super::linux::LinuxSystemProbe);
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    return Box::new(super::system::NoSystemProbe);
}

pub fn twelve_hour() -> Option<bool> {
    #[cfg(windows)]
    return super::windows::system::twelve_hour();
    #[cfg(target_os = "linux")]
    return linux_twelve_hour();
    #[cfg(target_os = "macos")]
    return mac_twelve_hour();
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    None
}

pub fn idle_ms() -> Option<u64> {
    #[cfg(windows)]
    return super::windows::system::idle_ms();
    #[cfg(target_os = "linux")]
    return super::linux::host_events::idle_ms();
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
        }
        // SAFETY: combined session state and any input event are valid Core Graphics constants.
        let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
        return (seconds.is_finite() && seconds >= 0.0).then_some((seconds * 1000.0) as u64);
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    None
}

/// True means the lock request was accepted. The caller still needs a lock observation.
pub fn request_lock(current: &dyn Fn() -> bool) -> Option<bool> {
    #[cfg(windows)]
    {
        // SAFETY: requests the normal lock on the app's interactive desktop.
        Some(current() && unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.is_ok())
    }
    #[cfg(target_os = "linux")]
    return super::linux::host_events::request_lock(current);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = current;
        None
    }
}

#[cfg(target_os = "linux")]
fn linux_twelve_hour() -> Option<bool> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("gnome"))
    {
        if let Ok(output) = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "clock-format"])
            .output()
        {
            match output.stdout.as_slice() {
                b"'12h'\n" => return Some(true),
                b"'24h'\n" => return Some(false),
                _ => {}
            }
        }
    }
    // SAFETY: a private locale uses the environment without changing the process locale.
    unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return None;
        }
        let pattern = libc::nl_langinfo_l(libc::T_FMT, locale);
        let result = (!pattern.is_null()).then(|| {
            let pattern = std::ffi::CStr::from_ptr(pattern).to_bytes();
            pattern
                .windows(2)
                .any(|pair| matches!(pair, b"%I" | b"%l" | b"%r" | b"%p"))
        });
        libc::freelocale(locale);
        result
    }
}

#[cfg(target_os = "macos")]
fn mac_twelve_hour() -> Option<bool> {
    use std::ffi::{c_char, c_void, CStr};
    type Ref = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(value: Ref);
        fn CFLocaleCopyCurrent() -> Ref;
        fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
        fn CFDateFormatterCreateDateFormatFromTemplate(
            allocator: Ref,
            template: Ref,
            options: usize,
            locale: Ref,
        ) -> Ref;
        fn CFStringGetCString(value: Ref, buffer: *mut c_char, size: isize, encoding: u32) -> bool;
    }
    // SAFETY: inputs to the Core Foundation queries are either default allocators or live CF
    // objects. Copy/Create objects are individually released, including on failure.
    unsafe {
        let locale = CFLocaleCopyCurrent();
        let null = std::ptr::null();
        let template = CFStringCreateWithCString(null, c"j".as_ptr(), UTF8);
        let format = if locale.is_null() || template.is_null() {
            null
        } else {
            CFDateFormatterCreateDateFormatFromTemplate(null, template, 0, locale)
        };
        let mut buffer = [0 as c_char; 80];
        let result = (!format.is_null()
            && CFStringGetCString(format, buffer.as_mut_ptr(), 80, UTF8))
        .then(|| {
            CStr::from_ptr(buffer.as_ptr())
                .to_bytes()
                .iter()
                .any(|b| matches!(b, b'h' | b'K'))
        });
        for value in [format, template, locale]
            .into_iter()
            .filter(|p| !p.is_null())
        {
            CFRelease(value);
        }
        result
    }
}
