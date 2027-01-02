//! Windows media playback observation via the Global System Media Transport Controls.
//!
//! THREADING: a dedicated `solmarin-media` thread joins the MTA, owns every WinRT object, and polls
//! the current session once a second (playback status, plus title and artist from the media
//! properties), storing the mapped result for the (Sync) public API. The blocking
//! `RequestAsync().join()` / `TryGetMediaPropertiesAsync().join()` are acceptable there because
//! nothing else runs on that thread. A call that stops answering would leave the last reading
//! behind, so an old reading is unknown. Titles and artists are never logged (ADR-0005).
//! Dropping the observer wakes the worker immediately if it is between polls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use solmarin_model::desk::MediaStatus;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::platform::{MediaObserver, NowPlaying};

const POLL: Duration = Duration::from_secs(1);
/// A reading this old is from before a call that stopped answering.
const STALE: Duration = Duration::from_secs(5);

type View = (Option<MediaStatus>, Option<NowPlaying>);

struct Reading {
    view: View,
    at: Instant,
    /// Transient player states can retain an older confirmed status in the view.
    playback_at: Option<Instant>,
}

type Shared = Arc<Mutex<Reading>>;

pub struct WindowsMediaObserver {
    status: Shared,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WindowsMediaObserver {
    pub fn new() -> Self {
        let status: Shared = Arc::new(Mutex::new(Reading {
            view: (None, None),
            at: Instant::now(),
            playback_at: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_status, thread_stop) = (Arc::clone(&status), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("solmarin-media".to_string())
            .spawn(move || media_thread(&thread_status, &thread_stop))
            .ok();
        // A failed spawn leaves the status at `None`: unknown, not a panic.
        Self {
            status,
            stop,
            thread,
        }
    }
}

impl Default for WindowsMediaObserver {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WindowsMediaObserver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl MediaObserver for WindowsMediaObserver {
    fn status(&self) -> Option<MediaStatus> {
        let reading = self.status.lock().expect("media status mutex");
        reading.view.0.filter(|_| reading.at.elapsed() < STALE)
    }
    fn status_reading(&self) -> Option<(MediaStatus, Instant)> {
        let reading = self.status.lock().expect("media status mutex");
        let at = reading.playback_at.filter(|at| at.elapsed() < STALE)?;
        reading.view.0.map(|status| (status, at))
    }
    fn now_playing(&self) -> Option<NowPlaying> {
        self.snapshot().1
    }
    fn snapshot(&self) -> View {
        let reading = self.status.lock().expect("media status mutex");
        if reading.at.elapsed() < STALE {
            reading.view.clone()
        } else {
            (None, None)
        }
    }
}

/// Maps a GSMTC playback status to ours. `Opened`/`Changing` are transitions, so they keep the
/// previous known value, or stay unknown if there is none (never guessed as Stopped).
fn map_playback(status: PlaybackStatus, prev: Option<MediaStatus>) -> Option<MediaStatus> {
    if status == PlaybackStatus::Playing {
        Some(MediaStatus::Playing)
    } else if status == PlaybackStatus::Paused {
        Some(MediaStatus::Paused)
    } else if status == PlaybackStatus::Opened || status == PlaybackStatus::Changing {
        prev
    } else {
        // Stopped, Closed.
        Some(MediaStatus::Stopped)
    }
}

/// What is playing, kept consistent with the status: nothing when the status is unknown or
/// Stopped, or when the session gives neither a title nor an artist (unknown, not "untitled").
fn map_now_playing(status: Option<MediaStatus>, title: &str, artist: &str) -> Option<NowPlaying> {
    let active = matches!(status, Some(MediaStatus::Playing | MediaStatus::Paused));
    (active && (!title.is_empty() || !artist.is_empty())).then(|| NowPlaying {
        title: title.to_string(),
        artist: artist.to_string(),
    })
}

/// Reads playback before requesting track properties, which can take much longer.
fn playback(
    manager: &Manager,
    prev: Option<MediaStatus>,
) -> windows::core::Result<(Option<MediaStatus>, bool, Option<Session>)> {
    let session = match manager.GetCurrentSession() {
        Ok(session) => session,
        // No current session: windows-rs turns the null object into an *empty* error (code
        // S_OK, windows-core `Type::from_abi`). That is "nothing is playing"; any other error is
        // a real failure and stays unknown.
        Err(error) if error.code() == windows::core::HRESULT(0) => {
            return Ok((Some(MediaStatus::Stopped), true, None))
        }
        Err(error) => return Err(error),
    };
    let playback = session.GetPlaybackInfo()?.PlaybackStatus()?;
    let status = map_playback(playback, prev);
    let confirmed = playback != PlaybackStatus::Opened && playback != PlaybackStatus::Changing;
    Ok((status, confirmed, session.into()))
}

fn metadata(session: &Session, status: Option<MediaStatus>) -> Option<NowPlaying> {
    if !matches!(status, Some(MediaStatus::Playing | MediaStatus::Paused)) {
        return None;
    }
    session
        .TryGetMediaPropertiesAsync()
        .and_then(|op| op.join())
        .and_then(|props| Ok((props.Title()?, props.Artist()?)))
        .ok()
        .and_then(|(title, artist)| {
            map_now_playing(status, &title.to_string_lossy(), &artist.to_string_lossy())
        })
}

fn publish_poll(
    shared: &Shared,
    status: Option<MediaStatus>,
    confirmed: bool,
    at: Instant,
    read_metadata: impl FnOnce() -> Option<NowPlaying>,
) {
    {
        let mut reading = shared.lock().expect("media status mutex");
        reading.view.0 = status;
        if !matches!(status, Some(MediaStatus::Playing | MediaStatus::Paused)) {
            reading.view.1 = None;
        }
        reading.at = at;
        if confirmed || status.is_none() {
            reading.playback_at = status.map(|_| at);
        }
    }
    let now = read_metadata();
    shared.lock().expect("media status mutex").view.1 = now;
}

fn media_thread(shared: &Shared, stop: &AtomicBool) {
    // SAFETY: first COM call on this dedicated thread; paired with `CoUninitialize` below.
    // WinRT objects work in the MTA this joins.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    poll_loop(shared, stop);

    // SAFETY: matches the `CoInitializeEx` above on this thread; every WinRT object lived inside
    // `poll_loop` and has been released.
    unsafe { CoUninitialize() };
}

fn poll_loop(shared: &Shared, stop: &AtomicBool) {
    let mut manager: Option<Manager> = None;
    while !stop.load(Ordering::SeqCst) {
        let read_at = Instant::now();
        if manager.is_none() {
            manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
        }
        let prev = shared.lock().expect("media status mutex").view.0;
        match manager.as_ref().map(|m| playback(m, prev)) {
            Some(Ok((status, confirmed, session))) => {
                publish_poll(shared, status, confirmed, read_at, || {
                    session
                        .as_ref()
                        .and_then(|session| metadata(session, status))
                });
            }
            _ => {
                // Drop the manager so the next tick re-requests a fresh one.
                manager = None;
                publish_poll(shared, None, false, read_at, || None);
            }
        }

        std::thread::park_timeout(POLL.saturating_sub(read_at.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_paused_and_terminal_states_map_directly() {
        for prev in [None, Some(MediaStatus::Paused)] {
            assert_eq!(
                map_playback(PlaybackStatus::Playing, prev),
                Some(MediaStatus::Playing)
            );
            assert_eq!(
                map_playback(PlaybackStatus::Paused, prev),
                Some(MediaStatus::Paused)
            );
            assert_eq!(
                map_playback(PlaybackStatus::Stopped, prev),
                Some(MediaStatus::Stopped)
            );
            assert_eq!(
                map_playback(PlaybackStatus::Closed, prev),
                Some(MediaStatus::Stopped)
            );
        }
    }

    #[test]
    fn opened_and_changing_keep_the_previous_value() {
        for transient in [PlaybackStatus::Opened, PlaybackStatus::Changing] {
            assert_eq!(
                map_playback(transient, Some(MediaStatus::Playing)),
                Some(MediaStatus::Playing)
            );
            assert_eq!(
                map_playback(transient, Some(MediaStatus::Paused)),
                Some(MediaStatus::Paused)
            );
            assert_eq!(map_playback(transient, None), None, "never guessed");
        }
    }

    #[test]
    fn a_reading_that_stopped_answering_becomes_unknown() {
        let playing = Some(MediaStatus::Playing);
        let song = (playing, map_now_playing(playing, "T", "A"));
        let read = |age, playback_age| WindowsMediaObserver {
            status: Arc::new(Mutex::new(Reading {
                view: song.clone(),
                at: Instant::now() - age,
                playback_at: Some(Instant::now() - playback_age),
            })),
            stop: Arc::default(),
            thread: None,
        };
        assert_eq!(read(Duration::ZERO, Duration::ZERO).snapshot(), song);
        let old = read(STALE, STALE);
        assert_eq!(old.snapshot(), (None, None));
        assert_eq!(old.status(), None);
        assert_eq!(old.now_playing(), None);
        let transient = read(Duration::ZERO, STALE);
        assert_eq!(transient.snapshot(), song);
        assert_eq!(transient.status_reading(), None);
    }

    #[test]
    fn slow_properties_cannot_hold_back_a_confirmed_playback_reading() {
        let read_at = Instant::now();
        let observer = WindowsMediaObserver {
            status: Arc::new(Mutex::new(Reading {
                view: (Some(MediaStatus::Paused), None),
                at: read_at - STALE,
                playback_at: Some(read_at - STALE),
            })),
            stop: Arc::default(),
            thread: None,
        };
        publish_poll(
            &observer.status,
            Some(MediaStatus::Playing),
            true,
            read_at,
            || {
                assert_eq!(
                    observer.status_reading(),
                    Some((MediaStatus::Playing, read_at))
                );
                map_now_playing(Some(MediaStatus::Playing), "Track", "Artist")
            },
        );
        assert_eq!(observer.now_playing().unwrap().title, "Track");
    }

    #[test]
    fn now_playing_follows_the_status() {
        let both = Some(NowPlaying {
            title: "T".to_string(),
            artist: "A".to_string(),
        });
        for active in [MediaStatus::Playing, MediaStatus::Paused] {
            assert_eq!(map_now_playing(Some(active), "T", "A"), both);
            assert_eq!(
                map_now_playing(Some(active), "", "A"),
                Some(NowPlaying {
                    title: String::new(),
                    artist: "A".to_string(),
                })
            );
            assert_eq!(map_now_playing(Some(active), "", ""), None, "unknown");
        }
        assert_eq!(map_now_playing(Some(MediaStatus::Stopped), "T", "A"), None);
        assert_eq!(map_now_playing(None, "T", "A"), None);
    }
}
