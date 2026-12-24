// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's auto-panner (Lemon Auto Pan), configured from a Fruity PanOMatic saved state.
//!
//! The controls are the public manual's: pan, volume, an LFO of three shapes on either or on neither. The order of the
//! LFO's targets in the saved state and the speed's scale are not published; both are inferred.

use super::planar::{at, Glide, Planar};
use os_dsp::level::curve;

pub const PARAMS: usize = 6;
pub const PAN: usize = 0;
pub const VOLUME: usize = 1;
pub const SHAPE: usize = 2;
pub const TARGET: usize = 3;
pub const AMOUNT: usize = 4;
pub const SPEED: usize = 5;

pub const CENTRE: i32 = 128;
pub const RANGES: [(i32, i32); PARAMS] = [(0, 256), (0, 320), (0, 2), (0, 2), (0, 128), (0, 55000)];
pub const DEFAULTS: [i32; PARAMS] = [CENTRE, 256, 0, 0, 64, 20000];
pub const SHAPES: [&str; 3] = ["Sine", "Triangle", "Square"];
pub const TARGETS: [&str; 3] = ["Off", "Pan", "Volume"];

/// One turn of the LFO in seconds: to the right is slower.
pub fn period(speed: i32) -> f64 {
    0.02 + f64::from(speed) / 10_000.0
}

/// The LFO at `phase` (0..1), -1..1.
pub fn wave(shape: i32, phase: f64) -> f32 {
    (match shape {
        0 => (std::f64::consts::TAU * phase).sin(),
        1 => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
        _ if phase < 0.5 => 1.0,
        _ => -1.0,
    }) as f32
}

/// Each side's gain at pan `p` (-1..1): the far side fades, the near one keeps its level.
pub fn sides(p: f32) -> (f32, f32) {
    let p = p.clamp(-1.0, 1.0);
    ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
}

pub struct AutoPan {
    rate: u32,
    v: [i32; PARAMS],
    phase: f64,
    step: f64,
    left: Glide,
    right: Glide,
}

impl AutoPan {
    pub fn new(rate: u32, v: &[i32]) -> AutoPan {
        let g = Glide::new(rate, 0.0);
        let mut a = AutoPan { rate, v: std::array::from_fn(|k| v[k]), phase: 0.0, step: 0.0, left: g, right: g };
        a.derive();
        a.reset();
        a
    }

    fn derive(&mut self) {
        self.step = 1.0 / (period(at(&self.v, SPEED, RANGES[SPEED])) * f64::from(self.rate));
    }

    fn aim(&mut self) {
        let v = |k: usize| at(&self.v, k, RANGES[k]);
        let mut pan = (v(PAN) - CENTRE) as f32 / CENTRE as f32;
        let mut volume = curve(v(VOLUME) as f32 / 256.0);
        let lfo = wave(v(SHAPE), self.phase) * v(AMOUNT) as f32 / 128.0;
        match v(TARGET) {
            1 => pan += lfo,
            // Down from the set volume, to silence at the full amount.
            2 => volume *= 1.0 - (v(AMOUNT) as f32 / 128.0 - lfo) * 0.5,
            _ => {}
        }
        let (l, r) = sides(pan);
        self.left.set(l * volume);
        self.right.set(r * volume);
    }
}

impl Planar for AutoPan {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.left.set_rate(rate);
        self.right.set_rate(rate);
        self.derive();
        self.reset();
    }
    fn reset(&mut self) {
        self.phase = 0.0;
        self.aim();
        self.left.end();
        self.right.end();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            self.aim();
            (*l, *r) = (*l * self.left.next(), *r * self.right.next());
            self.phase = (self.phase + self.step).fract();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn a_new_one_passes_the_signal_and_the_knobs_pan_and_level() {
        let x = sine(440.0, 0.5, 4800);
        assert_eq!(run(&mut AutoPan::new(RATE, &DEFAULTS), &x, &x), (x.clone(), x.clone()));
        let mut v = DEFAULTS;
        v[PAN] = 0;
        let (l, r) = run(&mut AutoPan::new(RATE, &v), &x, &x);
        assert!(l == x && r.iter().all(|&s| s == 0.0));
        (v[PAN], v[VOLUME]) = (CENTRE, 0);
        assert!(run(&mut AutoPan::new(RATE, &v), &x, &x).0.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn the_lfo_moves_the_sound_between_the_sides_or_its_level() {
        let ones = vec![1.0; 48000];
        // A turn a second: right first, then left.
        let v = [CENTRE, 256, 0, 1, 128, 9800];
        assert!((period(9800) - 1.0).abs() < 1e-9);
        let (l, r) = run(&mut AutoPan::new(RATE, &v), &ones, &ones);
        assert!(l[12000] < 0.01 && r[12000] > 0.99 && l[36000] > 0.99 && r[36000] < 0.01);
        let (l, r) = run(&mut AutoPan::new(RATE, &[CENTRE, 256, 2, 2, 128, 9800]), &ones, &ones);
        assert!(l == r && l[12000] > 0.99 && l[36000] < 0.01);
        assert!(period(0) < period(55000));
    }
}
