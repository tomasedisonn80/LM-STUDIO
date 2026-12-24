// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's crossover (Lemon Band Splitter): the sound in two or three bands, each with its own level at the main
//! output and at an output of its own.
//!
//! The controls and what they do follow Image-Line's public manual page of Frequency Splitter. The filters are the
//! textbook ones that add up to a flat level: Butterworth for 6 and 18 dB an octave, Linkwitz-Riley for the others.

use std::f32::consts::PI;

use super::blood_overdrive::{Svf, SvfAt};
use super::knob::*;
use super::masks::Masks;
use super::planar::{Glide, Planar};

pub const BANDS: usize = 0;
pub const LOW: usize = 1;
pub const LOW_SLOPE: usize = 2;
pub const HIGH: usize = 3;
pub const HIGH_SLOPE: usize = 4;
pub const FILTER: usize = 5;
pub const PRECISION: usize = 6;
/// The main output's levels, mutes and solos, three each, and then the sends'.
pub const MAIN: usize = 7;
pub const SENDS: usize = 16;
pub const PARAMS: usize = 25;

const SLOPES: &[&str] = &["6 dB", "12 dB", "18 dB", "24 dB", "36 dB", "48 dB", "72 dB", "96 dB"];
/// The order of each slope.
const ORDERS: [usize; 8] = [1, 2, 3, 4, 6, 8, 12, 16];
const HZ: Unit = Unit::Log(30.0, 16000.0, "Hz");

const fn volume(id: &'static str, name: &'static str, cap: &'static str) -> Knob {
    // The bottom is silence.
    knob(id, name, cap, (-600, 180), 0, DB)
}

pub const KNOBS: [Knob; PARAMS] = [
    choice("bands", "Bands", "BANDS", &["2 bands", "3 bands"], 1),
    knob("low", "Low frequency", "LOW", (0, 1000), 302, HZ),
    choice("low-slope", "Low slope", "SLOPE", SLOPES, 3),
    knob("high", "High frequency", "HIGH", (0, 1000), 743, HZ),
    choice("high-slope", "High slope", "SLOPE", SLOPES, 3),
    choice("filter", "Filter type", "FILTER", &["Normal", "Linear phase"], 0),
    choice("precision", "Precision", "PRECISION", &["Low", "Medium", "High", "Highest"], 1),
    volume("main-low", "Low level", "LOW"),
    volume("main-mid", "Mid level", "MID"),
    volume("main-high", "High level", "HIGH"),
    switch("mute-low", "Low mute", "MUTE L", 0),
    switch("mute-mid", "Mid mute", "MUTE M", 0),
    switch("mute-high", "High mute", "MUTE H", 0),
    switch("solo-low", "Low solo", "SOLO L", 0),
    switch("solo-mid", "Mid solo", "SOLO M", 0),
    switch("solo-high", "High solo", "SOLO H", 0),
    volume("send-low", "Low send", "LOW"),
    volume("send-mid", "Mid send", "MID"),
    volume("send-high", "High send", "HIGH"),
    switch("send-mute-low", "Low send mute", "MUTE L", 0),
    switch("send-mute-mid", "Mid send mute", "MUTE M", 0),
    switch("send-mute-high", "High send mute", "MUTE H", 0),
    switch("send-solo-low", "Low send solo", "SOLO L", 0),
    switch("send-solo-mid", "Mid send solo", "SOLO M", 0),
    switch("send-solo-high", "High send solo", "SOLO H", 0),
];

/// The levels of the three bands of an output whose settings start at `from`.
pub fn levels(v: &[f32; PARAMS], from: usize) -> [f32; 3] {
    let solo = (0..3).any(|k| v[from + 6 + k] > 0.5);
    std::array::from_fn(|k| {
        let heard = v[from + 3 + k] < 0.5 && (!solo || v[from + 6 + k] > 0.5);
        if heard && v[from + k] > -59.95 { gain(v[from + k]) } else { 0.0 }
    })
}

/// How much of a frequency each band takes, without the phases.
pub fn shares(v: &[f32; PARAMS], hz: f32) -> [f32; 3] {
    let below = |cut: f32, slope: f32| 1.0 / (1.0 + (hz.max(0.1) / cut).powi(ORDERS[slope as usize] as i32));
    let low = below(v[LOW], v[LOW_SLOPE]);
    if v[BANDS] < 0.5 {
        return [low, 0.0, 1.0 - low];
    }
    let under = below(v[HIGH].max(v[LOW]), v[HIGH_SLOPE]);
    [low, (1.0 - low) * under, (1.0 - low) * (1.0 - under)]
}

/// One crossover's constants: second-order sections, and a first-order one when the order is odd.
#[derive(Clone, Copy, Default)]
struct CrossAt {
    sections: [SvfAt; 8],
    n: usize,
    single: Option<f32>,
    /// The high half's sign for a flat sum.
    sign: f32,
}

impl CrossAt {
    fn new(hz: f32, slope: usize, rate: f32) -> CrossAt {
        let order = ORDERS[slope];
        let mut c = CrossAt { sign: 1.0, ..CrossAt::default() };
        let butterworth = |c: &mut CrossAt, m: usize| {
            for k in 0..m / 2 {
                let damping = 2.0 * (PI * (2 * k + 1) as f32 / (2 * m) as f32).sin();
                c.sections[c.n] = SvfAt::new(hz, damping, rate);
                c.n += 1;
            }
        };
        if order % 2 == 1 {
            butterworth(&mut c, order);
            let g = (PI * (hz / rate).clamp(1e-5, 0.49)).tan();
            c.single = Some(g / (1.0 + g));
        } else {
            // Twice a Butterworth filter of half the order; two single poles make one critically damped section.
            let half = order / 2;
            butterworth(&mut c, half);
            butterworth(&mut c, half);
            if half % 2 == 1 {
                c.sections[c.n] = SvfAt::new(hz, 2.0, rate);
                c.n += 1;
                c.sign = -1.0;
            }
        }
        c
    }
}

#[derive(Clone, Copy, Default)]
struct Cross {
    low: [Svf; 8],
    high: [Svf; 8],
    single: [f32; 2],
}

impl Cross {
    #[inline]
    fn next(&mut self, x: f32, c: &CrossAt) -> (f32, f32) {
        let (mut l, mut h) = (x, x);
        for k in 0..c.n {
            l = self.low[k].next(l, &c.sections[k]).0;
            let (a, b) = self.high[k].next(h, &c.sections[k]);
            h -= a + b;
        }
        if let Some(g) = c.single {
            let pole = |x: f32, s: &mut f32| {
                let v = (x - *s) * g;
                let low = v + *s;
                *s = low + v + 1e-20;
                low
            };
            let [a, b] = &mut self.single;
            l = pole(l, a);
            h -= pole(h, b);
        }
        (l, h * c.sign)
    }
}

pub struct BandSplitter {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    at: [CrossAt; 2],
    /// Each side's first split, its second, and the second's phase for the low band.
    cross: [[Cross; 3]; 2],
    masks: Option<Masks>,
    gains: [[Glide; 3]; 2],
}

const LONG: [usize; 4] = [1024, 2048, 4096, 8192];

impl BandSplitter {
    pub fn new(rate: u32, v: &[i32]) -> BandSplitter {
        let mut s = BandSplitter {
            rate: rate as f32,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            at: Default::default(),
            cross: Default::default(),
            masks: None,
            gains: [[Glide::new(rate, 0.0); 3]; 2],
        };
        s.derive();
        s.gains.iter_mut().flatten().for_each(Glide::end);
        s
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = self.v;
        self.at = [
            CrossAt::new(v[LOW], v[LOW_SLOPE] as usize, self.rate),
            CrossAt::new(v[HIGH].max(v[LOW]), v[HIGH_SLOPE] as usize, self.rate),
        ];
        if v[FILTER] > 0.5 {
            let size = LONG[v[PRECISION] as usize];
            if self.masks.as_ref().is_none_or(|m| m.late() != size) {
                self.masks = Some(Masks::new(3, size));
            }
            if let Some(m) = &mut self.masks {
                m.shape(self.rate, |b, hz| shares(&v, hz)[b]);
            }
        } else {
            self.masks = None;
        }
        for (out, from) in self.gains.iter_mut().zip([MAIN, SENDS]) {
            out.iter_mut().zip(levels(&v, from)).for_each(|(g, l)| g.set(l));
        }
    }
}

impl Planar for BandSplitter {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = BandSplitter::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = BandSplitter::new(self.rate as u32, &self.ints);
    }
    fn latency(&self) -> usize {
        self.masks.as_ref().map_or(0, Masks::late)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_ports(left, right, Default::default(), &mut []);
    }
    fn process_ports(&mut self, left: &mut [f32], right: &mut [f32], _: (&[f32], &[f32]), sends: &mut [(&mut [f32], &mut [f32])]) {
        let three = self.v[BANDS] > 0.5;
        for i in 0..left.len() {
            let x = [left[i], right[i]];
            let mut bands = [[0.0; 2]; 3];
            if let Some(m) = &mut self.masks {
                m.next(x, &mut bands);
            } else {
                for side in 0..2 {
                    let [first, second, around] = &mut self.cross[side];
                    let (low, rest) = first.next(x[side], &self.at[0]);
                    if three {
                        let (mid, high) = second.next(rest, &self.at[1]);
                        // The low band takes the second split's phase too.
                        let (a, b) = around.next(low, &self.at[1]);
                        (bands[0][side], bands[1][side], bands[2][side]) = (a + b, mid, high);
                    } else {
                        (bands[0][side], bands[2][side]) = (low, rest);
                    }
                }
            }
            let mut out = [0.0; 2];
            for (k, band) in bands.iter().enumerate() {
                let (main, send) = (self.gains[0][k].next(), self.gains[1][k].next());
                out = [out[0] + band[0] * main, out[1] + band[1] * main];
                if let Some((l, r)) = sends.get_mut(k).filter(|(l, _)| i < l.len()) {
                    (l[i], r[i]) = (band[0] * send, band[1] * send);
                }
            }
            (left[i], right[i]) = (out[0], out[1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> BandSplitter {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        BandSplitter::new(RATE, &v)
    }

    #[test]
    fn the_bands_add_up_flat_for_every_slope() {
        for filter in 0..2 {
            for slope in 0..8 {
                for hz in [50.0, 200.0, 1000.0, 3200.0, 9000.0] {
                    let g = db(steady(&mut with(&[(FILTER, filter), (LOW_SLOPE, slope), (HIGH_SLOPE, slope)]), hz, 0.5) / 0.5);
                    assert!(g.abs() < 0.1, "{filter} {slope} {hz}: {g}");
                }
            }
        }
    }

    #[test]
    fn slopes_fall_as_named() {
        // An octave over the split, the low band alone.
        let low = |filter, slope, hz| {
            let cut = KNOBS[LOW].parse("1 kHz").unwrap();
            let set = [(FILTER, filter), (BANDS, 0), (LOW, cut), (LOW_SLOPE, slope), (MAIN + 6, 1), (PRECISION, 3)];
            db(steady(&mut with(&set), hz, 0.5) / 0.5)
        };
        for (slope, fall) in [(1, 12.0), (3, 24.0), (5, 48.0)] {
            for filter in 0..2 {
                let octave = low(filter, slope, 2000.0) - low(filter, slope, 4000.0);
                assert!((octave - fall).abs() < 0.12 * fall, "{filter} {slope}: {octave}");
            }
        }
        assert!((low(0, 3, 1000.0) + 6.0).abs() < 0.1);
    }

    #[test]
    fn sends_carry_the_bands_with_their_own_levels() {
        let mut p = with(&[(MAIN + 3, 1), (MAIN + 4, 1), (MAIN + 5, 1), (SENDS + 1, -200), (SENDS + 5, 1)]);
        let x = sine(1000.0, 0.5, 9600);
        let (mut l, mut r) = (x.clone(), x.clone());
        let mut out = vec![vec![0.0; 9600]; 6];
        let mut sends: Vec<_> = out.chunks_mut(2).map(|c| c.split_at_mut(1)).map(|(a, b)| (&mut a[0][..], &mut b[0][..])).collect();
        p.process_ports(&mut l, &mut r, Default::default(), &mut sends);
        assert!(l.iter().all(|x| *x == 0.0));
        assert!((level(&out[2][4800..], 1000.0) - 0.05).abs() < 0.005 && out[4].iter().all(|x| *x == 0.0));
        assert!(level(&out[0][4800..], 1000.0) < 0.02);
    }
}
