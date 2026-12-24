// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's bank of eight delays (Lemon Delay Bank), each with two filters, a feedback path, grains and a feed
//! into the next one.
//!
//! The controls and the order of the parts follow Image-Line's public manual page of Fruity Delay Bank, and the names
//! and ranges of the settings the open-source converter DawVert. The curves behind the filters' knobs, the length of a
//! unit of time (a 480th of a step) and what the global feedback does (it scales every bank's) are inferred.

use std::f32::consts::PI;

use super::blood_overdrive::{Svf, SvfAt};
use super::knob::*;
use super::oversample::Oversampler;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const BANKS: usize = 8;
pub const DRY: usize = 0;
pub const WET: usize = 1;
pub const IN: usize = 2;
pub const FEEDBACK: usize = 3;
pub const OVERSAMPLE: usize = 4;
/// The settings before the banks'.
pub const GLOBAL: usize = 5;

/// A bank's settings, from its first one.
pub const ON: usize = 0;
pub const PAN: usize = 1;
pub const VOLUME: usize = 2;
pub const TYPE: usize = 3;
pub const SLOPE: usize = 4;
pub const GAIN: usize = 5;
pub const CUTOFF: usize = 6;
pub const RESONANCE: usize = 7;
pub const POST: usize = 8;
pub const MODE: usize = 9;
pub const LEAVE: usize = 10;
pub const TEMPO: usize = 11;
pub const TIME: usize = 12;
pub const OFFSET: usize = 13;
pub const SEPARATION: usize = 14;
pub const FB_PAN: usize = 15;
pub const FB_VOLUME: usize = 16;
pub const FB_TYPE: usize = 17;
pub const FB_SLOPE: usize = 18;
pub const FB_GAIN: usize = 19;
pub const FB_CUTOFF: usize = 20;
pub const FB_RESONANCE: usize = 21;
pub const DIVISION: usize = 22;
pub const SHAPE: usize = 23;
pub const OUT_PAN: usize = 24;
pub const OUT_VOLUME: usize = 25;
pub const NEXT: usize = 26;
pub const PER_BANK: usize = 27;
pub const PARAMS: usize = GLOBAL + BANKS * PER_BANK;

/// Setting `k` of bank `b`.
pub const fn of(b: usize, k: usize) -> usize {
    GLOBAL + b * PER_BANK + k
}

pub const TYPES: &[&str] = &["Off", "Low pass", "Band pass", "Notch", "High pass", "Low shelf", "Peaking", "High shelf"];
const SLOPES: &[&str] = &["12 dB", "24 dB", "36 dB"];
const LEVEL: Unit = Unit::Linear(100.0 / 128.0, 1, "%");
/// A pan or a balance, 64 in the middle.
const SIDES: Unit = Unit::Curve(|x| 200.0 * x - 100.0, "%");
const OFFSETS: Unit = Unit::Curve(|x| 100.0 * x - 50.0, "%");
const HZ: Unit = Unit::Log(20.0, 20000.0, "Hz");
const SHARE: Unit = Unit::Linear(100.0 / 65536.0, 2, "%");

macro_rules! bank {
    ($n:literal, $on:literal) => {
        [
            switch(concat!("on", $n), concat!("Bank ", $n, " on"), "BANK", $on),
            knob(concat!("pan", $n), concat!("Bank ", $n, " pan"), "PAN", (0, 128), 64, SIDES),
            knob(concat!("vol", $n), concat!("Bank ", $n, " volume"), "VOL", (0, 160), 128, LEVEL),
            choice(concat!("type", $n), concat!("Bank ", $n, " filter"), "FILTER", TYPES, 0),
            choice(concat!("slope", $n), concat!("Bank ", $n, " filter slope"), "SLOPE", SLOPES, 0),
            knob(concat!("gain", $n), concat!("Bank ", $n, " filter gain"), "GAIN", (0, 256), 128, LEVEL),
            knob(concat!("cut", $n), concat!("Bank ", $n, " cutoff"), "CUT", (0, 65536), 65536, HZ),
            knob(concat!("res", $n), concat!("Bank ", $n, " resonance"), "RES", (0, 65536), 0, SHARE),
            choice(concat!("post", $n), concat!("Bank ", $n, " filter place"), "PLACE", &["Pre", "Post"], 0),
            choice(concat!("mode", $n), concat!("Bank ", $n, " feedback mode"), "MODE", &["Off", "Inv", "Norm", "P.Pong"], 2),
            choice(concat!("leave", $n), concat!("Bank ", $n, " first echo"), "1ST ECHO", &["Process", "Leave"], 0),
            switch(concat!("tempo", $n), concat!("Bank ", $n, " tempo sync"), "TEMPO", 1),
            knob(concat!("time", $n), concat!("Bank ", $n, " time"), "TIME", (0, 7680), 1440, Unit::Linear(1.0 / 480.0, 3, " steps")),
            knob(concat!("ofs", $n), concat!("Bank ", $n, " stereo offset"), "OFS", (0, 512), 256, OFFSETS),
            knob(concat!("sep", $n), concat!("Bank ", $n, " separation"), "SEP", (0, 128), 64, SIDES),
            knob(concat!("fbpan", $n), concat!("Bank ", $n, " feedback pan"), "PAN", (0, 128), 64, SIDES),
            knob(concat!("fbvol", $n), concat!("Bank ", $n, " feedback volume"), "VOL", (0, 128), 64, LEVEL),
            choice(concat!("fbtype", $n), concat!("Bank ", $n, " feedback filter"), "FILTER", TYPES, 0),
            choice(concat!("fbslope", $n), concat!("Bank ", $n, " feedback filter slope"), "SLOPE", SLOPES, 0),
            knob(concat!("fbgain", $n), concat!("Bank ", $n, " feedback filter gain"), "GAIN", (0, 256), 128, LEVEL),
            knob(concat!("fbcut", $n), concat!("Bank ", $n, " feedback cutoff"), "CUT", (0, 65536), 65536, HZ),
            knob(concat!("fbres", $n), concat!("Bank ", $n, " feedback resonance"), "RES", (0, 65536), 0, SHARE),
            knob(concat!("div", $n), concat!("Bank ", $n, " grain division"), "DIV", (0, 4096), 0, Unit::Curve(|x| 64.0 * x, "")),
            knob(concat!("sh", $n), concat!("Bank ", $n, " grain shape"), "SH", (0, 128), 64, LEVEL),
            knob(concat!("outpan", $n), concat!("Bank ", $n, " output pan"), "PAN", (0, 128), 64, SIDES),
            knob(concat!("outvol", $n), concat!("Bank ", $n, " output volume"), "VOL", (-160, 160), 128, LEVEL),
            knob(concat!("next", $n), concat!("Bank ", $n, " to the next bank"), "NEXT", (-160, 160), 0, LEVEL),
        ]
    };
}

const LISTS: [[Knob; PER_BANK]; BANKS] =
    [bank!("1", 1), bank!("2", 0), bank!("3", 0), bank!("4", 0), bank!("5", 0), bank!("6", 0), bank!("7", 0), bank!("8", 0)];

pub const KNOBS: [Knob; PARAMS] = {
    let mut all = [knob("dry", "Dry", "DRY", (0, 128), 128, LEVEL); PARAMS];
    all[WET] = knob("wet", "Wet", "WET", (0, 128), 128, LEVEL);
    all[IN] = knob("in", "Input volume", "IN", (0, 128), 128, LEVEL);
    all[FEEDBACK] = knob("fb", "Global feedback", "FB", (0, 128), 128, LEVEL);
    all[OVERSAMPLE] = switch("oversample", "Oversampling", "2X", 0);
    let mut k = 0;
    while k < BANKS * PER_BANK {
        all[GLOBAL + k] = LISTS[k / PER_BANK][k % PER_BANK];
        k += 1;
    }
    all
};

/// The longest delay, in seconds.
const MOST: f32 = 6.0;

/// A filter of a bank, of up to three stages.
#[derive(Clone, Copy, Default)]
struct Shape {
    kind: usize,
    stages: usize,
    gain: f32,
    /// How much of the part a shelf or a peak raises is added.
    boost: f32,
    at: [SvfAt; 2],
}

impl Shape {
    fn new(kind: f32, slope: f32, level: f32, hz: f32, resonance: f32, rate: f32) -> Shape {
        let shelf = kind > 4.5;
        let q = if shelf { 0.8 } else { 0.5 * 40f32.powf(resonance / 100.0) };
        let stages = slope as usize + 1;
        Shape {
            kind: kind as usize,
            stages,
            gain: level / 100.0,
            // A shelf's and a peak's boost: up to 24 dB over all the stages.
            boost: gain(resonance * 0.24 / stages as f32) - 1.0,
            at: [SvfAt::new(hz, 1.0 / q, rate), SvfAt::new(hz, 1.4, rate)],
        }
    }

    #[inline]
    fn next(&self, x: f32, f: &mut Filter, doublings: usize) -> f32 {
        if self.kind == 0 {
            return x;
        }
        let Filter { stages, over } = f;
        over.next(x * self.gain, doublings, &mut |mut x| {
            for (k, s) in stages.iter_mut().enumerate().take(self.stages) {
                let (low, band) = s.next(x, &self.at[k.min(1)]);
                x = match self.kind {
                    1 => low,
                    2 => band,
                    3 => x - band,
                    4 => x - low - band,
                    5 => x + self.boost * low,
                    6 => x + self.boost * band,
                    _ => x + self.boost * (x - low - band),
                };
            }
            x
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Filter {
    stages: [Svf; 3],
    over: Oversampler,
}

#[derive(Clone)]
struct Bank {
    lines: [Line; 2],
    filters: [Filter; 2],
    loops: [Filter; 2],
    length: [f32; 2],
    shape: Shape,
    loop_shape: Shape,
    grain: f32,
    pan: [Glide; 2],
    out: [Glide; 2],
    next: Glide,
    feedback: [Glide; 2],
}

pub struct DelayBank {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    bpm: f64,
    banks: Vec<Bank>,
    dry: Glide,
    wet: Glide,
    input: Glide,
}

/// The two sides' gains of a pan in percent: the side it leaves falls.
fn panned(pan: f32, level: f32) -> [f32; 2] {
    [level * (1.0 - pan / 100.0).min(1.0), level * (1.0 + pan / 100.0).min(1.0)]
}

impl DelayBank {
    pub fn new(rate: u32, v: &[i32]) -> DelayBank {
        let r = rate as f32;
        let g = Glide::new(rate, 0.0);
        let bank = Bank {
            lines: std::array::from_fn(|_| Line::new((MOST * r) as usize)),
            filters: Default::default(),
            loops: Default::default(),
            length: [-1.0; 2],
            shape: Shape::default(),
            loop_shape: Shape::default(),
            grain: 0.0,
            pan: [g; 2],
            out: [g; 2],
            next: g,
            feedback: [g; 2],
        };
        let mut d = DelayBank {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            bpm: 120.0,
            banks: vec![bank; BANKS],
            dry: g,
            wet: g,
            input: g,
        };
        d.derive();
        d.land();
        d
    }

    fn land(&mut self) {
        [&mut self.dry, &mut self.wet, &mut self.input].into_iter().for_each(Glide::end);
        for b in &mut self.banks {
            b.pan.iter_mut().chain(&mut b.out).chain(&mut b.feedback).chain([&mut b.next]).for_each(Glide::end);
        }
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = &self.v;
        self.dry.set(v[DRY] / 100.0);
        self.wet.set(v[WET] / 100.0);
        self.input.set(v[IN] / 100.0);
        let rate = self.rate * if v[OVERSAMPLE] > 0.5 { 2.0 } else { 1.0 };
        for (b, bank) in self.banks.iter_mut().enumerate() {
            let v = &self.v[of(b, 0)..of(b + 1, 0)];
            bank.shape = Shape::new(v[TYPE], v[SLOPE], v[GAIN], v[CUTOFF], v[RESONANCE], rate);
            bank.loop_shape = Shape::new(v[FB_TYPE], v[FB_SLOPE], v[FB_GAIN], v[FB_CUTOFF], v[FB_RESONANCE], rate);
            let back = if v[MODE] < 0.5 { 0.0 } else { v[FB_VOLUME] / 100.0 * self.v[FEEDBACK] / 100.0 };
            let sides = [panned(v[PAN], v[VOLUME] / 100.0), panned(v[OUT_PAN], v[OUT_VOLUME] / 100.0), panned(v[FB_PAN], back)];
            for side in 0..2 {
                bank.pan[side].set(sides[0][side]);
                bank.out[side].set(sides[1][side]);
                bank.feedback[side].set(sides[2][side]);
            }
            bank.next.set(if b + 1 < BANKS { v[NEXT] / 100.0 } else { 0.0 });
        }
    }

    /// The delay of bank `b`'s sides in frames.
    fn times(&self, b: usize) -> [f32; 2] {
        let v = &self.v[of(b, 0)..];
        let bpm = if v[TEMPO] > 0.5 { self.bpm.max(1.0) } else { 120.0 };
        let base = (f64::from(v[TIME]) * 15.0 / bpm) as f32 * self.rate;
        let apart = v[OFFSET] / 100.0;
        // Down, the left is late; up, the right.
        [base * (1.0 + (-apart).max(0.0)), base * (1.0 + apart.max(0.0))].map(|t| t.clamp(1.0, MOST * self.rate))
    }
}

impl Planar for DelayBank {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        let bpm = self.bpm;
        *self = DelayBank::new(rate, &self.ints);
        self.bpm = bpm;
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate as u32);
    }
    fn set_tempo(&mut self, bpm: f64) {
        self.bpm = bpm;
    }
    fn hold(&self) -> f32 {
        let one = |b: usize| {
            let v = &self.v[of(b, 0)..];
            if v[ON] < 0.5 {
                return 0.0;
            }
            let t = self.times(b);
            let back = if v[MODE] < 0.5 { 0.0 } else { v[FB_VOLUME] * self.v[FEEDBACK] / 1e4 };
            let turns = if back > 0.001 { 6.9 / -back.min(0.995).ln() } else { 0.0 };
            t[0].max(t[1]) / self.rate * (1.0 + turns)
        };
        1.0 + (0..BANKS).map(one).sum::<f32>()
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let times: [_; BANKS] = std::array::from_fn(|b| self.times(b));
        let doublings = usize::from(self.v[OVERSAMPLE] > 0.5);
        let slide = settle(0.08, self.rate);
        for (l, r) in left.iter_mut().zip(right) {
            let (dry, wet, input) = (self.dry.next(), self.wet.next(), self.input.next());
            let source = [*l * input, *r * input];
            let mut out = [0.0; 2];
            let mut fed = [0.0; 2];
            for (b, bank) in self.banks.iter_mut().enumerate() {
                let v = &self.v[of(b, 0)..of(b + 1, 0)];
                if v[ON] < 0.5 {
                    fed = [0.0; 2];
                    continue;
                }
                let mut x: [f32; 2] = std::array::from_fn(|s| (source[s] + fed[s]) * bank.pan[s].next());
                if v[POST] < 0.5 {
                    x = std::array::from_fn(|s| bank.shape.next(x[s], &mut bank.filters[s], doublings));
                }
                let mut y: [f32; 2] = std::array::from_fn(|s| {
                    let length = &mut bank.length[s];
                    *length = if *length < 0.0 { times[b][s] } else { *length + (times[b][s] - *length) * slide };
                    // The line is written after it is read, which is a frame.
                    bank.lines[s].read(*length - 1.0)
                });
                // Inverted: what comes back has changed sides once; ping-pong: it changes them every time.
                let mode = v[MODE] as i32;
                let back = if mode == 3 { [y[1], y[0]] } else { y };
                let back: [f32; 2] = std::array::from_fn(|s| back[s] * bank.feedback[s].next());
                if mode == 1 {
                    x.swap(0, 1);
                }
                for s in 0..2 {
                    let w = if v[LEAVE] > 0.5 {
                        x[s] + bank.loop_shape.next(back[s], &mut bank.loops[s], doublings)
                    } else {
                        bank.loop_shape.next(x[s] + back[s], &mut bank.loops[s], doublings)
                    };
                    bank.lines[s].write(w.clamp(-8.0, 8.0) + 1e-20);
                }
                let apart = 1.0 + v[SEPARATION] / 100.0;
                let (mid, side) = (0.5 * (y[0] + y[1]), 0.5 * (y[0] - y[1]) * apart);
                y = [mid + side, mid - side];
                if v[DIVISION] > 0.01 {
                    // As many grains as fit the echo whole.
                    let grains = v[DIVISION].ceil();
                    bank.grain = (bank.grain + grains / times[b][0]).fract();
                    let envelope = (PI * bank.grain).sin().max(0.0).powf(4f32.powf(v[SHAPE] / 50.0 - 1.0));
                    y = y.map(|y| y * envelope);
                }
                if v[POST] > 0.5 {
                    y = std::array::from_fn(|s| bank.shape.next(y[s], &mut bank.filters[s], doublings));
                }
                let next = bank.next.next();
                fed = y.map(|y| y * next);
                for s in 0..2 {
                    out[s] += y[s] * bank.out[s].next();
                }
            }
            *l = *l * dry + out[0] * wet;
            *r = *r * dry + out[1] * wet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> DelayBank {
        let mut v = starts(&KNOBS);
        v[DRY] = 0;
        set.iter().for_each(|&(k, x)| v[k] = x);
        DelayBank::new(RATE, &v)
    }

    /// The peaks after each step (6000 frames) of a click on the left.
    fn echoes(p: &mut DelayBank) -> Vec<[f32; 2]> {
        let mut x = vec![0.0; 36000];
        x[0] = 1.0;
        let (l, r) = run(p, &x, &vec![0.0; 36000]);
        let peak = |x: &[f32]| x.iter().fold(0f32, |m, v| m.max(v.abs()));
        (0..6).map(|k| [peak(&l[k * 6000..][..100]), peak(&r[k * 6000..][..100])]).collect()
    }

    fn near(got: &[[f32; 2]], want: &[[f32; 2]]) {
        for (g, w) in got.iter().zip(want) {
            assert!((g[0] - w[0]).abs() < 0.01 && (g[1] - w[1]).abs() < 0.01, "{got:?}");
        }
    }

    #[test]
    fn echoes_fade_and_change_sides_by_the_mode() {
        let step = (of(0, TIME), 480);
        near(&echoes(&mut with(&[step])), &[[0.0; 2], [1.0, 0.0], [0.5, 0.0], [0.25, 0.0]]);
        near(&echoes(&mut with(&[step, (of(0, MODE), 0)])), &[[0.0; 2], [1.0, 0.0], [0.0; 2]]);
        near(&echoes(&mut with(&[step, (of(0, MODE), 1)])), &[[0.0; 2], [0.0, 1.0], [0.0, 0.5]]);
        near(&echoes(&mut with(&[step, (of(0, MODE), 3)])), &[[0.0; 2], [1.0, 0.0], [0.0, 0.5], [0.25, 0.0]]);
    }

    #[test]
    fn banks_feed_the_next_one() {
        let set = [
            (of(0, TIME), 480),
            (of(0, MODE), 0),
            (of(0, NEXT), -64),
            (of(0, OUT_VOLUME), 0),
            (of(1, ON), 1),
            (of(1, TIME), 960),
            (of(1, MODE), 0),
        ];
        near(&echoes(&mut with(&set)), &[[0.0; 2], [0.0; 2], [1.0, 0.0], [0.5, 0.0], [0.0; 2]]);
    }

    #[test]
    fn filters_shape_the_echoes() {
        let low = KNOBS[of(0, CUTOFF)].parse("500 Hz").unwrap();
        let set = |kind, slope| [(of(0, TIME), 480), (of(0, MODE), 0), (of(0, TYPE), kind), (of(0, SLOPE), slope), (of(0, CUTOFF), low)];
        let at = |kind, slope, hz| db(steady(&mut with(&set(kind, slope)), hz, 0.25) / 0.25);
        assert!(at(1, 0, 50.0).abs() < 0.5 && at(1, 0, 4000.0) < -30.0);
        assert!(at(1, 2, 4000.0) < at(1, 0, 4000.0) - 40.0);
        assert!(at(3, 0, 500.0) < -30.0 && at(4, 0, 50.0) < -30.0 && at(2, 0, 500.0).abs() < 0.5);
        let mut boosted = with(&[(of(0, TIME), 480), (of(0, MODE), 0), (of(0, TYPE), 6), (of(0, RESONANCE), 65536), (of(0, CUTOFF), low)]);
        assert!((db(steady(&mut boosted, 500.0, 0.05) / 0.05) - 24.0).abs() < 0.5);
        let doubled = [&set(1, 0)[..], &[(OVERSAMPLE, 1)]].concat();
        assert!(db(steady(&mut with(&doubled), 50.0, 0.25) / 0.25).abs() < 0.5);
    }

    #[test]
    fn grains_chop_the_echo_and_full_feedback_stays_in_bounds() {
        let x = vec![0.5; 24000];
        let (l, _) = run(&mut with(&[(of(0, TIME), 480), (of(0, MODE), 0), (of(0, DIVISION), 256)]), &x, &x);
        let quiet = l[12000..].iter().filter(|x| x.abs() < 0.05).count();
        assert!(quiet > 500, "{quiet}");
        let wild = [(of(0, TIME), 60), (of(0, FB_VOLUME), 128), (of(0, FB_TYPE), 6), (of(0, FB_RESONANCE), 65536), (of(0, FB_GAIN), 256)];
        assert!(run(&mut with(&wild), &x, &x).0.iter().all(|x| x.is_finite() && x.abs() <= 8.1));
    }
}
