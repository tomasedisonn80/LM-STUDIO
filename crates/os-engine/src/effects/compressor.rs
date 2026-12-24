// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's one-band compressor (Lemon Compressor), configured from a Fruity Compressor saved state.
//!
//! The controls, their ranges, the knee widths and the kinds of release follow Image-Line's public manual page. The
//! curves behind them are Lemon Studio's own: the manual says that the Vintage knee's ratio returns to 1:1 far above
//! the threshold and that TCR adjusts the release, not by how much.

use super::planar::{at, Glide, Planar};

pub const PARAMS: usize = 6;
pub const THRESHOLD: usize = 0;
pub const RATIO: usize = 1;
pub const GAIN: usize = 2;
pub const ATTACK: usize = 3;
pub const RELEASE: usize = 4;
pub const TYPE: usize = 5;

/// Tenths of a dB, tenths of the ratio, tenths of a dB, tenths of a ms, ms, the type.
pub const RANGES: [(i32, i32); PARAMS] = [(-600, 0), (4, 300), (-300, 300), (0, 4000), (1, 4000), (0, 7)];
pub const DEFAULTS: [i32; PARAMS] = [0, 10, 0, 100, 200, 0];
pub const TYPES: [&str; 8] = ["Hard", "Medium", "Vintage", "Soft", "Hard/R", "Medium/R", "Vintage/R", "Soft/R"];
/// The knees' widths in dB (manual, "Knee Type").
pub const KNEES: [f32; 4] = [0.0, 6.0, 7.0, 15.0];
const VINTAGE: i32 = 2;
/// How far above the threshold the Vintage curve has given up most of its ratio, in dB.
const VINTAGE_REACH: f32 = 20.0;

/// The gain reduction in dB (negative below a ratio of 1) for a level `over` dB above the threshold.
pub fn reduction(over: f32, slope: f32, knee: f32, vintage: bool) -> f32 {
    let half = knee / 2.0;
    let over = if knee > 0.0 && over.abs() < half {
        (over + half) * (over + half) / (2.0 * knee)
    } else {
        over.max(0.0)
    };
    // Vintage: the reduction levels off, which is a ratio falling back to 1:1.
    let over = if vintage { VINTAGE_REACH * (1.0 - (-over / VINTAGE_REACH).exp()) } else { over };
    slope * over
}

/// The steady output level in dB for an input level, without the gain and the limiter (the editor's curve).
pub fn curve(v: &[i32], input: f32) -> f32 {
    let kind = at(v, TYPE, RANGES[TYPE]) % 4;
    let threshold = at(v, THRESHOLD, RANGES[THRESHOLD]) as f32 / 10.0;
    input - reduction(input - threshold, slope(v), KNEES[kind as usize], kind == VINTAGE)
}

fn slope(v: &[i32]) -> f32 {
    1.0 - 10.0 / at(v, RATIO, RANGES[RATIO]) as f32
}

/// The level of a signal: its peaks, held over the gaps between them.
#[derive(Clone, Copy, Default)]
pub(crate) struct Peaks {
    level: f32,
    held: u32,
}

impl Peaks {
    /// `hold` frames at the peak, then a fall by `fall` per frame.
    #[inline]
    pub fn next(&mut self, x: f32, hold: u32, fall: f32) -> f32 {
        if x >= self.level {
            *self = Peaks { level: x, held: hold };
        } else if self.held > 0 {
            self.held -= 1;
        } else {
            self.level = (self.level * fall).max(x);
        }
        self.level
    }
}

/// The share of the way a follower goes in one frame to cover nine tenths of it in `seconds`.
pub(crate) fn step(seconds: f32, rate: f32) -> f32 {
    if seconds <= 0.0 { 1.0 } else { 1.0 - (-std::f32::consts::LN_10 / (seconds * rate)).exp() }
}

/// A peak limiter at 0 dB: it acts at once, so nothing passes above it, and lets go in 50 ms.
#[derive(Clone, Copy)]
pub(crate) struct Ceiling {
    level: f32,
}

impl Ceiling {
    pub fn new() -> Ceiling {
        Ceiling { level: 1.0 }
    }
    #[inline]
    pub fn next(&mut self, l: &mut f32, r: &mut f32, release: f32) {
        let peak = l.abs().max(r.abs()).max(1.0);
        self.level = if peak > self.level { peak } else { self.level + (peak - self.level) * release };
        if self.level > 1.0 {
            (*l, *r) = (*l / self.level, *r / self.level);
        }
    }
}

pub struct Compressor {
    rate: f32,
    v: [i32; PARAMS],
    peaks: Peaks,
    hold: u32,
    fall: f32,
    threshold: f32,
    slope: f32,
    knee: f32,
    vintage: bool,
    tcr: bool,
    attack: f32,
    release: f32,
    /// The reduction in dB, and TCR's slow part of it.
    gr: f32,
    slow: f32,
    slow_in: f32,
    slow_out: f32,
    gain: Glide,
    ceiling: Ceiling,
    ceiling_release: f32,
}

impl Compressor {
    pub fn new(rate: u32, v: &[i32]) -> Compressor {
        let mut c = Compressor {
            rate: rate as f32,
            v: std::array::from_fn(|k| v[k]),
            peaks: Peaks::default(),
            hold: 0,
            fall: 0.0,
            threshold: 0.0,
            slope: 0.0,
            knee: 0.0,
            vintage: false,
            tcr: false,
            attack: 1.0,
            release: 1.0,
            gr: 0.0,
            slow: 0.0,
            slow_in: 1.0,
            slow_out: 1.0,
            gain: Glide::new(rate, 1.0),
            ceiling: Ceiling::new(),
            ceiling_release: 1.0,
        };
        c.derive();
        c.gain.end();
        c
    }

    fn derive(&mut self) {
        let v = &self.v;
        let kind = at(v, TYPE, RANGES[TYPE]);
        self.threshold = at(v, THRESHOLD, RANGES[THRESHOLD]) as f32 / 10.0;
        self.slope = slope(v);
        self.knee = KNEES[(kind % 4) as usize];
        self.vintage = kind % 4 == VINTAGE;
        self.tcr = kind >= 4;
        self.attack = step(at(v, ATTACK, RANGES[ATTACK]) as f32 / 10_000.0, self.rate);
        let release = at(v, RELEASE, RANGES[RELEASE]) as f32 / 1000.0;
        // TCR: a short peak lets go in a quarter of the set time, a long loud passage in all of it.
        self.release = step(if self.tcr { release / 4.0 } else { release }, self.rate);
        self.slow_in = step(0.3, self.rate);
        self.slow_out = step(release, self.rate);
        self.gain.set(10f32.powf(at(v, GAIN, RANGES[GAIN]) as f32 / 200.0));
        self.hold = (0.01 * self.rate) as u32;
        self.fall = (-1.0 / (0.005 * self.rate)).exp();
        self.ceiling_release = step(0.05, self.rate);
    }

    #[inline]
    fn frame(&mut self, l: &mut f32, r: &mut f32, key: f32) {
        let level = self.peaks.next(key, self.hold, self.fall);
        let target = if level > 1e-6 {
            reduction(20.0 * level.log10() - self.threshold, self.slope, self.knee, self.vintage)
        } else {
            0.0
        };
        let mut release = self.release;
        if self.vintage && self.tcr {
            // An optical cell: the less light is left, the slower it fades.
            release /= 1.0 + 3.0 * (-self.gr.abs() / 4.0).exp();
        }
        self.gr += (target - self.gr) * if target.abs() > self.gr.abs() { self.attack } else { release };
        let mut gr = self.gr;
        if self.tcr {
            self.slow += (target - self.slow) * if target.abs() > self.slow.abs() { self.slow_in } else { self.slow_out };
            if self.slow.abs() > gr.abs() {
                gr = self.slow;
            }
        }
        let g = self.gain.next() * if gr == 0.0 { 1.0 } else { 10f32.powf(-gr / 20.0) };
        (*l, *r) = (*l * g, *r * g);
        self.ceiling.next(l, r, self.ceiling_release);
    }
}

impl Planar for Compressor {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
        self.gain.set_rate(rate);
        self.derive();
        self.reset();
    }
    fn reset(&mut self) {
        (self.peaks, self.gr, self.slow, self.ceiling) = (Peaks::default(), 0.0, 0.0, Ceiling::new());
        self.gain.end();
    }
    fn hold(&self) -> f32 {
        5.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let key = l.abs().max(r.abs());
            self.frame(l, r, key);
        }
    }
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        for ((l, r), (a, b)) in left.iter_mut().zip(right).zip(key_l.iter().zip(key_r)) {
            self.frame(l, r, a.abs().max(b.abs()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn out_db(v: [i32; PARAMS], amp: f32) -> f64 {
        db(steady(&mut Compressor::new(RATE, &v), 1000.0, amp))
    }

    #[test]
    fn four_to_one_turns_twelve_db_over_into_three() {
        let v = [-200, 40, 0, 0, 100, 0];
        assert!((out_db(v, 10f32.powf(-8.0 / 20.0)) + 17.0).abs() < 0.2);
        assert!((out_db(v, 10f32.powf(-30.0 / 20.0)) + 30.0).abs() < 0.01);
        // The make-up gain comes after.
        assert!((out_db([-200, 40, 60, 0, 100, 0], 10f32.powf(-8.0 / 20.0)) + 11.0).abs() < 0.2);
    }

    #[test]
    fn a_new_one_changes_nothing_below_full_scale_and_never_passes_it() {
        let x = sine(300.0, 0.9, 4800);
        let mut c = Compressor::new(RATE, &DEFAULTS);
        assert_eq!(run(&mut c, &x, &x).0, x);
        let loud = sine(300.0, 4.0, 4800);
        let (l, _) = run(&mut c, &loud, &loud);
        assert!(l.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn the_knees_start_as_wide_as_the_manual_says_and_vintage_lets_go() {
        for (k, knee) in KNEES.into_iter().enumerate() {
            let before = reduction(-knee / 2.0 - 0.01, 0.75, knee, k == 2);
            assert_eq!(before, 0.0);
            if knee > 0.0 {
                assert!(reduction(-knee / 2.0 + 0.5, 0.75, knee, k == 2) > 0.0);
            }
        }
        let step = |over: f32, vintage| reduction(over + 1.0, 0.75, 7.0, vintage) - reduction(over, 0.75, 7.0, vintage);
        assert!((step(40.0, false) - 0.75).abs() < 1e-3);
        assert!(step(40.0, true) < 0.15);
        // Expansion below 1:1.
        assert!(reduction(10.0, 1.0 - 1.0 / 0.4, 0.0, false) < -14.0);
    }

    #[test]
    fn a_sidechain_ducks_the_signal() {
        let mut c = Compressor::new(RATE, &[-300, 100, 0, 0, 50, 0]);
        let (mut l, key) = (sine(500.0, 0.01, 9600), sine(80.0, 0.8, 9600));
        let mut r = l.clone();
        c.process_key(&mut l, &mut r, &key, &key);
        assert!(level(&l[4800..], 500.0) < 0.001);
    }

    #[test]
    fn tcr_lets_go_of_a_click_sooner_than_of_a_long_passage() {
        let after = |frames: usize| {
            let mut c = Compressor::new(RATE, &[-300, 100, 0, 0, 1000, 4]);
            let mut x = sine(1000.0, 0.9, frames);
            x.extend(sine(1000.0, 0.01, 12000));
            let (l, _) = run(&mut c, &x, &x);
            level(&l[frames + 7200..], 1000.0)
        };
        assert!(after(240) > 1.5 * after(48000));
    }
}
