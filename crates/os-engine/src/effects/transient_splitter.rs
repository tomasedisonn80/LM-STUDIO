// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's transient splitter (Lemon Transient Splitter): the attacks and the rest of a sound as two parts, each with a
//! level, an effect and a tone control, which together are exactly the input until something is changed.
//!
//! The controls and what they do follow Image-Line's public manual page of Transmitter. The detector, the effects and
//! the scales the manual does not give are Lemon Studio's own.

use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const EFFECTS: [&str; 5] = ["Off", "Saturation", "Bounce", "Diffusion", "Delay"];
pub const SENSITIVITY: usize = 0;
pub const MODE: usize = 1;
pub const HOLD: usize = 2;
pub const RELEASE: usize = 3;
pub const LINK: usize = 4;
pub const LOOKAHEAD: usize = 5;
pub const ENV_HOLD: usize = 6;
pub const ENV_RELEASE: usize = 7;
/// The transient part's settings start here, and the sustain part's `PART` later.
pub const TRANSIENT: usize = 8;
pub const PART: usize = 14;
pub const SUSTAIN: usize = TRANSIENT + PART;
// A part's settings.
pub const ON: usize = 0;
pub const LEVEL: usize = 1;
pub const EFFECT: usize = 2;
pub const MIX: usize = 3;
pub const TILT: usize = 4;
pub const DRIVE: usize = 5;
pub const WARMTH: usize = 6;
pub const TIME_CURVE: usize = 7;
pub const AMP_CURVE: usize = 8;
pub const DIFFUSION: usize = 9;
pub const FIELD: usize = 10;
pub const FEEDBACK: usize = 11;
pub const TIME: usize = 12;
pub const SYNC: usize = 13;
pub const PARAMS: usize = SUSTAIN + PART;

macro_rules! part {
    ($id:literal, $name:literal, []) => {
        [
            switch(concat!($id, "-on"), concat!($name, " part"), "PART", 1),
            knob(concat!($id, "-level"), concat!($name, " level"), "LEVEL", (-600, 240), 0, DB),
            choice(concat!($id, "-effect"), concat!($name, " effect"), "EFFECT", &EFFECTS, 0),
            percent(concat!($id, "-mix"), concat!($name, " mix"), "MIX", 1000),
            knob(concat!($id, "-tilt"), concat!($name, " tilt"), "TILT", (-1000, 1000), 0, PERCENT),
            knob(concat!($id, "-drive"), concat!($name, " drive"), "DRIVE", (0, 360), 60, DB),
            percent(concat!($id, "-warmth"), concat!($name, " warmth"), "WARMTH", 300),
            knob(concat!($id, "-time-curve"), concat!($name, " time curve"), "TIME CURVE", (-1000, 1000), 500, PERCENT),
            knob(concat!($id, "-amp-curve"), concat!($name, " amp curve"), "AMP CURVE", (-1000, 1000), -500, PERCENT),
            percent(concat!($id, "-diffusion"), concat!($name, " diffusion"), "DIFFUSE", 600),
            knob(concat!($id, "-field"), concat!($name, " diffusion delay"), "DELAY", (0, 1000), 500, Unit::Log(5.0, 500.0, "ms")),
            percent(concat!($id, "-feedback"), concat!($name, " feedback"), "FEEDBACK", 400),
            knob(concat!($id, "-time"), concat!($name, " delay time"), "TIME", (1, 64), 12, Unit::Linear(0.0625, 4, " beats")),
            switch(concat!($id, "-sync"), concat!($name, " tempo sync"), "SYNC", 1),
        ]
    };
}

const TOP: [Knob; TRANSIENT] = [
    percent("sensitivity", "Sensitivity", "SENSITIVITY", 500),
    choice("mode", "Mode", "MODE", &["Smooth", "Balanced", "Dense"], 1),
    knob("hold", "Hold", "HOLD", (0, 1000), 400, Unit::Log(1.0, 500.0, "ms")),
    knob("release", "Release", "RELEASE", (0, 1000), 400, Unit::Log(1.0, 1000.0, "ms")),
    switch("stereo-link", "Stereo link", "LINK", 1),
    switch("lookahead", "Lookahead", "LOOKAHEAD", 0),
    knob("envelope-hold", "Envelope hold", "ENV HOLD", (0, 1000), 400, Unit::Log(1.0, 2000.0, "ms")),
    knob("envelope-release", "Envelope release", "ENV RELEASE", (0, 1000), 500, Unit::Log(1.0, 5000.0, "ms")),
];
const T: [Knob; PART] = part!("transient", "Transient", []);
const S: [Knob; PART] = part!("sustain", "Sustain", []);
pub const KNOBS: [Knob; PARAMS] = {
    let mut k = [TOP[0]; PARAMS];
    let mut i = 0;
    while i < PARAMS {
        k[i] = if i < TRANSIENT { TOP[i] } else if i < SUSTAIN { T[i - TRANSIENT] } else { S[i - SUSTAIN] };
        i += 1;
    }
    k
};

/// The lookahead the manual gives.
const AHEAD: f32 = 0.005;
/// The bounces, and the time they fill.
const BOUNCES: usize = 8;
const BOUNCING: f32 = 1.5;

/// Bounce `n` of the effect, from 1: when it comes (a share of the whole) and how loud it is.
pub fn bounce(n: usize, time_curve: f32, amp_curve: f32) -> (f32, f32) {
    let u = n as f32 / BOUNCES as f32;
    let k = 4.0 * time_curve;
    let t = if k.abs() < 1e-3 { u } else { (1.0 - (-k * u).exp()) / (1.0 - (-k).exp()) };
    let a = 4.0 * amp_curve;
    (t, 0.7 * (a * u - a.max(0.0)).exp())
}

/// How an attack is told from the rest.
#[derive(Clone, Copy)]
struct Detect {
    fast: f32,
    fast_out: f32,
    slow: f32,
    over: f32,
    /// Frames before another attack may start.
    rest: u32,
}

/// One channel's detector: how much of the sound is attack, from 0 to 1.
#[derive(Clone, Copy, Default)]
struct Detector {
    high: Pole,
    fast: Pole,
    slow: Pole,
    held: u32,
    rest: u32,
    share: f32,
}

impl Detector {
    /// `true` on the frame an attack starts.
    #[inline]
    fn hears(&mut self, x: f32, d: &Detect, k: f32) -> bool {
        let x = self.high.high(x, k).abs() + 0.3 * x.abs();
        let f = self.fast.follow(x, d.fast, d.fast_out);
        let s = self.slow.low(x, d.slow);
        self.rest = self.rest.saturating_sub(1);
        if self.rest == 0 && f > 2e-4 && f > s * d.over {
            self.rest = d.rest;
            return true;
        }
        false
    }
    #[inline]
    fn follow(&mut self, start: bool, hold: u32, rise: f32, fall: f32) -> f32 {
        if start {
            self.held = hold + 1;
        }
        if self.held > 0 {
            self.held -= 1;
            self.share = (self.share + rise).min(1.0);
        } else {
            self.share *= fall;
            if self.share < 1e-5 {
                self.share = 0.0;
            }
        }
        self.share
    }
}

/// The effect of one part.
struct Part {
    v: [f32; PART],
    level: Glide,
    mix: Glide,
    lines: [Line; 2],
    fields: [[Line; 4]; 2],
    tone: [Pole; 2],
    tilt: [Tilt; 2],
    time: Glide,
}

impl Part {
    fn new(rate: u32) -> Part {
        Part {
            v: [0.0; PART],
            level: Glide::new(rate, 1.0),
            mix: Glide::new(rate, 1.0),
            lines: std::array::from_fn(|_| Line::new(4 * rate as usize)),
            fields: std::array::from_fn(|_| std::array::from_fn(|_| Line::new(rate as usize / 2 + 64))),
            tone: Default::default(),
            tilt: Default::default(),
            time: Glide::new(rate, 0.0),
        }
    }
    fn clear(&mut self) {
        self.lines.iter_mut().chain(self.fields.iter_mut().flatten()).for_each(Line::clear);
        (self.tone, self.tilt) = Default::default();
        self.level.end();
        self.mix.end();
        self.time.end();
    }
    fn set(&mut self, v: &[f32], bpm: f64, rate: f32) {
        self.v.copy_from_slice(v);
        self.level.set(if v[LEVEL] <= -60.0 { 0.0 } else { gain(v[LEVEL]) });
        self.mix.set(v[MIX] / 100.0);
        // Free running, a beat is half a second.
        let beat = if v[SYNC] > 0.5 { 60.0 / bpm as f32 } else { 0.5 };
        self.time.set((v[TIME] * beat * rate).min(self.lines[0].most()));
    }
    /// The part after its effect and tone, before the level.
    fn next(&mut self, x: [f32; 2], rate: f32) -> [f32; 2] {
        let v = &self.v;
        let time = self.time.next();
        let mix = self.mix.next();
        let kind = v[EFFECT] as usize;
        let (k, tilt) = (pole(1000.0, rate), v[TILT] / 100.0 * 12.0);
        std::array::from_fn(|c| {
            let x = x[c];
            let wet = match kind {
                1 => {
                    let drive = gain(v[DRIVE]);
                    let soft = (x * drive).tanh();
                    // Warmth: the top of what the shaping added goes.
                    let low = self.tone[c].low(soft, pole(16000.0 * (0.06f32).powf(v[WARMTH] / 100.0), rate));
                    low / drive.sqrt()
                }
                2 => {
                    self.lines[c].write(x);
                    (1..=BOUNCES).fold(x, |sum, n| {
                        let (t, a) = bounce(n, v[TIME_CURVE] / 100.0, v[AMP_CURVE] / 100.0);
                        sum + a * self.lines[c].read(t * BOUNCING * rate)
                    })
                }
                3 => {
                    let g = 0.8 * v[DIFFUSION] / 100.0;
                    let field = v[FIELD] / 1000.0 * rate;
                    // Four echo networks of unlike lengths, a little different in each ear.
                    [0.31, 0.227, 0.149, 0.083].iter().enumerate().fold(x, |y, (i, share)| {
                        self.fields[c][i].all_pass(y, field * share * (1.0 + 0.037 * c as f32), g)
                    })
                }
                4 => {
                    let echo = self.lines[c].read((time - 1.0).max(0.0));
                    self.lines[c].write(x + echo * v[FEEDBACK] / 100.0 * 0.98);
                    x + echo
                }
                _ => x,
            };
            let y = if kind == 0 { x } else { x + (wet - x) * mix };
            if tilt == 0.0 { y } else { self.tilt[c].next(y, k, gain(-tilt.abs().copysign(tilt)), gain(tilt)) }
        })
    }
}

pub struct TransientSplitter {
    rate: f32,
    bpm: f64,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    detect: Detect,
    /// The key's high-pass.
    top: f32,
    channels: [Detector; 2],
    parts: [Part; 2],
    ahead: [Line; 2],
    hold: u32,
    fall: f32,
    /// The envelope put out for links.
    tss: Detector,
    tss_hold: u32,
    tss_fall: f32,
    /// The peak of the two parts, for the editor.
    seen: [f32; 2],
}

impl TransientSplitter {
    pub fn new(rate: u32, v: &[i32]) -> TransientSplitter {
        let mut t = TransientSplitter {
            rate: rate as f32,
            bpm: 120.0,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            detect: Detect { fast: 1.0, fast_out: 1.0, slow: 1.0, over: 1.0, rest: 0 },
            top: 0.0,
            channels: Default::default(),
            parts: std::array::from_fn(|_| Part::new(rate)),
            ahead: std::array::from_fn(|_| Line::new((AHEAD * rate as f32) as usize + 1)),
            hold: 0,
            fall: 0.0,
            tss: Detector::default(),
            tss_hold: 0,
            tss_fall: 0.0,
            seen: [0.0; 2],
        };
        t.derive();
        t.parts.iter_mut().for_each(Part::clear);
        t
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let (v, rate) = (&self.v, self.rate);
        // Fast and slow followers' times, and how long an attack keeps another from starting.
        let (fast, out, slow, rest) = [(0.002, 0.02, 0.12, 0.06), (0.0005, 0.008, 0.04, 0.025), (0.0003, 0.003, 0.015, 0.01)][v[MODE] as usize];
        self.detect = Detect {
            fast: settle(fast, rate),
            fast_out: settle(out, rate),
            slow: settle(slow, rate),
            over: 1.15 * 6f32.powf(1.0 - v[SENSITIVITY] / 100.0),
            rest: (rest * rate) as u32,
        };
        self.top = pole(300.0, rate);
        self.hold = (v[HOLD] / 1000.0 * rate) as u32;
        self.fall = 1.0 - settle(v[RELEASE] / 3000.0, rate);
        self.tss_hold = (v[ENV_HOLD] / 1000.0 * rate) as u32;
        self.tss_fall = 1.0 - settle(v[ENV_RELEASE] / 3000.0, rate);
        self.parts[0].set(&v[TRANSIENT..SUSTAIN], self.bpm, rate);
        self.parts[1].set(&v[SUSTAIN..], self.bpm, rate);
    }

    /// One frame, and the two parts as they are sent on.
    #[inline]
    fn frame(&mut self, l: &mut f32, r: &mut f32, key: [f32; 2]) -> [[f32; 2]; 2] {
        let v = &self.v;
        let link = v[LINK] > 0.5;
        let key = if link { [(key[0].abs().max(key[1].abs())).copysign(key[0]); 2] } else { key };
        let rise = 1.0 / (0.0005 * self.rate).max(1.0);
        let mut starts = [false; 2];
        for c in 0..2 {
            starts[c] = self.channels[c].hears(key[c], &self.detect, self.top);
        }
        if link {
            starts[1] = starts[0];
        }
        let share: [f32; 2] = std::array::from_fn(|c| self.channels[c].follow(starts[c], self.hold, rise, self.fall));
        self.tss.follow(starts[0] || starts[1], self.tss_hold, rise, self.tss_fall);
        let mut x = [*l, *r];
        if v[LOOKAHEAD] > 0.5 {
            let n = (AHEAD * self.rate).round() as usize;
            for c in 0..2 {
                self.ahead[c].write(x[c]);
                x[c] = self.ahead[c].back(n);
            }
        }
        let t: [f32; 2] = std::array::from_fn(|c| x[c] * share[c]);
        let parts = [t, std::array::from_fn(|c| x[c] - t[c])];
        let mut out = [0.0; 2];
        let mut sent = [[0.0; 2]; 2];
        for (k, part) in self.parts.iter_mut().enumerate() {
            sent[k] = part.next(parts[k], self.rate);
            let g = part.level.next() * part.v[ON];
            for c in 0..2 {
                out[c] += sent[k][c] * g;
            }
            self.seen[k] = (self.seen[k] * 0.9995).max(sent[k][0].abs().max(sent[k][1].abs()) * g);
        }
        (*l, *r) = (out[0], out[1]);
        sent
    }
}

impl Planar for TransientSplitter {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = TransientSplitter { bpm: self.bpm, ..TransientSplitter::new(rate, &self.ints) };
        self.derive();
        self.reset();
    }
    fn set_tempo(&mut self, bpm: f64) {
        if bpm != self.bpm && bpm > 0.0 {
            self.bpm = bpm;
            self.derive();
        }
    }
    fn reset(&mut self) {
        self.channels = Default::default();
        self.tss = Detector::default();
        self.parts.iter_mut().for_each(Part::clear);
        self.ahead.iter_mut().for_each(Line::clear);
    }
    fn latency(&self) -> usize {
        if self.v[LOOKAHEAD] > 0.5 { (AHEAD * self.rate).round() as usize } else { 0 }
    }
    fn hold(&self) -> f32 {
        10.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_ports(left, right, (&[], &[]), &mut []);
    }
    fn process_ports(&mut self, left: &mut [f32], right: &mut [f32], key: (&[f32], &[f32]), sends: &mut [(&mut [f32], &mut [f32])]) {
        // The host gives a sidechain's buffer whether or not something feeds it.
        let keyed = key.0.len() == left.len() && key.0.iter().chain(key.1).any(|v| *v != 0.0);
        for i in 0..left.len() {
            let heard = if keyed { [key.0[i], key.1[i]] } else { [left[i], right[i]] };
            let sent = self.frame(&mut left[i], &mut right[i], heard);
            for (send, x) in sends.iter_mut().zip(sent) {
                (send.0[i], send.1[i]) = (x[0], x[1]);
            }
        }
        for send in sends.iter_mut().skip(2) {
            send.0.fill(0.0);
            send.1.fill(0.0);
        }
    }
    fn outputs(&self, out: &mut [f64]) -> usize {
        out[0] = f64::from(self.tss.share);
        1
    }
    fn show(&self, values: &mut [f32]) {
        values[..4].copy_from_slice(&[self.channels[0].share, self.tss.share, self.seen[0], self.seen[1]]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    /// A tone that starts loud every quarter second and falls to a tenth.
    fn plucks() -> Vec<f32> {
        sine(600.0, 1.0, 48000).iter().enumerate().map(|(i, x)| x * (0.1 + 0.9 * (-((i % 12000) as f32) / 900.0).exp())).collect()
    }

    #[test]
    fn untouched_the_parts_are_the_input_again() {
        let x = plucks();
        let mut t = TransientSplitter::new(RATE, &starts(&KNOBS));
        let (l, _) = run(&mut t, &x, &x);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(t.hold > 0);
    }

    #[test]
    fn the_attack_goes_one_way_and_the_tail_the_other() {
        let x = plucks();
        let mut t = TransientSplitter::new(RATE, &starts(&KNOBS));
        let (mut l, mut r) = (x.clone(), x.clone());
        let mut s = vec![vec![0.0; x.len()]; 4];
        let mut b = s.iter_mut();
        let mut next = || &mut b.next().unwrap()[..];
        let mut sends = [(next(), next()), (next(), next())];
        t.process_ports(&mut l, &mut r, (&[], &[]), &mut sends);
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        // The third pluck's first 5 ms, and its end.
        assert!(power(&s[0][24048..24240]) > 20.0 * power(&s[2][24048..24240]));
        assert!(power(&s[0][34000..36000]) < 0.05 * power(&s[2][34000..36000]));
        let mut out = [0.0; 4];
        assert_eq!(t.outputs(&mut out), 1);
        assert!(out[0] < 0.1);
    }

    #[test]
    fn lookahead_reports_five_ms_and_a_muted_part_is_gone() {
        let mut v = starts(&KNOBS);
        v[LOOKAHEAD] = 1;
        assert_eq!(TransientSplitter::new(RATE, &v).latency(), 240);
        (v[TRANSIENT], v[SUSTAIN]) = (0, 0);
        let (l, _) = run(&mut TransientSplitter::new(RATE, &v), &plucks(), &plucks());
        assert!(l.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn bounces_come_faster_or_slower() {
        let gap = |n: usize, c: f32| bounce(n + 1, c, -0.5).0 - bounce(n, c, -0.5).0;
        assert!(gap(7, 0.5) < gap(1, 0.5) && gap(7, -0.5) > gap(1, -0.5));
        assert!(bounce(8, 0.0, -0.5).1 < bounce(1, 0.0, -0.5).1);
        assert!(bounce(8, 0.0, 0.5).1 > bounce(1, 0.0, 0.5).1);
        assert!((bounce(8, 0.7, 0.0).0 - 1.0).abs() < 1e-6);
        // Every effect stays bounded at its extremes.
        for e in 1..5 {
            let mut v = starts(&KNOBS);
            (v[SUSTAIN + EFFECT], v[SUSTAIN + FEEDBACK], v[SUSTAIN + DIFFUSION]) = (e, 1000, 1000);
            let (l, _) = run(&mut TransientSplitter::new(RATE, &v), &plucks(), &plucks());
            assert!(l.iter().all(|x| x.abs() < 12.0), "{e}");
        }
    }
}
