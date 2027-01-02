//! Only in the measuring version: Asa goes through her seven steps by herself, without a reading
//! from the app, once with the ring of five hours and once without.

use solmarin_bobber::app::{LinkState, Picture, Screen};
use solmarin_protocol::bobber::{displays::LimitKind, Account, Limit, Name, Usage};

/// How long one step stays.
const STEP_MS: u64 = 6_000;
/// A week in each step, from Full of life to Gone; the next round starts with new water.
const WEEKS: [u8; 7] = [100, 72, 52, 32, 16, 6, 0];
/// The five hours while the ring is shown.
const FIVE_HOURS: u8 = 80;

pub fn picture(now_ms: u64) -> Picture {
    let at = (now_ms / STEP_MS) as usize % (2 * WEEKS.len());
    let reading = |left| Limit::Fresh {
        left,
        valid_ms: 60_000,
    };
    let week = reading(WEEKS[at % WEEKS.len()]);
    let mut picture = Picture {
        link: LinkState::Connected(1),
        screen: Screen::LivingSea,
        has_usage: true,
        usage: Usage {
            count: 1,
            ..Usage::default()
        },
        ..Picture::default()
    };
    picture.usage.accounts[0] = Account {
        name: Name::from_text("Demo"),
        headline: week,
        week,
        five_hours: if at < WEEKS.len() {
            reading(FIVE_HOURS)
        } else {
            Limit::Absent
        },
    };
    picture.extras.detail.headline = LimitKind::Week;
    picture
}
