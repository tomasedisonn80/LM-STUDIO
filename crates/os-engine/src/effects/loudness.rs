// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's mastering limiters (Lemon Loudness and Lemon Quick Loudness): a clean look-ahead limiter that lets
//! the emphasised part of a peak through, a shaper that rounds that part off, and a last limiter for what is left
//! between the samples.
//!
//! The stages, the four modes, the ten steps of hardness and the switches follow Image-Line's public manual pages of
//! Emphasis and Emphasizer. The curves, times and the way the adaptive modes read a sound are Lemon Studio's own.

use std::collections::VecDeque;

use super::knob::*;
use super::loudness_meter::LoudnessMeter;
use super::oversample::Oversampler;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const INPUT: usize = 0;
pub const MODE: usize = 1;
pub const EMPHASIS: usize = 2;
pub const ENVELOPE: usize = 3;
pub const HARDNESS: usize = 4;
pub const LINK: usize = 5;
pub const MID_SIDE: usize = 6;
pub const OUTPUT: usize = 7;
pub const DC: usize = 8;
pub const INSTANT: usize = 9;
pub const TRUE_PEAK: usize = 10;
pub const OVERSAMPLING: usize = 11;
pub const MATCH: usize = 12;
pub const DELTA: usize = 13;
pub const BYPASS: usize = 14;
pub const PARAMS: usize = 15;

pub const KNOBS: [Knob; PARAMS] = [
    knob("input", "Input gain", "INPUT", (-240, 480), 0, DB),
    choice("mode", "Emphasis mode", "MODE", &["Versatile", "Loud", "Transient", "Steady"], 0),
    percent("emphasis", "Emphasis amount", "EMPHASIS", 500),
    knob("envelope", "Envelope order", "ENVELOPE", (1, 4), 2, Unit::Linear(1.0, 0, "")),
    knob("hardness", "Hardness", "HARDNESS", (0, 9), 4, Unit::Linear(1.0, 0, "")),
    percent("link", "Linking", "LINK", 1000),
    switch("mid-side", "Mid/side", "MID/SIDE", 0),
    knob("output", "Output ceiling", "OUTPUT", (-240, 0), 0, DB),
    switch("dc-block", "DC block", "DC BLOCK", 0),
    switch("instant", "Instant recovery", "INSTANT", 0),
    switch("true-peak", "True peak", "TRUE PEAK", 1),
    choice("oversampling", "Oversampling", "OVERSAMPLE", &["Off", "2x", "4x", "8x", "16x"], 0),
    switch("match", "Level matching", "MATCH", 0),
    switch("delta", "Delta", "DELTA", 0),
    switch("bypass", "Bypass", "BYPASS", 0),
];

pub const QUICK_PARAMS: usize = 6;
/// The smaller one's settings.
pub const QUICK_KNOBS: [Knob; QUICK_PARAMS] = [
    knob("input", "Input gain", "INPUT", (-240, 480), 0, DB),
    percent("emphasis", "Emphasis", "EMPHASIS", 300),
    knob("output", "Output gain", "OUTPUT", (0, 1000), 1000, Unit::Curve(output_db, "dB")),
    choice("clipping", "Clipping", "CLIPPING", &["Soft", "Hard"], 0),
    switch("match", "Level matching", "MATCH", 0),
    switch("bypass", "Bypass", "BYPASS", 0),
];

/// From silence (shown as -96 dB) to nothing taken away.
fn output_db(x: f64) -> f64 {
    if x <= 0.0 { -96.0 } else { (40.0 * x.log10()).max(-96.0) }
}

/// The smaller one's settings as the larger one's.
fn quick(v: &[i32]) -> [f32; PARAMS] {
    let q = values(&QUICK_KNOBS, v);
    let mut out = values(&KNOBS, &starts(&KNOBS));
    // Without emphasis the shaper does nothing.
    out[HARDNESS] = if q[1] == 0.0 { 0.0 } else { 3.0 + 6.0 * q[3] };
    (out[INPUT], out[MODE], out[EMPHASIS], out[OUTPUT], out[MATCH], out[BYPASS], out[TRUE_PEAK]) = (q[0], 3.0, q[1], q[2], q[4], q[5], 0.0);
    out
}

/// A limiter's gain, worked out ahead: the least gain needed over the look-ahead, let go slowly, drawn out by moving
/// averages, so that it is always there in time.
struct Ahead {
    frames: usize,
    need: VecDeque<(u64, f32)>,
    now: u64,
    fast: f32,
    slow: f32,
    averages: Vec<Average>,
}

struct Average {
    buf: Vec<f32>,
    at: usize,
    sum: f64,
}

impl Ahead {
    fn new(frames: usize, order: usize) -> Ahead {
        let order = order.clamp(1, 4);
        // Averages of `n` values are late by `n - 1`: together, exactly the look-ahead.
        let averages = (0..order)
            .map(|k| {
                let n = (frames * (k + 1) / order - frames * k / order) + 1;
                Average { buf: vec![1.0; n], at: 0, sum: n as f64 }
            })
            .collect();
        Ahead { frames, need: VecDeque::with_capacity(frames + 2), now: 0, fast: 1.0, slow: 1.0, averages }
    }

    #[inline]
    fn next(&mut self, need: f32, fast: f32, slow: f32) -> f32 {
        self.now += 1;
        while self.need.back().is_some_and(|n| n.1 >= need) {
            self.need.pop_back();
        }
        self.need.push_back((self.now, need));
        while self.need.front().is_some_and(|n| n.0 + (self.frames as u64) < self.now) {
            self.need.pop_front();
        }
        let least = self.need.front().map_or(1.0, |n| n.1);
        self.fast = least.min(self.fast + (least - self.fast) * fast);
        // The slow one only sinks to what lasts.
        self.slow += (least - self.slow) * if least < self.slow { slow * 4.0 } else { slow };
        let mut g = self.fast.min(self.slow.max(least * 0.7));
        g = g.min(least);
        for a in &mut self.averages {
            a.sum += f64::from(g) - f64::from(a.buf[a.at]);
            a.buf[a.at] = g;
            a.at = (a.at + 1) % a.buf.len();
            g = (a.sum / a.buf.len() as f64) as f32;
        }
        g
    }
}

/// The shaper: straight up to a knee that hardness moves out, then bent to reach the ceiling (or cut off by it).
pub fn shape(x: f32, hardness: f32) -> f32 {
    let knee = 0.25 + 0.75 * (hardness / 9.0).clamp(0.0, 1.0);
    let a = x.abs();
    if knee >= 0.999 {
        return x.clamp(-1.0, 1.0);
    }
    if a <= knee { x } else { (knee + (1.0 - knee) * ((a - knee) / (1.0 - knee)).tanh()).copysign(x) }
}

/// The most the emphasis lets through to the shaper, in dB.
const MOST: f32 = 9.0;

pub struct Loudness {
    rate: f32,
    v: [f32; PARAMS],
    ints: Vec<i32>,
    /// The smaller one: a shorter look-ahead and its own settings.
    quick: bool,
    first: [Ahead; 2],
    last: Ahead,
    lines: [Line; 2],
    after: [Line; 2],
    dry: [Line; 2],
    frames: [usize; 2],
    dc: [Pole; 2],
    over: [Oversampler; 2],
    emphasis: Pole,
    quicker: Pole,
    level: Pole,
    square: Pole,
    peak: Pole,
    /// Mean squares in and out, for the level matching.
    means: [Pole; 2],
    input: Glide,
    output: Glide,
    active: Glide,
    meter: LoudnessMeter,
    meters: [f32; 4],
}

impl Loudness {
    pub fn new(rate: u32, v: &[i32]) -> Loudness {
        Loudness::make(rate, v, false)
    }

    pub fn quick(rate: u32, v: &[i32]) -> Loudness {
        Loudness::make(rate, v, true)
    }

    fn make(rate: u32, ints: &[i32], is_quick: bool) -> Loudness {
        let v = if is_quick { quick(ints) } else { values(&KNOBS, ints) };
        let r = rate as f32;
        // 2 ms in all for the smaller one (manual), 5 for the other.
        let frames = if is_quick { [(0.0015 * r) as usize, (0.0005 * r) as usize] } else { [(0.004 * r) as usize, (0.001 * r) as usize] };
        let order = v[ENVELOPE] as usize;
        let line = |n: usize| std::array::from_fn(|_| Line::new(n + 8));
        let mut l = Loudness {
            rate: r,
            v,
            ints: ints[..if is_quick { QUICK_PARAMS } else { PARAMS }].to_vec(),
            quick: is_quick,
            first: std::array::from_fn(|_| Ahead::new(frames[0], order)),
            last: Ahead::new(frames[1], 1),
            lines: line(frames[0]),
            after: line(frames[1]),
            dry: line(frames[0] + frames[1]),
            frames,
            dc: Default::default(),
            over: Default::default(),
            emphasis: Pole(0.0),
            quicker: Pole(0.0),
            level: Pole(0.0),
            square: Pole(0.0),
            peak: Pole(0.0),
            means: Default::default(),
            input: Glide::new(rate, 1.0),
            output: Glide::new(rate, 1.0),
            active: Glide::new(rate, 1.0),
            meter: LoudnessMeter::new(rate),
            meters: [0.0; 4],
        };
        l.derive();
        l.input.end();
        l.output.end();
        l.active.end();
        l
    }

    fn derive(&mut self) {
        let v = &self.v;
        self.input.set(gain(v[INPUT]));
        self.output.set(if v[OUTPUT] <= -95.0 { 0.0 } else { gain(v[OUTPUT]) });
        self.active.set(1.0 - v[BYPASS]);
    }

    /// How many dB of the peaks the shaper gets, for the mode and the sound.
    #[inline]
    fn emphasised(&mut self, peak: f32) -> f32 {
        let (v, rate) = (&self.v, self.rate);
        let amount = v[EMPHASIS] / 100.0;
        let want = match v[MODE] as i32 {
            m @ (0 | 1) => {
                // Lively sounds hide what steady ones would show.
                let held = self.peak.follow(peak, 1.0, settle(0.3, rate));
                let mean = self.square.low(peak * peak, settle(0.3, rate));
                let crest = 20.0 * (held / (mean.sqrt() + 1e-6)).max(1.0).log10();
                let lively = ((crest - 3.0) / 9.0).clamp(0.0, 1.0);
                if m == 0 { 0.7 * lively } else { 0.6 + 0.4 * lively }
            }
            2 => {
                let fast = self.quicker.follow(peak, settle(0.0005, rate), settle(0.02, rate));
                let slow = self.level.low(peak, settle(0.06 + 0.2 * amount, rate));
                amount * (2.0 * (fast - slow) / (fast + 1e-6)).clamp(0.0, 1.0)
            }
            _ => amount,
        };
        let e = self.emphasis.follow(want, settle(0.002, rate), settle(0.05, rate));
        if v[HARDNESS] < 0.5 { 0.0 } else { e * MOST }
    }

    /// One frame: the output, and the reductions of the clean stage and of the other two in dB.
    #[inline]
    fn frame(&mut self, l: &mut f32, r: &mut f32) {
        let rate = self.rate;
        let mut x = [*l, *r];
        for c in 0..2 {
            self.dry[c].write(x[c]);
        }
        let dry: [f32; 2] = std::array::from_fn(|c| self.dry[c].back(self.frames[0] + self.frames[1]));
        if self.v[DC] > 0.5 {
            let k = pole(5.0, rate);
            x = std::array::from_fn(|c| self.dc[c].high(x[c], k));
        }
        let g = self.input.next();
        x = x.map(|x| x * g);
        let ms = self.v[MID_SIDE] > 0.5;
        if ms {
            x = [0.5 * (x[0] + x[1]), 0.5 * (x[0] - x[1])];
        }
        for c in 0..2 {
            self.lines[c].write(x[c]);
        }
        let mut peaks = x.map(f32::abs);
        if ms {
            // Either may use the whole height: together they must not pass it.
            let sum = peaks[0] + peaks[1];
            peaks = std::array::from_fn(|c| peaks[c].max(sum * 0.5));
        }
        let top = peaks[0].max(peaks[1]);
        let e = self.emphasised(top);
        let ceiling = gain(e);
        let link = self.v[LINK] / 100.0;
        // Let go in 40 ms and 400 ms, or nearly at once.
        let (fast, slow) = if self.v[INSTANT] > 0.5 { (settle(0.003, rate), 1.0) } else { (settle(0.04, rate), settle(0.4, rate)) };
        let mut clean = 1.0f32;
        let doublings = self.v[OVERSAMPLING] as usize;
        let hardness = self.v[HARDNESS];
        let mut y = [0.0; 2];
        for c in 0..2 {
            let peak = peaks[c] + (top - peaks[c]) * link;
            let g = self.first[c].next((ceiling / peak.max(1e-6)).min(1.0), fast, slow);
            clean = clean.min(g);
            let x = self.lines[c].back(self.frames[0]) * g;
            // Without emphasis the shaper has nothing to do.
            y[c] = if e < 0.01 { x } else { self.over[c].next(x, doublings, &mut |x| shape(x, hardness)) };
        }
        if ms {
            y = [y[0] + y[1], y[0] - y[1]];
        }
        for c in 0..2 {
            self.after[c].write(y[c]);
        }
        let mut peak = y[0].abs().max(y[1].abs());
        if self.v[TRUE_PEAK] > 0.5 {
            // The curve between the last frames, at quarters.
            for line in &self.after {
                for q in [0.75, 1.0, 1.25, 1.5, 1.75] {
                    peak = peak.max(line.read(q).abs() * 1.02);
                }
            }
        }
        let g = self.last.next((1.0 / peak.max(1e-6)).min(1.0), settle(0.03, rate), 1.0);
        let y: [f32; 2] = std::array::from_fn(|c| (self.after[c].back(self.frames[1]) * g).clamp(-1.0, 1.0));

        let slow = settle(0.5, rate);
        let before = self.means[0].low(dry[0] * dry[0] + dry[1] * dry[1], slow);
        let after = self.means[1].low(y[0] * y[0] + y[1] * y[1], slow);
        let matched = if self.v[MATCH] < 0.5 {
            1.0
        } else if self.quick {
            gain(-self.v[INPUT])
        } else {
            ((before + 1e-9) / (after + 1e-9)).sqrt().clamp(0.01, 4.0)
        };
        let (up, on) = (self.output.next(), self.active.next());
        let out: [f32; 2] = std::array::from_fn(|c| {
            let y = y[c] * matched * up;
            if self.v[DELTA] > 0.5 {
                let y = if self.v[MATCH] > 0.5 { y } else { y * gain(-self.v[INPUT]) };
                return dry[c] - y;
            }
            dry[c] + (y - dry[c]) * on
        });
        self.meter.hear(out[0], out[1]);
        let fall = 1.0 - 1.0 / (0.2 * rate);
        let m = &mut self.meters;
        m[0] = (m[0] * fall).max(-20.0 * clean.max(1e-6).log10());
        m[1] = (m[1] * fall).max(-20.0 * g.max(1e-6).log10());
        m[2] = (m[2] * fall).max(out[0].abs());
        m[3] = (m[3] * fall).max(out[1].abs());
        (*l, *r) = (out[0], out[1]);
    }
}

impl Planar for Loudness {
    fn set(&mut self, v: &[i32]) {
        let n = self.ints.len();
        if v[..n] != self.ints[..] {
            let order = self.v[ENVELOPE];
            self.ints.copy_from_slice(&v[..n]);
            self.v = if self.quick { quick(v) } else { values(&KNOBS, v) };
            if self.v[ENVELOPE] != order {
                self.first = std::array::from_fn(|_| Ahead::new(self.frames[0], self.v[ENVELOPE] as usize));
            }
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = Loudness::make(rate, &self.ints, self.quick);
    }
    fn reset(&mut self) {
        *self = Loudness::make(self.rate as u32, &self.ints, self.quick);
    }
    fn latency(&self) -> usize {
        self.frames[0] + self.frames[1]
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            self.frame(l, r);
        }
    }
    /// The two reductions, the output peaks and the loudness: momentary, short term and integrated.
    fn show(&self, values: &mut [f32]) {
        values[..4].copy_from_slice(&self.meters);
        values[4..7].copy_from_slice(&[self.meter.momentary(), self.meter.short_term(), self.meter.integrated()]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> Loudness {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        Loudness::new(RATE, &v)
    }

    /// Bursts of a tone, some far over full scale.
    fn bursts() -> Vec<f32> {
        sine(440.0, 1.0, 96000).iter().enumerate().map(|(i, x)| x * [0.2, 3.0, 0.6, 1.5][i / 3000 % 4]).collect()
    }

    #[test]
    fn nothing_passes_the_ceiling_in_any_mode() {
        let x = bursts();
        for mode in 0..4 {
            for (hard, ms, over, link) in [(0, 0, 0, 1000), (4, 0, 1, 0), (9, 1, 0, 1000), (9, 0, 4, 300)] {
                let mut p = with(&[(MODE, mode), (EMPHASIS, 1000), (HARDNESS, hard), (MID_SIDE, ms), (OVERSAMPLING, over), (LINK, link), (OUTPUT, -10)]);
                let half: Vec<f32> = x.iter().map(|x| -0.4 * x).collect();
                let (l, r) = run(&mut p, &x, &half);
                let top = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(top <= gain(-1.0) + 1e-5 && top > 0.5, "{mode} {hard} {top}");
            }
        }
    }

    #[test]
    fn below_the_ceiling_it_is_a_delay() {
        let x = sine(440.0, 0.2, 24000);
        for mut p in [with(&[(TRUE_PEAK, 0)]), Loudness::quick(RATE, &starts(&QUICK_KNOBS))] {
            let n = p.latency();
            let (l, _) = run(&mut p, &x, &x);
            assert!((n..24000).all(|i| (l[i] - x[i - n]).abs() < 1e-4));
        }
        assert_eq!(Loudness::quick(RATE, &starts(&QUICK_KNOBS)).latency(), 96);
    }

    #[test]
    fn hardness_and_emphasis_add_overtones_and_loudness() {
        let made = |set: &[(usize, i32)]| {
            let mut p = with(set);
            let x = sine(500.0, 2.0, 48000);
            let (l, _) = run(&mut p, &x, &x);
            (level(&l[24000..], 1500.0), level(&l[24000..], 500.0))
        };
        let clean = made(&[(MODE, 3), (EMPHASIS, 1000), (HARDNESS, 0), (INSTANT, 1)]);
        let hard = made(&[(MODE, 3), (EMPHASIS, 1000), (HARDNESS, 9), (INSTANT, 1)]);
        assert!(clean.0 < 0.02 && hard.0 > 0.1 && hard.1 > clean.1, "{clean:?} {hard:?}");
        assert_eq!(shape(0.9, 9.0), 0.9);
        assert!(shape(0.9, 2.0) < 0.9 && shape(50.0, 2.0) <= 1.0);
    }

    #[test]
    fn matching_keeps_the_level() {
        let x = sine(500.0, 0.1, 240_000);
        let (l, _) = run(&mut with(&[(INPUT, 120), (MATCH, 1)]), &x, &x);
        assert!((level(&l[200_000..], 500.0) - 0.1).abs() < 0.005);
    }
}
