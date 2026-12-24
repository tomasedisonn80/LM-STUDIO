// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the signature effects' sounds are made of: filters, delay lines, followers, a low-frequency oscillator and a
//! pitch shifter, all textbook ones.

use std::f32::consts::{PI, TAU};

/// The share of the way a one-pole smoother goes in a frame, to have gone 63 % of it after `seconds`.
pub fn pole(seconds: f32, rate: f32) -> f32 {
    if seconds <= 0.0 { 1.0 } else { 1.0 - (-1.0 / (seconds * rate)).exp() }
}

/// `v` between 0 and 1 as a value between `lo` and `hi`, each step the same ratio.
pub fn ratio(lo: f32, hi: f32, v: f32) -> f32 {
    lo * (hi / lo).powf(v.clamp(0.0, 1.0))
}

pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// `a` to `b` by `t`.
#[inline]
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Follows a value over a few milliseconds, so that a changed setting does not click.
#[derive(Clone, Copy)]
pub struct Glide {
    pub now: f32,
    to: f32,
}

impl Glide {
    pub fn new(v: f32) -> Self {
        Glide { now: v, to: v }
    }
    pub fn to(&mut self, v: f32) {
        self.to = v;
    }
    /// One frame on with [`pole`]'s share `k`.
    #[inline]
    pub fn next(&mut self, k: f32) -> f32 {
        self.now += (self.to - self.now) * k;
        self.now
    }
    pub fn jump(&mut self) {
        self.now = self.to;
    }
}

/// A one-pole low pass.
#[derive(Clone, Copy, Default)]
pub struct Pole(pub f32);

impl Pole {
    pub fn share(hz: f32, rate: f32) -> f32 {
        1.0 - (-TAU * hz.min(rate * 0.49) / rate).exp()
    }
    #[inline]
    pub fn low(&mut self, x: f32, k: f32) -> f32 {
        self.0 += (x - self.0) * k;
        self.0
    }
    #[inline]
    pub fn high(&mut self, x: f32, k: f32) -> f32 {
        x - self.low(x, k)
    }
}

/// A state variable filter solved for the current frame (Zavalishin, "The Art of VA Filter Design").
#[derive(Clone, Copy, Default)]
pub struct Svf {
    a: f32,
    b: f32,
}

/// An [`Svf`]'s coefficients.
#[derive(Clone, Copy)]
pub struct Tune {
    g: f32,
    k: f32,
    h: f32,
}

impl Tune {
    /// Damping `k` = 1 / Q.
    pub fn new(hz: f32, k: f32, rate: f32) -> Tune {
        let g = (PI * hz.clamp(5.0, rate * 0.48) / rate).tan();
        Tune { g, k, h: 1.0 / (1.0 + g * (g + k)) }
    }
}

impl Svf {
    /// The low, band and high outputs.
    #[inline]
    pub fn next(&mut self, x: f32, t: Tune) -> (f32, f32, f32) {
        let high = (x - (t.g + t.k) * self.a - self.b) * t.h;
        let v = t.g * high;
        let band = v + self.a;
        self.a = band + v;
        let v = t.g * band;
        let low = v + self.b;
        self.b = low + v;
        (low, band, high)
    }
}

/// A second-order section, for the bells and shelves of the equalizers (Bristow-Johnson's cookbook).
#[derive(Clone, Copy)]
pub struct Section {
    b: [f32; 3],
    a: [f32; 2],
}

impl Default for Section {
    fn default() -> Self {
        Section { b: [1.0, 0.0, 0.0], a: [0.0; 2] }
    }
}

impl Section {
    fn made(b: [f32; 3], a: [f32; 3]) -> Section {
        Section { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]] }
    }
    fn angle(hz: f32, q: f32, rate: f32) -> (f32, f32) {
        let w = TAU * hz.clamp(5.0, rate * 0.48) / rate;
        (w.cos(), w.sin() / (2.0 * q.max(0.01)))
    }
    pub fn bell(hz: f32, q: f32, db: f32, rate: f32) -> Section {
        let (c, al) = Section::angle(hz, q, rate);
        let a = 10f32.powf(db / 40.0);
        Section::made([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a])
    }
    /// A shelf over (`high`) or under `hz`.
    pub fn shelf(high: bool, hz: f32, db: f32, rate: f32) -> Section {
        let (c, al) = Section::angle(hz, std::f32::consts::FRAC_1_SQRT_2, rate);
        let c = if high { -c } else { c };
        let a = 10f32.powf(db / 40.0);
        let r = 2.0 * a.sqrt() * al;
        let s = if high { -1.0 } else { 1.0 };
        Section::made(
            [a * (a + 1.0 - (a - 1.0) * c + r), s * 2.0 * a * (a - 1.0 - (a + 1.0) * c), a * (a + 1.0 - (a - 1.0) * c - r)],
            [a + 1.0 + (a - 1.0) * c + r, s * -2.0 * (a - 1.0 + (a + 1.0) * c), a + 1.0 + (a - 1.0) * c - r],
        )
    }
}

#[derive(Clone, Copy, Default)]
pub struct Biquad([f32; 2]);

impl Biquad {
    #[inline]
    pub fn next(&mut self, x: f32, s: &Section) -> f32 {
        let y = s.b[0] * x + self.0[0];
        self.0[0] = s.b[1] * x - s.a[0] * y + self.0[1];
        self.0[1] = s.b[2] * x - s.a[1] * y;
        y
    }
}

/// A first-order all-pass by its coefficient.
#[derive(Clone, Copy, Default)]
pub struct Turn(f32);

impl Turn {
    /// The coefficient that turns the phase by a quarter at `hz`.
    pub fn at(hz: f32, rate: f32) -> f32 {
        let t = (PI * hz.clamp(5.0, rate * 0.48) / rate).tan();
        (t - 1.0) / (t + 1.0)
    }
    #[inline]
    pub fn next(&mut self, x: f32, c: f32) -> f32 {
        let y = c * x + self.0;
        self.0 = x - c * y;
        y
    }
}

/// A delay line of a power of two frames.
#[derive(Clone)]
pub struct Line {
    buf: Vec<f32>,
    at: usize,
}

impl Line {
    /// Room for delays of up to `frames`.
    pub fn new(frames: usize) -> Line {
        Line { buf: vec![0.0; (frames + 4).next_power_of_two()], at: 0 }
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = x;
    }
    /// The frame pushed `n` pushes before the last.
    #[inline]
    pub fn tap(&self, n: usize) -> f32 {
        self.buf[self.at.wrapping_sub(n) & (self.buf.len() - 1)]
    }
    /// As [`Line::tap`], between frames along a straight line.
    #[inline]
    pub fn linear(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.buf.len() - 4) as f32);
        let i = d as usize;
        mix(self.tap(i), self.tap(i + 1), d - i as f32)
    }
    /// As [`Line::tap`], between frames along a cubic; `d` from 1 on.
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, (self.buf.len() - 4) as f32);
        let i = d as usize;
        cubic([self.tap(i - 1), self.tap(i), self.tap(i + 1), self.tap(i + 2)], d - i as f32)
    }
}

/// Catmull-Rom between `p[1]` and `p[2]`.
#[inline]
pub fn cubic(p: [f32; 4], t: f32) -> f32 {
    let a = 0.5 * (3.0 * (p[1] - p[2]) + p[3] - p[0]);
    let b = p[0] - 2.5 * p[1] + 2.0 * p[2] - 0.5 * p[3];
    let c = 0.5 * (p[2] - p[0]);
    ((a * t + b) * t + c) * t + p[1]
}

/// A peak follower.
#[derive(Clone, Copy, Default)]
pub struct Follow(pub f32);

impl Follow {
    #[inline]
    pub fn next(&mut self, x: f32, up: f32, down: f32) -> f32 {
        let x = x.abs();
        self.0 += (x - self.0) * if x > self.0 { up } else { down };
        self.0
    }
}

/// Blocks an offset (a high pass at 5 Hz).
#[derive(Clone, Copy, Default)]
pub struct Block(Pole);

impl Block {
    #[inline]
    pub fn next(&mut self, x: f32, rate: f32) -> f32 {
        self.0.high(x, TAU * 5.0 / rate)
    }
}

/// `x` without its whole part, never negative.
#[inline]
pub fn wrap(x: f32) -> f32 {
    x - x.floor()
}

pub fn sine(p: f32) -> f32 {
    (TAU * p).sin()
}

pub fn triangle(p: f32) -> f32 {
    1.0 - 4.0 * (wrap(p + 0.25) - 0.5).abs()
}

/// A small noise source (xorshift).
#[derive(Clone, Copy)]
pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Noise {
        Noise(seed | 1)
    }
    fn step(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// From -1 to 1.
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.step() as i32 as f32 / 2_147_483_648.0
    }
    /// From 0 to 1.
    pub fn share(&mut self) -> f32 {
        self.step() as f32 / 4_294_967_296.0
    }
}

/// Shifts pitch by reading a delay line at another speed with two heads that fade into each other.
#[derive(Clone)]
pub struct Shifter {
    line: Line,
    window: f32,
    phase: f32,
}

impl Shifter {
    pub fn new(rate: f32) -> Shifter {
        let window = 0.06 * rate;
        Shifter { line: Line::new(window as usize + 8), window, phase: 0.0 }
    }
    pub fn clear(&mut self) {
        self.line.clear();
        self.phase = 0.0;
    }
    /// `x` with its pitch times `ratio`; 1 passes it through.
    #[inline]
    pub fn next(&mut self, x: f32, ratio: f32) -> f32 {
        self.line.push(x);
        if ratio == 1.0 {
            self.phase = 0.0;
            return x;
        }
        self.phase = wrap(self.phase + (1.0 - ratio) / self.window);
        let other = wrap(self.phase + 0.5);
        let gain = 0.5 - 0.5 * (TAU * self.phase).cos();
        self.line.read(1.0 + self.phase * self.window) * gain + self.line.read(1.0 + other * self.window) * (1.0 - gain)
    }
}

/// Holds a level under 1: the gain falls at once and comes back over a tenth of a second.
#[derive(Clone, Copy)]
pub struct Limit(f32);

impl Default for Limit {
    fn default() -> Self {
        Limit(1.0)
    }
}

impl Limit {
    #[inline]
    pub fn next(&mut self, l: &mut f32, r: &mut f32, rate: f32) {
        let peak = l.abs().max(r.abs());
        self.0 = (self.0 + (1.0 - self.0) * 10.0 / rate).min(if peak > 1.0 { 1.0 / peak } else { 1.0 });
        *l *= self.0;
        *r *= self.0;
    }
}

/// Beats a second and where the song is, followed from block to block.
#[derive(Clone, Copy)]
pub struct Clock {
    pub bpm: f64,
    /// Beats from the song's start.
    pub beat: f64,
    pub playing: bool,
    /// The song started or jumped since the last block.
    pub jumped: bool,
}

impl Default for Clock {
    fn default() -> Self {
        Clock { bpm: 120.0, beat: 0.0, playing: false, jumped: true }
    }
}

impl Clock {
    pub fn follow(&mut self, playing: bool, beat: Option<f64>, bpm: Option<f64>) {
        if let Some(b) = bpm.filter(|b| *b > 1.0) {
            self.bpm = b;
        }
        self.jumped = playing && !self.playing;
        if let (true, Some(b)) = (playing, beat) {
            self.jumped |= (b - self.beat).abs() > 0.02;
            self.beat = b;
        }
        self.playing = playing;
    }
    /// Beats in a frame.
    pub fn step(&self, rate: f32) -> f64 {
        self.bpm / 60.0 / f64::from(rate)
    }
    /// Frames in `beats`.
    pub fn frames(&self, beats: f64, rate: f32) -> f64 {
        beats / self.step(rate)
    }
}

/// A small room: eight combs and four all-passes a side, after Jezar's public domain Freeverb.
#[derive(Clone)]
pub struct Room {
    combs: [[(Vec<f32>, usize, f32); 8]; 2],
    passes: [[(Vec<f32>, usize); 4]; 2],
}

impl Room {
    pub fn new(rate: f32) -> Room {
        const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        const PASSES: [usize; 4] = [556, 441, 341, 225];
        let long = |n: usize, side: usize| vec![0.0; ((n + 23 * side) as f32 * rate / 44100.0) as usize];
        Room {
            combs: std::array::from_fn(|s| COMBS.map(|n| (long(n, s), 0, 0.0))),
            passes: std::array::from_fn(|s| PASSES.map(|n| (long(n, s), 0))),
        }
    }
    pub fn clear(&mut self) {
        self.combs.iter_mut().flatten().for_each(|(b, _, z)| {
            b.fill(0.0);
            *z = 0.0;
        });
        self.passes.iter_mut().flatten().for_each(|(b, _)| b.fill(0.0));
    }
    /// `size` and `damp` from 0 to 1; only what the room adds comes out.
    #[inline]
    pub fn next(&mut self, x: [f32; 2], size: f32, damp: f32) -> [f32; 2] {
        let into = (x[0] + x[1]) * 0.03;
        let feed = 0.7 + 0.28 * size;
        std::array::from_fn(|s| {
            let mut y = 0.0;
            for (b, i, z) in &mut self.combs[s] {
                let out = b[*i];
                *z += (out - *z) * (1.0 - 0.9 * damp);
                b[*i] = into + *z * feed;
                *i = (*i + 1) % b.len();
                y += out;
            }
            for (b, i) in &mut self.passes[s] {
                let out = b[*i];
                b[*i] = y + out * 0.5;
                *i = (*i + 1) % b.len();
                y = out - y;
            }
            y
        })
    }
}
