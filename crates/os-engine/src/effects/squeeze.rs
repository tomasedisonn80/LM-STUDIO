// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's bit reducer and puncher (Lemon Squeeze), after the public manual of Fruity Squeeze.
//!
//! Squarize lowers the number of steps, the puncher leaves some samples alone and then forces some to one value, over
//! and over, and a low-pass sits before or after the two. How FL Studio stores the settings is not public, so the
//! saved state and the scales of the knobs are Lemon Studio's own.

use super::blood_overdrive::{Svf, SvfAt};
use super::planar::{at, Glide, Planar};
use os_dsp::level::curve;

pub const PARAMS: usize = 10;
pub const SQUARIZE: usize = 0;
pub const PRESERVE: usize = 1;
pub const IMPACT: usize = 2;
pub const RELATION: usize = 3;
pub const AMOUNT: usize = 4;
pub const FREQ: usize = 5;
pub const RESONANCE: usize = 6;
pub const POST: usize = 7;
pub const MIX: usize = 8;
pub const GAIN: usize = 9;

pub const FULL: i32 = 1000;
pub const RANGES: [(i32, i32); PARAMS] =
    [(0, FULL), (0, FULL), (0, FULL), (0, 3), (0, FULL), (0, FULL), (0, FULL), (0, 1), (0, FULL), (0, 320)];
pub const DEFAULTS: [i32; PARAMS] = [0, 0, 0, 0, 0, FULL, 0, 1, FULL, 256];

fn share(v: i32) -> f32 {
    v as f32 / FULL as f32
}

/// The bits left, from 16 down to 1; `None` leaves the signal as it is.
pub fn bits(v: i32) -> Option<f32> {
    (v > 0).then(|| 16.0 - 15.0 * share(v))
}

/// Seconds of a stretch: up to one, fine at the start.
pub fn seconds(v: i32) -> f64 {
    (f64::from(v) / f64::from(FULL)).powi(3)
}

/// The low-pass; `None` when open.
pub fn cutoff_hz(v: i32) -> Option<f32> {
    (v < FULL).then(|| 20.0 * 1000f32.powf(share(v)))
}

/// The samples left alone and those forced, in seconds.
pub fn stretches(preserve: i32, impact: i32, relation: i32) -> (f64, f64) {
    let p = seconds(preserve);
    (p, match relation {
        1 => p,
        2 => 2.0 * p,
        3 => 0.5 * p,
        _ => seconds(impact),
    })
}

/// `x` on the steps `per` to 1.
#[inline]
pub fn square(x: f32, per: f32) -> f32 {
    if per > 0.0 { (x * per).round() / per } else { x }
}

/// The steps to 1 of a Squarize setting, 0 for none.
pub fn steps(v: i32) -> f32 {
    bits(v).map_or(0.0, |b| 2f32.powf(b - 1.0))
}

pub struct Squeeze {
    rate: f32,
    v: [i32; PARAMS],
    low: [Svf; 2],
    low_at: SvfAt,
    open: bool,
    steps: f32,
    preserve: u32,
    impact: u32,
    /// Where in the two stretches the next sample is.
    at: u32,
    amount: Glide,
    mix: Glide,
    gain: Glide,
}

impl Squeeze {
    pub fn new(rate: u32, v: &[i32]) -> Squeeze {
        let g = Glide::new(rate, 0.0);
        let mut s = Squeeze {
            rate: rate as f32,
            v: std::array::from_fn(|k| v[k]),
            low: Default::default(),
            low_at: SvfAt::default(),
            open: true,
            steps: 0.0,
            preserve: 0,
            impact: 0,
            at: 0,
            amount: g,
            mix: g,
            gain: g,
        };
        s.derive();
        s.reset();
        s
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        let hz = cutoff_hz(v[FREQ]);
        // Open and with a resonance there is nothing to hear either.
        self.open = hz.is_none();
        self.low_at = SvfAt::new(hz.unwrap_or(20000.0), std::f32::consts::SQRT_2 * 0.05f32.powf(share(v[RESONANCE])), self.rate);
        self.steps = steps(v[SQUARIZE]);
        let (p, i) = stretches(v[PRESERVE], v[IMPACT], v[RELATION]);
        let frames = |s: f64| (s * f64::from(self.rate)).round() as u32;
        (self.preserve, self.impact) = (frames(p), frames(i));
        self.amount.set(share(v[AMOUNT]));
        self.mix.set(share(v[MIX]));
        self.gain.set(curve(v[GAIN] as f32 / 256.0));
    }

    fn glides(&mut self) -> [&mut Glide; 3] {
        [&mut self.amount, &mut self.mix, &mut self.gain]
    }
}

impl Planar for Squeeze {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
        self.glides().into_iter().for_each(|g| g.set_rate(rate));
        self.derive();
        self.reset();
    }
    fn reset(&mut self) {
        self.low = Default::default();
        self.at = 0;
        self.glides().into_iter().for_each(Glide::end);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let post = self.v[POST] != 0;
        let turn = self.preserve + self.impact;
        for (l, r) in left.iter_mut().zip(right) {
            let (amount, mix, gain) = (self.amount.next(), self.mix.next(), self.gain.next());
            if self.at >= turn {
                self.at = 0;
            }
            let forced = self.at >= self.preserve && turn > 0;
            self.at += 1;
            for (x, low) in [l, r].into_iter().zip(&mut self.low) {
                let mut y = *x;
                if !post && !self.open {
                    y = low.next(y, &self.low_at).0;
                }
                y = square(y, self.steps);
                if forced {
                    y = amount;
                }
                if post && !self.open {
                    y = low.next(y, &self.low_at).0;
                }
                *x = (*x + (y - *x) * mix) * gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(changes: &[(usize, i32)]) -> Squeeze {
        let mut v = DEFAULTS;
        changes.iter().for_each(|&(k, x)| v[k] = x);
        Squeeze::new(RATE, &v)
    }

    #[test]
    fn a_new_one_changes_nothing_and_squarize_leaves_few_steps() {
        let x = sine(440.0, 0.9, 4800);
        assert_eq!(run(&mut with(&[]), &x, &x).0, x);
        let (y, _) = run(&mut with(&[(SQUARIZE, FULL)]), &x, &x);
        assert!(y.iter().all(|v| [-1.0, 0.0, 1.0].contains(v)) && y.contains(&1.0) && y.contains(&-1.0));
    }

    #[test]
    fn the_puncher_alternates_kept_and_forced_samples() {
        // 100 / 1000 cubed is a millisecond: 48 frames.
        let x = vec![0.5; 480];
        let ends = |changes: &[(usize, i32)], period: usize| {
            let (y, _) = run(&mut with(changes), &x, &x);
            for (i, v) in y.iter().enumerate() {
                assert_eq!(*v, if i % period < 48 { 0.5 } else { 0.0 }, "{i}");
            }
        };
        ends(&[(PRESERVE, 100), (RELATION, 1)], 96);
        ends(&[(PRESERVE, 100), (RELATION, 2)], 144);
        ends(&[(PRESERVE, 100), (RELATION, 3)], 72);
        ends(&[(PRESERVE, 100), (IMPACT, 200)], 48 + 384);
        let (y, _) = run(&mut with(&[(IMPACT, 100), (AMOUNT, FULL)]), &x, &x);
        assert!(y.iter().all(|&v| v == 1.0));
    }

    #[test]
    fn the_filter_works_before_or_after() {
        let low = |post, hz| steady(&mut with(&[(FREQ, 500), (POST, post)]), hz, 0.5);
        assert!((low(1, 60.0) - 0.5).abs() < 0.01 && low(1, 6000.0) < 0.01 && low(0, 6000.0) < 0.01);
        // Behind the squares it takes their edges away.
        let edge = |post| {
            let x = sine(100.0, 0.9, 9600);
            let (y, _) = run(&mut with(&[(FREQ, 400), (POST, post), (SQUARIZE, FULL)]), &x, &x);
            y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
        };
        assert!(edge(0) == 1.0 && edge(1) < 0.1);
    }
}
