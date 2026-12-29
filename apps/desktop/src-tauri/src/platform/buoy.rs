//! OS observations and requests used by the extra displays.

use kivori_protocol::buoy::LocalTime;

use super::system::SystemProbe;

use crate::ai::wire::AgentOrigin;
use kivori_protocol::buoy::displays::AgentHost;

/// Empty on platforms whose audio integration does not expose a passive output meter.
#[derive(Default)]
pub struct OutputMeter {
    #[cfg(windows)]
    meter: Option<super::windows::peak_meter::PeakMeter>,
}

impl OutputMeter {
    pub const AVAILABLE: bool = cfg!(windows);

    pub fn peak(&mut self, wanted: bool) -> Option<u8> {
        #[cfg(windows)]
        {
            if wanted && self.meter.is_none() {
                self.meter = super::windows::peak_meter::PeakMeter::start();
            }
            if let Some(meter) = &mut self.meter {
                meter.set_active(wanted);
                if wanted {
                    return meter.latest();
                }
            }
        }
        #[cfg(not(windows))]
        let _ = wanted;
        None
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
