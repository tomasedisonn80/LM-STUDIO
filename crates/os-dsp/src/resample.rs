// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The sampler's resampler: a windowed sinc over `N` frames either side of the read position, widened by the ratio
//! above the sample's own rate.
//!
//! ```text
//! w(u) = sin(a u) / (pi u) * (0.34 + 0.5 cos(pi u / N) + 0.16 cos(2 pi u / N))
//! a    = pi (ratio <= 1), pi / ratio (ratio > 1)
//! ```
//!
//! The default window has two ways to get weights:
//! - [`Quality::Exact`] evaluates the formula for every output sample (sines and cosines stepped from tap to tap in
//!   doubles). Exports use it.
//! - [`Quality::Table`] reads the weights from tables made once, interpolated linearly: within about 4e-7 of the
//!   formula and several times cheaper. Live playback uses it by default.
//!
// spec: audio/sampler.md ("The resampler", "How many frames", "Frames outside the data")

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Frames either side up to a ratio of 16.5.
pub const N_MIN: usize = 16;
/// Most frames either side (a ratio of 509 and above).
pub const N_MAX: usize = 512;

/// The interpolation kernel and how its weights are calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// Tables with linear interpolation (live playback).
    #[default]
    Table,
    /// The formula for every sample (export).
    Exact,
    /// Two-point linear interpolation.
    Linear,
    /// Cubic Hermite interpolation with slopes estimated from six points.
    Hermite,
    /// Table-based sinc over the selected number of source points.
    Sinc(u16),
}

impl Quality {
    pub fn from_points(points: u16) -> Self {
        match points {
            0 => Self::Table,
            2 => Self::Linear,
            6 => Self::Hermite,
            points => Self::Sinc(points),
        }
    }

    /// Frames on each side of a fractional position.
    pub fn half_width(self, ratio: f64) -> usize {
        match self {
            Self::Table | Self::Exact => half_width(ratio),
            Self::Linear => 1,
            Self::Hermite => 3,
            Self::Sinc(points) => usize::from(points / 2).clamp(1, MAX_SINC_HALF),
        }
    }
}

/// Frames either side at playback ratio `ratio` (source frames per output sample): 16 up to 16.5, then `Round(ratio)
/// + 3` rounded down to a multiple of 4, at most 512.
pub fn half_width(ratio: f64) -> usize {
    let r = ratio.abs().round_ties_even().min(1e6) as usize;
    ((r + 3) / 4 * 4).clamp(N_MIN, N_MAX)
}

/// The window at `v = u / N` (-1..1).
fn window(v: f64) -> f64 {
    let x = PI * v;
    0.34 + 0.5 * x.cos() + 0.16 * (2.0 * x).cos()
}

/// The weight of a frame at distance `u` (formula, doubles).
fn weight(u: f64, a: f64, n: usize) -> f64 {
    let s = if u == 0.0 { a / PI } else { (a * u).sin() / (PI * u) };
    s * window(u / n as f64)
}

/// Polyphase rows of the plain kernel (ratio <= 1, N = 16): row `j` holds the 32 weights at fraction `j / PHASES`.
const PHASES: usize = 1024;
/// Table points per unit of `sinc` and per unit of `|u| / N` of the window.
const SINC_RES: usize = 1024;
const WIN_RES: usize = 4096;
/// The 512-point option's support on either side of the read position.
const MAX_SINC_HALF: usize = 256;
/// The largest input to lookup, with room to interpolate at the last tap.
const SINC_SPAN: usize = MAX_SINC_HALF + 1;

fn poly_table() -> &'static [[f32; 2 * N_MIN]] {
    static T: OnceLock<Vec<[f32; 2 * N_MIN]>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=PHASES)
            .map(|j| {
                let f = j as f64 / PHASES as f64;
                let mut row = [0.0f32; 2 * N_MIN];
                for (t, w) in row.iter_mut().enumerate() {
                    *w = weight(f + (N_MIN - 1) as f64 - t as f64, PI, N_MIN) as f32;
                }
                row
            })
            .collect()
    })
}

fn sinc_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=SINC_SPAN * SINC_RES + 1)
            .map(|i| {
                let x = i as f64 / SINC_RES as f64;
                if x == 0.0 { 1.0 } else { ((PI * x).sin() / (PI * x)) as f32 }
            })
            .collect()
    })
}

fn win_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| (0..=WIN_RES + 1).map(|i| window((i as f64 / WIN_RES as f64).min(1.0)) as f32).collect())
}

/// Builds the common 32-point polyphase sinc table before playback so the audio thread only reads it.
/// The larger variable-ratio sinc table (1 MB) initializes lazily on first ratio > 1 or >32-point sinc use.
pub fn prepare_tables() {
    poly_table();
}

/// Linear interpolation in `table` at `x` table points.
#[inline]
fn lerp(table: &[f32], x: f32) -> f32 {
    let i = x as usize;
    match (table.get(i), table.get(i + 1)) {
        (Some(&a), Some(&b)) => a + (b - a) * (x - i as f32),
        _ => 0.0,
    }
}

/// The `2 n` weights of a read at fraction `f` (0 <= f < 1) past frame `k0`, for ratio `ratio`.
/// Weight `t` belongs to frame `k0 - n + 1 + t`.
pub fn weights(f: f64, ratio: f64, n: usize, quality: Quality, w: &mut [f32]) {
    let w = &mut w[..2 * n];
    let ratio = ratio.abs();
    match quality {
        Quality::Table | Quality::Sinc(_) if n == N_MIN && ratio <= 1.0 => {
            let poly = poly_table();
            let x = f * PHASES as f64;
            let j = (x as usize).min(PHASES - 1);
            let fr = (x - j as f64) as f32;
            let (a, b) = (&poly[j], &poly[j + 1]);
            for i in 0..2 * N_MIN {
                w[i] = a[i] + (b[i] - a[i]) * fr;
            }
        }
        Quality::Table | Quality::Sinc(_) => {
            // sinc(u / ratio) / ratio * window(u / N), from the two tables.
            let sinc = sinc_table();
            let win = win_table();
            let r = ratio.max(1.0);
            let (su, wu) = ((SINC_RES as f64 / r) as f32, (WIN_RES as f64 / n as f64) as f32);
            let scale = (1.0 / r) as f32;
            let u0 = (f + (n - 1) as f64) as f32;
            for (i, w) in w.iter_mut().enumerate() {
                let u = (u0 - i as f32).abs();
                *w = lerp(sinc, u * su) * scale * lerp(win, u * wu);
            }
        }
        Quality::Exact => {
            let b = PI / n as f64;
            let u0 = f + (n - 1) as f64;
            let (mut hs, mut h) = (b * u0).sin_cos();
            let (sb, cb) = b.sin_cos();
            if ratio <= 1.0 {
                // a = PI: sin(PI * (f + k)) = (-1)^k * sin(PI * f), exact without per-tap sin() or rotation drift.
                let sf = (PI * f).sin();
                let mut sign = if (n - 1) & 1 == 0 { sf } else { -sf };
                for (i, w) in w.iter_mut().enumerate() {
                    let u = u0 - i as f64;
                    let sinc = if u == 0.0 { 1.0 } else { sign / (PI * u) };
                    *w = (sinc * (0.18 + 0.5 * h + 0.32 * h * h)) as f32;
                    sign = -sign;
                    (hs, h) = (hs * cb - h * sb, h * cb + hs * sb);
                }
            } else {
                // sin(a u) and cos(pi u / N) stepped by one frame per tap: two rotations instead of three functions.
                let a = PI / ratio;
                let (mut s, mut c) = (a * u0).sin_cos();
                let (sa, ca) = a.sin_cos();
                for (i, w) in w.iter_mut().enumerate() {
                    let u = u0 - i as f64;
                    // The two taps next to the position are worked out directly: stepped sines lose their last digits
                    // there, where the quotient is largest.
                    let sinc = match u.abs() {
                        0.0 => a / PI,
                        d if d < 1.0 => (a * u).sin() / (PI * u),
                        _ => s / (PI * u),
                    };
                    *w = (sinc * (0.18 + 0.5 * h + 0.32 * h * h)) as f32;
                    // u -> u - 1
                    (s, c) = (s * ca - c * sa, c * ca + s * sa);
                    (hs, h) = (hs * cb - h * sb, h * cb + hs * sb);
                }
            }
        }
        Quality::Linear | Quality::Hermite => {
            for (i, w) in w.iter_mut().enumerate() {
                *w = interpolate(f as f32, quality, |j| if j == i { 1.0 } else { 0.0 });
            }
        }
    }
    if matches!(quality, Quality::Sinc(_)) {
        // A window shorter than the adaptive kernel loses gain at high playback ratios.
        // Normalize the chosen kernel to keep DC at the same level.
        let gain: f32 = w.iter().sum();
        if gain.abs() > f32::EPSILON {
            let scale = gain.recip();
            for weight in w {
                *weight *= scale;
            }
        }
    }
}

fn interpolate(f: f32, quality: Quality, at: impl Fn(usize) -> f32) -> f32 {
    if quality == Quality::Linear {
        let a = at(0);
        return a + (at(1) - a) * f;
    }
    let (a, b) = (at(2), at(3));
    // Fourth-order central differences give the slopes at the middle two points.
    let m0 = (at(0) - 8.0 * at(1) + 8.0 * b - at(4)) / 12.0;
    let m1 = (at(1) - 8.0 * a + 8.0 * at(4) - at(5)) / 12.0;
    let d = b - a;
    a + f * (m0 + f * (3.0 * d - 2.0 * m0 - m1 + f * (m0 + m1 - 2.0 * d)))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_stereo_avx2(w: &[f32], l: &[f32], r: &[f32]) -> (f32, f32) {
    use std::arch::x86_64::*;
    let n = w.len();
    unsafe {
        let mut al = _mm256_setzero_ps();
        let mut ar = _mm256_setzero_ps();
        let wp = w.as_ptr();
        let lp = l.as_ptr();
        let rp = r.as_ptr();
        let mut i = 0;
        while i + 8 <= n {
            let wv = _mm256_loadu_ps(wp.add(i));
            let lv = _mm256_loadu_ps(lp.add(i));
            let rv = _mm256_loadu_ps(rp.add(i));
            al = _mm256_fmadd_ps(lv, wv, al);
            ar = _mm256_fmadd_ps(rv, wv, ar);
            i += 8;
        }
        let hsum = |v: __m256| -> f32 {
            let lo = _mm256_castps256_ps128(v);
            let hi = _mm256_extractf128_ps::<1>(v);
            let s = _mm_add_ps(lo, hi);
            let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
            let s = _mm_add_ss(s, _mm_shuffle_ps::<1>(s, s));
            _mm_cvtss_f32(s)
        };
        let mut sl = hsum(al);
        let mut sr = hsum(ar);
        while i < n {
            let wi = *wp.add(i);
            sl += *lp.add(i) * wi;
            sr += *rp.add(i) * wi;
            i += 1;
        }
        (sl, sr)
    }
}

#[inline]
fn dot_stereo(w: &[f32], ls: &[f32], rs: &[f32]) -> (f32, f32) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
        // SAFETY: AVX2+FMA detected above and w, ls, rs all have matching lengths.
        return unsafe { dot_stereo_avx2(w, ls, rs) };
    }
    let (mut l, mut r) = (0.0f32, 0.0f32);
    for ((&wi, &a), &b) in w.iter().zip(ls).zip(rs) {
        l += a * wi;
        r += b * wi;
    }
    (l, r)
}

#[cfg(target_arch = "x86_64")]
fn exact_16_tables() -> &'static ([f64; 2 * N_MIN], [f64; 2 * N_MIN], [f64; 2 * N_MIN]) {
    static T: OnceLock<([f64; 2 * N_MIN], [f64; 2 * N_MIN], [f64; 2 * N_MIN])> = OnceLock::new();
    T.get_or_init(|| {
        let b = PI / N_MIN as f64;
        let mut c = [0.0f64; 2 * N_MIN];
        let mut s = [0.0f64; 2 * N_MIN];
        let mut o = [0.0f64; 2 * N_MIN];
        for i in 0..2 * N_MIN {
            let k = (N_MIN - 1) as f64 - i as f64;
            let (si, ci) = (b * k).sin_cos();
            c[i] = ci;
            s[i] = si;
            o[i] = k;
        }
        (c, s, o)
    })
}

/// Fused AVX2+FMA exact 32-tap sinc weight generation + stereo dot product for `0 < f < 1` and `ratio <= 1.0`.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn read_exact_16_avx2(f: f64, l: &[f32], r: &[f32]) -> (f32, f32) {
    use std::arch::x86_64::*;
    let (c_tab, s_tab, o_tab) = exact_16_tables();
    const B: f64 = PI / N_MIN as f64;
    // Reflect around 0.5 so `sin(PI * f) = sin(PI * (1 - f))` never suffers cancellation as `f -> 1`.
    let ff = if f <= 0.5 { f } else { 1.0 - f };
    let (sf1, cf1) = (ff * B).sin_cos();
    let (s2, c2) = (2.0 * sf1 * cf1, cf1 * cf1 - sf1 * sf1);
    let (s4, c4) = (2.0 * s2 * c2, c2 * c2 - s2 * s2);
    let (s8, c8) = (2.0 * s4 * c4, c4 * c4 - s4 * s4);
    let sf = 2.0 * s8 * c8;
    let (s1, c1) = if f <= 0.5 {
        (sf1, cf1)
    } else {
        // cos(B * f) = cos(B - B * ff), sin(B * f) = sin(B - B * ff); c_tab[14] = cos(B), s_tab[14] = sin(B).
        let cb = c_tab[N_MIN - 2];
        let sb = s_tab[N_MIN - 2];
        (sb * cf1 - cb * sf1, cb * cf1 + sb * sf1)
    };
    let s_pos = sf * std::f64::consts::FRAC_1_PI;
    let s_neg = -s_pos;
    unsafe {
        let f_v = _mm256_set1_pd(f);
        let cfb_v = _mm256_set1_pd(c1);
        let sfb_v = _mm256_set1_pd(s1);
        let sign_v = _mm256_set_pd(s_pos, s_neg, s_pos, s_neg);
        let c018 = _mm256_set1_pd(0.18);
        let c050 = _mm256_set1_pd(0.5);
        let c032 = _mm256_set1_pd(0.32);

        let cp = c_tab.as_ptr();
        let sp = s_tab.as_ptr();
        let op = o_tab.as_ptr();
        let lp = l.as_ptr();
        let rp = r.as_ptr();

        let mut al = _mm256_setzero_ps();
        let mut ar = _mm256_setzero_ps();
        let mut i = 0;
        while i < 2 * N_MIN {
            let u0 = _mm256_add_pd(f_v, _mm256_loadu_pd(op.add(i)));
            let h0 = _mm256_fnmadd_pd(sfb_v, _mm256_loadu_pd(sp.add(i)), _mm256_mul_pd(cfb_v, _mm256_loadu_pd(cp.add(i))));
            let w0 = _mm256_cvtpd_ps(_mm256_mul_pd(
                _mm256_div_pd(sign_v, u0),
                _mm256_fmadd_pd(_mm256_fmadd_pd(c032, h0, c050), h0, c018),
            ));

            let u1 = _mm256_add_pd(f_v, _mm256_loadu_pd(op.add(i + 4)));
            let h1 = _mm256_fnmadd_pd(sfb_v, _mm256_loadu_pd(sp.add(i + 4)), _mm256_mul_pd(cfb_v, _mm256_loadu_pd(cp.add(i + 4))));
            let w1 = _mm256_cvtpd_ps(_mm256_mul_pd(
                _mm256_div_pd(sign_v, u1),
                _mm256_fmadd_pd(_mm256_fmadd_pd(c032, h1, c050), h1, c018),
            ));

            let wv = _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(w0), w1);
            al = _mm256_fmadd_ps(_mm256_loadu_ps(lp.add(i)), wv, al);
            ar = _mm256_fmadd_ps(_mm256_loadu_ps(rp.add(i)), wv, ar);
            i += 8;
        }
        let hsum = |v: __m256| -> f32 {
            let lo = _mm256_castps256_ps128(v);
            let hi = _mm256_extractf128_ps::<1>(v);
            let s = _mm_add_ps(lo, hi);
            let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
            let s = _mm_add_ss(s, _mm_shuffle_ps::<1>(s, s));
            _mm_cvtss_f32(s)
        };
        (hsum(al), hsum(ar))
    }
}

/// One stereo frame read at source position `pos` (>= 0) and ratio `ratio`. Frames before the first read the first
/// frame and frames past the last read the last one. At a ratio of 1 on a whole position the frame comes out as it is.
pub fn read(left: &[f32], right: &[f32], pos: f64, ratio: f64, quality: Quality) -> (f32, f32) {
    let len = left.len().min(right.len());
    if len == 0 {
        return (0.0, 0.0);
    }
    let k0 = pos.max(0.0).floor();
    let f = pos.max(0.0) - k0;
    let k0 = k0 as i64;
    if f == 0.0 && ratio.abs() <= 1.0 {
        let i = (k0 as usize).min(len - 1);
        return (left[i], right[i]);
    }
    let n = quality.half_width(ratio);
    if matches!(quality, Quality::Linear | Quality::Hermite) {
        return read_by(len, pos, ratio, quality, |i| (left[i], right[i]));
    }
    let first = k0 - n as i64 + 1;
    #[cfg(target_arch = "x86_64")]
    if matches!(quality, Quality::Exact) && n == N_MIN && ratio.abs() <= 1.0
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
    {
        if first >= 0 && (first as usize) + 2 * N_MIN <= len {
            let s = first as usize;
            // SAFETY: AVX2+FMA checked above and slices have length 2 * N_MIN.
            return unsafe { read_exact_16_avx2(f, &left[s..s + 2 * N_MIN], &right[s..s + 2 * N_MIN]) };
        }
        let mut ls = [0.0f32; 2 * N_MIN];
        let mut rs = [0.0f32; 2 * N_MIN];
        for t in 0..2 * N_MIN {
            let i = (first + t as i64).clamp(0, len as i64 - 1) as usize;
            ls[t] = left[i];
            rs[t] = right[i];
        }
        // SAFETY: AVX2+FMA checked above and stack arrays have length 2 * N_MIN.
        return unsafe { read_exact_16_avx2(f, &ls, &rs) };
    }
    let mut small = [0.0f32; 2 * N_MIN];
    let mut big;
    let w: &mut [f32] = if n == N_MIN {
        &mut small
    } else {
        big = [0.0f32; 2 * N_MAX];
        &mut big[..2 * n]
    };
    weights(f, ratio, n, quality, w);
    if first >= 0 && (first as usize) + 2 * n <= len {
        let s = first as usize;
        dot_stereo(w, &left[s..s + 2 * n], &right[s..s + 2 * n])
    } else if n == N_MIN {
        let mut ls = [0.0f32; 2 * N_MIN];
        let mut rs = [0.0f32; 2 * N_MIN];
        for t in 0..2 * N_MIN {
            let i = (first + t as i64).clamp(0, len as i64 - 1) as usize;
            ls[t] = left[i];
            rs[t] = right[i];
        }
        dot_stereo(w, &ls, &rs)
    } else {
        let mut ls = [0.0f32; 2 * N_MAX];
        let mut rs = [0.0f32; 2 * N_MAX];
        for t in 0..2 * n {
            let i = (first + t as i64).clamp(0, len as i64 - 1) as usize;
            ls[t] = left[i];
            rs[t] = right[i];
        }
        dot_stereo(w, &ls[..2 * n], &rs[..2 * n])
    }
}

/// The frames a [`read`] at `pos` and `ratio` of a sample of `len` frames uses: the first and the last (inclusive).
pub fn reach(len: usize, pos: f64, ratio: f64) -> (usize, usize) {
    reach_with_quality(len, pos, ratio, Quality::Table)
}

/// The frames read by the selected kernel.
pub fn reach_with_quality(len: usize, pos: f64, ratio: f64, quality: Quality) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    let k0 = pos.max(0.0).floor();
    let f = pos.max(0.0) - k0;
    let last = len as i64 - 1;
    let k0 = k0 as i64;
    if f == 0.0 && ratio.abs() <= 1.0 {
        let i = k0.min(last) as usize;
        return (i, i);
    }
    let n = quality.half_width(ratio) as i64;
    ((k0 - n + 1).clamp(0, last) as usize, (k0 + n).clamp(0, last) as usize)
}

/// [`read`] of a sample of `len` frames that are not in one slice: `at(i)` gives frame `i` (both sides), for `i` in
/// [`reach`]. The same arithmetic in the same order, so the same frames give the same result to the bit.
pub fn read_by(len: usize, pos: f64, ratio: f64, quality: Quality, at: impl Fn(usize) -> (f32, f32)) -> (f32, f32) {
    if len == 0 {
        return (0.0, 0.0);
    }
    let k0 = pos.max(0.0).floor();
    let f = pos.max(0.0) - k0;
    let k0 = k0 as i64;
    if f == 0.0 && ratio.abs() <= 1.0 {
        return at((k0 as usize).min(len - 1));
    }
    let n = quality.half_width(ratio);
    let first = k0 - n as i64 + 1;
    if matches!(quality, Quality::Linear | Quality::Hermite) {
        let mut frames = [(0.0, 0.0); 6];
        for (i, frame) in frames[..2 * n].iter_mut().enumerate() {
            *frame = at((first + i as i64).clamp(0, len as i64 - 1) as usize);
        }
        let f = f as f32;
        return (interpolate(f, quality, |i| frames[i].0), interpolate(f, quality, |i| frames[i].1));
    }
    #[cfg(target_arch = "x86_64")]
    if matches!(quality, Quality::Exact) && n == N_MIN && ratio.abs() <= 1.0
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
    {
        let mut ls = [0.0f32; 2 * N_MIN];
        let mut rs = [0.0f32; 2 * N_MIN];
        for t in 0..2 * N_MIN {
            let (a, b) = at((first + t as i64).clamp(0, len as i64 - 1) as usize);
            ls[t] = a;
            rs[t] = b;
        }
        // SAFETY: AVX2+FMA checked above and stack arrays have length 2 * N_MIN.
        return unsafe { read_exact_16_avx2(f, &ls, &rs) };
    }
    let mut small = [0.0f32; 2 * N_MIN];
    let mut big;
    let w: &mut [f32] = if n == N_MIN {
        &mut small
    } else {
        big = [0.0f32; 2 * N_MAX];
        &mut big[..2 * n]
    };
    weights(f, ratio, n, quality, w);
    if n == N_MIN {
        let mut ls = [0.0f32; 2 * N_MIN];
        let mut rs = [0.0f32; 2 * N_MIN];
        for t in 0..2 * N_MIN {
            let (a, b) = at((first + t as i64).clamp(0, len as i64 - 1) as usize);
            ls[t] = a;
            rs[t] = b;
        }
        dot_stereo(w, &ls, &rs)
    } else {
        let mut ls = [0.0f32; 2 * N_MAX];
        let mut rs = [0.0f32; 2 * N_MAX];
        for t in 0..2 * n {
            let (a, b) = at((first + t as i64).clamp(0, len as i64 - 1) as usize);
            ls[t] = a;
            rs[t] = b;
        }
        dot_stereo(w, &ls[..2 * n], &rs[..2 * n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(f: f64, ratio: f64) -> Vec<f64> {
        let n = half_width(ratio);
        let a = if ratio > 1.0 { PI / ratio } else { PI };
        (0..2 * n).map(|t| weight(f + (n - 1) as f64 - t as f64, a, n)).collect()
    }

    #[test]
    fn frames_either_side_grow_with_the_ratio() {
        assert_eq!(half_width(0.5), 16);
        assert_eq!(half_width(16.5), 16);
        assert_eq!(half_width(17.0), 20);
        assert_eq!(half_width(20.5), 20);
        assert_eq!(half_width(24.5), 24);
        assert_eq!(half_width(32.0), 32);
        assert_eq!(half_width(47.9), 48);
        assert_eq!(half_width(10000.0), 512);
    }

    #[test]
    fn both_qualities_follow_the_formula() {
        for &ratio in &[0.25, 0.9187, 1.0, 1.0884, 1.5, 2.0, 3.7, 8.0, 16.4, 23.0] {
            let n = half_width(ratio);
            for &f in &[0.0, 1e-9, 0.123, 0.5, 0.77, 0.999_999] {
                let want = exact(f, ratio);
                for q in [Quality::Exact, Quality::Table] {
                    let mut w = vec![0.0f32; 2 * n];
                    weights(f, ratio, n, q, &mut w);
                    let err = w.iter().zip(&want).map(|(a, b)| (f64::from(*a) - b).abs()).fold(0.0, f64::max);
                    let tol = if q == Quality::Exact { 1e-7 } else { 1e-6 };
                    assert!(err < tol, "{q:?} ratio {ratio} f {f}: off by {err}");
                }
            }
        }
    }

    #[test]
    fn a_constant_reads_as_itself_and_a_tone_keeps_its_level() {
        let one = vec![0.5f32; 4000];
        for q in [Quality::Table, Quality::Exact] {
            for &(pos, ratio) in &[(100.25, 0.9187), (2000.5, 1.0), (1500.7, 1.7), (1500.1, 3.0)] {
                let (l, r) = read(&one, &one, pos, ratio, q);
                assert!((l - 0.5).abs() < 2e-3 && l == r, "{q:?} {pos} {ratio}: {l}");
            }
            // Edges hold the first and last frames.
            let (l, _) = read(&one, &one, 0.3, 0.9187, q);
            assert!((l - 0.5).abs() < 2e-3);
            let (l, _) = read(&one, &one, 3999.6, 0.9187, q);
            assert!((l - 0.5).abs() < 2e-3);
        }
        // A 1 kHz tone at 48 kHz read between its samples.
        let tone: Vec<f32> = (0..4000).map(|i| (i as f64 * 2.0 * PI * 1000.0 / 48000.0).sin() as f32).collect();
        for q in [Quality::Table, Quality::Exact] {
            for &p in &[1000.5, 1234.25, 2000.9] {
                let (l, _) = read(&tone, &tone, p, 0.9187, q);
                let want = (p * 2.0 * PI * 1000.0 / 48000.0).sin() as f32;
                assert!((l - want).abs() < 2e-3, "{q:?} at {p}: {l} vs {want}");
            }
        }
    }

    #[test]
    fn a_whole_position_at_ratio_one_is_the_frame() {
        let x: Vec<f32> = (0..100).map(|i| i as f32 * 0.01).collect();
        assert_eq!(read(&x, &x, 42.0, 1.0, Quality::Table), (0.42, 0.42));
        assert_eq!(read(&x, &x, 42.0, 1.0, Quality::Exact), (0.42, 0.42));
    }

    // A read through a frame function is the slice read to the bit, and touches only the frames `reach` names.
    #[test]
    fn a_read_by_frames_is_the_slice_read() {
        let left: Vec<f32> = (0..3000).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
        let right: Vec<f32> = left.iter().rev().copied().collect();
        for q in [Quality::Table, Quality::Exact, Quality::Linear, Quality::Hermite, Quality::Sinc(16), Quality::Sinc(24), Quality::Sinc(512)] {
            for &ratio in &[0.5, 1.0, 1.0884, 3.0, 17.0, 40.0, 900.0] {
                for &pos in &[0.0, 0.25, 7.0, 15.5, 1000.0, 1000.3, 2990.7, 2999.0, 3200.5] {
                    let (lo, hi) = reach_with_quality(left.len(), pos, ratio, q);
                    let at = |i: usize| {
                        assert!(i >= lo && i <= hi, "{i} outside {lo}..={hi}");
                        (left[i], right[i])
                    };
                    let a = read(&left, &right, pos, ratio, q);
                    let b = read_by(left.len(), pos, ratio, q, at);
                    assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "{q:?} {ratio} {pos}");
                }
            }
        }
    }

    #[test]
    fn live_kernels_use_the_selected_number_of_taps() {
        let input: Vec<_> = (0..1024).map(|i| if i % 7 == 0 { 1.0 } else { 0.0 }).collect();
        let qualities = [2, 6, 16, 24, 32, 64, 128, 256, 512];
        let mut output = Vec::new();
        for points in qualities {
            let q = Quality::from_points(points);
            let (first, last) = reach_with_quality(input.len(), 512.25, 1.7, q);
            assert_eq!(last - first + 1, usize::from(points));
            output.push(read(&input, &input, 512.25, 1.7, q).0.to_bits());
            let ones = [1.0; 1024];
            assert!((read(&ones, &ones, 512.25, 32.0, q).0 - 1.0).abs() < 1e-5);
        }
        output.sort_unstable();
        output.dedup();
        assert_eq!(output.len(), qualities.len());
    }
}
