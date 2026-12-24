// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the racks are built from: waveshapers, a filter of many kinds and speaker cabinets. The formulas are common
//! ones or Lemon Studio's own, named after what they do; none is taken from the plugins these effects stand in for.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::kit::{mix, ratio, Biquad, Glide, Line, Section, Svf, Tune, Turn};

/// A curve for one frame: `x` driven by `drive` (1 = as it is), `t` its second knob from 0 to 1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Tanh,
    Exponential,
    Flat,
    Cube,
    Log,
    Soft,
    Rubber,
    Ribbon,
    Sine,
    Bits,
    Jam,
}

pub fn shape(kind: Shape, x: f32, drive: f32) -> f32 {
    let v = x * drive;
    let a = v.abs();
    match kind {
        Shape::Tanh => v.tanh(),
        Shape::Exponential => v.signum() * (1.0 - (-a).exp()),
        Shape::Flat => v.clamp(-1.0, 1.0),
        Shape::Cube => {
            let c = v.clamp(-1.0, 1.0);
            1.5 * c - 0.5 * c * c * c
        }
        Shape::Log => v.signum() * (1.0 + 4.0 * a).ln() / 5f32.ln() / (1.0 + 0.15 * a),
        Shape::Soft => v / (1.0 + a),
        // The louder half of the wave is pulled flat, the other stretched.
        Shape::Rubber => if v >= 0.0 { v / (1.0 + v) } else { 1.3 * (v / 1.3).tanh() },
        Shape::Ribbon => {
            let c = v.clamp(-2.0, 2.0);
            c - c * c.abs() * 0.25
        }
        Shape::Sine => (v * FRAC_PI_2).sin(),
        Shape::Bits => {
            let steps = 128.0 / drive.max(1.0);
            (x * steps).round() / steps
        }
        Shape::Jam => {
            let whole = (v.clamp(-8.0, 8.0) * 127.0) as i32;
            ((whole ^ (whole >> 2)) & 0xff) as i8 as f32 / 127.0
        }
    }
}

/// Folds what goes over `top` back, again and again.
pub fn fold(x: f32, top: f32) -> f32 {
    let top = top.max(0.02);
    let p = (x / top + 1.0).rem_euclid(4.0);
    (if p < 2.0 { p - 1.0 } else { 3.0 - p }) * top
}

/// Lowers the number of levels and the rate at which frames change.
#[derive(Clone, Copy, Default)]
pub struct Crush {
    phase: f32,
    held: [f32; 2],
}

impl Crush {
    /// `every`: frames to hold one for (1 = all); `bits` down to 1.
    #[inline]
    pub fn next(&mut self, x: [f32; 2], every: f32, bits: f32) -> [f32; 2] {
        self.phase += 1.0;
        if self.phase >= every {
            self.phase = (self.phase - every).min(1.0);
            self.held = if bits >= 16.0 { x } else { x.map(|v| {
                let steps = 2f32.powf(bits - 1.0);
                (v * steps).round() / steps
            }) };
        }
        self.held
    }
}

pub const FILTERS: [&str; 22] = [
    "Low pass 6", "High pass 6", "Low pass 12", "High pass 12", "Band pass 12", "Low pass 24", "High pass 24", "Notch",
    "Low pass 12 Alt", "Band pass 12 Alt", "High pass 12 Alt", "Low pass 24 Alt", "Peak", "Comb +", "Comb -", "Vowel",
    "Phaser 1", "Phaser 2", "Phaser 3", "Low shelf", "High shelf", "All pass",
];

/// The first three resonances of A, E, I, O and U, in Hz (Peterson and Barney's averages for men).
pub const VOWELS: [[f32; 3]; 5] = [[730.0, 1090.0, 2440.0], [530.0, 1840.0, 2480.0], [270.0, 2290.0, 3010.0], [570.0, 840.0, 2410.0], [300.0, 870.0, 2240.0]];

/// A vowel's resonances between the five, `at` from 0 to 1, moved by `size`.
pub fn vowel(at: f32, size: f32) -> [f32; 3] {
    let p = at.clamp(0.0, 1.0) * 4.0;
    let i = (p as usize).min(3);
    std::array::from_fn(|k| VOWELS[i][k] * (VOWELS[i + 1][k] / VOWELS[i][k]).powf(p - i as f32) * size)
}

/// One side of a filter of [`FILTERS`].
#[derive(Clone)]
pub struct Filter {
    a: Svf,
    b: Svf,
    c: Svf,
    turns: [Turn; 12],
    shelf: Biquad,
    line: Line,
    back: f32,
}

/// Its coefficients.
#[derive(Clone, Copy)]
pub struct FilterTune {
    kind: usize,
    tunes: [Tune; 3],
    turns: [f32; 3],
    section: Section,
    delay: f32,
    res: f32,
}

impl FilterTune {
    /// `cut` and `res` from 0 to 1.
    pub fn new(kind: usize, cut: f32, res: f32, rate: f32) -> FilterTune {
        let hz = ratio(20.0, 20000.0, cut);
        let k = 2f32.sqrt() * (0.02f32 / 2f32.sqrt()).powf(res);
        let t = Tune::new(hz, k, rate);
        let mut tunes = [t; 3];
        match kind {
            // Two sections: the resonance is the second's.
            5 | 6 | 11 => tunes[0] = Tune::new(hz, 1.3, rate),
            7 | 21 => tunes[0] = Tune::new(hz, 2.0 - 1.9 * res, rate),
            15 => {
                let f = vowel(cut, ratio(0.6, 1.7, res));
                tunes = f.map(|f| Tune::new(f, 0.09, rate));
            }
            _ => {}
        }
        // A phaser's notches lie apart by the resonance.
        let apart = 1.0 + 3.0 * res;
        let turns = [1.0 / apart, 1.0, apart].map(|m| Turn::at(hz * m, rate));
        let db = 36.0 * res - 18.0;
        let section = match kind {
            19 => Section::shelf(false, hz, db, rate),
            20 => Section::shelf(true, hz, db, rate),
            _ => Section::default(),
        };
        FilterTune { kind, tunes, turns, section, delay: rate / hz, res }
    }
}

impl Filter {
    pub fn new(rate: f32) -> Filter {
        Filter {
            a: Svf::default(),
            b: Svf::default(),
            c: Svf::default(),
            turns: Default::default(),
            shelf: Biquad::default(),
            line: Line::new((rate / 19.0) as usize),
            back: 0.0,
        }
    }

    pub fn clear(&mut self) {
        (self.a, self.b, self.c, self.back) = (Svf::default(), Svf::default(), Svf::default(), 0.0);
        self.turns = Default::default();
        self.shelf = Biquad::default();
        self.line.clear();
    }

    #[inline]
    pub fn next(&mut self, x: f32, t: &FilterTune) -> f32 {
        let [u, v, w] = t.tunes;
        match t.kind {
            0 | 1 => {
                let y = self.turns[0].next(x, t.turns[1]);
                0.5 * if t.kind == 0 { x + y } else { x - y }
            }
            2 => self.a.next(x, u).0,
            3 => self.a.next(x, u).2,
            4 => self.a.next(x, u).1 * u_damping(t),
            5 => {
                let y = self.a.next(x, u).0;
                self.b.next(y, v).0
            }
            6 => {
                let y = self.a.next(x, u).2;
                self.b.next(y, v).2
            }
            7 => {
                let (low, _, high) = self.a.next(x, u);
                low + high
            }
            // The others are driven: a loud resonance is held back.
            8 => self.a.next((x - 0.3 * self.back).tanh(), u).0,
            9 => self.a.next(x, u).1.tanh(),
            10 => self.a.next(x.tanh(), u).2,
            11 => {
                let y = self.a.next(x.tanh(), u).0;
                self.b.next(y, v).0.tanh()
            }
            12 => x + self.a.next(x, u).1 * u_damping(t) * (1.0 + 5.0 * t.res),
            13 | 14 => {
                let sign = if t.kind == 13 { 1.0 } else { -1.0 };
                self.line.push(x + sign * self.back * t.res * 0.95);
                self.back = self.line.read(t.delay.max(1.0));
                mix(x, self.back * sign, 0.5)
            }
            15 => 1.4 * (0.09 * self.a.next(x, u).1 + 0.06 * self.b.next(x, v).1 + 0.03 * self.c.next(x, w).1) * 2.0,
            16..=18 => {
                let stages = [10, 8, 12][t.kind - 16];
                let mut y = x + 0.5 * self.back;
                for i in 0..stages {
                    y = self.turns[i].next(y, t.turns[i * 3 / stages]);
                }
                self.back = if t.kind == 17 { -y } else { y } * 0.7;
                0.5 * (x + y)
            }
            19 | 20 => self.shelf.next(x, &t.section),
            _ => {
                let (_, band, _) = self.a.next(x, u);
                x - 2.0 * band * all_damping(t)
            }
        }
    }
}

fn u_damping(t: &FilterTune) -> f32 {
    2f32.sqrt() * (0.02f32 / 2f32.sqrt()).powf(t.res)
}
fn all_damping(t: &FilterTune) -> f32 {
    2.0 - 1.9 * t.res
}

/// Loudspeaker cabinets made of filters: a bottom resonance, the box's hollow, the cone's bright bump and its steep
/// end, with one early reflection from the open back.
#[derive(Clone, Copy)]
pub struct Cabinet {
    pub name: &'static str,
    low: f32,
    boom: f32,
    hollow: (f32, f32),
    bright: (f32, f32),
    high: f32,
    back: f32,
}

const fn cabinet(name: &'static str, low: f32, boom: f32, hollow: (f32, f32), bright: (f32, f32), high: f32, back: f32) -> Cabinet {
    Cabinet { name, low, boom, hollow, bright, high, back }
}

impl Cabinet {
    /// The same with the microphone moved to the cone's edge.
    pub fn aside(&self) -> Cabinet {
        Cabinet { bright: (self.bright.0 * 0.85, self.bright.1 - 4.0), high: self.high * 0.75, ..*self }
    }
}

pub const CABINETS: [Cabinet; 10] = [
    cabinet("Small combo", 120.0, 3.0, (450.0, -4.0), (2600.0, 5.0), 4600.0, 0.25),
    cabinet("Open twin", 90.0, 2.0, (500.0, -5.0), (3000.0, 6.0), 5600.0, 0.3),
    cabinet("British pair", 95.0, 3.0, (400.0, -3.0), (2400.0, 7.0), 5000.0, 0.2),
    cabinet("Closed four", 85.0, 5.0, (450.0, -5.0), (2800.0, 6.0), 4800.0, 0.0),
    cabinet("Heavy four", 75.0, 6.0, (600.0, -7.0), (3400.0, 7.0), 5200.0, 0.0),
    cabinet("Vintage four", 95.0, 4.0, (380.0, -2.0), (2100.0, 6.0), 4200.0, 0.0),
    cabinet("Bass fifteen", 45.0, 5.0, (350.0, -4.0), (1600.0, 3.0), 3200.0, 0.0),
    cabinet("Bass tens", 60.0, 3.0, (500.0, -3.0), (2500.0, 5.0), 4500.0, 0.0),
    cabinet("Tiny radio", 320.0, 4.0, (900.0, 3.0), (1900.0, 8.0), 3000.0, 0.1),
    cabinet("Horn", 260.0, 2.0, (700.0, 5.0), (2300.0, 9.0), 6000.0, 0.15),
];

#[derive(Clone, Copy)]
pub struct CabinetTune {
    low: Tune,
    high: [Tune; 2],
    bells: [Section; 3],
    back: f32,
    delay: usize,
}

impl CabinetTune {
    pub fn new(c: &Cabinet, rate: f32) -> CabinetTune {
        CabinetTune {
            low: Tune::new(c.low, 1.0, rate),
            // A fourth-order Butterworth's two dampings.
            high: [1.848, 0.765].map(|k| Tune::new(c.high, k, rate)),
            bells: [
                Section::bell(c.low * 1.3, 1.2, c.boom, rate),
                Section::bell(c.hollow.0, 0.9, c.hollow.1, rate),
                Section::bell(c.bright.0, 1.1, c.bright.1, rate),
            ],
            back: c.back,
            delay: (0.0011 * rate) as usize,
        }
    }
}

/// One side of a cabinet.
#[derive(Clone)]
pub struct CabinetSide {
    filters: [Svf; 3],
    bells: [Biquad; 3],
    line: Line,
}

impl CabinetSide {
    pub fn new(rate: f32) -> CabinetSide {
        CabinetSide { filters: Default::default(), bells: Default::default(), line: Line::new((0.002 * rate) as usize) }
    }
    pub fn clear(&mut self) {
        (self.filters, self.bells) = Default::default();
        self.line.clear();
    }
    #[inline]
    pub fn next(&mut self, x: f32, t: &CabinetTune) -> f32 {
        self.line.push(x);
        let mut y = x - t.back * self.line.tap(t.delay);
        y = self.filters[0].next(y, t.low).2;
        for (b, s) in self.bells.iter_mut().zip(&t.bells) {
            y = b.next(y, s);
        }
        for k in 0..2 {
            y = self.filters[k + 1].next(y, t.high[k]).0;
        }
        y * 0.8
    }
}

/// Swept voices: one side of a chorus.
#[derive(Clone)]
pub struct Voices {
    line: Line,
    fed: f32,
}

/// What a chorus does in a frame, times in frames.
#[derive(Clone, Copy)]
pub struct Sweep {
    pub delay: f32,
    pub depth: f32,
    pub feed: f32,
    pub voices: usize,
}

impl Voices {
    pub fn new(frames: f32) -> Voices {
        Voices { line: Line::new(frames as usize + 8), fed: 0.0 }
    }
    pub fn clear(&mut self) {
        self.line.clear();
        self.fed = 0.0;
    }
    #[inline]
    pub fn next(&mut self, x: f32, s: Sweep, phase: f32) -> f32 {
        self.line.push(x + s.feed * self.fed);
        let mut y = 0.0;
        for i in 0..s.voices {
            let p = phase + i as f32 / s.voices as f32;
            y += self.line.read(1.0 + s.delay + s.depth * (0.5 + 0.5 * (TAU * p).sin()));
        }
        y /= (s.voices as f32).sqrt();
        self.fed = (y / (s.voices as f32).sqrt()).clamp(-4.0, 4.0);
        y
    }
}

/// Glides for a few settings at once.
#[derive(Clone, Copy)]
pub struct Glides<const N: usize>(pub [Glide; N]);

impl<const N: usize> Glides<N> {
    pub fn new(v: [f32; N]) -> Self {
        Glides(v.map(Glide::new))
    }
    pub fn to(&mut self, v: [f32; N]) {
        self.0.iter_mut().zip(v).for_each(|(g, v)| g.to(v));
    }
    #[inline]
    pub fn next(&mut self, k: f32) -> [f32; N] {
        std::array::from_fn(|i| self.0[i].next(k))
    }
    pub fn jump(&mut self) {
        self.0.iter_mut().for_each(Glide::jump);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(rate: f32, hz: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let n = rate as usize;
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for i in 0..n {
            let y = f64::from(f((TAU * hz * i as f32 / rate).sin()));
            if i > n / 2 {
                let p = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(rate);
                a += y * p.cos();
                b += y * p.sin();
            }
        }
        (a.hypot(b) * 4.0 / n as f64) as f32
    }

    #[test]
    fn every_filter_does_what_it_is_called() {
        let rate = 48000.0;
        // 1 kHz of 20 Hz to 20 kHz.
        let cut = (50f32).ln() / 1000f32.ln();
        let at = |kind: usize, hz: f32| {
            let t = FilterTune::new(kind, cut, 0.0, rate);
            let mut f = Filter::new(rate);
            gain(rate, hz, |x| f.next(x * 0.1, &t)) * 10.0
        };
        for kind in [0, 2, 5, 8, 11] {
            assert!(at(kind, 100.0) > 0.8 && at(kind, 8000.0) < 0.3, "{} {} {}", FILTERS[kind], at(kind, 100.0), at(kind, 8000.0));
        }
        for kind in [1, 3, 6, 10] {
            assert!(at(kind, 100.0) < 0.3 && at(kind, 8000.0) > 0.8, "{} {} {}", FILTERS[kind], at(kind, 100.0), at(kind, 8000.0));
        }
        assert!(at(4, 1000.0) > 0.9 && at(4, 100.0) < 0.3 && at(7, 1000.0) < 0.05 && at(12, 1000.0) > 1.5);
        assert!(at(19, 100.0) < 0.2 && at(19, 10000.0) > 0.9 && at(20, 100.0) > 0.9 && at(20, 10000.0) < 0.2);
        for hz in [100.0, 1000.0, 5000.0] {
            assert!((at(21, hz) - 1.0).abs() < 0.01, "{}", at(21, hz));
        }
        // None grows without end, however resonant.
        for kind in 0..FILTERS.len() {
            for cut in [0.0, 0.5, 1.0] {
                let t = FilterTune::new(kind, cut, 1.0, rate);
                let mut f = Filter::new(rate);
                let top = (0..48000).map(|i| f.next(((i as u64 * i as u64) % 97) as f32 / 48.0 - 1.0, &t).abs()).fold(0.0, f32::max);
                assert!(top < 60.0, "{} {top}", FILTERS[kind]);
            }
        }
    }

    #[test]
    fn shapes_stay_in_bounds_and_folding_comes_back() {
        for kind in [Shape::Tanh, Shape::Exponential, Shape::Flat, Shape::Cube, Shape::Log, Shape::Soft, Shape::Rubber, Shape::Ribbon, Shape::Sine, Shape::Bits, Shape::Jam] {
            for i in -100..=100 {
                let y = shape(kind, i as f32 / 100.0, 40.0);
                assert!(y.abs() <= 1.4, "{kind:?} {y}");
            }
        }
        assert!((fold(1.5, 1.0) - 0.5).abs() < 1e-6 && (fold(-1.5, 1.0) + 0.5).abs() < 1e-6 && (fold(0.3, 1.0) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_cabinet_drops_both_ends() {
        let rate = 48000.0;
        for c in &CABINETS {
            let t = CabinetTune::new(c, rate);
            let at = |hz| {
                let mut s = CabinetSide::new(rate);
                gain(rate, hz, |x| s.next(x, &t))
            };
            assert!(at(12000.0) < 0.1 * at(1500.0) && at(15.0) < 0.3 * at(1500.0), "{}", c.name);
        }
    }
}
