// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The pieces the instruments' sounds are made of.

use std::f32::consts::{PI, TAU};

/// How far a two-sample correction reaches around a jump, for shapes without aliasing at low cost (PolyBLEP).
pub fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Rising saw at phase `t` (0..1), `dt` the phase step.
pub fn saw(t: f32, dt: f32) -> f32 {
    2.0 * t - 1.0 - blep(t, dt)
}

/// Pulse, high for the share `pw` of the cycle.
pub fn pulse(t: f32, dt: f32, pw: f32) -> f32 {
    let t2 = (t - pw).rem_euclid(1.0);
    (if t < pw { 1.0 } else { -1.0 }) + blep(t, dt) - blep(t2, dt)
}

pub fn triangle(t: f32) -> f32 {
    let x = (t + 0.25).fract();
    1.0 - 4.0 * (x - 0.5).abs()
}

pub fn sine(t: f32) -> f32 {
    (TAU * t).sin()
}

/// A phase that steps on, 0..1.
#[derive(Clone, Copy, Default)]
pub struct Phase(pub f32);

impl Phase {
    pub fn step(&mut self, dt: f32) -> f32 {
        let t = self.0;
        self.0 = (self.0 + dt).rem_euclid(1.0);
        t
    }
}

/// White noise (xorshift).
#[derive(Clone, Copy)]
pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Noise {
        Noise(seed.wrapping_mul(0x9e37_79b9) | 1)
    }
    pub fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// -1..1.
    pub fn next(&mut self) -> f32 {
        self.bits() as i32 as f32 / i32::MAX as f32
    }
    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        0.5 + 0.5 * self.next()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Attack,
    Hold,
    Decay,
    Release,
    Done,
}

/// The times (seconds) and sustain of an [`Env`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

/// An envelope: a straight rise, a hold, and falls that slow down as they near their end.
#[derive(Clone, Copy)]
pub struct Env {
    stage: Stage,
    level: f32,
    held: f32,
}

impl Default for Env {
    fn default() -> Self {
        Env { stage: Stage::Attack, level: 0.0, held: 0.0 }
    }
}

impl Env {
    /// One whose rise starts from `level`.
    pub fn from(level: f32) -> Env {
        Env { level, ..Env::default() }
    }
    pub fn release(&mut self) {
        if self.stage != Stage::Done {
            self.stage = Stage::Release;
        }
    }
    /// Starts again from where it is.
    pub fn retrigger(&mut self) {
        (self.stage, self.held) = (Stage::Attack, 0.0);
    }
    pub fn done(&self) -> bool {
        self.stage == Stage::Done
    }
    pub fn level(&self) -> f32 {
        self.level
    }
    /// The level one step of `dt` seconds on.
    pub fn step(&mut self, a: &Adsr, dt: f32) -> f32 {
        // A fall covers 99.9 % of its way in its time.
        let fall = |time: f32| 1.0 - (-6.9 * dt / time.max(1e-4)).exp();
        match self.stage {
            Stage::Attack => {
                self.level += dt / a.attack.max(5e-4);
                if self.level >= 1.0 {
                    (self.level, self.stage) = (1.0, Stage::Hold);
                }
            }
            Stage::Hold => {
                self.held += dt;
                if self.held >= a.hold {
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level += (a.sustain - self.level) * fall(a.decay);
                if a.sustain <= 0.0 && self.level < 1e-4 {
                    self.stage = Stage::Done;
                }
            }
            Stage::Release => {
                self.level -= self.level * fall(a.release.max(0.004));
                if self.level < 1e-4 {
                    (self.level, self.stage) = (0.0, Stage::Done);
                }
            }
            Stage::Done => self.level = 0.0,
        }
        self.level
    }
}

/// A two-pole state variable filter that stays stable while it is swept (trapezoidal integration).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    a: f32,
    b: f32,
}

/// An [`Svf`]'s settings.
#[derive(Clone, Copy)]
pub struct Tuned {
    g: f32,
    k: f32,
    d: f32,
}

impl Tuned {
    /// `res` 0 (none) to 1 (nearly ringing by itself).
    pub fn new(hz: f32, res: f32, rate: f32) -> Tuned {
        let g = (PI * hz.clamp(10.0, rate * 0.46) / rate).tan();
        let k = 2.0 * (1.0 - 0.985 * res.clamp(0.0, 1.0));
        Tuned { g, k, d: 1.0 / (1.0 + g * (g + k)) }
    }
}

impl Svf {
    /// Low, band and high pass.
    pub fn step(&mut self, x: f32, t: &Tuned) -> (f32, f32, f32) {
        let v1 = (self.a + t.g * (x - self.b)) * t.d;
        let v2 = self.b + t.g * v1;
        self.a = 2.0 * v1 - self.a;
        self.b = 2.0 * v2 - self.b;
        (v2, v1, x - t.k * v1 - v2)
    }
}

/// A one-pole low pass; `c` from [`smooth`].
#[derive(Clone, Copy, Default)]
pub struct Pole(pub f32);

pub fn smooth(hz: f32, rate: f32) -> f32 {
    1.0 - (-TAU * hz.min(rate * 0.49) / rate).exp()
}

impl Pole {
    pub fn step(&mut self, x: f32, c: f32) -> f32 {
        self.0 += (x - self.0) * c;
        self.0
    }
}

/// 2 to the power `x`, within 0.001 %: for loops over hundreds of partials, where the exact one takes too long.
#[inline]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0) + 127.0;
    let whole = (x + 0.5) as i32;
    let f = x - whole as f32;
    let y = 1.0 + f * (0.693_147_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * (0.001_333_4 + f * 0.000_154_0353)))));
    f32::from_bits((whole << 23) as u32) * y
}

/// `e` to the power `x`, as [`exp2`].
#[inline]
pub fn exp(x: f32) -> f32 {
    exp2(x * std::f32::consts::LOG2_E)
}

/// The sine and cosine of `t` cycles, 0..0.5, within 0.0000005.
#[inline]
pub fn turned(t: f32) -> (f32, f32) {
    // About a quarter turn: the sine is even there, the cosine odd.
    let x = TAU * (t - 0.25);
    let y = x * x;
    let even = 1.0 + y * (-0.5 + y * (1.0 / 24.0 + y * (-1.0 / 720.0 + y * (1.0 / 40320.0 - y / 3_628_800.0))));
    let odd = x * (1.0 + y * (-1.0 / 6.0 + y * (1.0 / 120.0 + y * (-1.0 / 5040.0 + y * (1.0 / 362_880.0 - y / 39_916_800.0)))));
    (even, -odd)
}

/// The part of `x` past its whole number, 0..1, also below 0; `x` within two billion.
#[inline]
pub fn wrap(x: f32) -> f32 {
    let f = x - (x as i32) as f32;
    if f < 0.0 { f + 1.0 } else { f }
}

/// The cosine of `t` cycles, as [`turned`].
#[inline]
pub fn cosine(t: f32) -> f32 {
    -turned((wrap(t) - 0.5).abs()).1
}

pub fn semitones(x: f32) -> f32 {
    2f32.powf(x / 12.0)
}

pub fn key_hz(key: f32) -> f32 {
    440.0 * semitones(key - 69.0)
}

/// A ring of samples read at any distance back.
pub struct Line {
    buf: Vec<f32>,
    at: usize,
}

impl Line {
    pub fn new(len: usize) -> Line {
        Line { buf: vec![0.0; len.max(4).next_power_of_two()], at: 0 }
    }
    pub fn write(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = x;
    }
    /// The sample `back` samples ago (0: the last written).
    pub fn read(&self, back: f32) -> f32 {
        let back = back.clamp(0.0, (self.buf.len() - 2) as f32);
        let (i, f) = (back as usize, back.fract());
        let m = self.buf.len() - 1;
        let (a, b) = (self.buf[self.at.wrapping_sub(i) & m], self.buf[self.at.wrapping_sub(i + 1) & m]);
        a + (b - a) * f
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// A two-voice stereo chorus.
pub struct Chorus {
    lines: [Line; 2],
    phase: Phase,
    rate: f32,
}

impl Chorus {
    pub fn new(rate: f32) -> Chorus {
        Chorus { lines: std::array::from_fn(|_| Line::new((rate * 0.05) as usize)), phase: Phase(0.0), rate }
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
    }
    /// `depth` and `mix` 0..1.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], hz: f32, depth: f32, mix: f32) {
        for (a, b) in l.iter_mut().zip(r) {
            let t = self.phase.step(hz / self.rate);
            self.lines[0].write(*a);
            self.lines[1].write(*b);
            let ms = |t: f32| (12.0 + 8.0 * depth * sine(t)) * 0.001 * self.rate;
            let wet = [self.lines[0].read(ms(t)), self.lines[1].read(ms((t + 0.25).fract()))];
            *a = *a * (1.0 - 0.5 * mix) + wet[0] * mix * 0.7;
            *b = *b * (1.0 - 0.5 * mix) + wet[1] * mix * 0.7;
        }
    }
}

/// A stereo echo with a filter in its loop.
pub struct Echo {
    lines: [Line; 2],
    tone: [Pole; 2],
    time: f32,
    rate: f32,
}

impl Echo {
    /// The longest echo, seconds.
    pub const LONGEST: f32 = 2.5;

    pub fn new(rate: f32) -> Echo {
        Echo { lines: std::array::from_fn(|_| Line::new((rate * Self::LONGEST) as usize)), tone: Default::default(), time: 0.0, rate }
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.tone = Default::default();
    }
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], seconds: f32, feedback: f32, tone_hz: f32, mix: f32, cross: bool) {
        let want = (seconds.clamp(0.001, Self::LONGEST - 0.01) * self.rate).max(1.0);
        if self.time == 0.0 {
            self.time = want;
        }
        let c = smooth(tone_hz, self.rate);
        let slow = smooth(4.0, self.rate);
        for (a, b) in l.iter_mut().zip(r) {
            self.time += (want - self.time) * slow;
            let wet = [self.lines[0].read(self.time), self.lines[1].read(self.time)];
            let back = [self.tone[0].step(wet[0], c) * feedback, self.tone[1].step(wet[1], c) * feedback];
            if cross {
                self.lines[0].write((*a + *b) * 0.5 + back[1]);
                self.lines[1].write(back[0]);
            } else {
                self.lines[0].write(*a + back[0]);
                self.lines[1].write(*b + back[1]);
            }
            *a += wet[0] * mix;
            *b += wet[1] * mix;
        }
    }
}

/// A reverb of eight crossed delay lines.
pub struct Room {
    lines: [Line; 8],
    tone: [Pole; 8],
    rate: f32,
}

impl Room {
    const MS: [f32; 8] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.7, 73.1];

    pub fn new(rate: f32) -> Room {
        Room { lines: std::array::from_fn(|k| Line::new((Self::MS[k] * 0.0021 * rate) as usize)), tone: Default::default(), rate }
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.tone = Default::default();
    }
    /// `decay` seconds to -60 dB, `size` 0.3..2.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], decay: f32, size: f32, tone_hz: f32, mix: f32) {
        let c = smooth(tone_hz, self.rate);
        let len: [f32; 8] = std::array::from_fn(|k| Self::MS[k] * 0.001 * size.clamp(0.3, 2.0) * self.rate);
        let keep: [f32; 8] = std::array::from_fn(|k| 10f32.powf(-3.0 * len[k] / self.rate / decay.max(0.05)));
        for (a, b) in l.iter_mut().zip(r) {
            let mut x: [f32; 8] = std::array::from_fn(|k| self.lines[k].read(len[k]));
            let (wl, wr) = (x[0] + x[2] + x[4] + x[6], x[1] + x[3] + x[5] + x[7]);
            for k in 0..8 {
                x[k] = self.tone[k].step(x[k], c) * keep[k];
            }
            // A reflection about the mean mixes the lines without gain.
            let mean = x.iter().sum::<f32>() * 0.25;
            for (k, line) in self.lines.iter_mut().enumerate() {
                line.write(x[k] - mean + if k % 2 == 0 { *a } else { *b } * 0.5);
            }
            *a += wl * 0.35 * mix;
            *b += wr * 0.35 * mix;
        }
    }
}

/// Six all-pass stages swept by a sine.
#[derive(Default)]
pub struct Phaser {
    z: [[f32; 6]; 2],
    last: [f32; 2],
    phase: Phase,
}

impl Phaser {
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], hz: f32, centre: f32, octaves: f32, feedback: f32, mix: f32, rate: f32) {
        for chunk in 0..l.len().div_ceil(16) {
            let span = chunk * 16..(chunk * 16 + 16).min(l.len());
            let t = self.phase.step(hz * span.len() as f32 / rate);
            for (c, x) in [&mut l[span.clone()], &mut r[span]].into_iter().enumerate() {
                let f = centre * 2f32.powf(octaves * sine((t + 0.25 * c as f32).fract()));
                let g = (PI * f.clamp(20.0, rate * 0.45) / rate).tan();
                let g = (g - 1.0) / (g + 1.0);
                for s in x {
                    let mut y = *s + self.last[c] * feedback;
                    for z in &mut self.z[c] {
                        let out = g * y + *z;
                        *z = y - g * out;
                        y = out;
                    }
                    self.last[c] = y;
                    *s += (y - *s) * mix * 0.5;
                }
            }
        }
    }
}

/// A saturation that leaves quiet sound alone at `amount` 0 and squares it at 1.
pub fn drive(x: f32, amount: f32) -> f32 {
    if amount <= 0.0 {
        return x;
    }
    let g = 1.0 + 24.0 * amount * amount;
    (x * g).tanh() / (1.0 + (g - 1.0) * 0.12).min(g)
}

/// Samples held for several frames and rounded to a few steps, as an old converter gives them.
#[derive(Clone, Copy, Default)]
pub struct Crusher {
    held: [f32; 2],
    count: f32,
}

impl Crusher {
    /// `amount` 0..1: down to a fortieth of the rate, and to four bits.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], amount: f32) {
        if amount <= 0.0 {
            return;
        }
        let (hold, steps) = (1.0 + 39.0 * amount * amount, 2f32.powf(15.0 - 12.0 * amount));
        for (a, b) in l.iter_mut().zip(r) {
            self.count += 1.0;
            if self.count >= hold {
                self.count -= hold;
                self.held = [(*a * steps).round() / steps, (*b * steps).round() / steps];
            }
            (*a, *b) = (self.held[0], self.held[1]);
        }
    }
}

/// The waves an LFO can have, -1..1; `held` is what a random one holds.
pub fn sway(shape: i32, t: f32, held: f32) -> f32 {
    match shape {
        0 => triangle(t),
        1 => 1.0 - 2.0 * t,
        2 => if t < 0.5 { 1.0 } else { -1.0 },
        3 => sine(t),
        _ => held,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_powers_and_turns_are_true() {
        for i in -4000..4000 {
            let x = i as f32 * 0.01;
            assert!((exp2(x) / x.exp2() - 1.0).abs() < 1e-5, "2^{x}: {} for {}", exp2(x), x.exp2());
        }
        assert!((-900..900).all(|i| (cosine(i as f32 * 0.01) - (TAU * i as f32 * 0.01).cos()).abs() < 1e-4));
        assert!(exp(-200.0) < 1e-37 && exp2(500.0).is_finite());
        for i in 0..=5000 {
            let t = i as f32 / 10000.0;
            let ((a, b), (c, d)) = (turned(t), (f64::from(t) * std::f64::consts::TAU).sin_cos());
            assert!((f64::from(a) - c).abs() < 1e-6 && (f64::from(b) - d).abs() < 1e-6, "{t}: {a} {b}");
        }
    }
}
