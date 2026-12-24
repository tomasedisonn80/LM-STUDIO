// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's analog phaser (Lemon Analog Phaser): four all-pass stages swept between two frequencies, as in the
//! small phaser pedals of the seventies, with a delay behind them and the noise of the hardware.
//!
//! The controls and what they do follow Image-Line's public manual page of Vintage Phaser, and the order and ranges of
//! the settings the open-source converter DawVert. What the stored numbers mean (hundredths of a Hz, sixtieths of a
//! percent, the speed's curve) is inferred from those ranges.

use std::f32::consts::{PI, TAU};

use super::knob::*;
use super::oversample::Oversampler;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const MIN: usize = 0;
pub const MAX: usize = 1;
pub const FEEDBACK: usize = 2;
pub const MANUAL: usize = 3;
pub const FREQ: usize = 4;
pub const HQ: usize = 5;
pub const SPEED: usize = 6;
pub const SYNC: usize = 7;
pub const SINE: usize = 8;
pub const TENSION: usize = 9;
pub const START: usize = 10;
pub const LR: usize = 11;
pub const DELAY: usize = 12;
pub const KEEP_PITCH: usize = 13;
pub const DELAY_MIX: usize = 14;
pub const STEREO: usize = 15;
pub const TIME: usize = 16;
pub const TIME_SYNC: usize = 17;
pub const DELAY_FEEDBACK: usize = 18;
pub const LP: usize = 19;
pub const HP: usize = 20;
pub const MIX: usize = 21;
pub const MONO: usize = 22;
pub const NOISE: usize = 23;
pub const GATE: usize = 24;
pub const COLOR: usize = 25;
pub const COLOR_FREQ: usize = 26;
pub const INPUT_HP: usize = 27;
pub const FEEDBACK_HP: usize = 28;
pub const RATE_LOW: usize = 29;
pub const RATE_HIGH: usize = 30;
pub const SCALE: usize = 31;
pub const PULL: usize = 32;
/// The settings an FL project holds; the rest came with a later engine whose place in the file is not known.
pub const STORED: usize = 33;
pub const ENGINE: usize = 33;
pub const DRIVE: usize = 34;
pub const INVERT: usize = 35;
pub const PARAMS: usize = 36;

const HZ: Unit = Unit::Linear(0.01, 2, " Hz");
const TENTH_HZ: Unit = Unit::Linear(0.1, 1, " Hz");
const SIXTIETHS: Unit = Unit::Linear(1.0 / 60.0, 1, "%");
const DEGREES: Unit = Unit::Linear(0.06, 1, " deg");
const LFO_RATE: Unit = Unit::Linear(0.0001, 4, " Hz");

const fn share(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Knob {
    knob(id, name, cap, (0, 6000), start, SIXTIETHS)
}

pub const KNOBS: [Knob; PARAMS] = [
    knob("min", "Minimum frequency", "MIN", (0, 2_048_000), 20_000, HZ),
    knob("max", "Maximum frequency", "MAX", (0, 2_048_000), 300_000, HZ),
    share("feedback", "Feedback", "FEEDBACK", 1800),
    switch("manual", "Manual", "MANUAL", 0),
    knob("freq", "Manual frequency", "FREQ", (0, 2_048_000), 80_000, HZ),
    switch("hq", "High quality", "HQ", 1),
    knob("speed", "Speed", "SPEED", (0, 245_760), 80_000, Unit::Linear(100.0 / 245_760.0, 2, "%")),
    switch("sync", "Tempo sync", "TEMPO", 0),
    choice("shape", "LFO shape", "TYPE", &["Triangle", "Sine"], 0),
    share("tension", "Tension", "TENSION", 0),
    knob("start", "Start phase", "START", (0, 6000), 0, DEGREES),
    knob("lr", "Left/right phase", "L/R PHASE", (0, 6000), 0, DEGREES),
    switch("delay", "Delay", "DELAY", 0),
    switch("keep-pitch", "Delay keeps pitch", "KEEP PITCH", 0),
    share("delay-mix", "Delay mix", "MIX", 2000),
    knob("stereo", "Delay stereo", "STEREO", (0, 6000), 3000, Unit::Linear(1.0 / 30.0, 1, "%")),
    knob("time", "Delay time", "TIME", (0, 768), 144, Unit::Linear(1.0 / 48.0, 2, " steps")),
    switch("time-sync", "Delay tempo sync", "TEMPO", 1),
    share("delay-feedback", "Delay feedback", "FEEDBACK", 2400),
    knob("lp", "Delay low pass", "LP", (0, 204_800), 80_000, TENTH_HZ),
    knob("hp", "Delay high pass", "HP", (0, 204_800), 1000, TENTH_HZ),
    knob("mix", "Mix", "MIX", (0, 100), 50, Unit::Linear(1.0, 0, "%")),
    switch("mono", "Mono input", "MONO", 0),
    share("noise", "Noise", "NOISE", 0),
    switch("gate", "Noise gate", "GATE", 1),
    knob("color", "Color gain", "GAIN", (0, 6000), 0, Unit::Linear(0.002, 1, " dB")),
    knob("color-freq", "Color frequency", "FREQ", (0, 650_000), 20_000, HZ),
    knob("input-hp", "Input high pass", "INPUT HP", (0, 80_000), 2000, HZ),
    knob("feedback-hp", "Feedback high pass", "FB HP", (0, 80_000), 2000, HZ),
    knob("rate-low", "Lowest rate", "RATE 1", (0, 150_000), 500, LFO_RATE),
    knob("rate-high", "Highest rate", "RATE 2", (0, 150_000), 50_000, LFO_RATE),
    share("scale", "LFO scale", "SCALE", 0),
    share("pull", "LFO pull", "PULL", 0),
    choice("engine", "Engine", "ENGINE", &["V1", "V2"], 0),
    share("drive", "Drive", "DRIVE", 0),
    switch("invert", "Invert feedback", "INV FB", 0),
];

pub const STAGES: usize = 4;
/// The longest delay, at the slowest tempo it is whole at.
const MOST: f32 = 4.0;

#[derive(Clone, Default)]
struct Channel {
    input_hp: Pole,
    feedback_hp: Pole,
    stages: [f32; STAGES],
    out: f32,
    over: Oversampler,
    /// The dry sound's, for the same phase.
    dry_over: Oversampler,
    color: Pole,
    line: Line,
    /// The delay's length on its way.
    length: f32,
    lp: Pole,
    hp: Pole,
    /// Where the pitch-keeping delay reads: two readers a window apart.
    old: f32,
    fade: f32,
}

pub struct AnalogPhaser {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    bpm: f64,
    channels: [Channel; 2],
    phase: f64,
    playing: bool,
    noise: Noise,
    level: Pole,
    mix: Glide,
    /// The sweep's place, for the picture.
    at: [f32; 2],
}

/// The LFO at `phase` cycles, 0 to 1.
pub fn lfo(phase: f32, sine: bool, tension: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    let x = if sine { 0.5 - 0.5 * (TAU * p).cos() } else { 1.0 - (2.0 * p - 1.0).abs() };
    // A sagging supply lingers at the bottom.
    x.powf(1.0 + 3.0 * tension)
}

/// The LFO's rate in Hz.
pub fn speed(v: &[f32; PARAMS], bpm: f64) -> f64 {
    let p = f64::from(v[SPEED]) / 100.0;
    if v[SYNC] > 0.5 {
        // From 16 bars a cycle to a quarter of a step.
        bpm / 15.0 / 2f64.powf(8.0 - 10.0 * p)
    } else {
        let (a, b) = (f64::from(v[RATE_LOW]).max(1e-4), f64::from(v[RATE_HIGH]).max(1e-4));
        a * (b / a).powf(p)
    }
}

impl AnalogPhaser {
    pub fn new(rate: u32, v: &[i32]) -> AnalogPhaser {
        let r = rate as f32;
        let mut p = AnalogPhaser {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            bpm: 120.0,
            channels: std::array::from_fn(|_| Channel { line: Line::new((MOST * r) as usize), length: -1.0, ..Channel::default() }),
            phase: 0.0,
            playing: false,
            noise: Noise::default(),
            level: Pole::default(),
            mix: Glide::new(rate, 0.0),
            at: [0.0; 2],
        };
        p.derive();
        p.mix.end();
        p.phase = f64::from(p.v[START] / 360.0);
        p
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        self.mix.set(self.v[MIX] / 100.0);
    }

    /// The delay of each side in frames.
    fn times(&self) -> [f32; 2] {
        let v = &self.v;
        let bpm = if v[TIME_SYNC] > 0.5 { self.bpm.max(1.0) } else { 120.0 };
        let base = v[TIME] * (15.0 / bpm) as f32 * self.rate;
        // Off its middle the knob makes one side up to half as late again.
        let side = v[STEREO] / 100.0 - 1.0;
        [base * (1.0 + (-side).max(0.0) / 2.0), base * (1.0 + side.max(0.0) / 2.0)]
    }
}

impl Planar for AnalogPhaser {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        let bpm = self.bpm;
        *self = AnalogPhaser::new(rate, &self.ints);
        self.bpm = bpm;
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate as u32);
    }
    fn set_tempo(&mut self, bpm: f64) {
        self.bpm = bpm;
    }
    fn set_beats(&mut self, beats: Option<f64>) {
        let start = f64::from(self.v[START] / 360.0);
        match beats {
            // In time with the song, the LFO is where the song is.
            Some(b) if self.v[SYNC] > 0.5 => self.phase = start + b * 60.0 / self.bpm.max(1.0) * speed(&self.v, self.bpm),
            Some(_) if !self.playing => self.phase = start,
            _ => {}
        }
        self.playing = beats.is_some();
    }
    fn hold(&self) -> f32 {
        if self.v[DELAY] < 0.5 {
            return 1.0;
        }
        let turns = 6.9 / -(self.v[DELAY_FEEDBACK] / 100.0).clamp(0.01, 0.97).ln();
        1.0 + self.times()[0].max(self.times()[1]) / self.rate * (1.0 + turns)
    }
    fn show(&self, values: &mut [f32]) {
        values[..2].copy_from_slice(&self.at);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (rate, v) = (self.rate, self.v);
        let hz = speed(&self.v, self.bpm);
        let step = hz / f64::from(rate);
        let (lo, hi) = (v[MIN].max(10.0), v[MAX].max(10.0));
        let depth = 1.0 / (1.0 + v[SCALE] / 100.0 * hz as f32);
        let pull = v[PULL] / 100.0 * (hz as f32 / 10.0).min(1.0);
        let doublings = usize::from(v[HQ] > 0.5);
        let inner = rate * (1 << doublings) as f32;
        let feedback = v[FEEDBACK] / 100.0 * 0.95 * if v[ENGINE] < 0.5 && v[INVERT] > 0.5 { -1.0 } else { 1.0 };
        let ota = v[ENGINE] > 0.5;
        let drive = 0.5 + v[DRIVE] / 100.0 * 7.5;
        let (input_hp, feedback_hp) = (pole(v[INPUT_HP], rate), pole(v[FEEDBACK_HP], inner));
        let (color, color_k) = (gain(v[COLOR]) - 1.0, pole(v[COLOR_FREQ], rate));
        let hiss = (v[NOISE] / 100.0).powi(2) * 0.05;
        let (up, down) = (settle(0.002, rate), settle(0.15, rate));
        let times = self.times();
        let (lp, hp) = (pole(v[LP].max(20.0), rate), pole(v[HP], rate));
        let glide = settle(0.08, rate);
        let window = 0.05 * rate;
        for (l, r) in left.iter_mut().zip(right) {
            let mix = self.mix.next();
            if v[MONO] > 0.5 {
                let m = 0.5 * (*l + *r);
                (*l, *r) = (m, m);
            }
            let open = if v[GATE] > 0.5 { (self.level.follow(l.abs().max(r.abs()), up, down) * 300.0).min(1.0) } else { 1.0 };
            for (side, (x, c)) in [l, r].into_iter().zip(&mut self.channels).enumerate() {
                let dry = c.dry_over.next(*x, doublings, &mut |x| x);
                let f = if v[MANUAL] > 0.5 {
                    v[FREQ].max(10.0)
                } else {
                    let p = self.phase as f32 + side as f32 * v[LR] / 360.0;
                    let y = (lfo(p, v[SINE] > 0.5, v[TENSION] / 100.0) - 0.5) * depth + 0.5;
                    lo * (hi / lo).powf(y * (1.0 - pull))
                };
                self.at[side] = f;
                let g = (PI * (f / inner).min(0.45)).tan();
                let k = g / (1.0 + g);
                let x_in = c.input_hp.high(*x, input_hp);
                let Channel { stages, out, over, feedback_hp: fb, .. } = c;
                let mut wet = over.next(x_in, doublings, &mut |x| {
                    let mut y = x + feedback * fb.high(*out, feedback_hp);
                    if ota {
                        y = (y * drive).tanh() / drive;
                    }
                    for s in stages.iter_mut() {
                        let mut d = (y - *s) * k;
                        if ota {
                            // The transconductance amplifier gives out before the capacitor is full.
                            d = (d * 2.0 * drive).tanh() / (2.0 * drive);
                        }
                        let low = d + *s;
                        *s = low + d + 1e-20;
                        y = 2.0 * low - y;
                    }
                    *out = y.clamp(-4.0, 4.0);
                    y
                });
                wet += color * c.color.low(wet, color_k);
                wet += self.noise.next() * hiss * open;
                if v[DELAY] > 0.5 {
                    if c.length < 0.0 {
                        (c.length, c.old) = (times[side], times[side]);
                    }
                    let echo = if v[KEEP_PITCH] > 0.5 {
                        // A new length fades in instead of sliding there.
                        if c.fade <= 0.0 && (c.length - times[side]).abs() > 0.5 {
                            (c.old, c.length, c.fade) = (c.length, times[side], 1.0);
                        }
                        c.fade = (c.fade - 1.0 / window).max(0.0);
                        c.line.read(c.length) * (1.0 - c.fade) + c.line.read(c.old) * c.fade
                    } else {
                        c.length += (times[side] - c.length) * glide;
                        c.line.read(c.length)
                    };
                    let echo = c.hp.high(c.lp.low(echo, lp), hp);
                    c.line.write(wet + echo * v[DELAY_FEEDBACK] / 100.0 * 0.98);
                    wet += (echo - wet) * v[DELAY_MIX] / 100.0;
                }
                *x = dry + (wet - dry) * mix;
            }
            self.phase += step;
        }
        self.phase = self.phase.rem_euclid(1024.0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> AnalogPhaser {
        let mut v = starts(&KNOBS);
        (v[FEEDBACK], v[INPUT_HP]) = (0, 0);
        set.iter().for_each(|&(k, x)| v[k] = x);
        AnalogPhaser::new(RATE, &v)
    }

    #[test]
    fn four_stages_cut_two_notches_around_the_frequency() {
        // Each stage turns by 2 atan(f / f0), so half a turn in all is at tan(22.5 degrees) of it, and at its inverse.
        let p = |hz| steady(&mut with(&[(MANUAL, 1), (FREQ, 100_000)]), hz, 0.5) / 0.5;
        assert!(p(414.2) < 0.02 && p(2414.2) < 0.03, "{} {}", p(414.2), p(2414.2));
        assert!((p(1000.0) - 1.0).abs() < 0.02 && p(20.0) > 0.98);
        let deep = |v| steady(&mut with(&[(MANUAL, 1), (FREQ, 100_000), (FEEDBACK, 4000), (INVERT, v)]), 1000.0, 0.1);
        assert!(deep(0) > 2.0 * deep(1), "{} {}", deep(0), deep(1));
    }

    #[test]
    fn dry_is_dry_and_the_delay_repeats() {
        let x = sine(500.0, 0.5, 9600);
        assert_eq!(run(&mut with(&[(MIX, 0), (HQ, 0)]), &x, &x).0, x);
        let mut p = with(&[(MANUAL, 1), (MIX, 100), (DELAY, 1), (DELAY_MIX, 6000), (TIME, 48), (HP, 0), (LP, 204_800)]);
        let mut x = vec![0.0; 24000];
        x[0] = 1.0;
        let (l, _) = run(&mut p, &x, &x);
        let peak = |a: usize| l[a..a + 200].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak(5990) > 0.1 && peak(3000) < 1e-3, "{} {}", peak(5990), peak(3000));
        assert!(peak(11990) < peak(5990) && peak(11990) > 0.01);
    }

    #[test]
    fn the_lfo_goes_with_the_song_and_noise_waits_for_sound() {
        let v = with(&[(SYNC, 1), (SPEED, 245_760 * 8 / 10)]);
        // One step.
        assert!((speed(&v.v, 120.0) - 8.0).abs() < 0.01);
        assert_eq!([lfo(0.0, false, 0.0), lfo(0.5, false, 0.0), lfo(0.5, true, 0.5)], [0.0, 1.0, 1.0]);
        let quiet = vec![0.0; 4800];
        let sum = |g| run(&mut with(&[(NOISE, 6000), (GATE, g)]), &quiet, &quiet).0.iter().map(|x| x.abs()).sum::<f32>();
        assert!(sum(0) > 10.0 && sum(1) < 1e-6);
    }

    #[test]
    fn the_second_engine_saturates_and_stays_in_bounds() {
        let mut p = with(&[(ENGINE, 1), (DRIVE, 6000), (FEEDBACK, 6000), (MIX, 100)]);
        let x = sine(200.0, 1.0, 48000);
        let (l, _) = run(&mut p, &x, &x);
        assert!(l.iter().all(|x| x.is_finite() && x.abs() < 4.0) && level(&l, 600.0) > 0.001);
    }
}
