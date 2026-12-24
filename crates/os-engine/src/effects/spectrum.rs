// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The levels of a sound's frequencies, for the pictures of a spectrum.

use std::f64::consts::TAU;

use super::eq::fft::Fft;

/// The level of each of the first `x.len() / 2` bins (1 for a full-scale sine), under a Hann window. The length is a
/// power of two.
pub fn levels(x: &[f32]) -> Vec<f32> {
    levels_of(x, true)
}

/// The same, without the window unless `window`: then a steady sound spreads over its neighbours.
pub fn levels_of(x: &[f32], window: bool) -> Vec<f32> {
    let n = x.len();
    let share = |i: usize| if window { 0.5 - 0.5 * (TAU * i as f64 / n as f64).cos() } else { 0.5 };
    let mut re: Vec<f64> = (0..n).map(|i| f64::from(x[i]) * share(i)).collect();
    let mut im = vec![0.0; n];
    Fft::new(n).run(&mut re, &mut im, false);
    // Half the window's sum, twice: a sine is split between two bins.
    (0..n / 2).map(|k| (re[k].hypot(im[k]) * 4.0 / n as f64) as f32).collect()
}

/// The highest level between two frequencies, or the level at the nearest bin when none lies between them.
pub fn between(levels: &[f32], rate: f32, from: f32, to: f32) -> f32 {
    let bin = rate / (2.0 * levels.len() as f32);
    let (a, b) = ((from / bin).ceil() as usize, (to / bin) as usize);
    if a > b || a >= levels.len() {
        // Between two bins: a straight line.
        let x = (0.5 * (from + to) / bin).min(levels.len() as f32 - 1.001);
        let k = x as usize;
        return levels[k] + (levels[k + 1] - levels[k]) * x.fract();
    }
    levels[a..=b.min(levels.len() - 1)].iter().copied().fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn a_sine_shows_its_level_at_its_place() {
        let l = levels(&sine(3000.0, 0.5, 4096));
        assert!((between(&l, RATE as f32, 2900.0, 3100.0) - 0.5).abs() < 0.02);
        assert!(between(&l, RATE as f32, 5000.0, 10000.0) < 1e-4 && between(&l, RATE as f32, 100.0, 101.0) < 1e-4);
    }
}
