// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The building blocks the library's sounds are made of: oscillators, envelopes, filters, noise and a small room.

use std::f32::consts::{PI, TAU};

/// The rate every library sound is made at.
pub const RATE: u32 = 44100;
pub const SR: f32 = RATE as f32;

/// Seconds as frames.
pub fn frames(seconds: f32) -> usize {
    (seconds * SR).round().max(1.0) as usize
}

/// The frequency of a MIDI key.
pub fn hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// Decibels as a gain.
pub fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// The library's own random numbers (xorshift): a sound comes out the same on every machine and every run.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// -1..1.
    pub fn bi(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// An exponential fall that is 60 dB down after `t60` seconds.
#[derive(Clone, Copy)]
pub struct Decay {
    pub value: f32,
    k: f32,
}

impl Decay {
    pub fn new(t60: f32) -> Decay {
        Decay { value: 1.0, k: (-6.9078 / (t60.max(1e-4) * SR)).exp() }
    }

    pub fn next(&mut self) -> f32 {
        let v = self.value;
        self.value *= self.k;
        v
    }
}

/// A straight rise over `attack` seconds, then 1.
pub fn attack(i: usize, attack: f32) -> f32 {
    if attack <= 0.0 { 1.0 } else { (i as f32 / (attack * SR)).min(1.0) }
}

/// A state variable filter (trapezoidal), one channel.
#[derive(Clone, Default)]
pub struct Svf {
    g: f32,
    k: f32,
    a1: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    pub fn new(freq: f32, q: f32) -> Svf {
        let mut f = Svf::default();
        f.set(freq, q);
        f
    }

    pub fn set(&mut self, freq: f32, q: f32) {
        self.g = (PI * freq.clamp(10.0, SR * 0.47) / SR).tan();
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + self.g * (self.g + self.k));
    }

    /// Low, band and high outputs.
    pub fn run(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * (self.ic1 + self.g * v3);
        let v2 = self.ic2 + self.g * v1;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - self.k * v1 - v2)
    }

    pub fn low(&mut self, x: f32) -> f32 {
        self.run(x).0
    }

    /// The band output at unity gain in the middle.
    pub fn band(&mut self, x: f32) -> f32 {
        self.run(x).1 * self.k
    }

    pub fn high(&mut self, x: f32) -> f32 {
        self.run(x).2
    }
}

/// The correction that keeps a jump at phase 0 from folding back (`t` 0..1, `dt` the phase step).
fn blep(t: f32, dt: f32) -> f32 {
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

/// An oscillator with its phase in cycles.
#[derive(Clone)]
pub struct Osc(pub f32);

impl Osc {
    fn step(&mut self, f: f32) -> (f32, f32) {
        let (t, dt) = (self.0, f / SR);
        self.0 = (t + dt).fract();
        (t, dt)
    }

    pub fn sine(&mut self, f: f32) -> f32 {
        (self.step(f).0 * TAU).sin()
    }

    pub fn saw(&mut self, f: f32) -> f32 {
        let (t, dt) = self.step(f);
        2.0 * t - 1.0 - blep(t, dt)
    }

    pub fn pulse(&mut self, f: f32, width: f32) -> f32 {
        let (t, dt) = self.step(f);
        let up = if t < width { 1.0 } else { -1.0 };
        up + blep(t, dt) - blep((t + 1.0 - width).fract(), dt)
    }

    pub fn triangle(&mut self, f: f32) -> f32 {
        1.0 - 4.0 * (self.step(f).0 - 0.5).abs()
    }
}

/// A sum of decaying sines by rotation, for sounds of many partials.
pub struct Partial {
    re: f32,
    im: f32,
    c: f32,
    s: f32,
}

impl Partial {
    /// A partial at `f` that falls 60 dB in `t60` seconds, at `level`, starting at `phase` cycles.
    pub fn new(f: f32, t60: f32, level: f32, phase: f32) -> Partial {
        let w = TAU * f / SR;
        let k = (-6.9078 / (t60.max(1e-3) * SR)).exp();
        let p = phase * TAU;
        Partial { re: level * p.cos(), im: level * p.sin(), c: k * w.cos(), s: k * w.sin() }
    }

    /// Adds the partial to `out`.
    pub fn add(mut self, out: &mut [f32]) {
        for x in out {
            *x += self.im;
            (self.re, self.im) = (self.re * self.c - self.im * self.s, self.re * self.s + self.im * self.c);
            if self.re.abs() + self.im.abs() < 1e-7 {
                break;
            }
        }
    }
}

/// Stereo audio at [`RATE`].
#[derive(Clone, Default)]
pub struct Audio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Audio {
    pub fn silent(n: usize) -> Audio {
        Audio { l: vec![0.0; n], r: vec![0.0; n] }
    }

    pub fn mono(x: Vec<f32>) -> Audio {
        Audio { r: x.clone(), l: x }
    }

    pub fn len(&self) -> usize {
        self.l.len()
    }

    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }

    pub fn peak(&self) -> f32 {
        self.l.iter().chain(&self.r).fold(0.0, |p, x| p.max(x.abs()))
    }

    pub fn gain(&mut self, g: f32) {
        self.l.iter_mut().chain(&mut self.r).for_each(|x| *x *= g);
    }

    /// The loudest sample at `level`.
    pub fn normalize(&mut self, level: f32) {
        let p = self.peak();
        if p > 1e-9 {
            self.gain(level / p);
        }
    }

    /// Soft saturation by `drive`, unity for small signals.
    pub fn saturate(&mut self, drive: f32) {
        self.l.iter_mut().chain(&mut self.r).for_each(|x| *x = (*x * drive).tanh() / drive);
    }

    /// Brings the loudest sample to full level and squeezes the peaks by `drive`: a drum with less spike and more body.
    pub fn squeeze(&mut self, drive: f32) {
        self.normalize(1.0);
        self.saturate(drive);
    }

    /// Scales what differs between the sides (0: mono, 1: as it is).
    pub fn width(&mut self, w: f32) {
        for (l, r) in self.l.iter_mut().zip(&mut self.r) {
            let (m, s) = ((*l + *r) * 0.5, (*l - *r) * 0.5 * w);
            (*l, *r) = (m + s, m - s);
        }
    }

    /// Takes out what lies below `freq`: no sound carries an offset or rumble.
    pub fn low_cut(&mut self, freq: f32) {
        for x in [&mut self.l, &mut self.r] {
            let mut f = Svf::new(freq, 0.707);
            x.iter_mut().for_each(|v| *v = f.high(*v));
        }
    }

    /// The last `seconds` fade to nothing.
    pub fn fade_out(&mut self, seconds: f32) {
        let n = frames(seconds).min(self.len());
        let start = self.len() - n;
        for x in [&mut self.l, &mut self.r] {
            for (i, v) in x[start..].iter_mut().enumerate() {
                let g = 1.0 - (i + 1) as f32 / n as f32;
                *v *= g * g * (3.0 - 2.0 * g);
            }
        }
    }

    /// Mixes `o` in from frame `at`; what runs past the end comes in again at the start when `wrap` (a loop's tails).
    pub fn mix(&mut self, o: &Audio, at: usize, gain: f32, pan: f32, wrap: bool) {
        let n = self.len();
        let angle = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        let (gl, gr) = (gain * angle.cos() * 2f32.sqrt(), gain * angle.sin() * 2f32.sqrt());
        for i in 0..o.len() {
            let mut p = at + i;
            if p >= n {
                if !wrap {
                    break;
                }
                p %= n;
            }
            self.l[p] += o.l[i] * gl;
            self.r[p] += o.r[i] * gr;
        }
    }

    /// A sustained sound made to repeat without a click: the frames before `end` cross into those before `start`.
    pub fn cross_loop(&mut self, start: usize, end: usize, over: usize) {
        for x in [&mut self.l, &mut self.r] {
            for i in 0..over {
                let t = (i + 1) as f32 / over as f32;
                let (a, b) = (x[end - over + i], x[start - over + i]);
                x[end - over + i] = a * (1.0 - t).sqrt() + b * t.sqrt();
            }
        }
    }
}

/// A small room: four delays feeding each other, damped. `wet` is added to the dry sound, whose length grows by `tail`
/// seconds.
pub fn room(a: &Audio, size: f32, t60: f32, damp: f32, wet: f32, tail: f32) -> Audio {
    let n = a.len() + (tail * SR).round() as usize;
    let mut out = a.clone();
    out.l.resize(n, 0.0);
    out.r.resize(n, 0.0);
    let lens = [0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617].map(|t: f32| frames(t * size));
    let gains = lens.map(|d| (-6.9078 * d as f32 / (t60 * SR)).exp());
    let keep = (-TAU * damp / SR).exp();
    let mut lines = lens.map(|d| vec![0f32; d]);
    let (mut low, mut pos) = ([0f32; 6], [0usize; 6]);
    // Two short all-passes per side spread the first echoes.
    let mut ap = [113usize, 337, 131, 359].map(|d| (vec![0f32; d], 0usize));
    let mut diffuse = |x: f32, k: usize| {
        let mut x = x;
        for (buf, p) in &mut ap[k..k + 2] {
            let d = buf[*p];
            let v = x - 0.6 * d;
            buf[*p] = v;
            *p = (*p + 1) % buf.len();
            x = d + 0.6 * v;
        }
        x
    };
    for i in 0..n {
        let (il, ir) = if i < a.len() { (diffuse(a.l[i], 0), diffuse(a.r[i], 2)) } else { (diffuse(0.0, 0), diffuse(0.0, 2)) };
        let mut o = [0f32; 6];
        for k in 0..6 {
            low[k] += (1.0 - keep) * (lines[k][pos[k]] - low[k]);
            o[k] = low[k] * gains[k];
        }
        let sum = o.iter().sum::<f32>() / 3.0;
        for k in 0..6 {
            lines[k][pos[k]] = o[k] - sum + if k % 2 == 0 { il } else { ir };
            pos[k] = (pos[k] + 1) % lens[k];
        }
        out.l[i] += wet * (o[0] - o[2] + o[4]);
        out.r[i] += wet * (o[1] - o[3] + o[5]);
    }
    out
}

/// A plucked string: a delay as long as a period, with a loss filter, struck with filtered noise. `bright` 0..1 is the
/// pick's hardness, `t60` the fundamental's fall, `at` where along the string it is plucked.
pub fn string(f: f32, seconds: f32, t60: f32, bright: f32, at: f32, rng: &mut Rng) -> Vec<f32> {
    let n = frames(seconds);
    let period = SR / f;
    // The loss filter `(1-s) x + s x[-1]` delays by `s` samples at low frequencies.
    let s = 0.5 - 0.42 * bright;
    let len = (period - s).floor().max(2.0) as usize;
    let frac = period - s - len as f32;
    // First-order all-pass for the part of a sample left.
    let c = (1.0 - frac) / (1.0 + frac);
    let g = (-6.9078 / (t60 * f)).exp();
    let mut line = vec![0f32; len];
    let mut lp = Svf::new(400.0 + 9000.0 * bright * bright, 0.6);
    let mut noise: Vec<f32> = (0..len).map(|_| rng.bi()).collect();
    for _ in 0..2 {
        noise.iter_mut().for_each(|x| *x = lp.low(*x));
    }
    let shift = ((len as f32 * at) as usize).clamp(1, len);
    for i in 0..len {
        line[i] = noise[i] - noise[(i + len - shift) % len];
    }
    let mean = line.iter().sum::<f32>() / len as f32;
    line.iter_mut().for_each(|x| *x -= mean);
    let (mut p, mut x1, mut ax, mut ay) = (0, 0f32, 0f32, 0f32);
    (0..n)
        .map(|_| {
            let x = line[p];
            let y = g * ((1.0 - s) * x + s * x1);
            x1 = x;
            let a = c * (y - ay) + ax;
            (ax, ay) = (y, a);
            line[p] = a;
            p = (p + 1) % len;
            x
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frequency of `x` by counting where it rises through zero.
    fn pitch(x: &[f32], near: f32) -> f32 {
        let (mut a, mut b) = (Svf::new(near * 1.1, 0.8), Svf::new(near * 1.1, 0.8));
        let y: Vec<f32> = x.iter().map(|v| b.low(a.low(*v))).collect();
        let up: Vec<f32> = y.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f32 - w[0] / (w[1] - w[0])).collect();
        SR * (up.len() - 1) as f32 / (up[up.len() - 1] - up[0])
    }

    #[test]
    fn a_plucked_string_is_in_tune() {
        for (key, bright) in [(40.0, 0.3), (52.0, 0.6), (64.0, 0.9)] {
            let f = hz(key);
            let x = string(f, 2.0, 3.0, bright, 0.2, &mut Rng::new(3));
            let cents = 1200.0 * (pitch(&x[SR as usize / 2..], f) / f).log2();
            assert!(cents.abs() < 4.0, "key {key}: {cents} cents");
        }
    }

    #[test]
    fn a_room_dies_away() {
        let mut a = Audio::silent(100);
        a.l[0] = 1.0;
        let r = room(&a, 1.0, 0.6, 5000.0, 1.0, 2.0);
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        assert!(energy(&r.r[2000..20000]) > 1e-3, "it echoes on the other side too");
        assert!(energy(&r.l[80000..]) < 1e-5 * energy(&r.l));
    }

    #[test]
    fn loop_ends_meet() {
        let mut o = Osc(0.0);
        let mut a = Audio::mono((0..20000).map(|_| o.saw(110.7) * 0.5).collect());
        let next = a.l[8000 - 1];
        a.cross_loop(8000, 18000, 4000);
        assert!((a.l[17999] - next).abs() < 1e-3);
    }
}
