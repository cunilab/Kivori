//! Read the Windows default render endpoint's peak scalar on an owning COM thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

const SAMPLE: Duration = Duration::from_millis(40);
const REBIND: Duration = Duration::from_millis(240);

#[derive(Default)]
struct State {
    active: AtomicBool,
    stop: AtomicBool,
    sample: Mutex<Option<(Instant, u8)>>,
}

pub struct PeakMeter {
    state: Arc<State>,
    worker: JoinHandle<()>,
    active_since: Option<Instant>,
}

impl PeakMeter {
    pub fn start() -> Option<Self> {
        Self::spawn(|background| {
            // SAFETY: this thread owns the apartment and releases its COM objects first.
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
                run(background);
                unsafe { CoUninitialize() };
            }
        })
    }

    fn spawn(run: impl FnOnce(&State) + Send + 'static) -> Option<Self> {
        let state = Arc::new(State::default());
        let background = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("solmarin-output-peak".into())
            .spawn(move || run(&background))
            .ok()?;
        Some(Self {
            state,
            worker,
            active_since: None,
        })
    }

    pub fn is_finished(&self) -> bool {
        self.worker.is_finished()
    }

    #[cfg(test)]
    pub fn finished_for_test() -> Self {
        let meter = Self::spawn(|_| {}).expect("start fixture");
        let deadline = Instant::now() + Duration::from_secs(2);
        while !meter.is_finished() {
            assert!(Instant::now() < deadline, "meter fixture did not exit");
            thread::yield_now();
        }
        meter
    }

    pub fn set_active(&mut self, active: bool) {
        if self.state.active.swap(active, Ordering::AcqRel) != active {
            self.active_since = active.then(Instant::now);
            self.worker.thread().unpark();
        }
    }

    pub fn latest(&self) -> Option<u8> {
        let since = self.active_since?;
        let (at, peak) = (*self.state.sample.try_lock().ok()?)?;
        (at >= since && at.elapsed() <= 3 * SAMPLE).then_some(peak)
    }
}

impl Drop for PeakMeter {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
        self.worker.thread().unpark();
    }
}

fn run(state: &State) {
    // SAFETY: the thread has initialized COM and owns all the interfaces below.
    let Ok(devices) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return;
    };
    let mut bound: Option<(Vec<u16>, IAudioMeterInformation)> = None;
    let mut refresh_at = Instant::now();
    while !state.stop.load(Ordering::Acquire) {
        if !state.active.load(Ordering::Acquire) {
            bound = None;
            *state.sample.lock().expect("output peak mutex") = None;
            refresh_at = Instant::now();
            thread::park();
            continue;
        }
        let now = Instant::now();
        if now >= refresh_at {
            refresh_at = now + REBIND;
            bound = rebind(&devices, bound).ok();
        }
        let peak = bound.as_ref().and_then(|(_, meter)| {
            if !state.active.load(Ordering::Acquire) {
                return None;
            }
            // SAFETY: called in this interface's apartment. This reads just one peak scalar.
            let value = unsafe { meter.GetPeakValue() }.ok()?;
            value
                .is_finite()
                .then(|| (value.clamp(0.0, 1.0).sqrt() * 63.0).round() as u8)
        });
        if peak.is_none() {
            bound = None;
        }
        let mut sample = state.sample.lock().expect("output peak mutex");
        if state.active.load(Ordering::Acquire) {
            *sample = peak.map(|peak| (now, peak));
        }
        drop(sample);
        thread::park_timeout(SAMPLE);
    }
}

fn rebind(
    devices: &IMMDeviceEnumerator,
    bound: Option<(Vec<u16>, IAudioMeterInformation)>,
) -> windows::core::Result<(Vec<u16>, IAudioMeterInformation)> {
    // SAFETY: all calls run in the owning apartment. GetId returns an allocated string.
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let id = device.GetId()?;
        let name = id.as_wide().to_vec();
        CoTaskMemFree(Some(id.0.cast()));
        if let Some(binding) = bound.filter(|(previous, _)| *previous == name) {
            return Ok(binding);
        }
        Ok((name, device.Activate(CLSCTX_ALL, None)?))
    }
}
