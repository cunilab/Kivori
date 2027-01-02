//! Average costs of successfully drawn and transferred sea frames over two seconds.

use solmarin_protocol::frame_timing::Metric;

/// The renderer's parts, in the order of [`solmarin_usage_renderer::canvas::Part`].
const PARTS: [Metric; 7] = [
    Metric::Setup,
    Metric::Clear,
    Metric::Water,
    Metric::Asa,
    Metric::Line,
    Metric::Ring,
    Metric::Words,
];

/// What one picture cost, in microseconds, and the tiles it sent.
#[derive(Clone, Copy, Default)]
pub struct Costs {
    pub draw: u64,
    pub transfer: u64,
    pub panel: u64,
    pub parts: [u64; PARTS.len()],
    pub tiles: u64,
}

#[derive(Default)]
pub struct FrameTiming {
    since: Option<u64>,
    frames: u64,
    sum: Costs,
}

impl FrameTiming {
    pub fn record(
        &mut self,
        started: u64,
        transferred: u64,
        costs: Costs,
    ) -> Option<[(Metric, u64); 12]> {
        let elapsed = transferred - *self.since.get_or_insert(started);
        self.frames += 1;
        let sum = &mut self.sum;
        sum.draw += costs.draw;
        sum.transfer += costs.transfer;
        sum.panel += costs.panel;
        for (total, part) in sum.parts.iter_mut().zip(costs.parts) {
            *total += part;
        }
        sum.tiles += costs.tiles;
        if elapsed < 2_000_000 {
            return None;
        }
        let tenths = |micros: u64| micros / (100 * self.frames);
        let sum = self.sum;
        let mut result = [(Metric::Draw, 0); 12];
        result[..5].copy_from_slice(&[
            (Metric::Draw, tenths(sum.draw)),
            (Metric::Transfer, tenths(sum.transfer)),
            (Metric::Panel, tenths(sum.panel)),
            (Metric::Rate, self.frames * 10_000_000 / elapsed),
            (Metric::Tiles, sum.tiles * 10 / self.frames),
        ]);
        for ((slot, metric), micros) in result[5..].iter_mut().zip(PARTS).zip(sum.parts) {
            *slot = (metric, tenths(micros));
        }
        *self = Self::default();
        Some(result)
    }
}
