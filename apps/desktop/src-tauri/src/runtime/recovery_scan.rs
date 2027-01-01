use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::state::DeviceCommand;
use crate::firmware::{FlashFailure, RecoveryTarget};

const SCAN_INTERVAL: Duration = Duration::from_millis(200);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

type Scan = Result<RecoveryTarget, FlashFailure>;

pub(super) enum ScanResult {
    Watch(u32, Scan),
    Request(DeviceCommand, Scan),
}

#[derive(PartialEq, Eq)]
enum ScanFor {
    Watch(u32),
    Request(Instant),
}

/// Serial and drive discovery can stall inside the OS. The device loop only joins a finished
/// probe, and dropping the handle at shutdown detaches it. A wedged probe retains the single slot.
#[derive(Default)]
pub(super) struct RecoveryScans {
    running: Option<(ScanFor, JoinHandle<Scan>)>,
    pending: Option<(Instant, DeviceCommand)>,
    watch_at: Option<Instant>,
}

impl RecoveryScans {
    pub(super) fn request(&mut self, command: DeviceCommand, now: Instant) {
        self.pending = Some((now, command));
    }

    pub(super) fn poll(
        &mut self,
        now: Instant,
        question: Option<u32>,
        scan: impl FnOnce() -> Scan + Send + 'static,
    ) -> Option<ScanResult> {
        let completed = if self
            .running
            .as_ref()
            .is_some_and(|(_, task)| task.is_finished())
        {
            self.running
                .take()
                .map(|(kind, task)| (kind, task.join().unwrap_or(Err(FlashFailure::Unknown))))
        } else {
            None
        };

        if let Some((started, _)) = self.pending.as_ref() {
            let kind = ScanFor::Request(*started);
            let result = match completed {
                _ if now.duration_since(*started) >= REQUEST_TIMEOUT => {
                    Some(Err(FlashFailure::Timeout))
                }
                Some((completed, result)) if completed == kind => Some(result),
                _ => None,
            };
            if let Some(result) = result {
                return self
                    .pending
                    .take()
                    .map(|(_, command)| ScanResult::Request(command, result));
            }
            self.start(kind, scan);
        } else if let Some(id) = question {
            if let Some((ScanFor::Watch(watched), result)) = completed {
                if id == watched {
                    return Some(ScanResult::Watch(id, result));
                }
            }
            if self.watch_at.is_none_or(|deadline| now >= deadline) && self.running.is_none() {
                self.watch_at = Some(now + SCAN_INTERVAL);
                self.start(ScanFor::Watch(id), scan);
            }
        }
        None
    }

    fn start(&mut self, kind: ScanFor, scan: impl FnOnce() -> Scan + Send + 'static) {
        if self.running.is_none() {
            self.running = Some((kind, thread::spawn(scan)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_stalled_watch_does_not_block_ticks_requests_or_shutdown() {
        let (entered, in_scan) = mpsc::channel();
        let (resume, blocked) = mpsc::channel::<()>();
        let (finished, stopped) = mpsc::channel();
        let device = thread::spawn(move || {
            let mut scans = RecoveryScans::default();
            let now = Instant::now();
            assert!(scans
                .poll(now, Some(1), move || {
                    entered.send(()).unwrap();
                    let _ = blocked.recv();
                    Err(FlashFailure::NoDownloadMode)
                })
                .is_none());
            scans.request(DeviceCommand::RestoreFirmware, now);
            assert!(scans
                .poll(now, Some(1), || panic!("started a second scan"))
                .is_none());
            assert!(matches!(
                scans.poll(now + REQUEST_TIMEOUT, None, || panic!(
                    "started a second scan"
                )),
                Some(ScanResult::Request(
                    DeviceCommand::RestoreFirmware,
                    Err(FlashFailure::Timeout)
                ))
            ));
            drop(scans);
            finished.send(()).unwrap();
        });
        in_scan.recv_timeout(Duration::from_secs(3)).unwrap();
        let returned_while_blocked = stopped.recv_timeout(Duration::from_secs(3));
        drop(resume);
        device.join().unwrap();
        assert!(returned_while_blocked.is_ok());
    }

    #[test]
    fn an_answer_gets_its_own_scan_even_if_the_watch_just_finished() {
        let mut scans = RecoveryScans::default();
        let now = Instant::now();
        assert!(scans
            .poll(now, Some(1), || Err(FlashFailure::NoDownloadMode))
            .is_none());
        wait_for_scan(&scans);
        scans.request(
            DeviceCommand::RestoreFirmwareFor {
                product: "example".into(),
                board: "example".into(),
                question_id: 1,
            },
            now,
        );
        assert!(scans
            .poll(now, Some(1), || Err(FlashFailure::RecoveryChanged))
            .is_none());
        wait_for_scan(&scans);
        assert!(matches!(
            scans.poll(now, Some(1), || panic!("already checked the answer")),
            Some(ScanResult::Request(
                DeviceCommand::RestoreFirmwareFor { question_id: 1, .. },
                Err(FlashFailure::RecoveryChanged)
            ))
        ));
    }

    fn wait_for_scan(scans: &RecoveryScans) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while scans
            .running
            .as_ref()
            .is_some_and(|(_, task)| !task.is_finished())
        {
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }
}
