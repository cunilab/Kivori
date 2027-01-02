//! Which account the screen is for: the one closest to running out, until a double tap picks one.

use solmarin_protocol::bobber::{Account, Limit, Name, Usage, ACCOUNTS};

/// The account shown while nobody has picked one: current readings before old ones, then the lowest
/// left, in a tie the first in the list. Without any number it is the first with something to show,
/// else the first. The app's `followed` is the same rule, and both are tested with
/// `tests/followed-account.txt`.
#[must_use]
pub fn followed(accounts: &[Account]) -> usize {
    let closest = accounts
        .iter()
        .enumerate()
        .filter_map(|(at, account)| {
            let reading = account.headline.last()?;
            Some((reading.stale, reading.left, at))
        })
        .min()
        .map(|(.., at)| at);
    closest
        .or_else(|| {
            accounts.iter().position(|account| {
                matches!(
                    account.headline,
                    Limit::NoLimit { .. } | Limit::Unavailable { .. }
                )
            })
        })
        .unwrap_or(0)
}

/// The account a double tap picked. The list carries no id, so it is known by its name.
#[derive(Clone, Copy)]
pub struct Pick {
    at: usize,
    names: [Name; ACCOUNTS],
    count: usize,
}

impl Pick {
    /// Picks the account at `at`, which must be in the list.
    #[must_use]
    pub fn new(usage: &Usage, at: usize) -> Self {
        Self {
            at,
            names: usage.accounts.map(|account| account.name),
            count: usize::from(usage.count).min(ACCOUNTS),
        }
    }

    /// Where the picked account is in the list.
    #[must_use]
    pub const fn at(self) -> usize {
        self.at
    }

    /// The pick in a newer list, wherever the account has moved to, or under the new name it has in
    /// its old place. `None` when it is gone: the screen follows again.
    #[must_use]
    pub fn in_list(self, usage: &Usage) -> Option<Self> {
        let next = Self::new(usage, self.at);
        let name = self.names[self.at];
        let names = &next.names[..next.count];
        if names.get(self.at) == Some(&name) {
            return Some(next);
        }
        if let Some(at) = names.iter().position(|&other| other == name) {
            return Some(Self { at, ..next });
        }
        let renamed = next.count >= self.count
            && (0..self.count).all(|at| at == self.at || next.names[at] == self.names[at]);
        renamed.then_some(next)
    }
}
