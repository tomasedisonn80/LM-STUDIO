// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's one-band filter (Lemon Tone Filter): seven types with a frequency, a Q, and a gain for those that
//! raise or lower a part of the sound.
//!
//! The types and controls are those on Image-Line's public manual page of Fruity Free Filter. The page gives no ranges:
//! they are Lemon Studio's own. The coefficients are Robert Bristow-Johnson's public "Audio EQ Cookbook".

use std::f64::consts::TAU;

use super::knob::*;
use super::planar::{Glide, Planar};

pub const TYPE: usize = 0;
pub const FREQ: usize = 1;
pub const Q: usize = 2;
pub const GAIN: usize = 3;
pub const PARAMS: usize = 4;

pub const TYPES: [&str; 7] = ["Low pass", "Band pass", "High pass", "Notch", "Low shelf", "Peaking", "High shelf"];

pub const KNOBS: [Knob; PARAMS] = [
    choice("type", "Filter type", "TYPE", &TYPES, 0),
    knob("freq", "Frequency", "FREQ", (0, 1000), 566, Unit::Log(20.0, 20000.0, "Hz")),
    knob("q", "Q", "Q", (10, 2000), 71, Unit::Linear(0.01, 2, "")),
    knob("gain", "Gain (shelves and peaking)", "GAIN", (-180, 180), 0, DB),
];

/// Whether the type uses the gain.
pub fn has_gain(kind: i32) -> bool {
    kind >= 4
}

/// The filter's `b0 b1 b2 a1 a2`, for a type, Hz, a Q and dB.
fn design(kind: i32, hz: f64, q: f64, db: f64, rate: f64) -> [f64; 5] {
    let w = TAU * hz.clamp(10.0, rate * 0.49) / rate;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / (2.0 * q);
    let a = 10f64.powf(db / 40.0);
    let [b0, b1, b2, a0, a1, a2] = match kind {
        0 => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        1 => [alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        2 => [(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        3 => [1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        5 => [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
        _ => {
            // A high shelf is a low shelf seen from the other end.
            let (cos, turn) = if kind == 4 { (cos, 1.0) } else { (-cos, -1.0) };
            let (up, down, root) = (a + 1.0, a - 1.0, 2.0 * a.sqrt() * alpha);
            [
                a * (up - down * cos + root),
                turn * 2.0 * a * (down - up * cos),
                a * (up - down * cos - root),
                up + down * cos + root,
                turn * -2.0 * (down + up * cos),
                up + down * cos - root,
            ]
        }
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

/// The level in dB at `hz` with stored settings `v`, for the editor's curve.
pub fn response(v: &[i32], hz: f64, rate: f64) -> f64 {
    let at = |k: usize| KNOBS[k].value(v[k]);
    let [b0, b1, b2, a1, a2] = design(v[TYPE], at(FREQ), at(Q), at(GAIN), rate);
    let (s1, c1) = (TAU * hz / rate).sin_cos();
    let (s2, c2) = (2.0 * TAU * hz / rate).sin_cos();
    let above = (b0 + b1 * c1 + b2 * c2).hypot(b1 * s1 + b2 * s2);
    let below = (1.0 + a1 * c1 + a2 * c2).hypot(a1 * s1 + a2 * s2);
    20.0 * (above / below).max(1e-6).log10()
}

/// Frames between two looks at the gliding settings.
const STEP: usize = 16;

pub struct ToneFilter {
    rate: f64,
    ints: [i32; PARAMS],
    /// The logarithm of the frequency, that of the Q, and the gain in dB.
    glides: [Glide; 3],
    held: [[f64; 2]; 2],
}

impl ToneFilter {
    pub fn new(rate: u32, v: &[i32]) -> ToneFilter {
        // The glides move once per step.
        let glide = Glide::new(rate / STEP as u32, 0.0);
        let mut f = ToneFilter { rate: f64::from(rate), ints: std::array::from_fn(|k| v[k]), glides: [glide; 3], held: [[0.0; 2]; 2] };
        f.derive();
        f.glides.iter_mut().for_each(Glide::end);
        f
    }

    fn derive(&mut self) {
        let v = values(&KNOBS, &self.ints);
        for (glide, to) in self.glides.iter_mut().zip([v[FREQ].ln(), v[Q].ln(), v[GAIN]]) {
            glide.set(to);
        }
    }
}

impl Planar for ToneFilter {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = ToneFilter::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = ToneFilter::new(self.rate as u32, &self.ints);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.chunks_mut(STEP).zip(right.chunks_mut(STEP)) {
            let [hz, q, db] = self.glides.each_mut().map(|g| f64::from(g.next()));
            let [b0, b1, b2, a1, a2] = design(self.ints[TYPE], hz.exp(), q.exp(), db, self.rate);
            for (side, held) in [l, r].into_iter().zip(&mut self.held) {
                for x in side {
                    let input = f64::from(*x);
                    let y = b0 * input + held[0];
                    *held = [b1 * input - a1 * y + held[1], b2 * input - a2 * y];
                    *x = y as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level in dB a sine of `hz` comes out with.
    fn level(v: &[i32], hz: f32) -> f64 {
        let mut f = ToneFilter::new(48000, v);
        let mut l: Vec<f32> = (0..48000).map(|n| (std::f32::consts::TAU * hz * n as f32 / 48000.0).sin()).collect();
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        assert_eq!(l, r);
        let power: f64 = l[24000..].iter().map(|x| f64::from(x * x)).sum::<f64>() / 24000.0;
        10.0 * (2.0 * power).max(1e-12).log10()
    }

    #[test]
    fn every_type_does_its_part() {
        let freq = KNOBS[FREQ].parse("1 kHz").unwrap();
        let q = KNOBS[Q].parse("0.71").unwrap();
        // At 100 Hz, 1 kHz and 10 kHz.
        let want: [[f64; 3]; 7] = [
            [0.0, -3.0, -43.0], [-17.0, 0.0, -19.0], [-40.0, -3.0, 0.0], [0.0, -60.0, 0.0],
            [12.0, 6.0, 0.0], [0.0, 12.0, 0.0], [0.0, 6.0, 12.0],
        ];
        for (kind, want) in want.iter().enumerate() {
            let v = [kind as i32, freq, q, 120];
            for (hz, want) in [100.0, 1000.0, 10000.0].into_iter().zip(want) {
                let got = level(&v, hz);
                assert!(if *want < -50.0 { got < -30.0 } else { (got - want).abs() < 2.5 }, "{} at {hz}: {got}", TYPES[kind]);
                assert!(got < -30.0 || (got - response(&v, f64::from(hz), 48000.0)).abs() < 0.1, "the curve is the sound");
            }
        }
    }

    #[test]
    fn the_gain_only_acts_on_shelves_and_peaking() {
        for kind in 0..7 {
            let (a, b) = (response(&[kind, 566, 71, 0], 1000.0, 48000.0), response(&[kind, 566, 71, 150], 1000.0, 48000.0));
            assert_eq!((a - b).abs() > 0.1, has_gain(kind), "{kind}");
        }
    }
}
