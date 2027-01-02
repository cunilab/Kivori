//! macOS backends against the real machine. Read-only tests run by default; tests that change
//! the user's volume/mute are `#[ignore]` and restore the original state via a Drop guard.
#![cfg(target_os = "macos")]

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use solmarin_desktop::platform::macos::{
    local_time, MacMediaObserver, MacMicBackend, MacSystemProbe, MacVolumeBackend,
};
use solmarin_desktop::platform::system::{cpu_percent, SystemProbe};
use solmarin_desktop::platform::{
    mics_muted, ActionAvailability, ChangeOrigin, ConfirmationClass, MediaObserver, MicBackend,
    VolumeBackend, VolumeChange,
};

#[test]
fn volume_backend_reads_the_default_output_or_reports_runtime_unavailable() {
    let backend = MacVolumeBackend::new();
    match backend.availability() {
        ActionAvailability::Available { confirmation } => {
            assert_eq!(confirmation, ConfirmationClass::StateConfirmed);
            let percent = backend.read().expect("read volume");
            assert!(percent <= 100);
            let _muted = backend.read_mute().expect("read mute");
        }
        ActionAvailability::RuntimeUnavailable { reason } => {
            eprintln!("no usable output device: {reason}");
            assert!(backend.read().is_err());
        }
        other => panic!("macOS is implemented; got {other:?}"),
    }
}

/// Read-only: lists the capture devices and reads their mute and use. It never writes a mute.
#[test]
fn mic_backend_lists_capture_devices_and_never_claims_muted_without_reading_it() {
    let backend = MacMicBackend::new();
    let devices = backend.devices().expect("list capture devices");
    for device in &devices {
        assert!(!device.name.is_empty());
    }
    match backend.availability() {
        ActionAvailability::Available { .. } => assert!(!devices.is_empty()),
        ActionAvailability::RuntimeUnavailable { .. } => assert!(devices.is_empty()),
        other => panic!("macOS is implemented; got {other:?}"),
    }
    // An unmuted or unmutable microphone must never read as muted.
    if devices.iter().any(|d| {
        matches!(
            d.mute,
            solmarin_desktop::platform::MicMute::Live
                | solmarin_desktop::platform::MicMute::Unsettable
        )
    }) {
        assert_eq!(mics_muted(&devices), Some(false));
    }
    let _in_use: Option<bool> = backend.in_use();
}

#[test]
fn cpu_is_a_percentage_between_two_samples() {
    let probe = MacSystemProbe;
    let a = probe.cpu_times().expect("first sample");
    sleep(Duration::from_millis(200));
    let b = probe.cpu_times().expect("second sample");
    let pct = cpu_percent(a, b).unwrap_or_else(|| panic!("ticks did not advance: {a:?} -> {b:?}"));
    assert!(pct <= 100, "{pct}");
}

#[test]
fn ram_is_a_plausible_percentage() {
    let pct = MacSystemProbe.ram_percent().expect("ram");
    assert!((1..=100).contains(&pct), "{pct}");
}

#[test]
fn local_time_matches_date_within_a_minute() {
    let out = Command::new("date")
        .arg("+%H:%M")
        .output()
        .expect("run date");
    let ours = local_time().expect("local time");
    let text = String::from_utf8(out.stdout).unwrap();
    let (h, m) = text.trim().split_once(':').unwrap();
    let theirs = h.parse::<i32>().unwrap() * 60 + m.parse::<i32>().unwrap();
    let mine = i32::from(ours.hour) * 60 + i32::from(ours.minute);
    let diff = (theirs - mine).rem_euclid(24 * 60);
    assert!(
        diff <= 1 || diff == 24 * 60 - 1,
        "date={text} ours={ours:?}"
    );
}

/// Live smoke test: whatever is (or is not) playing, reads never block and drop is prompt.
/// Prints only the status and whether a title is known (never the title: ADR-0005).
#[test]
fn media_observer_reads_without_blocking_and_stops_promptly() {
    let observer = MacMediaObserver::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut status = None;
    while Instant::now() < deadline {
        let t = Instant::now();
        status = observer.status();
        let now = observer.now_playing();
        assert!(
            t.elapsed() < Duration::from_millis(50),
            "reads must not block"
        );
        if status.is_some() {
            eprintln!("media: status={status:?} title_known={}", now.is_some());
            break;
        }
        sleep(Duration::from_millis(100));
    }
    eprintln!("media after <=3 s: status={status:?}");
    let t = Instant::now();
    drop(observer);
    assert!(
        t.elapsed() < Duration::from_millis(1500),
        "drop took {:?}",
        t.elapsed()
    );
    // No adapter child may outlive the observer.
    let leftover = Command::new("pgrep")
        .args(["-f", "mediaremote-adapter.pl"])
        .output()
        .expect("pgrep");
    let ours = String::from_utf8_lossy(&leftover.stdout)
        .lines()
        .filter_map(|pid| pid.trim().parse::<u32>().ok())
        .filter(|pid| is_child_of_this_test(*pid))
        .count();
    assert_eq!(ours, 0, "adapter process left running");
}

fn is_child_of_this_test(pid: u32) -> bool {
    Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })
        == Some(std::process::id())
}

/// Restores the original volume and mute on drop, including on panic.
struct Restore<'a> {
    backend: &'a MacVolumeBackend,
    volume: u8,
    muted: bool,
}

impl<'a> Restore<'a> {
    fn capture(backend: &'a MacVolumeBackend) -> Self {
        Self {
            backend,
            volume: backend.read().expect("read volume"),
            muted: backend.read_mute().expect("read mute"),
        }
    }
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        let volume = self.backend.set(self.volume);
        let mute = self.backend.set_mute(self.muted);
        // AppleScript is a fallback: it can round an otherwise exact native restoration.
        if volume != Ok(self.volume) || mute != Ok(self.muted) {
            let _ = Command::new("osascript")
                .arg("-e")
                .arg(format!(
                    "set volume output volume {} output muted {}",
                    self.volume, self.muted
                ))
                .status();
        }
    }
}

fn target(original: u8) -> u8 {
    if original >= 50 {
        original - 10
    } else {
        original + 10
    }
}

/// Collects changes for up to `timeout`, stopping early once `done` is satisfied.
fn collect(
    backend: &MacVolumeBackend,
    timeout: Duration,
    done: impl Fn(&[VolumeChange]) -> bool,
) -> Vec<VolumeChange> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    while Instant::now() < deadline && !done(&seen) {
        if let Some(c) = backend.try_recv_change() {
            seen.push(c);
        } else {
            sleep(Duration::from_millis(10));
        }
    }
    seen
}

#[test]
#[ignore = "changes the real system volume and mute (restored afterwards)"]
fn write_round_trips_and_classifies_echo_versus_external() {
    let backend = MacVolumeBackend::new();
    assert!(matches!(
        backend.availability(),
        ActionAvailability::Available { .. }
    ));
    let guard = Restore::capture(&backend);
    eprintln!("original: volume={} muted={}", guard.volume, guard.muted);

    // The initial bind publishes EndpointRebind; drain it.
    let initial = collect(&backend, Duration::from_millis(300), |s| !s.is_empty());
    eprintln!("initial: {initial:?}");

    // Volume: original +/- 10 and back, read-back must equal.
    let t = target(guard.volume);
    assert_eq!(backend.set(t), Ok(t));
    assert_eq!(backend.read(), Ok(t));
    let echo = collect(&backend, Duration::from_millis(500), |s| !s.is_empty());
    eprintln!("after own set({t}): {echo:?}");
    assert!(
        echo.iter().all(|c| c.origin == ChangeOrigin::Solmarin),
        "own write must echo as Solmarin or not at all: {echo:?}"
    );

    // External change via AppleScript.
    let ext = target(t);
    let ok = Command::new("osascript")
        .arg("-e")
        .arg(format!("set volume output volume {ext}"))
        .status()
        .expect("osascript")
        .success();
    assert!(ok);
    let seen = collect(&backend, Duration::from_secs(2), |s| {
        s.iter().any(|c| c.origin == ChangeOrigin::External)
    });
    eprintln!("after osascript {ext}: {seen:?}");
    let external = seen
        .iter()
        .find(|c| c.origin == ChangeOrigin::External)
        .expect("external change observed");
    // osascript's 0..100 maps through its own scale; allow one point of rounding.
    assert!(external.percent.abs_diff(ext) <= 1, "{external:?}");

    // AppleScript may also change mute; settle both fields before testing a mute-only echo.
    assert_eq!(backend.set(t), Ok(t));
    let muted_before = backend
        .read_mute()
        .expect("read current mute before toggle");
    let settled = collect(&backend, Duration::from_secs(2), |changes| {
        changes
            .last()
            .is_some_and(|change| change.percent == t && change.muted == Some(muted_before))
    });
    assert!(
        settled
            .last()
            .is_some_and(|change| change.percent == t && change.muted == Some(muted_before)),
        "volume must settle before classifying a mute-only echo: {settled:?}"
    );

    // Mute: toggle and back.
    assert_eq!(backend.set_mute(!muted_before), Ok(!muted_before));
    assert_eq!(backend.read_mute(), Ok(!muted_before));
    let echo = collect(&backend, Duration::from_millis(500), |s| {
        s.iter()
            .any(|c| c.percent == t && c.muted == Some(!muted_before))
    });
    eprintln!("after own set_mute({}): {echo:?}", !muted_before);
    assert!(
        echo.iter()
            .any(|change| change.percent == t && change.muted == Some(!muted_before)),
        "mute-only notification must contain the observed toggled state: {echo:?}"
    );
    assert!(
        echo.iter().all(|c| c.origin == ChangeOrigin::Solmarin),
        "{echo:?}"
    );
    assert_eq!(backend.set_mute(muted_before), Ok(muted_before));

    let original = (guard.volume, guard.muted);
    drop(guard);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let restored = (backend.read(), backend.read_mute());
        if restored == (Ok(original.0), Ok(original.1)) {
            eprintln!("restored: volume={} muted={}", original.0, original.1);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original audio state was not restored: {restored:?}"
        );
        sleep(Duration::from_millis(10));
    }
}
