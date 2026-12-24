// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's seven-band equalizer with one filter per band (Lemon Seven-Band EQ), configured from a Fruity
//! Parametric EQ saved state: the filters of [`super::eq`] without its slopes and its higher-quality modes.
//!
//! The manual calls the Parametric EQ 2 this one's successor. That both share the scales of level, frequency and width
//! is inferred from their matching ranges.

use super::eq::{self, Equalizer, Options, BANDS};
use super::planar::Planar;

/// Levels, frequencies, widths and types of the seven bands, then the main level.
pub const PARAMS: usize = 29;
pub const LEVEL: usize = 0;
pub const FREQ: usize = 7;
pub const WIDTH: usize = 14;
pub const KIND: usize = 21;
pub const MAIN: usize = 28;
pub const KINDS: [&str; 8] = ["Off", "Low-pass", "Band-pass", "High-pass", "Notch", "Low shelf", "Peak", "High shelf"];

pub const fn range(k: usize) -> (i32, i32) {
    match k {
        MAIN | 0..FREQ => (-1800, 1800),
        KIND..MAIN => (0, 7),
        _ => (0, 65536),
    }
}

/// Every band flat, as the newer EQ starts.
pub const DEFAULTS: [i32; PARAMS] = {
    let mut v = [0; PARAMS];
    let mut b = 0;
    while b < BANDS {
        v[FREQ + b] = ((2 * b as i32 + 3) * 65536 + 9) / 18;
        v[WIDTH + b] = if b == 0 || b == BANDS - 1 { 40124 } else { 25412 };
        v[KIND + b] = eq::DEFAULT_KINDS[b];
        b += 1;
    }
    v
};

/// The settings as the newer EQ's parameters, no slopes.
pub fn as_eq2(v: &[i32]) -> [i32; eq::PARAMS] {
    std::array::from_fn(|i| match i {
        0..MAIN => v[i],
        eq::MAIN => v[MAIN],
        _ => 0,
    })
}

pub struct SevenBand {
    v: [i32; PARAMS],
    rate: u32,
    eq: Equalizer,
}

impl SevenBand {
    pub fn new(rate: u32, v: &[i32]) -> SevenBand {
        SevenBand {
            v: std::array::from_fn(|k| v[k]),
            rate,
            eq: Equalizer::new(f64::from(rate), &as_eq2(v), Options::default()),
        }
    }
}

impl Planar for SevenBand {
    fn set(&mut self, v: &[i32]) {
        for (k, (old, &new)) in self.v.iter_mut().zip(v).enumerate() {
            if *old != new {
                *old = new;
                self.eq.set_param(if k == MAIN { eq::MAIN } else { k }, new);
            }
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        if rate != self.rate {
            *self = SevenBand::new(rate, &self.v);
        }
        self.eq.reset();
    }
    fn reset(&mut self) {
        self.eq.reset();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.eq.process(left, right);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn a_peak_lifts_its_frequency_and_the_main_level_everything() {
        let mut v = DEFAULTS;
        let flat = steady(&mut SevenBand::new(RATE, &v), 632.0, 0.1);
        assert!((flat - 0.1).abs() < 1e-3);
        // Band 4 stands in the middle of the scale.
        assert_eq!(v[FREQ + 3], 32768);
        v[LEVEL + 3] = 1200;
        let mut eq = SevenBand::new(RATE, &v);
        assert!((db(steady(&mut eq, 632.0, 0.1)) + 8.0).abs() < 0.3);
        v[LEVEL + 3] = 0;
        v[MAIN] = -600;
        eq.set(&v);
        assert!((db(steady(&mut eq, 632.0, 0.1)) + 26.0).abs() < 0.3);
        v[KIND + 3] = 1;
        eq.set(&v);
        assert!(db(steady(&mut eq, 8000.0, 0.1)) < -50.0);
    }
}
