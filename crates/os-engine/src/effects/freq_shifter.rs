// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's frequency shifter (Lemon Frequency Shifter), configured from a Frequency Shifter saved state: every
//! frequency moved by the same number of Hz, or the sound multiplied by an oscillator or a sidechain.
//!
//! The order of the saved ints and their ranges, and the curve of the frequency knob, are those DawVert publishes;
//! what the controls do is on Image-Line's manual page. The shift is the usual one: a pair of all-pass chains a
//! quarter turn apart (Olli Niemitalo's published coefficients) and a complex oscillator.

use super::knob::*;
use super::oversample::Oversampler;
use super::parts::pole;
use super::parts::Pole;
use super::planar::{Glide, Planar};

pub const MIX: usize = 0;
pub const TYPE: usize = 1;
pub const FREQUENCY: usize = 2;
pub const LR_PHASE: usize = 3;
pub const LEFT: usize = 4;
pub const RIGHT: usize = 5;
pub const FEEDBACK: usize = 6;
pub const STEREO: usize = 7;
pub const RANGE: usize = 8;
pub const START_PHASE: usize = 9;
pub const PARAMS: usize = 10;

const WHOLE: Unit = Unit::Linear(0.01, 2, "%");

pub const KNOBS: [Knob; PARAMS] = [
    knob("mix", "Mix", "MIX", (0, 10000), 10000, WHOLE),
    choice("type", "Type", "TYPE", &["Shifter", "Shifter HQ", "Ring mod", "Sidechain"], 0),
    knob("frequency", "Frequency", "FREQ", (0, 70000), 35000, Unit::Curve(|x| x, "of range")),
    knob("lr-phase", "L/R phase", "L/R PHASE", (0, 10000), 0, WHOLE),
    knob("left", "Sideband left", "SIDE L", (0, 10000), 10000, WHOLE),
    knob("right", "Sideband right", "SIDE R", (0, 10000), 10000, WHOLE),
    knob("feedback", "Feedback", "FEEDBACK", (0, 10000), 0, WHOLE),
    knob("stereo", "Stereo", "STEREO", (0, 10000), 5000, WHOLE),
    choice("range", "Frequency range", "RANGE", &["20 kHz", "200 Hz", "Tempo"], 0),
    knob("start-phase", "Start phase", "START", (0, 10000), 0, WHOLE),
];

/// The shift in Hz for the knob, the range and the tempo.
pub fn hertz(v: &[i32], bpm: f64) -> f64 {
    let x = f64::from(v[FREQUENCY].clamp(0, 70000)) / 70000.0;
    match v[RANGE] {
        // Multiples and shares of the beat, from 1/16 to 16.
        2 => bpm / 60.0 * 2f64.powf(((x * 8.0).round()) - 4.0),
        1 => 200.0 * x.powi(7),
        _ => 20000.0 * x.powi(7),
    }
}

/// Two chains of all-passes a quarter turn apart.
#[derive(Clone, Copy, Default)]
struct Quarter {
    z: [[[f64; 4]; 4]; 2],
    late: f64,
}

const CHAINS: [[f64; 4]; 2] = [
    [0.692_387_8, 0.936_065_432_295_9, 0.988_229_522_686, 0.998_748_845_273_7],
    [0.402_192_116_242_6, 0.856_171_088_242, 0.972_290_954_565_1, 0.995_288_479_127_8],
];

impl Quarter {
    #[inline]
    fn next(&mut self, x: f32) -> (f32, f32) {
        let mut out = [0.0; 2];
        for (c, chain) in CHAINS.iter().enumerate() {
            let mut x = f64::from(x) + 1e-20;
            for (z, a) in self.z[c].iter_mut().zip(chain) {
                let y = a * a * (x + z[3]) - z[1];
                *z = [x, z[0], y, z[2]];
                x = y;
            }
            out[c] = x;
        }
        let late = std::mem::replace(&mut self.late, out[0]);
        (late as f32, out[1] as f32)
    }
}

pub struct FreqShifter {
    rate: f64,
    bpm: f64,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    quarter: [Quarter; 2],
    over: [Oversampler; 2],
    phase: f64,
    step: f64,
    fed: [f32; 2],
    still: [Pole; 2],
    mix: Glide,
    width: Glide,
}

impl FreqShifter {
    pub fn new(rate: u32, v: &[i32]) -> FreqShifter {
        let mut f = FreqShifter {
            rate: f64::from(rate),
            bpm: 120.0,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            quarter: Default::default(),
            over: Default::default(),
            phase: 0.0,
            step: 0.0,
            fed: [0.0; 2],
            still: Default::default(),
            mix: Glide::new(rate, 1.0),
            width: Glide::new(rate, 1.0),
        };
        f.derive();
        f.mix.end();
        f.width.end();
        f.phase = f64::from(f.v[START_PHASE]) / 100.0;
        f
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        self.mix.set(self.v[MIX] / 100.0);
        self.width.set(self.v[STEREO] / 50.0);
        self.step = hertz(&self.ints, self.bpm) / self.rate;
    }

    #[inline]
    fn frame(&mut self, l: &mut f32, r: &mut f32, key: [f32; 2]) {
        let v = &self.v;
        let kind = v[TYPE] as i32;
        let feedback = 0.95 * v[FEEDBACK] / 100.0;
        self.phase = (self.phase + self.step).fract();
        let dry = [*l, *r];
        let still = pole(5.0, self.rate as f32);
        let mut wet = [0.0; 2];
        for c in 0..2 {
            let x = dry[c] + self.fed[c] * feedback;
            let phase = (self.phase + if c == 1 { f64::from(v[LR_PHASE]) / 100.0 } else { 0.0 }) * std::f64::consts::TAU;
            wet[c] = match kind {
                2 => x * phase.sin() as f32,
                3 => x * key[c],
                _ => {
                    // From the lower sideband to the upper.
                    let up = v[LEFT + c] / 50.0 - 1.0;
                    let q = &mut self.quarter[c];
                    let turn = |i: f32, q: f32, p: f64| {
                        let (s, k) = (p.sin() as f32, p.cos() as f32);
                        i * k + q * s * up
                    };
                    if kind == 1 {
                        let (mut p, half) = (phase - self.step * std::f64::consts::PI, self.step * std::f64::consts::PI);
                        self.over[c].next(x, 1, &mut |x| {
                            let (i, j) = q.next(x);
                            p += half;
                            turn(i, j, p)
                        })
                    } else {
                        let (i, j) = q.next(x);
                        turn(i, j, phase)
                    }
                }
            };
            // A loop with a gain near one is kept in bounds and free of a standing offset.
            self.fed[c] = self.still[c].high(wet[c], still).clamp(-4.0, 4.0);
        }
        let (mix, width) = (self.mix.next(), self.width.next());
        let (mid, side) = (0.5 * (wet[0] + wet[1]), 0.5 * (wet[0] - wet[1]) * width);
        (*l, *r) = (dry[0] + (mid + side - dry[0]) * mix, dry[1] + (mid - side - dry[1]) * mix);
    }
}

impl Planar for FreqShifter {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = FreqShifter { bpm: self.bpm, ..FreqShifter::new(rate, &self.ints) };
        self.derive();
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate as u32);
    }
    fn set_tempo(&mut self, bpm: f64) {
        if bpm != self.bpm && bpm > 0.0 {
            self.bpm = bpm;
            self.derive();
        }
    }
    fn hold(&self) -> f32 {
        5.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            self.frame(l, r, [0.0; 2]);
        }
    }
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        for ((l, r), (a, b)) in left.iter_mut().zip(right).zip(key_l.iter().zip(key_r)) {
            self.frame(l, r, [*a, *b]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> FreqShifter {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        FreqShifter::new(RATE, &v)
    }

    #[test]
    fn every_partial_moves_by_the_same_hertz() {
        let x: Vec<f32> = sine(400.0, 0.4, 48000).iter().zip(sine(3000.0, 0.4, 48000)).map(|(a, b)| a + b).collect();
        for hq in 0..2 {
            let mut p = with(&[(TYPE, hq)]);
            let hz = hertz(&p.ints, 120.0);
            assert!((hz - 156.25).abs() < 1e-9);
            let (y, _) = run(&mut p, &x, &x);
            let y = &y[4800..];
            assert!((level(y, 400.0 + hz) - 0.4).abs() < 0.02 && (level(y, 3000.0 + hz) - 0.4).abs() < 0.02, "{hq}");
            assert!(level(y, 400.0 - hz) < 0.01 && level(y, 400.0) < 0.01, "{hq}");
        }
        let (y, _) = run(&mut with(&[(LEFT, 0)]), &x, &x);
        assert!(level(&y[4800..], 400.0 - 156.25) > 0.35);
    }

    #[test]
    fn ring_modulation_leaves_both_sidebands() {
        let x = sine(1000.0, 0.8, 48000);
        let (y, _) = run(&mut with(&[(TYPE, 2)]), &x, &x);
        assert!((level(&y, 1156.25) - 0.4).abs() < 0.01 && (level(&y, 843.75) - 0.4).abs() < 0.01);
        let mut p = with(&[(TYPE, 3)]);
        let (mut l, mut r, key) = (x.clone(), x.clone(), sine(100.0, 1.0, 48000));
        p.process_key(&mut l, &mut r, &key, &key);
        assert!((level(&l, 900.0) - 0.4).abs() < 0.01);
        assert!((hertz(&[0, 0, 35000, 0, 0, 0, 0, 0, 2], 120.0) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn full_feedback_stays_bounded() {
        let x = sine(1000.0, 0.8, 96000);
        let (y, _) = run(&mut with(&[(FEEDBACK, 10000), (RANGE, 1)]), &x, &x);
        assert!(y.iter().all(|x| x.abs() < 8.0));
    }
}
