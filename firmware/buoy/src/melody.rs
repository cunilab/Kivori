//! The four buzzer melodies, the sound check and a player that never waits: ask it at any time
//! what the pin should be doing now.

/// One note as `(frequency in Hz, length in ms)`; frequency 0 is a pause.
pub type Note = (u16, u16);

// The tunes of `const M` in the draft v2 design, each moved up as a whole so that its long notes are
// in or near 2500 to 3000 Hz, where the bench buzzer is loudest.
/// Five semitones up.
pub const DONE: &[Note] = &[(1397, 90), (1760, 90), (2093, 90), (2794, 220)];
/// The doorbell, already twice: two chimes with a pause between them. Eight semitones up.
pub const NEED: &[Note] = &[(3136, 160), (2489, 260), (0, 180), (3136, 160), (2489, 260)];
/// A short laugh for a tickle.
pub const TICKLE: &[Note] = &[(1568, 70), (0, 35), (1976, 70), (0, 35), (2349, 100)];
/// One short note at the newly selected volume.
pub const VOLUME: &[Note] = &[(2794, 90)];
/// Fourteen semitones up.
pub const LOW: &[Note] = &[(3520, 170), (2960, 170), (2349, 320)];
/// Two semitones up.
pub const RESET: &[Note] = &[
    (1175, 80),
    (1760, 80),
    (2349, 80),
    (2960, 120),
    (2349, 80),
    (2960, 260),
];

/// The sound check: a slow rise over the range in which a small buzzer is usually loudest
/// somewhere.
pub const SWEEP_FROM_HZ: u16 = 1500;
pub const SWEEP_TO_HZ: u16 = 4000;
pub const SWEEP_MS: u64 = 3000;
/// How long the sound check stays on each pitch on its way up.
const SWEEP_STEP_MS: u64 = 20;

/// How much of a note's length sounds; the rest is the gap before the next one (as in the draft).
const SOUND_PERCENT: u64 = 88;
/// How long the pin is held low after a note, so the current in the buzzer coil can stop before
/// the pin is let go.
pub const SETTLE_MS: u64 = 2;

/// What the buzzer pin should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buzz {
    /// Square wave at this frequency.
    Tone(u16),
    /// Drive the pin low, for [`SETTLE_MS`] after a note.
    Low,
    /// Let go of the pin: input with pull-up.
    Silent,
}

/// What one of the buzzer's pins does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinDrive {
    /// Input with pull-up: the rest state.
    Released,
    Low,
    /// The square wave of its PWM channel.
    Wave,
}

/// One pin of the buzzer, as the board or a test drives it.
pub trait BuzzerPin {
    fn set(&mut self, drive: PinDrive);
}

/// Puts every buzzer pin where `buzz` wants it. They are always in the same state, so that with no
/// note playing there is no voltage across a buzzer wired between two of them.
pub fn drive(pins: &mut [impl BuzzerPin], buzz: Buzz) {
    let state = match buzz {
        Buzz::Tone(_) => PinDrive::Wave,
        Buzz::Low => PinDrive::Low,
        Buzz::Silent => PinDrive::Released,
    };
    for pin in pins {
        pin.set(state);
    }
}

/// Plays one melody, or the sound check, at a time.
pub struct Player {
    notes: &'static [Note],
    /// The sound check is on instead of notes.
    sweeping: bool,
    started_ms: u64,
    /// What the last poll left the pin doing.
    out: Buzz,
    low_since: u64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub const fn new() -> Self {
        Self {
            notes: &[],
            sweeping: false,
            started_ms: 0,
            out: Buzz::Silent,
            low_since: 0,
        }
    }

    /// Starts `notes`, dropping whatever was playing. The sound begins at the next [`Self::poll`].
    pub fn start(&mut self, notes: &'static [Note], now_ms: u64) {
        self.notes = notes;
        self.sweeping = false;
        self.started_ms = now_ms;
    }

    /// Starts the sound check, dropping whatever was playing.
    pub fn sweep(&mut self, now_ms: u64) {
        self.start(&[], now_ms);
        self.sweeping = true;
    }

    pub fn stop(&mut self) {
        self.notes = &[];
        self.sweeping = false;
    }

    /// Output after the last tick, used to update volume during an unchanged note.
    pub const fn output(&self) -> Buzz {
        self.out
    }

    /// The pitch the sound check is on, to the nearest 100 Hz, for the screen.
    pub fn sweep_label_hz(&self) -> Option<u16> {
        match self.out {
            Buzz::Tone(hz) if self.sweeping => Some((hz + 50) / 100 * 100),
            _ => None,
        }
    }

    /// The new pin state, only when it differs from the last one returned.
    pub fn poll(&mut self, now_ms: u64) -> Option<Buzz> {
        let want = match (self.tone_at(now_ms), self.out) {
            (Some(hz), _) => Buzz::Tone(hz),
            (None, Buzz::Tone(_)) => {
                self.low_since = now_ms;
                Buzz::Low
            }
            (None, Buzz::Low) if now_ms - self.low_since >= SETTLE_MS => Buzz::Silent,
            (None, out) => out,
        };
        if want == self.out {
            return None;
        }
        self.out = want;
        Some(want)
    }

    /// Times count from the melody's start, so late polls do not add up to a slow melody.
    fn tone_at(&self, now_ms: u64) -> Option<u16> {
        let mut at = now_ms.saturating_sub(self.started_ms);
        if self.sweeping {
            return (at < SWEEP_MS).then(|| sweep_hz(at));
        }
        for &(hz, ms) in self.notes {
            let ms = u64::from(ms);
            if at < ms {
                let sounding = hz != 0 && at < ms * SOUND_PERCENT / 100;
                return sounding.then_some(hz);
            }
            at -= ms;
        }
        None
    }
}

/// From [`SWEEP_FROM_HZ`] in the first step to [`SWEEP_TO_HZ`] in the last.
fn sweep_hz(at_ms: u64) -> u16 {
    let last = SWEEP_MS / SWEEP_STEP_MS - 1;
    let rise = u64::from(SWEEP_TO_HZ - SWEEP_FROM_HZ);
    SWEEP_FROM_HZ + (rise * (at_ms / SWEEP_STEP_MS) / last) as u16
}

/// PWM divider and top value for a tone, from the system clock. The frequency is
/// `clock_hz / (divider * (top + 1))`; half of `top` gives a square wave.
pub fn pwm_for(clock_hz: u32, tone_hz: u16) -> (u8, u16) {
    let ticks = clock_hz / u32::from(tone_hz.max(1));
    let divider = ticks.div_ceil(0x1_0000).clamp(1, 255);
    let top = (ticks / divider).saturating_sub(1).min(0xFFFF);
    (divider as u8, top as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pin change of a melody as `(ms, state)`, polled each millisecond.
    fn changes(notes: &'static [Note]) -> Vec<(u64, Buzz)> {
        let mut player = Player::new();
        player.start(notes, 1000);
        (1000..4000)
            .filter_map(|now| player.poll(now).map(|b| (now - 1000, b)))
            .collect()
    }

    #[test]
    fn every_note_ends_low_for_a_moment_and_then_with_the_pin_let_go() {
        for notes in [DONE, NEED, LOW, RESET] {
            let changes = changes(notes);
            let tones = notes.iter().filter(|n| n.0 != 0).count();
            assert_eq!(changes.len(), 3 * tones);
            for note in changes.chunks(3) {
                assert!(matches!(note[0].1, Buzz::Tone(_)));
                assert_eq!(note[1].1, Buzz::Low);
                assert_eq!(note[2], (note[1].0 + SETTLE_MS, Buzz::Silent));
            }
        }
    }

    #[test]
    fn the_doorbell_keeps_its_times_and_its_pause() {
        // Each tone starts at its note and goes low at 88% of the note's length.
        let tones: Vec<_> = changes(NEED)
            .into_iter()
            .filter(|c| c.1 != Buzz::Silent)
            .collect();
        let expected = [
            (0, Buzz::Tone(3136)),
            (140, Buzz::Low),
            (160, Buzz::Tone(2489)),
            (388, Buzz::Low),
            (600, Buzz::Tone(3136)),
            (740, Buzz::Low),
            (760, Buzz::Tone(2489)),
            (988, Buzz::Low),
        ];
        assert_eq!(tones, expected);
    }

    #[test]
    fn stopping_in_the_middle_of_a_note_goes_low_and_then_lets_go() {
        let mut player = Player::new();
        player.start(DONE, 0);
        assert_eq!(player.poll(5), Some(Buzz::Tone(1397)));
        player.stop();
        assert_eq!(player.poll(6), Some(Buzz::Low));
        assert_eq!(player.poll(7), None);
        assert_eq!(player.poll(6 + SETTLE_MS), Some(Buzz::Silent));
        assert_eq!(player.poll(100), None);
    }

    #[test]
    fn the_sound_check_rises_for_three_seconds_and_ends_like_a_note() {
        let mut player = Player::new();
        player.sweep(1000);
        let changes: Vec<_> = (1000..9000)
            .filter_map(|now| player.poll(now).map(|b| (now - 1000, b)))
            .collect();
        let (tones, end) = changes.split_at(changes.len() - 2);
        assert_eq!(end, [(3000, Buzz::Low), (3000 + SETTLE_MS, Buzz::Silent)]);
        let tones: Vec<_> = tones
            .iter()
            .map(|&(at, buzz)| match buzz {
                Buzz::Tone(hz) => (at, hz),
                _ => panic!("{buzz:?} in the middle of the sweep, at {at}"),
            })
            .collect();
        assert_eq!(tones.first(), Some(&(0, 1500)));
        assert_eq!(tones.last(), Some(&(2980, 4000)));
        // Slowly: no jump of more than 17 Hz, each pitch held for 20 ms.
        for step in tones.windows(2) {
            assert_eq!(step[1].0 - step[0].0, 20);
            assert!(step[1].1 > step[0].1 && step[1].1 - step[0].1 <= 17);
        }
    }

    #[test]
    fn the_screen_is_told_the_sweep_pitch_to_the_nearest_100_hz() {
        let mut player = Player::new();
        player.sweep(0);
        let mut seen = Vec::new();
        for now in 0..4000 {
            player.poll(now);
            match player.sweep_label_hz() {
                Some(hz) if seen.last() != Some(&hz) => seen.push(hz),
                _ => {}
            }
        }
        assert_eq!(seen, (15..=40).map(|h| h * 100).collect::<Vec<u16>>());
        assert_eq!(player.sweep_label_hz(), None);
        // A melody is not the sound check.
        player.start(DONE, 4000);
        player.poll(4000);
        assert_eq!(player.sweep_label_hz(), None);
    }

    struct Fake(PinDrive);

    impl BuzzerPin for Fake {
        fn set(&mut self, drive: PinDrive) {
            self.0 = drive;
        }
    }

    #[test]
    fn every_buzzer_pin_is_in_the_same_state_and_rests_when_no_tone_sounds() {
        use PinDrive::*;
        // Unlike each other to begin with, so that a pin left out shows.
        let mut pins = [Released, Low, Wave, Low, Wave].map(Fake);
        let mut player = Player::new();
        let mut now = 0;
        // Every melody and the sound check, each also cut off in the middle of its sound.
        let tunes = [Some(DONE), Some(NEED), Some(LOW), Some(RESET), None];
        for (tune, lasts) in tunes.iter().flat_map(|&t| [(t, 4000), (t, 50)]) {
            match tune {
                Some(notes) => player.start(notes, now),
                None => player.sweep(now),
            }
            for ms in 0..lasts + 10 {
                if ms == lasts {
                    player.stop();
                }
                if let Some(buzz) = player.poll(now) {
                    drive(&mut pins, buzz);
                    let want = match buzz {
                        Buzz::Tone(_) => Wave,
                        Buzz::Low => Low,
                        Buzz::Silent => Released,
                    };
                    assert!(pins.iter().all(|pin| pin.0 == want), "{buzz:?} at {now}");
                }
                now += 1;
            }
            assert!(pins.iter().all(|pin| pin.0 == Released), "{tune:?} {lasts}");
        }
    }

    #[test]
    fn pwm_settings_give_every_note_within_a_tenth_of_a_percent() {
        for hz in SWEEP_FROM_HZ..=SWEEP_TO_HZ {
            let (divider, top) = pwm_for(125_000_000, hz);
            let got = 125_000_000.0 / (f64::from(divider) * (f64::from(top) + 1.0));
            assert!((got / f64::from(hz) - 1.0).abs() < 0.001, "{hz} gave {got}");
        }
        for notes in [DONE, NEED, LOW, RESET] {
            for &(hz, _) in notes.iter().filter(|n| n.0 != 0) {
                let (divider, top) = pwm_for(125_000_000, hz);
                let got = 125_000_000.0 / (f64::from(divider) * (f64::from(top) + 1.0));
                assert!((got / f64::from(hz) - 1.0).abs() < 0.001, "{hz} gave {got}");
            }
        }
    }
}
