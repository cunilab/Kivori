//! A small stroke font for the few characters the screens use, so text is smooth at any size.
//!
//! Drawn for this crate: no font file, and no other font's outlines, are used.
//!
//! Each glyph is a path of `M`, `L` and `Q` on a grid where 20 units are the font size: capitals
//! from 0 to the baseline at 14, small letters from 4, descenders to 18.

use crate::canvas::U;

pub const BASELINE: i32 = 14;
/// Side space between two glyphs, in units.
const GAP: i32 = 4;
const GAP_BOLD: i32 = 5;

#[derive(Clone, Copy)]
pub struct Glyph {
    pub width: i32,
    pub path: &'static str,
}

const fn g(width: i32, path: &'static str) -> Glyph {
    Glyph { width, path }
}

/// Horizontal units to sub-pixels; letters are a tenth narrower than the grid.
pub fn across(units: i32, size: i32) -> i32 {
    units * size * U * 9 / 200
}

/// Vertical units to sub-pixels.
pub fn down(units: i32, size: i32) -> i32 {
    units * size * U / 20
}

pub fn advance(glyph: Glyph, size: i32, bold: bool) -> i32 {
    let gap = if bold { GAP_BOLD } else { GAP };
    across(glyph.width + gap, size)
}

/// Width of a text in sub-pixels, without the space after the last glyph.
pub fn width(text: &str, size: i32, bold: bool) -> i32 {
    let gap = if bold { GAP_BOLD } else { GAP };
    let total: i32 = text.chars().map(|c| advance(glyph(c), size, bold)).sum();
    if text.is_empty() {
        0
    } else {
        total - across(gap, size)
    }
}

/// What stands in for a character the font lacks: a box, which a test keeps off the screens.
pub const MISSING: Glyph = g(8, "M0 0L8 0L8 14L0 14L0 0");

pub fn glyph(c: char) -> Glyph {
    match c {
        ' ' => g(1, ""),
        '0' => g(8, "M4 0Q0 0 0 7Q0 14 4 14Q8 14 8 7Q8 0 4 0"),
        '1' => g(8, "M1 3L5 0L5 14"),
        '2' => g(8, "M0 4Q0 0 4 0Q8 0 8 4Q8 6 6 8L0 14L8 14"),
        '3' => g(8, "M0 2Q1 0 4 0Q8 0 8 3Q8 7 3 7Q8 7 8 10Q8 14 4 14Q1 14 0 12"),
        '4' => g(8, "M6 14L6 0L0 10L8 10"),
        '5' => g(8, "M7 0L1 0L0 7Q2 5 4 5Q8 5 8 9Q8 14 4 14Q1 14 0 12"),
        '6' => g(8, "M7 1Q6 0 4 0Q0 0 0 8Q0 14 4 14Q8 14 8 10Q8 6 4 6Q1 6 0 9"),
        '7' => g(8, "M0 0L8 0L3 14"),
        '8' => g(8, "M4 7Q1 7 1 3Q1 0 4 0Q7 0 7 3Q7 7 4 7Q0 7 0 11Q0 14 4 14Q8 14 8 11Q8 7 4 7"),
        '9' => g(8, "M8 5Q7 8 4 8Q0 8 0 4Q0 0 4 0Q8 0 8 6Q8 14 4 14Q2 14 1 13"),
        '%' => g(14, "M3 0Q0 0 0 3Q0 6 3 6Q6 6 6 3Q6 0 3 0M12 0L2 14M11 8Q8 8 8 11Q8 14 11 14Q14 14 14 11Q14 8 11 8"),
        'A' => g(10, "M0 14L5 0L10 14M2 10L8 10"),
        'B' => g(8, "M0 0L0 14L5 14Q8 14 8 10Q8 7 4 7L0 7M0 0L4 0Q7 0 7 3Q7 7 4 7"),
        'C' => g(10, "M10 3Q8 0 5 0Q0 0 0 7Q0 14 5 14Q8 14 10 11"),
        'D' => g(9, "M0 0L0 14L3 14Q9 14 9 7Q9 0 3 0L0 0"),
        'E' => g(7, "M7 0L0 0L0 14L7 14M0 7L6 7"),
        'F' => g(7, "M7 0L0 0L0 14M0 7L6 7"),
        'G' => g(10, "M10 3Q8 0 5 0Q0 0 0 7Q0 14 5 14Q10 14 10 8L6 8"),
        'H' => g(9, "M0 0L0 14M9 0L9 14M0 7L9 7"),
        'I' => g(0, "M0 0L0 14"),
        'J' => g(7, "M7 0L7 10Q7 14 3 14Q0 14 0 11"),
        'K' => g(9, "M0 0L0 14M8 0L0 8M3 5L9 14"),
        'L' => g(7, "M0 0L0 14L7 14"),
        'M' => g(10, "M0 14L0 0L5 9L10 0L10 14"),
        'N' => g(9, "M0 14L0 0L9 14L9 0"),
        'O' => g(10, "M5 0Q0 0 0 7Q0 14 5 14Q10 14 10 7Q10 0 5 0"),
        'P' => g(8, "M0 14L0 0L4 0Q8 0 8 4Q8 8 4 8L0 8"),
        'Q' => g(10, "M5 0Q0 0 0 7Q0 14 5 14Q10 14 10 7Q10 0 5 0M6 10L10 14"),
        'R' => g(8, "M0 14L0 0L4 0Q8 0 8 4Q8 8 4 8L0 8M4 8L8 14"),
        'S' => g(8, "M8 2Q7 0 4 0Q0 0 0 4Q0 7 4 7Q8 7 8 10Q8 14 4 14Q1 14 0 12"),
        'T' => g(8, "M0 0L8 0M4 0L4 14"),
        'U' => g(9, "M0 0L0 9Q0 14 4 14Q9 14 9 9L9 0"),
        'V' => g(10, "M0 0L5 14L10 0"),
        'W' => g(14, "M0 0L3 14L7 3L11 14L14 0"),
        'X' => g(9, "M0 0L9 14M9 0L0 14"),
        'Y' => g(10, "M0 0L5 7L10 0M5 7L5 14"),
        'Z' => g(9, "M0 0L9 0L0 14L9 14"),
        'a' => g(7, "M1 5Q2 4 4 4Q7 4 7 7L7 14M7 9L4 9Q0 9 0 12Q0 14 3 14Q6 14 7 11"),
        'b' => g(7, "M0 0L0 14M0 7Q1 4 3 4Q7 4 7 9Q7 14 3 14Q1 14 0 11"),
        'c' => g(7, "M7 6Q6 4 4 4Q0 4 0 9Q0 14 4 14Q6 14 7 12"),
        'd' => g(7, "M7 0L7 14M7 7Q6 4 4 4Q0 4 0 9Q0 14 4 14Q6 14 7 11"),
        'e' => g(8, "M0 9L8 9Q8 4 4 4Q0 4 0 9Q0 14 4 14Q6 14 8 12"),
        'f' => g(5, "M5 0Q2 0 2 3L2 14M0 5L5 5"),
        'g' => g(7, "M7 4L7 15Q7 18 4 18Q2 18 1 17M7 7Q6 4 4 4Q0 4 0 9Q0 13 4 13Q6 13 7 11"),
        'h' => g(7, "M0 0L0 14M0 7Q2 4 4 4Q7 4 7 8L7 14"),
        'i' => g(0, "M0 4L0 14M0 0L0 1"),
        'j' => g(3, "M3 0L3 1M3 4L3 15Q3 18 0 18"),
        'k' => g(7, "M0 0L0 14M6 4L0 10M2 8L7 14"),
        'l' => g(0, "M0 0L0 14"),
        'm' => g(12, "M0 4L0 14M0 7Q1 4 4 4Q6 4 6 8L6 14M6 7Q8 4 10 4Q12 4 12 8L12 14"),
        'n' => g(7, "M0 4L0 14M0 7Q2 4 4 4Q7 4 7 8L7 14"),
        'o' => g(8, "M4 4Q0 4 0 9Q0 14 4 14Q8 14 8 9Q8 4 4 4"),
        'p' => g(7, "M0 4L0 18M0 7Q1 4 3 4Q7 4 7 9Q7 14 3 14Q1 14 0 11"),
        'q' => g(7, "M7 4L7 18M7 7Q6 4 4 4Q0 4 0 9Q0 14 4 14Q6 14 7 11"),
        'r' => g(5, "M0 4L0 14M0 8Q1 4 5 4"),
        's' => g(6, "M6 5Q5 4 3 4Q0 4 0 7Q0 9 3 9Q6 9 6 11Q6 14 3 14Q1 14 0 13"),
        't' => g(5, "M2 1L2 11Q2 14 5 14M0 5L5 5"),
        'u' => g(7, "M0 4L0 10Q0 14 3 14Q6 14 7 11M7 4L7 14"),
        'v' => g(8, "M0 4L4 14L8 4"),
        'w' => g(12, "M0 4L3 14L6 6L9 14L12 4"),
        'x' => g(7, "M0 4L7 14M7 4L0 14"),
        'y' => g(8, "M0 4L4 14M8 4L3 16Q2 18 0 18"),
        'z' => g(7, "M0 4L7 4L0 14L7 14"),
        ',' => g(1, "M1 13L1 14L0 17"),
        '!' => g(0, "M0 0L0 9M0 13L0 14"),
        '\'' => g(0, "M0 0L0 3"),
        '"' => g(4, "M0 0L0 3M4 0L4 3"),
        '#' => g(10, "M4 0L1 14M9 0L6 14M0 5L10 5M0 9L10 9"),
        '$' => g(8, "M4 0L4 16M8 4Q7 2 4 2Q0 2 0 5Q0 7 4 8Q8 9 8 11Q8 14 4 14Q1 14 0 12"),
        '&' => g(10, "M10 14L2 6Q0 3 2 1Q5 0 6 2Q8 4 4 7Q0 9 0 11Q0 14 4 14Q8 14 9 8"),
        '(' => g(4, "M4 0Q0 3 0 8Q0 13 4 16"),
        ')' => g(4, "M0 0Q4 3 4 8Q4 13 0 16"),
        '*' => g(8, "M4 2L4 10M1 4L7 8M7 4L1 8"),
        '+' => g(8, "M0 8L8 8M4 4L4 12"),
        '-' => g(6, "M0 8L6 8"),
        '.' => g(0, "M0 13L0 14"),
        '/' => g(7, "M0 14L7 0"),
        ':' => g(0, "M0 4L0 5M0 11L0 12"),
        ';' => g(1, "M1 4L1 5M1 11L1 13L0 16"),
        '<' => g(7, "M7 3L0 8L7 13"),
        '=' => g(8, "M0 6L8 6M0 10L8 10"),
        '>' => g(7, "M0 3L7 8L0 13"),
        '?' => g(7, "M0 3Q0 0 4 0Q7 0 7 3Q7 5 5 6Q3 7 3 10M3 13L3 14"),
        '@' => g(13, "M12 13Q11 15 7 15Q0 15 0 8Q0 1 7 1Q13 1 13 7Q13 11 10 11Q9 11 9 8L9 5M9 6Q8 4 6 5Q4 5 4 8Q4 11 6 11Q8 11 9 8"),
        '[' => g(4, "M4 0L0 0L0 16L4 16"),
        '\\' => g(7, "M0 0L7 14"),
        ']' => g(4, "M0 0L4 0L4 16L0 16"),
        '^' => g(8, "M0 7L4 2L8 7"),
        '_' => g(8, "M0 16L8 16"),
        '`' => g(2, "M0 0L2 3"),
        '{' => g(5, "M5 0Q2 0 2 4L2 6Q2 8 0 8Q2 8 2 10L2 12Q2 16 5 16"),
        '|' => g(0, "M0 0L0 16"),
        '}' => g(5, "M0 0Q3 0 3 4L3 6Q3 8 5 8Q3 8 3 10L3 12Q3 16 0 16"),
        '~' => g(8, "M0 8Q2 5 4 8Q6 11 8 8"),
        _ => MISSING,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_wire_character_has_a_glyph() {
        for byte in b' '..=b'~' {
            let ch = char::from(byte);
            assert_ne!(glyph(ch).path, MISSING.path, "missing {ch:?}");
        }
    }
}
