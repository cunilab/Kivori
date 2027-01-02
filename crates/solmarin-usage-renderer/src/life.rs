//! Asa's seven steps of life, and the half second she takes from one to the next.
//!
//! The step follows the water: the week, or the only limit there is. What a display remembers
//! here is the last reading it drew, so that a change is shown as a movement and a reading that
//! goes back and forth by a point at a border does not switch her.

use solmarin_protocol::bobber::Name;

/// From one step to the next, and the water falling.
const CHANGE_MS: u64 = 500;
/// New water rising.
const RISE_MS: u64 = 1_000;
/// A whole weight, and a whole percent in the water's height.
pub(crate) const ONE: i32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Life,
    Happy,
    Calm,
    Panic,
    Weak,
    Last,
    Gone,
}

pub(crate) const STEPS: [Step; 7] = [
    Step::Life,
    Step::Happy,
    Step::Calm,
    Step::Panic,
    Step::Weak,
    Step::Last,
    Step::Gone,
];

impl Step {
    pub(crate) const fn of(left: u8) -> Self {
        match left {
            0 => Self::Gone,
            1..=10 => Self::Last,
            11..=20 => Self::Weak,
            21..=40 => Self::Panic,
            41..=60 => Self::Calm,
            61..=80 => Self::Happy,
            81.. => Self::Life,
        }
    }

    /// The number a report carries for it.
    pub(crate) const fn code(self) -> u8 {
        self as u8
    }

    pub(crate) fn from_code(code: u8) -> Option<Self> {
        STEPS.get(usize::from(code)).copied()
    }

    /// The highest reading of this step.
    const fn top(self) -> u8 {
        match self {
            Self::Gone => 0,
            Self::Last => 10,
            Self::Weak => 20,
            Self::Panic => 40,
            Self::Calm => 60,
            Self::Happy => 80,
            Self::Life => 100,
        }
    }

    /// The step after a new reading. Going down counts at once; going up only from two points
    /// past the border, except out of Gone, where any water brings her back.
    const fn after(self, left: u8) -> Self {
        let next = Self::of(left);
        if !matches!(self, Self::Gone) && left == self.top() + 1 {
            self
        } else {
            next
        }
    }
}

/// How much of each step Asa shows, and how high the water stands, both in parts of [`ONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moment {
    pub weights: [i32; 7],
    /// Percent times [`ONE`].
    pub water: i32,
}

impl Moment {
    /// A reading shown as it is, with nothing on its way.
    pub(crate) fn settled_at(left: u8) -> Self {
        Self::settled(Step::of(left), left)
    }

    fn settled(step: Step, left: u8) -> Self {
        let mut weights = [0; 7];
        weights[step as usize] = ONE;
        Self {
            weights,
            water: i32::from(left) * ONE,
        }
    }

    /// The step she shows most of, which is the one her face is from.
    pub(crate) fn face(&self) -> Step {
        let mut most = 0;
        for at in 1..STEPS.len() {
            if self.weights[at] > self.weights[most] {
                most = at;
            }
        }
        STEPS[most]
    }

    pub(crate) fn weight(&self, step: Step) -> i32 {
        self.weights[step as usize]
    }
}

/// Which account a reading is of: its shown name, and which of the accounts under that name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Who {
    pub name: Name,
    pub twin: u8,
}

impl From<Name> for Who {
    fn from(name: Name) -> Self {
        Self { name, twin: 0 }
    }
}

#[derive(Clone, Copy)]
struct Seen {
    who: Who,
    left: u8,
    step: Step,
    from: Moment,
    since: u64,
}

/// Eases in and out, from 0 to [`ONE`] over `length`.
fn progress(elapsed: u64, length: u64) -> i32 {
    if elapsed >= length {
        return ONE;
    }
    let x = (elapsed * ONE as u64 / length) as i32;
    x * x * (3 * ONE - 2 * x) / (ONE * ONE)
}

fn between(from: i32, to: i32, part: i32) -> i32 {
    from + (to - from) * part / ONE
}

/// What one display remembers of the sea it drew.
#[derive(Clone, Copy, Default)]
pub(crate) struct Life {
    seen: Option<Seen>,
    moving: bool,
}

impl Life {
    pub(crate) const fn new() -> Self {
        Self {
            seen: None,
            moving: false,
        }
    }

    /// The step the sea of `who` shows for this reading, after what was seen of it before.
    pub(crate) fn step_for(&self, who: impl Into<Who>, left: u8) -> Step {
        match self.seen {
            Some(seen) if seen.who == who.into() => seen.step.after(left),
            _ => Step::of(left),
        }
    }

    /// Takes in what the sea of `who` shows at `time_ms`. Another account starts as it is. The
    /// step is `told` where another display, which saw more, has said it.
    pub(crate) fn observe(
        &mut self,
        who: impl Into<Who>,
        left: u8,
        told: Option<Step>,
        time_ms: u64,
    ) {
        let who = who.into();
        let step = told.unwrap_or_else(|| self.step_for(who, left));
        match self.seen {
            Some(seen) if seen.who == who => {
                if seen.left == left && seen.step == step {
                    return;
                }
                let from = seen.at(time_ms);
                self.seen = Some(Seen {
                    who,
                    left,
                    step,
                    from,
                    since: time_ms,
                });
                self.moving = true;
            }
            _ => {
                self.seen = Some(Seen {
                    who,
                    left,
                    step,
                    from: Moment::settled(step, left),
                    since: 0,
                });
                self.moving = false;
            }
        }
    }

    /// What to draw at `time_ms`, after [`Self::observe`].
    pub(crate) fn moment(&mut self, time_ms: u64) -> Option<Moment> {
        let seen = self.seen?;
        if seen.done(time_ms) {
            self.moving = false;
        }
        Some(seen.at(time_ms))
    }

    /// Whether a change is still on its way to the picture.
    pub(crate) fn changing(&self) -> bool {
        self.moving
    }
}

impl Seen {
    fn water_ms(&self) -> u64 {
        if i32::from(self.left) * ONE > self.from.water {
            RISE_MS
        } else {
            CHANGE_MS
        }
    }

    /// A time before the change is a still picture, which shows what is there now.
    fn elapsed(&self, time_ms: u64) -> u64 {
        time_ms.checked_sub(self.since).unwrap_or(u64::MAX)
    }

    fn done(&self, time_ms: u64) -> bool {
        self.elapsed(time_ms) >= self.water_ms().max(CHANGE_MS)
    }

    fn at(&self, time_ms: u64) -> Moment {
        let to = Moment::settled(self.step, self.left);
        let elapsed = self.elapsed(time_ms);
        let pose = progress(elapsed, CHANGE_MS);
        let mut weights: [i32; 7] =
            core::array::from_fn(|at| between(self.from.weights[at], to.weights[at], pose));
        // The weights are always a whole together, whatever the rounding left over.
        let rest = ONE - weights.iter().sum::<i32>();
        weights[self.step as usize] += rest;
        Moment {
            weights,
            water: between(
                self.from.water,
                to.water,
                progress(elapsed, self.water_ms()),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name() -> Name {
        Name::from_text("Claude")
    }

    fn shown(life: &mut Life, left: u8, time: u64) -> Step {
        life.observe(name(), left, None, time);
        life.moment(time + 2_000).unwrap().face()
    }

    #[test]
    fn each_step_has_both_its_borders() {
        for (step, low, high) in [
            (Step::Life, 81, 100),
            (Step::Happy, 61, 80),
            (Step::Calm, 41, 60),
            (Step::Panic, 21, 40),
            (Step::Weak, 11, 20),
            (Step::Last, 1, 10),
            (Step::Gone, 0, 0),
        ] {
            for left in [low, high] {
                assert_eq!(Step::of(left), step, "{left}%");
                assert_eq!(shown(&mut Life::new(), left, 100), step, "{left}%");
            }
        }
    }

    #[test]
    fn one_point_up_or_down_at_a_border_does_not_switch_back() {
        for (step, below) in [
            (Step::Happy, 80),
            (Step::Calm, 60),
            (Step::Panic, 40),
            (Step::Weak, 20),
            (Step::Last, 10),
        ] {
            let mut life = Life::new();
            let mut time = 1_000;
            let above = shown(&mut life, below + 1, time);
            assert_ne!(above, step);
            for left in [below, below + 1, below, below + 1, below] {
                time += 3_000;
                assert_eq!(shown(&mut life, left, time), step, "{left}%");
            }
            assert_eq!(
                shown(&mut life, below + 2, time + 3_000),
                above,
                "two points past the border"
            );
        }
        let mut life = Life::new();
        assert_eq!(shown(&mut life, 0, 100), Step::Gone);
        assert_eq!(shown(&mut life, 1, 3_000), Step::Last);
        assert_eq!(shown(&mut life, 0, 6_000), Step::Gone);
    }

    #[test]
    fn a_change_takes_half_a_second_and_new_water_a_whole_one() {
        let mut life = Life::new();
        life.observe(name(), 30, None, 5_000);
        assert!(!life.changing());
        life.observe(name(), 15, None, 9_000);
        assert!(life.changing());
        let mut last = life.moment(9_000).unwrap();
        assert_eq!(
            (last.weight(Step::Panic), last.water),
            (ONE, 30 * ONE),
            "it starts where it was"
        );
        for time in (9_033..=9_500).step_by(33).chain([9_500]) {
            let now = life.moment(time).unwrap();
            assert_eq!(now.weights.iter().sum::<i32>(), ONE);
            assert!(now.weight(Step::Weak) >= last.weight(Step::Weak));
            assert!(
                now.weight(Step::Weak) - last.weight(Step::Weak) <= 30,
                "no jump"
            );
            assert!(now.water <= last.water && last.water - now.water <= 2 * ONE);
            last = now;
        }
        assert_eq!((last.weight(Step::Weak), last.water), (ONE, 15 * ONE));
        assert!(!life.changing());

        life.observe(name(), 100, None, 20_000);
        assert_eq!(life.moment(20_500).unwrap().weight(Step::Life), ONE);
        let half = life.moment(20_500).unwrap().water;
        assert!((55 * ONE..=60 * ONE).contains(&half), "{half}");
        assert!(life.changing());
        assert_eq!(life.moment(21_000).unwrap().water, 100 * ONE);
        assert!(!life.changing());
    }

    #[test]
    fn a_change_in_the_middle_of_a_change_goes_on_from_there() {
        let mut life = Life::new();
        life.observe(name(), 90, None, 0);
        life.observe(name(), 50, None, 1_000);
        let before = life.moment(1_250).unwrap();
        life.observe(name(), 5, None, 1_250);
        assert_eq!(life.moment(1_250).unwrap(), before);
    }

    #[test]
    fn another_account_and_a_still_picture_show_what_is_there() {
        let mut life = Life::new();
        life.observe(name(), 90, None, 0);
        life.observe(Name::from_text("Codex"), 5, None, 1_000);
        assert_eq!(life.moment(1_000).unwrap(), Moment::settled(Step::Last, 5));
        life.observe(Name::from_text("Codex"), 70, None, 2_000);
        assert_eq!(life.moment(0).unwrap(), Moment::settled(Step::Happy, 70));
    }
}
