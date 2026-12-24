// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's drawn-curve distortion (Lemon Wave Shaper), configured from a Fruity WaveShaper saved state.
//!
//! The saved state is a 22-byte header and a curve in the layout that FL's other plugins store ([`os_dsp::curve`]).
//! From the public manual: unipolar shapes both halves of the wave with one curve, bipolar gives each half its own
//! half of the graph. The level knobs follow the shared level curve.

use super::oversample::Oversampler;
use super::planar::{at, Glide, Planar};
use os_dsp::curve::{map_table, Curve, Point, MAP};
use os_dsp::level::curve as level_curve;
use os_dsp::num::Reader;

/// The int settings (ints 1 to 3 of the state), the two switches (bytes 16 and 17) and the oversampling, which has no
/// known place in the state.
pub const PARAMS: usize = 6;
pub const PRE: usize = 0;
pub const MIX: usize = 1;
pub const POST: usize = 2;
pub const BIPOLAR: usize = 3;
pub const CENTRE: usize = 4;
pub const OVERSAMPLE: usize = 5;

pub const RANGES: [(i32, i32); PARAMS] = [(64, 192), (0, 128), (0, 128), (0, 1), (0, 1), (0, 3)];
pub const DEFAULTS: [i32; PARAMS] = [128, 128, 128, 0, 0, 0];
/// Where the curve starts.
pub const HEADER: usize = 22;
const TABLE: usize = 4096;

/// A straight line from the bottom left to the top right: nothing changes.
pub fn straight() -> Curve {
    let mut c = Curve::default_of(MAP);
    c.points = vec![Point::default(), Point { dist: 1.0, level: 1.0, ..Point::default() }];
    c.keep_sytrus();
    c
}

/// The curve of a saved state.
pub fn curve_of(state: &[u8]) -> Option<Curve> {
    let b = state.get(HEADER..)?;
    // The kind is read as it is, so that a curve stored as an envelope shows and plays.
    let kind = i32::from_le_bytes(b.get(..4)?.try_into().ok()?);
    let mut c = Curve::read(&mut Reader::new(b), kind)?;
    c.kind = MAP;
    c.keep_sytrus();
    Some(c)
}

/// The state with the curve's points replaced; what surrounds them stays as stored.
pub fn with_curve(state: &[u8], points: &[Point]) -> Vec<u8> {
    let b = state.get(HEADER..).unwrap_or_default();
    let kind = b.get(..4).map_or(MAP, |k| i32::from_le_bytes(k.try_into().unwrap()));
    let mut c = Curve::read(&mut Reader::new(b), kind).unwrap_or_else(straight);
    c.points = points.to_vec();
    let mut out = state.get(..HEADER).map_or_else(|| default_state()[..HEADER].to_vec(), <[u8]>::to_vec);
    c.write(&mut out);
    out
}

/// A new instance's saved state.
pub fn default_state() -> Vec<u8> {
    let mut b = super::state_of(&[1, DEFAULTS[PRE], DEFAULTS[MIX], DEFAULTS[POST]]);
    b.extend([0; 6]);
    straight().write(&mut b);
    b
}

/// The curve as output levels for inputs from the graph's left to its right, 0..1.
pub fn table(c: &Curve, n: usize) -> Vec<f32> {
    if c.is_flat() { vec![c.points[0].level; n + 1] } else { map_table(c, 0.0, 1.0 / n as f64, n) }
}

/// The table's value at `x` (0..1).
#[inline]
fn look(t: &[f32], x: f32) -> f32 {
    let p = x.clamp(0.0, 1.0) * (t.len() - 1) as f32;
    let i = (p as usize).min(t.len() - 2);
    t[i] + (t[i + 1] - t[i]) * (p - i as f32)
}

/// A sample through the curve.
#[inline]
pub fn shape(t: &[f32], bipolar: bool, x: f32) -> f32 {
    if bipolar { 2.0 * look(t, 0.5 + 0.5 * x) - 1.0 } else { look(t, x.abs()).copysign(x) }
}

pub struct WaveShaper {
    rate: u32,
    v: [i32; PARAMS],
    raw: Vec<u8>,
    table: Vec<f32>,
    over: [Oversampler; 2],
    dc: [f32; 2],
    dc_k: f32,
    pre: Glide,
    mix: Glide,
    post: Glide,
}

impl WaveShaper {
    pub fn new(rate: u32, v: &[i32], raw: &[u8]) -> WaveShaper {
        let g = Glide::new(rate, 1.0);
        let mut w = WaveShaper {
            rate,
            v: std::array::from_fn(|k| v[k]),
            raw: Vec::new(),
            table: table(&straight(), TABLE),
            over: Default::default(),
            dc: [0.0; 2],
            dc_k: 0.0,
            pre: g,
            mix: g,
            post: g,
        };
        w.set_state(raw);
        w.derive();
        w.reset();
        w
    }

    /// From a saved state; `None` when its header or its curve cannot be read.
    pub fn from_state(rate: u32, b: &[u8]) -> Option<WaveShaper> {
        curve_of(b)?;
        let [pre, mix, post] = super::ints(b, 1)?;
        Some(WaveShaper::new(rate, &[pre, mix, post, i32::from(b[16] & 1), i32::from(b[17] & 1), 0], b))
    }

    fn derive(&mut self) {
        let knob = |k| level_curve(at(&self.v, k, RANGES[k]) as f32 / 128.0);
        self.pre.set(knob(PRE));
        self.mix.set(at(&self.v, MIX, RANGES[MIX]) as f32 / 128.0);
        self.post.set(knob(POST));
        self.dc_k = 1.0 - (-std::f32::consts::TAU * 5.0 / self.rate as f32).exp();
    }
}

impl Planar for WaveShaper {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        if raw != self.raw {
            self.raw = raw.to_vec();
            if let Some(c) = curve_of(raw) {
                self.table = table(&c, TABLE);
            }
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
        for g in [&mut self.pre, &mut self.mix, &mut self.post] {
            g.set_rate(rate);
        }
        self.derive();
        self.reset();
    }
    fn reset(&mut self) {
        (self.over, self.dc) = Default::default();
        for g in [&mut self.pre, &mut self.mix, &mut self.post] {
            g.end();
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let bipolar = self.v[BIPOLAR] != 0;
        let doublings = at(&self.v, OVERSAMPLE, RANGES[OVERSAMPLE]) as usize;
        let table = &self.table[..];
        for (l, r) in left.iter_mut().zip(right) {
            let (pre, mix, post) = (self.pre.next(), self.mix.next(), self.post.next());
            for (c, s) in [l, r].into_iter().enumerate() {
                let dry = *s;
                let wet = self.over[c].next(dry * pre, doublings, &mut |x| shape(table, bipolar, x));
                let mut y = (if mix == 1.0 { wet } else { dry + (wet - dry) * mix }) * post;
                if self.v[CENTRE] != 0 {
                    self.dc[c] += (y - self.dc[c]) * self.dc_k;
                    y -= self.dc[c];
                }
                *s = y;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn points(p: &[(f32, f32)]) -> Vec<Point> {
        p.iter().map(|&(dist, level)| Point { dist, level, ..Point::default() }).collect()
    }

    #[test]
    fn a_new_one_passes_the_signal() {
        let x = sine(300.0, 0.9, 4800);
        let mut w = WaveShaper::from_state(RATE, &default_state()).unwrap();
        let (l, _) = run(&mut w, &x, &x);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(WaveShaper::from_state(RATE, &default_state()[..40]).is_none());
    }

    #[test]
    fn unipolar_treats_both_halves_alike_and_bipolar_does_not() {
        // The lower half of the graph rises to the top, the upper half stays there.
        let mut state = with_curve(&default_state(), &points(&[(0.0, 0.0), (0.5, 1.0), (0.5, 1.0)]));
        let x = sine(300.0, 0.25, 4800);
        let (l, _) = run(&mut WaveShaper::from_state(RATE, &state).unwrap(), &x, &x);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - 2.0 * b).abs() < 1e-3));
        state[16] = 1;
        let (l, _) = run(&mut WaveShaper::from_state(RATE, &state).unwrap(), &x, &x);
        for (a, b) in l.iter().zip(&x) {
            let want = if *b < 0.0 { 1.0 + 4.0 * b * 0.5 * 1.0 - 0.0 } else { 1.0 };
            assert!((a - want.min(1.0)).abs() < 1e-2, "{b} gives {a}, not {want}");
        }
        // Centre takes the offset out.
        state[17] = 1;
        let x = sine(300.0, 0.25, 96000);
        let (l, _) = run(&mut WaveShaper::from_state(RATE, &state).unwrap(), &x, &x);
        assert!((l[48000..].iter().sum::<f32>() / 48000.0).abs() < 0.01);
    }

    #[test]
    fn a_curve_written_back_keeps_the_header_and_the_mix_leaves_the_dry_signal() {
        let mut state = default_state();
        state[20] = 7;
        let p = points(&[(0.0, 0.2), (1.0, 0.9)]);
        let b = with_curve(&state, &p);
        assert_eq!(b[..HEADER], state[..HEADER]);
        assert_eq!(curve_of(&b).unwrap().points, p);
        let mut v = DEFAULTS;
        v[MIX] = 0;
        let x = sine(300.0, 0.5, 4800);
        assert_eq!(run(&mut WaveShaper::new(RATE, &v, &b), &x, &x).0, x);
    }
}
