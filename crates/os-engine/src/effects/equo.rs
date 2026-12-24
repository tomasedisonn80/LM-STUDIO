// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's morphing graphic equalizer (Lemon Morph EQ), after the public manual of EQUO: 31 bands a third of an
//! octave apart, each with a level, a place between the sides and a level for a second output, in a master bank and
//! eight banks that one knob morphs through.
//!
//! The bands are parallel band-passes. The input stays whole and each band adds its share times how far its gain is
//! from 1, so a flat curve changes nothing at all. What the bands leave out of the input (most of it at
//! the top of the spectrum) gets the last band's gain, so that a curve all at one level is that level for every tone. The whole runs twice, each time
//! with the gains' square roots, which makes the slopes between unlike bands twice as steep. How FL Studio stores the settings is not public, so the saved state
//! and the scales are Lemon Studio's own.

use super::oversample::Oversampler;
use super::planar::{at, Glide, Planar};
use os_dsp::level::curve;

pub const PARAMS: usize = 12;
pub const SHIFT: usize = 0;
pub const MIX: usize = 1;
pub const MORPH: usize = 2;
pub const SMOOTH: usize = 3;
pub const VOLUME: usize = 4;
pub const SEND_ONLY: usize = 5;
pub const ADD: usize = 6;
pub const OVERSAMPLE: usize = 7;
pub const WIDTH: usize = 8;
/// What the editor shows: the bank (0: the master), what of it, and the tool it is drawn with.
pub const BANK: usize = 9;
pub const SHOW: usize = 10;
pub const TOOL: usize = 11;

pub const FULL: i32 = 1000;
pub const RANGES: [(i32, i32); PARAMS] =
    [(-FULL, FULL), (-FULL, FULL), (0, 700), (0, 100), (0, 320), (0, 1), (0, 1), (0, 1), (0, 100), (0, 8), (0, 2), (0, 2)];
pub const DEFAULTS: [i32; PARAMS] = [0, FULL, 0, 0, 256, 0, 0, 0, 50, 1, 0, 0];

pub const VERSION: i32 = 1;
pub const BANDS: usize = 31;
pub const BANKS: usize = 9;
/// The curves of a bank.
pub const LEVEL: usize = 0;
pub const PAN: usize = 1;
pub const SEND: usize = 2;
const KINDS: usize = 3;
/// Bytes before the curves: the version and the settings.
const HEAD: usize = 4 * (1 + PARAMS);
const SWITCHES: usize = HEAD + 2 * BANKS * KINDS * BANDS;
pub const STATE_LEN: usize = SWITCHES + KINDS * BANDS;

/// What a band's switch says: it does nothing, it works, or it works and drawing leaves it alone.
pub const OFF: u8 = 0;
pub const ON: u8 = 1;
pub const LOCKED: u8 = 2;

/// The middle of a band: 20 Hz to 20 kHz.
pub fn band_hz(k: f32) -> f32 {
    20.0 * 1000f32.powf(k / (BANDS - 1) as f32)
}

/// The curves of all banks, each value from -1000 to 1000, and the switches of the bands of each kind of curve.
#[derive(Clone, PartialEq)]
pub struct Curves(pub [[[i16; BANDS]; KINDS]; BANKS], pub [[u8; BANDS]; KINDS]);

impl Default for Curves {
    /// Level and side in the middle, the second output's levels full.
    fn default() -> Self {
        Curves([[[0; BANDS], [0; BANDS], [FULL as i16; BANDS]]; BANKS], [[ON; BANDS]; KINDS])
    }
}

impl Curves {
    /// Those of a saved state; a short one's missing values are the start's.
    pub fn of(raw: &[u8]) -> Curves {
        let mut c = Curves::default();
        let stored = raw.get(HEAD..raw.len().min(SWITCHES)).unwrap_or(&[]).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]));
        for (to, v) in c.0.iter_mut().flatten().flatten().zip(stored) {
            *to = v.clamp(-FULL as i16, FULL as i16);
        }
        for (to, v) in c.1.iter_mut().flatten().zip(raw.get(SWITCHES..).unwrap_or(&[])) {
            *to = (*v).min(LOCKED);
        }
        c
    }

    /// `raw` with these curves.
    pub fn written(&self, raw: &[u8]) -> Vec<u8> {
        let mut out = raw.to_vec();
        out.resize(HEAD, 0);
        out.extend(self.0.iter().flatten().flatten().flat_map(|v| v.to_le_bytes()));
        out.extend(self.1.iter().flatten());
        out
    }

    /// Curve `kind` of the banks 1 to 8 as morphed and shifted, from -1 to 1.
    pub fn shape(&self, kind: usize, morph: i32, shift: i32) -> [f32; BANDS] {
        let place = morph.clamp(0, 700) as f32 / 100.0;
        let bank = (place as usize).min(6);
        let t = place - bank as f32;
        let mixed: [f32; BANDS] = std::array::from_fn(|k| {
            let (a, b) = (f32::from(self.0[1 + bank][kind][k]), f32::from(self.0[2 + bank][kind][k]));
            (a + (b - a) * t) / FULL as f32
        });
        // Up to all 30 steps either way; the ends' values follow behind.
        let by = shift as f32 / FULL as f32 * (BANDS - 1) as f32;
        std::array::from_fn(|k| {
            let from = (k as f32 - by).clamp(0.0, (BANDS - 1) as f32);
            let i = (from as usize).min(BANDS - 2);
            mixed[i] + (mixed[i + 1] - mixed[i]) * (from - i as f32)
        })
    }
}

/// A new instance's saved state.
pub fn default_state() -> Vec<u8> {
    let head: Vec<u8> = std::iter::once(&VERSION).chain(&DEFAULTS).flat_map(|v| v.to_le_bytes()).collect();
    Curves::default().written(&head)
}

/// A level curve's value as a gain: 18 dB at the top, silence at the bottom.
pub fn gain(x: f32) -> f32 {
    if x >= 0.0 { 10f32.powf(x * 0.9) } else { (1.0 + x.max(-1.0)).powi(2) }
}

/// The curve's value for a gain in dB, within what it reaches.
pub fn place_of(db: f32) -> f32 {
    if db >= 0.0 { (db / 18.0).min(1.0) } else { 10f32.powf(db / 40.0) - 1.0 }
}

/// The gains of each band, one side after the other: the main output's, then the second output's.
type Gains = [[f32; 2]; 2];

/// The gains of band `k` for the settings.
fn gains_of(c: &Curves, v: &[i32; PARAMS]) -> [Gains; BANDS] {
    let mix = v[MIX] as f32 / FULL as f32;
    let [level, pan, send] = [LEVEL, PAN, SEND].map(|kind| c.shape(kind, v[MORPH], v[SHIFT]));
    std::array::from_fn(|k| {
        let master = |kind: usize| f32::from(c.0[0][kind][k]) / FULL as f32;
        let works = |kind: usize| c.1[kind][k] != OFF;
        let g = if works(LEVEL) { gain(level[k] * mix) * gain(master(LEVEL)) } else { 1.0 };
        let p = if works(PAN) { (pan[k] * mix + master(PAN)).clamp(-1.0, 1.0) } else { 0.0 };
        let s = if works(SEND) { 0.25 * (send[k] + 1.0) * (master(SEND) + 1.0) } else { 1.0 };
        let sides = [g * (1.0 - p).min(1.0), g * (1.0 + p).min(1.0)];
        [sides, sides.map(|x| x * s)]
    })
}

/// Bands added below and above, which repeat the end bands' gains so that these reach to the ends of the spectrum.
const BELOW: usize = 17;
const ABOVE: usize = 8;
const ALL: usize = BELOW + BANDS + ABOVE;
/// Frames between two looks at the gains.
const STEP: usize = 32;

/// The filters of one channel.
#[derive(Clone)]
struct Bank {
    a: [f32; ALL],
    b: [f32; ALL],
}

/// The filters' constants.
struct Consts {
    g: [f32; ALL],
    d: [f32; ALL],
    k: f32,
    /// What makes the bands' sum 1.
    scale: f32,
}

impl Consts {
    fn new(width: i32, rate: f32) -> Consts {

        let q = 6.0 * 0.25f32.powf(width as f32 / 100.0);
        let k = 1.0 / q;
        let hz: [f32; ALL] = std::array::from_fn(|i| band_hz(i as f32 - BELOW as f32));
        let mut g = [0.0; ALL];
        let mut d = [0.0; ALL];
        for i in 0..ALL {
            // Bands that do not fit under half the rate stay silent.
            if hz[i] < 0.49 * rate {
                g[i] = (std::f32::consts::PI * hz[i] / rate).tan();
                d[i] = 1.0 / (1.0 + g[i] * (g[i] + k));
            }
        }
        // The sum at the middle band.
        let sum: f32 = hz.iter().map(|f| {
            let x = q * (hz[BELOW + 15] / f - f / hz[BELOW + 15]);
            1.0 / (1.0 + x * x)
        }).sum();
        Consts { g, d, k, scale: 1.0 / sum }
    }
}

impl Bank {
    /// `x` with its bands' gains less 1 in `gains`.
    #[inline]
    fn next(&mut self, x: f32, c: &Consts, gains: &[f32; ALL]) -> f32 {
        const N: usize = 8;
        let (mut sum, mut all) = ([0.0f32; N], [0.0f32; N]);
        for i in 0..ALL {
            let band = (self.a[i] + c.g[i] * (x - self.b[i])) * c.d[i];
            let low = self.b[i] + c.g[i] * band;
            self.a[i] = 2.0 * band - self.a[i] + 1e-20;
            self.b[i] = 2.0 * low - self.b[i];
            sum[i % N] += band * gains[i];
            all[i % N] += band;
        }
        let k = c.k * c.scale;
        x + sum.iter().sum::<f32>() * k + gains[ALL - 1] * (x - all.iter().sum::<f32>() * k)
    }
}

/// The gains as the filters use them: per output and side, all bands.
type Spread = [[[f32; ALL]; 2]; 2];

pub struct Equo {
    rate: u32,
    v: [i32; PARAMS],
    curves: Curves,
    consts: Consts,
    /// Per output and side, the two passes.
    banks: [[[Bank; 2]; 2]; 2],
    over: [Oversampler; 2],
    want: Spread,
    /// The gains at the last look, now, and what each frame adds.
    now: Spread,
    slope: Spread,
    /// Frames until the next look.
    left: usize,
    volume: Glide,
}

impl Equo {
    pub fn new(rate: u32, v: &[i32], state: &[u8]) -> Equo {
        let zero = [[[0.0; ALL]; 2]; 2];
        let mut e = Equo {
            rate,
            v: std::array::from_fn(|k| v[k]),
            curves: Curves::of(state),
            consts: Consts::new(50, rate as f32),
            banks: std::array::from_fn(|_| std::array::from_fn(|_| std::array::from_fn(|_| Bank { a: [0.0; ALL], b: [0.0; ALL] }))),
            over: Default::default(),
            want: zero,
            now: zero,
            slope: zero,
            left: 0,
            volume: Glide::new(rate, 0.0),
        };
        e.filters();
        e.derive();
        e.reset();
        e
    }

    fn doubled(&self) -> bool {
        self.v[OVERSAMPLE] != 0
    }

    fn filters(&mut self) {
        let rate = self.rate as f32 * if self.doubled() { 2.0 } else { 1.0 };
        self.consts = Consts::new(at(&self.v, WIDTH, RANGES[WIDTH]), rate);
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        let gains = gains_of(&self.curves, &v);
        for i in 0..ALL {
            let g = &gains[i.saturating_sub(BELOW).min(BANDS - 1)];
            for side in 0..2 {
                // What a band adds to the whole input.
                self.want[0][side][i] = g[0][side].sqrt() - 1.0;
                self.want[1][side][i] = g[1][side].sqrt() - 1.0;
            }
        }
        self.volume.set(curve(v[VOLUME] as f32 / 256.0));
    }

    /// The gains move on towards what is wanted.
    fn look(&mut self) {
        let seconds = 0.005 * 400f32.powf(at(&self.v, SMOOTH, RANGES[SMOOTH]) as f32 / 100.0);
        let k = 1.0 - (-(STEP as f32) / (seconds * self.rate as f32)).exp();
        let all = self.want.iter().flatten().flatten().zip(self.now.iter_mut().flatten().flatten()).zip(self.slope.iter_mut().flatten().flatten());
        for ((want, now), slope) in all {
            let d = want - *now;
            if d.abs() < 1e-5 {
                (*now, *slope) = (*want, 0.0);
            } else {
                *slope = d * k / STEP as f32;
            }
        }
    }

    fn work(&mut self, left: &mut [f32], right: &mut [f32], mut send: Option<(&mut [f32], &mut [f32])>) {
        let doublings = usize::from(self.doubled());
        let (add, muted) = (self.v[ADD] != 0, self.v[SEND_ONLY] != 0);
        for i in 0..left.len().min(right.len()) {
            if self.left == 0 {
                self.look();
                self.left = STEP;
            }
            self.left -= 1;
            for (now, slope) in self.now.iter_mut().flatten().flatten().zip(self.slope.iter().flatten().flatten()) {
                *now += slope;
            }
            let volume = self.volume.next();
            for side in 0..2 {
                let x = if side == 0 { left[i] } else { right[i] };
                let (c, now) = (&self.consts, &self.now);
                let [main, second] = &mut self.banks;
                let sends = send.is_some();
                let mut last = (0.0, 0.0);
                // Nothing here makes new overtones, so of two frames at twice the rate the last one is the output.
                self.over[side].next(x, doublings, &mut |x| {
                    let pass = |banks: &mut [Bank; 2], gains| banks.iter_mut().fold(x, |x, b| b.next(x, c, gains));
                    last.0 = pass(&mut main[side], &now[0][side]);
                    if sends {
                        last.1 = pass(&mut second[side], &now[1][side]);
                    }
                    x
                });
                let (m, s) = last;
                let out = if muted { 0.0 } else { m * volume } + if add { x } else { 0.0 };
                if side == 0 { left[i] = out } else { right[i] = out }
                if let Some((l, r)) = &mut send {
                    if side == 0 { l[i] = s * volume } else { r[i] = s * volume }
                }
            }
        }
    }
}

impl Planar for Equo {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] == self.v {
            return;
        }
        let same = self.v[WIDTH] == v[WIDTH] && self.v[OVERSAMPLE] == v[OVERSAMPLE];
        self.v.copy_from_slice(&v[..PARAMS]);
        if !same {
            self.filters();
        }
        self.derive();
    }
    fn set_state(&mut self, raw: &[u8]) {
        self.curves = Curves::of(raw);
        self.derive();
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.volume.set_rate(rate);
        self.filters();
        self.reset();
    }
    fn reset(&mut self) {
        for b in self.banks.iter_mut().flatten().flatten() {
            b.a.fill(0.0);
            b.b.fill(0.0);
        }
        self.over = Default::default();
        self.now = self.want;
        self.slope = [[[0.0; ALL]; 2]; 2];
        self.left = 0;
        self.volume.end();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.work(left, right, None);
    }
    fn process_send(&mut self, left: &mut [f32], right: &mut [f32], send_l: &mut [f32], send_r: &mut [f32]) {
        self.work(left, right, Some((send_l, send_r)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(changes: &[(usize, i32)], draw: impl Fn(&mut Curves)) -> Equo {
        let mut v = DEFAULTS;
        changes.iter().for_each(|&(k, x)| v[k] = x);
        let mut c = Curves::default();
        draw(&mut c);
        Equo::new(RATE, &v, &c.written(&default_state()))
    }

    #[test]
    fn a_flat_curve_changes_nothing_and_the_state_reads_back() {
        let x = sine(440.0, 0.7, 9600);
        assert_eq!(run(&mut with(&[], |_| ()), &x, &x).0, x);
        assert_eq!(default_state().len(), STATE_LEN);
        let mut c = Curves::default();
        c.0[8][SEND][30] = -321;
        assert!(Curves::of(&c.written(&default_state())) == c);
        c.1[PAN][3] = LOCKED;
        let raw = c.written(&default_state());
        assert!(Curves::of(&raw) == c && raw.len() == STATE_LEN);
        assert!(Curves::of(&[]) == Curves::default());
        // A state from before the switches has them all on.
        assert!(Curves::of(&default_state()[..SWITCHES]) == Curves::default());
    }

    #[test]
    fn a_whole_curve_moves_every_tone_alike() {
        for width in [0, 50, 100] {
            for over in [0, 1] {
                for hz in [30.0, 100.0, 1000.0, 1120.0, 8000.0, 16000.0] {
                    let mut e = with(&[(WIDTH, width), (OVERSAMPLE, over)], |c| c.0[1][LEVEL] = [500; BANDS]);
                    let d = db(steady(&mut e, hz, 0.1) / 0.1);
                    assert!((d - 9.0).abs() < 0.01, "{hz} Hz, width {width}, over {over}: {d}");
                }
            }
        }
    }

    #[test]
    fn a_curve_shapes_its_bands_and_mix_turns_it_over() {
        // Band 17 is 1 kHz.
        let up = |c: &mut Curves| (15..20).for_each(|k| c.0[1][LEVEL][k] = 1000);
        let at = |changes: &[(usize, i32)], hz| db(steady(&mut with(changes, up), hz, 0.05) / 0.05);
        assert!(at(&[], 1000.0) > 14.0 && at(&[], 60.0).abs() < 1.5);
        assert!(at(&[(MIX, -1000)], 1000.0) < -9.0 && at(&[(MIX, 0)], 1000.0).abs() < 0.01);
        // A third of the range is ten bands: a decade.
        assert!(at(&[(SHIFT, 333)], 10000.0) > 14.0 && at(&[(SHIFT, 333)], 1000.0) < 3.0);
        // Bank 2 is flat.
        assert!(at(&[(MORPH, 100)], 1000.0).abs() < 0.01 && (5.0..10.0).contains(&at(&[(MORPH, 50)], 1000.0)));
        let silent = |changes: &[(usize, i32)]| steady(&mut with(changes, |c| c.0[0][LEVEL] = [-1000; BANDS]), 1000.0, 0.5);
        assert!(silent(&[]) < 0.01 && (silent(&[(ADD, 1)]) - 0.5).abs() < 0.01);
    }

    #[test]
    fn a_band_turned_off_does_nothing() {
        for (switch, heard) in [(OFF, 0.5), (LOCKED, 0.0), (ON, 0.0)] {
            let mut e = with(&[], |c| (c.0[1][LEVEL], c.1[LEVEL]) = ([-1000; BANDS], [switch; BANDS]));
            assert!((steady(&mut e, 1000.0, 0.5) - heard).abs() < 0.01, "{switch}");
        }
    }

    #[test]
    fn bands_pan_and_reach_the_second_output() {
        let mut e = with(&[], |c| {
            c.0[1][PAN] = [1000; BANDS];
            c.0[1][SEND][..18].fill(-1000);
        });
        let x: Vec<f32> = sine(200.0, 0.3, 48000).iter().zip(sine(6000.0, 0.3, 48000)).map(|(a, b)| a + b).collect();
        let (mut l, mut r) = (x.clone(), x);
        let (mut sl, mut sr) = (vec![9.0; 48000], vec![9.0; 48000]);
        e.process_send(&mut l, &mut r, &mut sl, &mut sr);
        assert!(level(&l[24000..], 200.0) < 0.01 && (level(&r[24000..], 200.0) - 0.3).abs() < 0.01);
        assert!(level(&sr[24000..], 200.0) < 0.03 && (level(&sr[24000..], 6000.0) - 0.3).abs() < 0.03);
        let mut e = with(&[(SEND_ONLY, 1)], |_| ());
        let x = r.clone();
        e.process_send(&mut l, &mut r, &mut sl, &mut sr);
        assert!(l.iter().chain(&r).all(|&v| v == 0.0) && sr == x);
    }

    #[test]
    fn smooth_slows_the_change() {
        let moved = |smooth| {
            let mut e = with(&[(SMOOTH, smooth)], |c| c.0[2][LEVEL] = [-1000; BANDS]);
            let mut v = DEFAULTS;
            (v[SMOOTH], v[MORPH]) = (smooth, 100);
            e.set(&v);
            let x = sine(1000.0, 0.5, 9600);
            let (y, _) = run(&mut e, &x, &x);
            level(&y[4800..], 1000.0)
        };
        assert!(moved(0) < 0.01 && moved(100) > 0.4);
    }
}
