// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's stereo widener (Lemon Stereo Spread): a copy of the middle, scattered in time, is added to one side
//! and taken from the other, so that the two together still make the sound that came in.
//!
//! The controls and what they do follow Image-Line's public manual page of Spreader, and the order and ranges of the
//! settings the open-source converter DawVert. The scattering is Lemon Studio's own: a chain of all-passes.

use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const SPREAD: usize = 0;
pub const SEPARATION: usize = 1;
pub const LOW_BYPASS: usize = 2;
pub const MONO: usize = 3;
pub const ON: usize = 4;
/// What the editor's scope shows.
pub const PRE: usize = 5;
pub const POST: usize = 6;
pub const PARAMS: usize = 7;

pub const KNOBS: [Knob; PARAMS] = [
    knob("spread", "Spread", "SPREAD", (0, 10000), 5000, Unit::Linear(0.01, 2, "%")),
    knob("separation", "Separation", "SEPARATION", (-10000, 10000), 0, Unit::Linear(0.01, 2, "%")),
    knob("low-bypass", "Low bypass", "LOW BYPASS", (1000, 1_000_000), 10_000, Unit::Linear(0.01, 2, " Hz")),
    switch("mono", "Mono lows", "MONO", 0),
    switch("on", "Effect on", "ON", 1),
    switch("pre", "Show the input", "PRE-FX", 1),
    switch("post", "Show the output", "POST-FX", 1),
];

/// The all-passes' delays in milliseconds; no two share a factor worth hearing.
const SCATTER: [f32; 6] = [1.13, 1.97, 3.31, 5.23, 7.79, 11.9];

pub struct StereoSpread {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    low: [[Pole; 2]; 2],
    /// Keeps the lows out of the spread, more firmly than what the split leaves of them.
    keep: [Pole; 2],
    lines: [Line; 6],
    spread: Glide,
    mid: Glide,
    side: Glide,
    mono: Glide,
}

impl StereoSpread {
    pub fn new(rate: u32, v: &[i32]) -> StereoSpread {
        let r = rate as f32;
        let g = Glide::new(rate, 0.0);
        let mut s = StereoSpread {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            low: Default::default(),
            keep: Default::default(),
            lines: std::array::from_fn(|_| Line::new((0.013 * r) as usize)),
            spread: g,
            mid: g,
            side: g,
            mono: g,
        };
        s.derive();
        [&mut s.spread, &mut s.mid, &mut s.side, &mut s.mono].into_iter().for_each(Glide::end);
        s
    }

    /// What is added to the parts of the sound; nothing when the effect is off.
    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = &self.v;
        let on = if v[ON] > 0.5 { 1.0 } else { 0.0 };
        let apart = v[SEPARATION] / 100.0;
        self.spread.set(on * v[SPREAD] / 100.0);
        self.mid.set(-on * apart.max(0.0));
        self.side.set(on * apart.min(0.0));
        self.mono.set(on * v[MONO]);
    }
}

impl Planar for StereoSpread {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = StereoSpread::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = StereoSpread::new(self.rate as u32, &self.ints);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = pole(self.v[LOW_BYPASS], self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            let (mid, side) = (0.5 * (*l + *r), 0.5 * (*l - *r));
            let mut split = |x: f32, c: usize| {
                let a = self.low[c][0].low(x, k);
                self.low[c][1].low(a, k)
            };
            let (mid_low, side_low) = (split(mid, 0), split(side, 1));
            let (mid_high, side_high) = (mid - mid_low, side - side_low);
            let mut made = mid;
            for p in &mut self.keep {
                made -= p.low(made, k);
            }
            for (line, ms) in self.lines.iter_mut().zip(SCATTER) {
                made = line.all_pass(made, ms / 1000.0 * self.rate, 0.6);
            }
            let m = mid_high * self.mid.next();
            let s = side_high * self.side.next() + made * self.spread.next() - side_low * self.mono.next();
            // Only what changes is added, so that an effect at rest is exact.
            *l += m + s;
            *r += m - s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> StereoSpread {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        StereoSpread::new(RATE, &v)
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut g = Noise::default();
        (0..n).map(|_| 0.3 * g.next()).collect()
    }

    #[test]
    fn a_mono_sound_grows_wide_and_its_sum_stays() {
        let x = noise(24000);
        let (l, r) = run(&mut with(&[(SPREAD, 10000)]), &x, &x);
        assert!(l.iter().zip(&r).zip(&x).all(|((a, b), x)| (0.5 * (a + b) - x).abs() < 1e-5));
        let (mut lr, mut ll, mut rr) = (0.0, 0.0, 0.0);
        l.iter().zip(&r).for_each(|(a, b)| (lr, ll, rr) = (lr + a * b, ll + a * a, rr + b * b));
        let alike = lr / (ll * rr).sqrt();
        // Not 0: the lows under the bypass stay in the middle.
        assert!(alike.abs() < 0.35, "{alike}");
        assert_eq!(run(&mut with(&[(SPREAD, 0)]), &x, &x).0, x);
        assert_eq!(run(&mut with(&[(SPREAD, 10000), (ON, 0)]), &x, &x).0, x);
    }

    #[test]
    fn lows_under_the_bypass_are_not_spread() {
        let side = |hz: f64| {
            let x = sine(hz, 0.5, 48000);
            let (l, r) = run(&mut with(&[(SPREAD, 10000)]), &x, &x);
            let s: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l - r)).collect();
            level(&s[9600..], hz)
        };
        // Two octaves under the start of 100 Hz, against well over it.
        assert!(side(25.0) < 0.05 && side(1000.0) > 0.3, "{} {}", side(25.0), side(1000.0));
    }

    #[test]
    fn separation_merges_and_parts_and_lows_can_be_mono() {
        let (x, quiet) = (sine(4000.0, 0.5, 48000), vec![0.0; 48000]);
        let at = |sep| {
            let (l, r) = run(&mut with(&[(SPREAD, 0), (SEPARATION, sep)]), &x, &quiet);
            (level(&l[4800..], 4000.0), level(&r[4800..], 4000.0))
        };
        let (l, r) = at(-10000);
        assert!((l - 0.25).abs() < 0.02 && (r - 0.25).abs() < 0.02, "{l} {r}");
        let bass = sine(40.0, 0.5, 48000);
        let (l, r) = run(&mut with(&[(SPREAD, 0), (LOW_BYPASS, 100_000), (MONO, 1)]), &bass, &quiet);
        assert!((level(&l, 40.0) - 0.25).abs() < 0.03 && (level(&r, 40.0) - 0.25).abs() < 0.03);
    }
}
