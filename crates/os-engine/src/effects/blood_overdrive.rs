// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's soft overdrive (Lemon Overdrive), configured from a Fruity Blood Overdrive saved state.
//!
//! The order of the stages is the public manual's: band-pass (Pre Band, Color), preamplifier (Pre Amp, x100), a
//! two-pole low-pass (Post Filter), gain reduction (Post Gain), digital clipping. The manual also says that a signal
//! may leave the preamplifier up to 300% louder than it came. The scales of the knobs are Lemon Studio's choice.

use super::planar::{at, Glide, Planar};
use std::f32::consts::FRAC_1_SQRT_2;

pub const PARAMS: usize = 6;
pub const PRE_BAND: usize = 0;
pub const COLOR: usize = 1;
pub const PRE_AMP: usize = 2;
pub const X100: usize = 3;
pub const POST_FILTER: usize = 4;
pub const POST_GAIN: usize = 5;

pub const FULL: i32 = 10000;
pub const RANGES: [(i32, i32); PARAMS] = [(0, FULL), (0, FULL), (0, FULL), (0, 1), (0, FULL), (0, FULL)];
pub const DEFAULTS: [i32; PARAMS] = [0, 5000, 0, 0, 0, FULL];

fn share(v: i32) -> f32 {
    v as f32 / FULL as f32
}

/// The centre of the band before the drive.
pub fn color_hz(v: i32) -> f32 {
    80.0 * 100f32.powf(share(v))
}

/// The low-pass after the drive: open at 0.
pub fn post_filter_hz(v: i32) -> Option<f32> {
    (v > 0).then(|| 20000.0 * 0.01f32.powf(share(v)))
}

/// What the preamplifier multiplies by.
pub fn drive(v: i32, x100: i32) -> f32 {
    1.0 + share(v) * if x100 != 0 { 1000.0 } else { 10.0 }
}

/// The preamplifier's curve: three times as loud near zero, 1 at the top.
#[inline]
pub fn shape(x: f32) -> f32 {
    let y = (1.0 - (-3.0 * x.abs()).exp()) * (1.0 / (1.0 - 0.049_787_07));
    y.min(1.0).copysign(x)
}

/// A state-variable filter (trapezoidal), low-pass and band-pass.
#[derive(Clone, Copy, Default)]
pub(crate) struct Svf {
    a: f32,
    b: f32,
}

/// Its constants for a cutoff and a damping `k` (1 / Q).
#[derive(Clone, Copy, Default)]
pub(crate) struct SvfAt {
    g: f32,
    k: f32,
    d: f32,
}

impl SvfAt {
    pub fn new(hz: f32, k: f32, rate: f32) -> SvfAt {
        let g = (std::f32::consts::PI * (hz / rate).clamp(1e-5, 0.49)).tan();
        SvfAt { g, k, d: 1.0 / (1.0 + g * (g + k)) }
    }
}

impl Svf {
    /// The low-pass and the band-pass (1 at its centre).
    #[inline]
    pub fn next(&mut self, x: f32, c: &SvfAt) -> (f32, f32) {
        let band = (self.a + c.g * (x - self.b)) * c.d;
        let low = self.b + c.g * band;
        self.a = 2.0 * band - self.a + 1e-20;
        self.b = 2.0 * low - self.b;
        (low, band * c.k)
    }
}

pub struct Overdrive {
    rate: f32,
    v: [i32; PARAMS],
    pre: [Svf; 2],
    post: [Svf; 2],
    pre_at: SvfAt,
    post_at: SvfAt,
    open: bool,
    band: Glide,
    drive: Glide,
    gain: Glide,
}

impl Overdrive {
    pub fn new(rate: u32, v: &[i32]) -> Overdrive {
        let g = Glide::new(rate, 0.0);
        let mut o = Overdrive {
            rate: rate as f32,
            v: std::array::from_fn(|k| v[k]),
            pre: Default::default(),
            post: Default::default(),
            pre_at: SvfAt::default(),
            post_at: SvfAt::default(),
            open: true,
            band: g,
            drive: g,
            gain: g,
        };
        o.derive();
        o.reset();
        o
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        self.pre_at = SvfAt::new(color_hz(v[COLOR]), 1.0, self.rate);
        let hz = post_filter_hz(v[POST_FILTER]);
        self.open = hz.is_none();
        self.post_at = SvfAt::new(hz.unwrap_or(20000.0), 2.0 * FRAC_1_SQRT_2, self.rate);
        self.band.set(share(v[PRE_BAND]));
        self.drive.set(drive(v[PRE_AMP], v[X100]));
        self.gain.set(share(v[POST_GAIN]));
    }
}

impl Planar for Overdrive {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
        for g in [&mut self.band, &mut self.drive, &mut self.gain] {
            g.set_rate(rate);
        }
        self.derive();
        self.reset();
    }
    fn reset(&mut self) {
        (self.pre, self.post) = Default::default();
        for g in [&mut self.band, &mut self.drive, &mut self.gain] {
            g.end();
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let (band, drive, gain) = (self.band.next(), self.drive.next(), self.gain.next());
            for (c, s) in [l, r].into_iter().enumerate() {
                let (_, bp) = self.pre[c].next(*s, &self.pre_at);
                let x = shape((*s + (bp - *s) * band) * drive);
                let (low, _) = self.post[c].next(x, &self.post_at);
                *s = (if self.open { x } else { low } * gain).clamp(-1.0, 1.0);
            }
        }
    }
}

/// The band-pass before the drive at `hz`, for the editor's picture.
pub fn band_gain(v: &[i32], hz: f32) -> f32 {
    let f = hz / color_hz(v[COLOR]);
    let (re, im) = (1.0 - f * f, f);
    // H = jf / (1 - f^2 + jf), mixed with the input by Pre Band.
    let d = re * re + im * im;
    let (hr, hi) = (im * im / d, f * re / d);
    let b = share(v[PRE_BAND]);
    (1.0 - b + b * hr).hypot(b * hi)
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn quiet_sounds_come_out_three_times_louder_and_none_above_full_scale() {
        let quiet = steady(&mut Overdrive::new(RATE, &DEFAULTS), 1000.0, 0.001) / 0.001;
        assert!((3.0..3.3).contains(&quiet), "{quiet}");
        let x = sine(200.0, 1.0, 9600);
        let (l, _) = run(&mut Overdrive::new(RATE, &[0, 5000, FULL, 1, 0, FULL]), &x, &x);
        assert!(l.iter().all(|v| v.abs() <= 1.0));
        // Driven a thousandfold it is a square wave.
        assert!(level(&l, 200.0) > 1.25 && level(&l, 600.0) > 0.4);
    }

    #[test]
    fn the_filters_act_before_and_after_the_drive() {
        let mut band = DEFAULTS;
        (band[PRE_BAND], band[COLOR]) = (FULL, 5000);
        assert!((color_hz(5000) - 800.0).abs() < 0.1);
        let at = |v: &[i32], hz| steady(&mut Overdrive::new(RATE, v), hz, 0.001);
        assert!(at(&band, 100.0) < 0.2 * at(&band, 800.0));
        let mut post = DEFAULTS;
        post[POST_FILTER] = FULL;
        assert!(at(&post, 2000.0) < 0.02 * at(&DEFAULTS, 2000.0));
        let mut half = DEFAULTS;
        half[POST_GAIN] = 5000;
        assert!((at(&half, 500.0) / at(&DEFAULTS, 500.0) - 0.5).abs() < 1e-3);
    }
}
