//! Tap, double tap and hold from the touch sensor's level. Times are those of the design drafts.

/// A press this long is a hold. It is reported while the finger is still on.
pub const HOLD_MS: u64 = 1000;
/// A second tap that starts this soon after a tap makes the two a double tap.
pub const TAP_WINDOW_MS: u64 = 250;
/// The level must stay this long before it counts, so a loose jumper wire does not tap.
pub const DEBOUNCE_MS: u64 = 20;

/// What the finger did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// The finger lifted after a short press. Reported at once, before a second tap can be known.
    Tap,
    /// A second tap inside the window, after the [`Gesture::Tap`] of the first.
    DoubleTap,
    /// The window after a tap closed with no second one.
    TapSettled,
    /// Nobody tapped a third time after a double tap.
    DoubleSettled,
    /// A third lift in the same burst.
    TripleTap,
    Hold,
}

/// Feed it the touch level about every millisecond.
#[derive(Default)]
pub struct Recognizer {
    raw: bool,
    raw_since: u64,
    down: bool,
    down_since: u64,
    held: bool,
    taps: u8,
    last_release: u64,
}

impl Recognizer {
    pub const fn new() -> Self {
        Self {
            raw: false,
            raw_since: 0,
            down: false,
            down_since: 0,
            held: false,
            taps: 0,
            last_release: 0,
        }
    }

    /// The debounced contact, before it becomes a hold.
    pub const fn pressing(&self) -> bool {
        self.down && !self.held
    }

    pub fn pressing_for(&self, now_ms: u64) -> Option<u64> {
        self.pressing()
            .then(|| now_ms.saturating_sub(self.down_since))
    }

    /// Returns a gesture at the sample that completes it.
    pub fn update(&mut self, touched: bool, now_ms: u64) -> Option<Gesture> {
        if touched != self.raw {
            self.raw = touched;
            self.raw_since = now_ms;
        }
        if self.raw != self.down && now_ms - self.raw_since >= DEBOUNCE_MS {
            self.down = self.raw;
            if self.down {
                self.down_since = self.raw_since;
                self.held = false;
            } else if !self.held {
                self.taps = self.taps.saturating_add(1);
                self.last_release = self.raw_since;
                return match self.taps {
                    1 => Some(Gesture::Tap),
                    2 => Some(Gesture::DoubleTap),
                    3 => Some(Gesture::TripleTap),
                    _ => None,
                };
            }
        }
        if self.down {
            if !self.held && now_ms - self.down_since >= HOLD_MS {
                self.held = true;
                self.taps = 0;
                return Some(Gesture::Hold);
            }
        } else if self.taps > 0 && !self.raw && now_ms - self.last_release >= TAP_WINDOW_MS {
            return match core::mem::take(&mut self.taps) {
                1 => Some(Gesture::TapSettled),
                2 => Some(Gesture::DoubleSettled),
                _ => None,
            };
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a touch trace of `(level, duration_ms)` and returns the gestures with their times.
    fn run(trace: &[(bool, u64)]) -> Vec<(u64, Gesture)> {
        let mut recognizer = Recognizer::new();
        let (mut now, mut out) = (0, Vec::new());
        for &(level, ms) in trace {
            for _ in 0..ms {
                if let Some(gesture) = recognizer.update(level, now) {
                    out.push((now, gesture));
                }
                now += 1;
            }
        }
        out
    }

    fn kinds(trace: &[(bool, u64)]) -> Vec<Gesture> {
        run(trace).into_iter().map(|(_, g)| g).collect()
    }

    #[test]
    fn a_tap_is_reported_at_the_lift_and_again_once_no_second_one_can_follow() {
        assert_eq!(
            run(&[(false, 100), (true, 100), (false, 1000)]),
            [
                (200 + DEBOUNCE_MS, Gesture::Tap),
                (200 + TAP_WINDOW_MS, Gesture::TapSettled)
            ]
        );
    }

    #[test]
    fn two_quick_taps_are_a_tap_and_a_double_tap_and_slow_ones_are_two_taps() {
        use Gesture::*;
        let quick = [(true, 80), (false, 150), (true, 80), (false, 1000)];
        assert_eq!(kinds(&quick), [Tap, DoubleTap, DoubleSettled]);
        let slow = [(true, 80), (false, 500), (true, 80), (false, 1000)];
        assert_eq!(kinds(&slow), [Tap, TapSettled, Tap, TapSettled]);
    }

    #[test]
    fn a_third_quick_tap_suppresses_the_double_tap_settle() {
        let (press, gap) = ((true, 60), (false, 100));
        let trace = [press, gap, press, gap, press, (false, 1000)];
        assert_eq!(
            kinds(&trace),
            [Gesture::Tap, Gesture::DoubleTap, Gesture::TripleTap]
        );
    }

    #[test]
    fn a_hold_fires_once_while_still_touched_and_its_release_is_no_tap() {
        assert_eq!(
            run(&[(false, 50), (true, 3000), (false, 1000)]),
            [(50 + HOLD_MS, Gesture::Hold)]
        );
        assert_eq!(
            kinds(&[(true, HOLD_MS - 50), (false, 1000)]),
            [Gesture::Tap, Gesture::TapSettled]
        );
    }

    #[test]
    fn a_hold_after_a_tap_is_a_hold_and_the_tap_never_settles() {
        let trace = [(true, 80), (false, 100), (true, 1500), (false, 1000)];
        assert_eq!(kinds(&trace), [Gesture::Tap, Gesture::Hold]);
    }

    #[test]
    fn glitches_shorter_than_the_debounce_time_do_nothing() {
        assert!(kinds(&[(false, 50), (true, 10), (false, 1000)]).is_empty());
        let dropout = [(true, 600), (false, 10), (true, 600), (false, 1000)];
        assert_eq!(kinds(&dropout), [Gesture::Hold]);
    }
}
