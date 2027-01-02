//! Optional on-board timing samples carried by the existing diagnostic message.

use crate::{Diagnostic, ErrorCategory};

/// Draw, display, and frame rate measurements emitted only by diagnostic firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// Shared renderer, in units of 100 microseconds.
    Draw,
    /// Tile detection and panel updates together, in units of 100 microseconds.
    Transfer,
    /// Time spent updating the panel, in units of 100 microseconds.
    Panel,
    /// Successful pictures per second, multiplied by ten.
    Rate,
    /// The words' cache and the wave's position, in units of 100 microseconds, as the six
    /// parts of the renderer below are.
    Setup,
    /// Clearing what is drawn again.
    Clear,
    /// The water's fill.
    Water,
    /// The starfish.
    Asa,
    /// The water's line.
    Line,
    /// The ring of five hours.
    Ring,
    /// The number and its labels.
    Words,
    /// Tiles of 512 bytes sent to the panel for a picture, multiplied by ten.
    Tiles,
}

/// Each metric and the top four bits of its diagnostic code.
const TAGS: [(Metric, u16); 12] = [
    (Metric::Draw, 0xa000),
    (Metric::Transfer, 0xb000),
    (Metric::Panel, 0xc000),
    (Metric::Rate, 0xd000),
    (Metric::Setup, 0x1000),
    (Metric::Clear, 0x2000),
    (Metric::Water, 0x3000),
    (Metric::Asa, 0x4000),
    (Metric::Line, 0x5000),
    (Metric::Ring, 0x6000),
    (Metric::Words, 0x7000),
    (Metric::Tiles, 0x8000),
];

impl Metric {
    /// Encodes a sample, saturating to the diagnostic value field.
    #[must_use]
    pub fn diagnostic(self, value: u64) -> Diagnostic {
        let tag = TAGS
            .iter()
            .find_map(|&(metric, tag)| (metric == self).then_some(tag))
            .unwrap_or_default();
        Diagnostic {
            category: ErrorCategory::Io,
            code: tag | value.min(0x0fff) as u16,
        }
    }

    /// Extracts a timing sample from a diagnostic in the reserved range.
    #[must_use]
    pub fn decode(diagnostic: Diagnostic) -> Option<(Self, u16)> {
        if diagnostic.category != ErrorCategory::Io {
            return None;
        }
        let metric = TAGS
            .iter()
            .find_map(|&(metric, tag)| (tag == diagnostic.code & 0xf000).then_some(metric))?;
        Some((metric, diagnostic.code & 0x0fff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_metric_comes_back_from_its_diagnostic() {
        for (metric, _) in TAGS {
            assert_eq!(
                Metric::decode(metric.diagnostic(321)),
                Some((metric, 321)),
                "{metric:?}"
            );
            assert_eq!(
                Metric::decode(metric.diagnostic(9_999)),
                Some((metric, 4_095))
            );
        }
        assert_eq!(
            Metric::decode(Diagnostic {
                category: ErrorCategory::Io,
                code: 0x0001,
            }),
            None
        );
    }
}
