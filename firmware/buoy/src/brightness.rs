//! The panel transfer applies brightness to RGB565 without changing renderer colours.

pub struct Brightness {
    step: u8,
    five_bits: [[u8; 32]; 4],
    six_bits: [[u8; 64]; 4],
}

impl Brightness {
    pub fn new(step: u8) -> Self {
        let step = step.clamp(1, 5);
        // Equal steps in display-encoded intensity. A common scale for each channel keeps hues.
        let scale = [108, 145, 182, 219, 256][usize::from(step - 1)];
        let mut result = Self {
            step,
            five_bits: [[0; 32]; 4],
            six_bits: [[0; 64]; 4],
        };
        // Stable 2-by-2 ordered dithering shares the low bits across nearby pixels.
        for (phase, offset) in [32, 160, 224, 96].into_iter().enumerate() {
            for value in 0..64 {
                let quantized = ((value * scale + offset) >> 8) as u8;
                result.six_bits[phase][value] = quantized;
                if value < 32 {
                    result.five_bits[phase][value] = quantized;
                }
            }
        }
        result
    }

    pub const fn step(&self) -> u8 {
        self.step
    }

    #[inline]
    pub fn pixel(&self, value: u16, x: usize, y: usize) -> u16 {
        if self.step == 5 {
            return value;
        }
        let phase = (y & 1) * 2 + (x & 1);
        let rb = &self.five_bits[phase];
        let g = &self.six_bits[phase];
        (u16::from(rb[usize::from(value >> 11)]) << 11)
            | (u16::from(g[usize::from((value >> 5) & 63)]) << 5)
            | u16::from(rb[usize::from(value & 31)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_steps_keep_black_and_dim_white_evenly() {
        let mut last = 0;
        for step in 1..=5 {
            let brightness = Brightness::new(step);
            for (x, y) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                assert_eq!(brightness.pixel(0, x, y), 0);
                let white = brightness.pixel(0xffff, x, y);
                assert_eq!(white >> 11, white & 31);
                assert!((i32::from((white >> 5) & 63) - 2 * i32::from(white & 31)).abs() <= 2);
                if step == 5 {
                    assert_eq!(white, 0xffff);
                }
            }
            let white = brightness.pixel(0xffff, 0, 0);
            assert!(white > last);
            last = white;
        }
    }
}
