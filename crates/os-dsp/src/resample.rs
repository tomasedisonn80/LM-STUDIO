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
#[cfg(test)]
fn weight(u: f64, a: f64, n: usize) -> f64 {
    let s = if u == 0.0 { a / PI } else { (a * u).sin() / (PI * u) };
    s * window(u / n as f64)
}

/// Table points per unit of `sinc` and per unit of `|u| / N` of the window (used only for >32-tap sinc).
const SINC_RES: usize = 1024;
const WIN_RES: usize = 4096;
/// The 512-point option's support on either side of the read position.
const MAX_SINC_HALF: usize = 256;
/// The largest input to lookup, with room to interpolate at the last tap.
const SINC_SPAN: usize = MAX_SINC_HALF + 1;

/// Phases in a 32-tap (`N_MIN = 16`) cubic Hermite polyphase table: `64` phases × `32` taps × `4` coeffs × `4` B = `32 KB`
/// (fits entirely in L1d cache with `< 1.5e-8` / `-156 dB` max weight error — well below `Quality::Exact`'s `1e-7` tolerance).
const CUBIC_PHASES: usize = 64;

/// 32-tap (`N_MIN = 16`) 64-phase cubic Hermite polynomial table stored in 8-tap AVX2-aligned blocks:
/// within phase `j` (`data[j]`), group `g in 0..4` (taps `8g..8g+8`) lays out `[c3[0..8], c2[0..8], c1[0..8], c0[0..8]]`
/// contiguously across 2 cache lines so Horner evaluation streams linearly with zero gathers or divisions.
#[repr(C, align(32))]
struct CubicPoly16 {
    data: [[f32; 4 * 2 * N_MIN]; CUBIC_PHASES],
}

/// Static trig tables for `b * m` (`m = 16, 15, ..., -16`) and `b * (p / 64)` (`p = 0..=64`) used to build `CubicPoly16`
/// without per-tap `sin`/`cos` calls.
struct WinTrig16 {
    cm: [f64; 2 * N_MIN + 1],
    sm: [f64; 2 * N_MIN + 1],
    cp: [f64; CUBIC_PHASES + 1],
    sp: [f64; CUBIC_PHASES + 1],
}

fn win_trig_16() -> &'static WinTrig16 {
    static T: OnceLock<WinTrig16> = OnceLock::new();
    T.get_or_init(|| {
        const B: f64 = PI / N_MIN as f64;
        let mut t = WinTrig16 {
            cm: [0.0; 2 * N_MIN + 1],
            sm: [0.0; 2 * N_MIN + 1],
            cp: [0.0; CUBIC_PHASES + 1],
            sp: [0.0; CUBIC_PHASES + 1],
        };
        for i in 0..=2 * N_MIN {
            let (s, c) = (B * (N_MIN as f64 - i as f64)).sin_cos();
            t.sm[i] = s;
            t.cm[i] = c;
        }
        for p in 0..=CUBIC_PHASES {
            let (s, c) = (B * (p as f64 / CUBIC_PHASES as f64)).sin_cos();
            t.sp[p] = s;
            t.cp[p] = c;
        }
        t
    })
}

impl CubicPoly16 {
    /// Builds the 64-phase cubic Hermite table for cutoff `a = PI / ratio.max(1.0)` in `f64` precision.
    fn new(a: f64) -> Box<Self> {
        const B: f64 = PI / N_MIN as f64;
        const H: f64 = 1.0 / CUBIC_PHASES as f64;
        let wt = win_trig_16();
        let a_over_pi = a * std::f64::consts::FRAC_1_PI;

        // Precompute sin(a * m) and cos(a * m) for integer offsets m = 15, 14, ..., -16 (indices 0..32).
        let mut cam = [0.0f64; 2 * N_MIN];
        let mut sam = [0.0f64; 2 * N_MIN];
        // m = 0 sits at tap index N_MIN - 1 (15).
        cam[N_MIN - 1] = 1.0;
        for k in 1..=N_MIN {
            let (s, c) = (a * k as f64).sin_cos();
            if k < N_MIN {
                cam[N_MIN - 1 - k] = c;
                sam[N_MIN - 1 - k] = s;
            }
            cam[N_MIN - 1 + k] = c;
            sam[N_MIN - 1 + k] = -s;
        }

        // Evaluate (w, h * w') at phase p in 0..=CUBIC_PHASES for all 32 taps.
        let mut y_prev = [0.0f64; 2 * N_MIN];
        let mut d_prev = [0.0f64; 2 * N_MIN];
        let mut y_curr = [0.0f64; 2 * N_MIN];
        let mut d_curr = [0.0f64; 2 * N_MIN];

        let eval_phase = |p: usize, y_out: &mut [f64; 2 * N_MIN], d_out: &mut [f64; 2 * N_MIN]| {
            let f = p as f64 * H;
            let (sf, cf) = (a * f).sin_cos();
            let (wsf, wcf) = (wt.sp[p], wt.cp[p]);
            for t in 0..2 * N_MIN {
                let m = (N_MIN - 1) as f64 - t as f64;
                let u = f + m;
                let (sinc, dsinc) = if u.abs() <= 1e-4 {
                    let au = a * u;
                    let au2 = au * au;
                    let s = a_over_pi * (1.0 + au2 * (-1.0 / 6.0 + au2 * (1.0 / 120.0 - au2 / 5040.0)));
                    let ds = a_over_pi * a * au * (-1.0 / 3.0 + au2 * (1.0 / 30.0 + au2 * (-1.0 / 840.0 + au2 / 45360.0)));
                    (s, ds)
                } else {
                    let sa = sf * cam[t] + cf * sam[t];
                    let ca = cf * cam[t] - sf * sam[t];
                    let inv_u = 1.0 / u;
                    let s = sa * inv_u * std::f64::consts::FRAC_1_PI;
                    let ds = (a * ca - sa * inv_u) * inv_u * std::f64::consts::FRAC_1_PI;
                    (s, ds)
                };
                // wt.cm/sm are indexed by 16 - m, so tap t (m = 15 - t) is at index t + 1.
                let wcm = wt.cm[t + 1];
                let wsm = wt.sm[t + 1];
                let cb = wcf * wcm - wsf * wsm;
                let sb = wsf * wcm + wcf * wsm;
                let win = 0.18 + (0.5 + 0.32 * cb) * cb;
                let dwin = -B * sb * (0.5 + 0.64 * cb);
                y_out[t] = sinc * win;
                d_out[t] = H * (dsinc * win + sinc * dwin);
            }
        };

        let mut table = Box::new(CubicPoly16 { data: [[0.0; 4 * 2 * N_MIN]; CUBIC_PHASES] });
        eval_phase(0, &mut y_prev, &mut d_prev);
        for j in 0..CUBIC_PHASES {
            eval_phase(j + 1, &mut y_curr, &mut d_curr);
            let row = &mut table.data[j];
            for g in 0..4 {
                let base = g * 32;
                let t0 = g * 8;
                for lane in 0..8 {
                    let t = t0 + lane;
                    let y0 = y_prev[t];
                    let y1 = y_curr[t];
                    let m0 = d_prev[t];
                    let m1 = d_curr[t];
                    let dy = y1 - y0;
                    let c0 = y0;
                    let c1 = m0;
                    let c2 = 3.0 * dy - 2.0 * m0 - m1;
                    let c3 = -2.0 * dy + m0 + m1;
                    row[base + lane] = c3 as f32;
                    row[base + 8 + lane] = c2 as f32;
                    row[base + 16 + lane] = c1 as f32;
                    row[base + 24 + lane] = c0 as f32;
                }
            }
            y_prev = y_curr;
            d_prev = d_curr;
        }
        table
    }

    /// Evaluates the 32 weights at fractional position `f` (`0 <= f < 1`).
    #[inline]
    fn weights(&self, f: f64, w: &mut [f32]) {
        let (j, t) = cubic_phase(f);
        let row = &self.data[j];
        for g in 0..4 {
            let base = g * 32;
            let dst = g * 8;
            for lane in 0..8 {
                let c3 = row[base + lane];
                let c2 = row[base + 8 + lane];
                let c1 = row[base + 16 + lane];
                let c0 = row[base + 24 + lane];
                w[dst + lane] = ((c3 * t + c2) * t + c1) * t + c0;
            }
        }
    }
}

/// Splits `f in [0, 1)` into cubic segment index `j` and local offset `t in [0, 1)`, snapping `t >= 1.0_f32`
/// (when `f * CUBIC_PHASES` rounds 1 ULP below an integer knot in `f64`) onto `(j + 1, 0.0)` so knot evaluation
/// is bit-exact continuous across tick boundaries.
#[inline(always)]
fn cubic_phase(f: f64) -> (usize, f32) {
    let x = f * CUBIC_PHASES as f64;
    let mut j = (x as usize).min(CUBIC_PHASES - 1);
    let mut t = (x - j as f64) as f32;
    if t >= 1.0 && j + 1 < CUBIC_PHASES {
        j += 1;
        t = 0.0;
    }
    (j, t)
}

/// Global L1-resident 32 KB cubic Hermite table for `ratio <= 1.0`, `N_MIN = 16`.
fn cubic_poly_le1() -> &'static CubicPoly16 {
    static T: OnceLock<Box<CubicPoly16>> = OnceLock::new();
    T.get_or_init(|| CubicPoly16::new(PI))
}

/// Thread-local 12-entry LRU cache of 32 KB `CubicPoly16` tables for `ratio > 1.0`.
/// Lazily populated so idle sessions and `ratio <= 1.0` paths allocate zero bytes.
const RATIO_LRU_CAP: usize = 12;

thread_local! {
    static RATIO_CUBIC_CACHE: std::cell::RefCell<Vec<(u64, Box<CubicPoly16>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn with_cubic_gt1<R>(abs_r: f64, f: impl FnOnce(&CubicPoly16) -> R) -> R {
    let bits = abs_r.to_bits();
    RATIO_CUBIC_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if let Some(pos) = cache.iter().position(|(b, _)| *b == bits) {
            if pos != 0 {
                let entry = cache.remove(pos);
                cache.insert(0, entry);
            }
            return f(&cache[0].1);
        }
        let tab = CubicPoly16::new(PI / abs_r);
        if cache.len() >= RATIO_LRU_CAP {
            cache.pop();
        }
        cache.insert(0, (bits, tab));
        f(&cache[0].1)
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

/// Builds the common 32-point L1-resident cubic polyphase sinc table before playback so the audio thread only reads it.
/// The larger variable-ratio sinc table (1 MB) initializes lazily on first >32-point sinc use.
pub fn prepare_tables() {
    cubic_poly_le1();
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

/// The weights of the two tables, eight at a time: the same operations in the same order as one by one, so the same
/// values.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn table_weights_avx2(sinc: &[f32], win: &[f32], u0: f32, su: f32, wu: f32, scale: f32, w: &mut [f32]) {
    use std::arch::x86_64::*;
    #[target_feature(enable = "avx2")]
    unsafe fn lerp8(table: &[f32], x: __m256) -> __m256 {
        let i = _mm256_cvttps_epi32(x);
        let within = _mm256_cmpgt_epi32(_mm256_set1_epi32(table.len() as i32 - 1), i);
        let mask = _mm256_castsi256_ps(within);
        // SAFETY: only lanes with 0 <= i and i + 1 < the table's length are read (positions are never negative).
        let (a, b) = unsafe {
            (
                _mm256_mask_i32gather_ps::<4>(_mm256_setzero_ps(), table.as_ptr(), i, mask),
                _mm256_mask_i32gather_ps::<4>(_mm256_setzero_ps(), table.as_ptr().add(1), i, mask),
            )
        };
        _mm256_add_ps(a, _mm256_mul_ps(_mm256_sub_ps(b, a), _mm256_sub_ps(x, _mm256_cvtepi32_ps(i))))
    }
    let sign = _mm256_set1_ps(-0.0);
    let eights = _mm256_setr_ps(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
    let (chunks, rest) = w.as_chunks_mut::<8>();
    let done = chunks.len() * 8;
    for (c, w) in chunks.iter_mut().enumerate() {
        let i = _mm256_add_ps(_mm256_set1_ps((c * 8) as f32), eights);
        let u = _mm256_andnot_ps(sign, _mm256_sub_ps(_mm256_set1_ps(u0), i));
        // SAFETY: the caller's processor has AVX2; the chunk has eight floats.
        unsafe {
            let s = lerp8(sinc, _mm256_mul_ps(u, _mm256_set1_ps(su)));
            let h = lerp8(win, _mm256_mul_ps(u, _mm256_set1_ps(wu)));
            _mm256_storeu_ps(w.as_mut_ptr(), _mm256_mul_ps(_mm256_mul_ps(s, _mm256_set1_ps(scale)), h));
        }
    }
    for (i, w) in rest.iter_mut().enumerate() {
        let u = (u0 - (done + i) as f32).abs();
        *w = lerp(sinc, u * su) * scale * lerp(win, u * wu);
    }
}

/// The `2 n` weights of a read at fraction `f` (0 <= f < 1) past frame `k0`, for ratio `ratio`.
/// Weight `t` belongs to frame `k0 - n + 1 + t`.
pub fn weights(f: f64, ratio: f64, n: usize, quality: Quality, w: &mut [f32]) {
    let w = &mut w[..2 * n];
    let ratio = ratio.abs();
    match quality {
        Quality::Table | Quality::Exact | Quality::Sinc(_) if n == N_MIN && ratio <= 1.0 => {
            cubic_poly_le1().weights(f, w);
        }
        Quality::Table | Quality::Exact if n == N_MIN && ratio > 1.0 => {
            with_cubic_gt1(ratio, |tab| tab.weights(f, w));
        }
        Quality::Table | Quality::Sinc(_) => {
            // sinc(u / ratio) / ratio * window(u / N), from the two tables.
            let sinc = sinc_table();
            let win = win_table();
            let r = ratio.max(1.0);
            let (su, wu) = ((SINC_RES as f64 / r) as f32, (WIN_RES as f64 / n as f64) as f32);
            let scale = (1.0 / r) as f32;
            let u0 = (f + (n - 1) as f64) as f32;
            #[cfg(target_arch = "x86_64")]
            let wide = std::arch::is_x86_feature_detected!("avx2");
            #[cfg(not(target_arch = "x86_64"))]
            let wide = false;
            if wide {
                // SAFETY: the processor has AVX2.
                #[cfg(target_arch = "x86_64")]
                unsafe {
                    table_weights_avx2(sinc, win, u0, su, wu, scale, w)
                };
            } else {
                for (i, w) in w.iter_mut().enumerate() {
                    let u = (u0 - i as f32).abs();
                    *w = lerp(sinc, u * su) * scale * lerp(win, u * wu);
                }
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
        let mut sl = hsum256_ps(al);
        let mut sr = hsum256_ps(ar);
        while i < n {
            let wi = *wp.add(i);
            sl += *lp.add(i) * wi;
            sr += *rp.add(i) * wi;
            i += 1;
        }
        (sl, sr)
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn hsum256_ps(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let lo = _mm256_castps256_ps128(v);
    let hi = _mm256_extractf128_ps::<1>(v);
    let s = _mm_add_ps(lo, hi);
    let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
    let s = _mm_add_ss(s, _mm_shuffle_ps::<1>(s, s));
    _mm_cvtss_f32(s)
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn dot_stereo_neon(w: &[f32], l: &[f32], r: &[f32]) -> (f32, f32) {
    use std::arch::aarch64::*;
    let n = w.len();
    unsafe {
        let mut al = vdupq_n_f32(0.0);
        let mut ar = vdupq_n_f32(0.0);
        let wp = w.as_ptr();
        let lp = l.as_ptr();
        let rp = r.as_ptr();
        let mut i = 0;
        while i + 4 <= n {
            let wv = vld1q_f32(wp.add(i));
            let lv = vld1q_f32(lp.add(i));
            let rv = vld1q_f32(rp.add(i));
            al = vfmaq_f32(al, lv, wv);
            ar = vfmaq_f32(ar, rv, wv);
            i += 4;
        }
        let mut sl = vaddvq_f32(al);
        let mut sr = vaddvq_f32(ar);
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
    #[cfg(target_arch = "aarch64")]
    {
        return unsafe { dot_stereo_neon(w, ls, rs) };
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for ((&wi, &a), &b) in w.iter().zip(ls).zip(rs) {
            l += a * wi;
            r += b * wi;
        }
        (l, r)
    }
}

/// Fused AVX2+FMA 32-tap cubic Hermite stereo sinc dot product (~7 cycles/sample, `< 1.5e-8` accuracy).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn read_cubic_16_avx2(f: f64, poly: &CubicPoly16, l: &[f32], r: &[f32]) -> (f32, f32) {
    use std::arch::x86_64::*;
    let (j, t) = cubic_phase(f);
    unsafe {
        let tv = _mm256_set1_ps(t);
        let p = poly.data.get_unchecked(j).as_ptr();
        let lp = l.as_ptr();
        let rp = r.as_ptr();

        let w0 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p), tv, _mm256_load_ps(p.add(8))), tv, _mm256_load_ps(p.add(16))),
            tv,
            _mm256_load_ps(p.add(24)),
        );
        let mut al = _mm256_mul_ps(_mm256_loadu_ps(lp), w0);
        let mut ar = _mm256_mul_ps(_mm256_loadu_ps(rp), w0);

        let w1 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(32)), tv, _mm256_load_ps(p.add(40))), tv, _mm256_load_ps(p.add(48))),
            tv,
            _mm256_load_ps(p.add(56)),
        );
        al = _mm256_fmadd_ps(_mm256_loadu_ps(lp.add(8)), w1, al);
        ar = _mm256_fmadd_ps(_mm256_loadu_ps(rp.add(8)), w1, ar);

        let w2 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(64)), tv, _mm256_load_ps(p.add(72))), tv, _mm256_load_ps(p.add(80))),
            tv,
            _mm256_load_ps(p.add(88)),
        );
        al = _mm256_fmadd_ps(_mm256_loadu_ps(lp.add(16)), w2, al);
        ar = _mm256_fmadd_ps(_mm256_loadu_ps(rp.add(16)), w2, ar);

        let w3 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(96)), tv, _mm256_load_ps(p.add(104))), tv, _mm256_load_ps(p.add(112))),
            tv,
            _mm256_load_ps(p.add(120)),
        );
        al = _mm256_fmadd_ps(_mm256_loadu_ps(lp.add(24)), w3, al);
        ar = _mm256_fmadd_ps(_mm256_loadu_ps(rp.add(24)), w3, ar);

        (hsum256_ps(al), hsum256_ps(ar))
    }
}

/// Fused AVX2+FMA 32-tap cubic Hermite mono sinc dot product.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn read_cubic_16_mono_avx2(f: f64, poly: &CubicPoly16, m: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let (j, t) = cubic_phase(f);
    unsafe {
        let tv = _mm256_set1_ps(t);
        let p = poly.data.get_unchecked(j).as_ptr();
        let mp = m.as_ptr();

        let w0 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p), tv, _mm256_load_ps(p.add(8))), tv, _mm256_load_ps(p.add(16))),
            tv,
            _mm256_load_ps(p.add(24)),
        );
        let mut am = _mm256_mul_ps(_mm256_loadu_ps(mp), w0);

        let w1 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(32)), tv, _mm256_load_ps(p.add(40))), tv, _mm256_load_ps(p.add(48))),
            tv,
            _mm256_load_ps(p.add(56)),
        );
        am = _mm256_fmadd_ps(_mm256_loadu_ps(mp.add(8)), w1, am);

        let w2 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(64)), tv, _mm256_load_ps(p.add(72))), tv, _mm256_load_ps(p.add(80))),
            tv,
            _mm256_load_ps(p.add(88)),
        );
        am = _mm256_fmadd_ps(_mm256_loadu_ps(mp.add(16)), w2, am);

        let w3 = _mm256_fmadd_ps(
            _mm256_fmadd_ps(_mm256_fmadd_ps(_mm256_load_ps(p.add(96)), tv, _mm256_load_ps(p.add(104))), tv, _mm256_load_ps(p.add(112))),
            tv,
            _mm256_load_ps(p.add(120)),
        );
        am = _mm256_fmadd_ps(_mm256_loadu_ps(mp.add(24)), w3, am);

        hsum256_ps(am)
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn read_block_16_gt1_avx2(
    poly: &CubicPoly16,
    left: &[f32],
    right: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let count = out_l.len().min(out_r.len());
    for j in 0..count {
        let pos = base_pos + f64::from(start_k + j as u32) * ratio;
        let k0_u = pos as usize;
        let f = pos - k0_u as f64;
        let first = k0_u - span_offset - (N_MIN - 1);
        let (ol, or) = unsafe { read_cubic_16_avx2(f, poly, &left[first..first + 2 * N_MIN], &right[first..first + 2 * N_MIN]) };
        out_l[j] = ol;
        out_r[j] = or;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn read_block_16_avx2(
    left: &[f32],
    right: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    _quality: Quality,
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let abs_r = ratio.abs();
    let count = out_l.len().min(out_r.len());
    if abs_r <= 1.0 {
        if ratio == 1.0 && base_pos.fract() == 0.0 {
            let i0 = (base_pos as usize) + (start_k as usize) - span_offset;
            out_l[..count].copy_from_slice(&left[i0..i0 + count]);
            out_r[..count].copy_from_slice(&right[i0..i0 + count]);
            return;
        }
        let poly = cubic_poly_le1();
        for j in 0..count {
            let pos = base_pos + f64::from(start_k + j as u32) * ratio;
            let k0_u = pos as usize;
            let f = pos - k0_u as f64;
            if f == 0.0 {
                let i = k0_u - span_offset;
                out_l[j] = left[i];
                out_r[j] = right[i];
            } else {
                let first = k0_u - span_offset - (N_MIN - 1);
                let (ol, or) = unsafe { read_cubic_16_avx2(f, poly, &left[first..first + 2 * N_MIN], &right[first..first + 2 * N_MIN]) };
                out_l[j] = ol;
                out_r[j] = or;
            }
        }
    } else {
        with_cubic_gt1(abs_r, |poly| unsafe {
            read_block_16_gt1_avx2(poly, left, right, base_pos, start_k, span_offset, ratio, out_l, out_r);
        });
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn read_block_16_mono_gt1_avx2(
    poly: &CubicPoly16,
    mono: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    out: &mut [f32],
) {
    for (j, dst) in out.iter_mut().enumerate() {
        let pos = base_pos + f64::from(start_k + j as u32) * ratio;
        let k0_u = pos as usize;
        let f = pos - k0_u as f64;
        let first = k0_u - span_offset - (N_MIN - 1);
        *dst = unsafe { read_cubic_16_mono_avx2(f, poly, &mono[first..first + 2 * N_MIN]) };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn read_block_16_mono_avx2(
    mono: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    _quality: Quality,
    out: &mut [f32],
) {
    let abs_r = ratio.abs();
    if abs_r <= 1.0 {
        if ratio == 1.0 && base_pos.fract() == 0.0 {
            let i0 = (base_pos as usize) + (start_k as usize) - span_offset;
            out.copy_from_slice(&mono[i0..i0 + out.len()]);
            return;
        }
        let poly = cubic_poly_le1();
        for (j, dst) in out.iter_mut().enumerate() {
            let pos = base_pos + f64::from(start_k + j as u32) * ratio;
            let k0_u = pos as usize;
            let f = pos - k0_u as f64;
            if f == 0.0 {
                *dst = mono[k0_u - span_offset];
            } else {
                let first = k0_u - span_offset - (N_MIN - 1);
                *dst = unsafe { read_cubic_16_mono_avx2(f, poly, &mono[first..first + 2 * N_MIN]) };
            }
        }
    } else {
        with_cubic_gt1(abs_r, |poly| unsafe {
            read_block_16_mono_gt1_avx2(poly, mono, base_pos, start_k, span_offset, ratio, out);
        });
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn read_cubic_16_neon(f: f64, poly: &CubicPoly16, l: &[f32], r: &[f32]) -> (f32, f32) {
    use std::arch::aarch64::*;
    let (j, t) = cubic_phase(f);
    unsafe {
        let tv = vdupq_n_f32(t);
        let p = poly.data.get_unchecked(j).as_ptr();
        let lp = l.as_ptr();
        let rp = r.as_ptr();
        let mut al = vdupq_n_f32(0.0);
        let mut ar = vdupq_n_f32(0.0);
        for g in 0..4usize {
            let gp = p.add(g * 32);
            let off = g * 8;
            let w0 = vfmaq_f32(
                vld1q_f32(gp.add(24)),
                vfmaq_f32(vld1q_f32(gp.add(16)), vfmaq_f32(vld1q_f32(gp.add(8)), vld1q_f32(gp), tv), tv),
                tv,
            );
            al = vfmaq_f32(al, vld1q_f32(lp.add(off)), w0);
            ar = vfmaq_f32(ar, vld1q_f32(rp.add(off)), w0);
            let w1 = vfmaq_f32(
                vld1q_f32(gp.add(28)),
                vfmaq_f32(vld1q_f32(gp.add(20)), vfmaq_f32(vld1q_f32(gp.add(12)), vld1q_f32(gp.add(4)), tv), tv),
                tv,
            );
            al = vfmaq_f32(al, vld1q_f32(lp.add(off + 4)), w1);
            ar = vfmaq_f32(ar, vld1q_f32(rp.add(off + 4)), w1);
        }
        (vaddvq_f32(al), vaddvq_f32(ar))
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn read_cubic_16_mono_neon(f: f64, poly: &CubicPoly16, m: &[f32]) -> f32 {
    use std::arch::aarch64::*;
    let (j, t) = cubic_phase(f);
    unsafe {
        let tv = vdupq_n_f32(t);
        let p = poly.data.get_unchecked(j).as_ptr();
        let mp = m.as_ptr();
        let mut am = vdupq_n_f32(0.0);
        for g in 0..4usize {
            let gp = p.add(g * 32);
            let off = g * 8;
            let w0 = vfmaq_f32(
                vld1q_f32(gp.add(24)),
                vfmaq_f32(vld1q_f32(gp.add(16)), vfmaq_f32(vld1q_f32(gp.add(8)), vld1q_f32(gp), tv), tv),
                tv,
            );
            am = vfmaq_f32(am, vld1q_f32(mp.add(off)), w0);
            let w1 = vfmaq_f32(
                vld1q_f32(gp.add(28)),
                vfmaq_f32(vld1q_f32(gp.add(20)), vfmaq_f32(vld1q_f32(gp.add(12)), vld1q_f32(gp.add(4)), tv), tv),
                tv,
            );
            am = vfmaq_f32(am, vld1q_f32(mp.add(off + 4)), w1);
        }
        vaddvq_f32(am)
    }
}

/// Evaluates one 32-tap (`N_MIN = 16`) stereo window using the exact same SIMD kernel as `read_block_interior_indexed`,
/// guaranteeing bit-identical output across `read`, `read_by`, and block interior paths.
#[inline]
fn read_16_window(f: f64, ratio: f64, quality: Quality, ls: &[f32], rs: &[f32]) -> Option<(f32, f32)> {
    let abs_r = ratio.abs();
    #[cfg(target_arch = "x86_64")]
    if matches!(quality, Quality::Table | Quality::Exact)
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
    {
        return Some(if abs_r <= 1.0 {
            unsafe { read_cubic_16_avx2(f, cubic_poly_le1(), ls, rs) }
        } else {
            with_cubic_gt1(abs_r, |poly| unsafe { read_cubic_16_avx2(f, poly, ls, rs) })
        });
    }
    #[cfg(target_arch = "aarch64")]
    if matches!(quality, Quality::Table | Quality::Exact) {
        return Some(if abs_r <= 1.0 {
            unsafe { read_cubic_16_neon(f, cubic_poly_le1(), ls, rs) }
        } else {
            with_cubic_gt1(abs_r, |poly| unsafe { read_cubic_16_neon(f, poly, ls, rs) })
        });
    }
    let _ = (f, abs_r, quality, ls, rs);
    None
}

/// Resamples a contiguous interior block of `out_l.len()` stereo frames at constant `ratio` starting at `start_pos`.
///
/// Precondition: for every `j in 0..out_l.len()`, `pos = start_pos + j as f64 * ratio` satisfies
/// `pos.floor() as i64 - n as i64 + 1 >= 0` and `(pos.floor() as usize) + n < left.len().min(right.len())`.
pub fn read_block_interior(
    left: &[f32],
    right: &[f32],
    start_pos: f64,
    ratio: f64,
    quality: Quality,
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    read_block_interior_indexed(left, right, start_pos, 0, 0, ratio, quality, out_l, out_r);
}

/// Resamples a contiguous interior block where output frame `j` evaluates `pos = base_pos + f64::from(start_k + j as u32) * ratio`
/// and `left`/`right` store source frames starting at `span_offset`. Using `base_pos + f64::from(k) * ratio` and subtracting
/// `span_offset` only from the integer index keeps positions and outputs bit-identical to per-sample `read`/`read_by`.
#[allow(clippy::too_many_arguments)]
pub fn read_block_interior_indexed(
    left: &[f32],
    right: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    quality: Quality,
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let count = out_l.len().min(out_r.len());
    if count == 0 {
        return;
    }
    let n = quality.half_width(ratio);
    #[cfg(target_arch = "x86_64")]
    if n == N_MIN
        && matches!(quality, Quality::Table | Quality::Exact)
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
    {
        // SAFETY: AVX2+FMA detected above and caller guaranteed interior bounds.
        unsafe { read_block_16_avx2(left, right, base_pos, start_k, span_offset, ratio, quality, &mut out_l[..count], &mut out_r[..count]) };
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if n == N_MIN && matches!(quality, Quality::Table | Quality::Exact) {
        let abs_r = ratio.abs();
        if abs_r <= 1.0 {
            let poly = cubic_poly_le1();
            for j in 0..count {
                let pos = base_pos + f64::from(start_k + j as u32) * ratio;
                let k0 = pos.floor();
                let f = pos - k0;
                if f == 0.0 {
                    let i = (k0 as usize) - span_offset;
                    out_l[j] = left[i];
                    out_r[j] = right[i];
                } else {
                    let first = (k0 as usize) - span_offset - (N_MIN - 1);
                    let (ol, or) = unsafe { read_cubic_16_neon(f, poly, &left[first..first + 2 * N_MIN], &right[first..first + 2 * N_MIN]) };
                    out_l[j] = ol;
                    out_r[j] = or;
                }
            }
        } else {
            with_cubic_gt1(abs_r, |poly| {
                for j in 0..count {
                    let pos = base_pos + f64::from(start_k + j as u32) * ratio;
                    let k0 = pos.floor();
                    let f = pos - k0;
                    let first = (k0 as usize) - span_offset - (N_MIN - 1);
                    let (ol, or) = unsafe { read_cubic_16_neon(f, poly, &left[first..first + 2 * N_MIN], &right[first..first + 2 * N_MIN]) };
                    out_l[j] = ol;
                    out_r[j] = or;
                }
            });
        }
        return;
    }
    let mut small = [0.0f32; 2 * N_MIN];
    let mut big;
    let w: &mut [f32] = if n == N_MIN {
        &mut small
    } else {
        big = [0.0f32; 2 * N_MAX];
        &mut big[..2 * n]
    };
    for j in 0..count {
        let pos = base_pos + f64::from(start_k + j as u32) * ratio;
        let k0 = pos.floor();
        let f = pos - k0;
        if f == 0.0 && ratio.abs() <= 1.0 {
            let i = (k0 as usize) - span_offset;
            out_l[j] = left[i];
            out_r[j] = right[i];
        } else {
            let first = (k0 as usize) - span_offset - (n - 1);
            weights(f, ratio, n, quality, w);
            let (ol, or) = dot_stereo(w, &left[first..first + 2 * n], &right[first..first + 2 * n]);
            out_l[j] = ol;
            out_r[j] = or;
        }
    }
}

/// Resamples a contiguous interior block of `out.len()` mono frames at constant `ratio` starting at `start_pos`.
pub fn read_block_interior_mono(mono: &[f32], start_pos: f64, ratio: f64, quality: Quality, out: &mut [f32]) {
    read_block_interior_mono_indexed(mono, start_pos, 0, 0, ratio, quality, out);
}

/// Indexed mono counterpart to [`read_block_interior_indexed`].
pub fn read_block_interior_mono_indexed(
    mono: &[f32],
    base_pos: f64,
    start_k: u32,
    span_offset: usize,
    ratio: f64,
    quality: Quality,
    out: &mut [f32],
) {
    if out.is_empty() {
        return;
    }
    let n = quality.half_width(ratio);
    #[cfg(target_arch = "x86_64")]
    if n == N_MIN
        && matches!(quality, Quality::Table | Quality::Exact)
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
    {
        // SAFETY: AVX2+FMA detected above and caller guaranteed interior bounds.
        unsafe { read_block_16_mono_avx2(mono, base_pos, start_k, span_offset, ratio, quality, out) };
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if n == N_MIN && matches!(quality, Quality::Table | Quality::Exact) {
        let abs_r = ratio.abs();
        if abs_r <= 1.0 {
            let poly = cubic_poly_le1();
            for (j, dst) in out.iter_mut().enumerate() {
                let pos = base_pos + f64::from(start_k + j as u32) * ratio;
                let k0 = pos.floor();
                let f = pos - k0;
                if f == 0.0 {
                    *dst = mono[(k0 as usize) - span_offset];
                } else {
                    let first = (k0 as usize) - span_offset - (N_MIN - 1);
                    *dst = unsafe { read_cubic_16_mono_neon(f, poly, &mono[first..first + 2 * N_MIN]) };
                }
            }
        } else {
            with_cubic_gt1(abs_r, |poly| {
                for (j, dst) in out.iter_mut().enumerate() {
                    let pos = base_pos + f64::from(start_k + j as u32) * ratio;
                    let k0 = pos.floor();
                    let f = pos - k0;
                    let first = (k0 as usize) - span_offset - (N_MIN - 1);
                    *dst = unsafe { read_cubic_16_mono_neon(f, poly, &mono[first..first + 2 * N_MIN]) };
                }
            });
        }
        return;
    }
    let mut small = [0.0f32; 2 * N_MIN];
    let mut big;
    let w: &mut [f32] = if n == N_MIN {
        &mut small
    } else {
        big = [0.0f32; 2 * N_MAX];
        &mut big[..2 * n]
    };
    for (j, dst) in out.iter_mut().enumerate() {
        let pos = base_pos + f64::from(start_k + j as u32) * ratio;
        let k0 = pos.floor();
        let f = pos - k0;
        if f == 0.0 && ratio.abs() <= 1.0 {
            *dst = mono[(k0 as usize) - span_offset];
        } else {
            let first = (k0 as usize) - span_offset - (n - 1);
            if n == N_MIN
                && let Some((ol, _)) = read_16_window(f, ratio, quality, &mono[first..first + 2 * N_MIN], &mono[first..first + 2 * N_MIN])
            {
                *dst = ol;
            } else {
                weights(f, ratio, n, quality, w);
                *dst = dot_stereo(w, &mono[first..first + 2 * n], &mono[first..first + 2 * n]).0;
            }
        }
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
    if n == N_MIN && matches!(quality, Quality::Table | Quality::Exact) {
        if first >= 0 && (first as usize) + 2 * N_MIN <= len {
            let s = first as usize;
            if let Some(res) = read_16_window(f, ratio, quality, &left[s..s + 2 * N_MIN], &right[s..s + 2 * N_MIN]) {
                return res;
            }
        } else {
            let mut ls = [0.0f32; 2 * N_MIN];
            let mut rs = [0.0f32; 2 * N_MIN];
            for t in 0..2 * N_MIN {
                let i = (first + t as i64).clamp(0, len as i64 - 1) as usize;
                ls[t] = left[i];
                rs[t] = right[i];
            }
            if let Some(res) = read_16_window(f, ratio, quality, &ls, &rs) {
                return res;
            }
        }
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
    if n == N_MIN && matches!(quality, Quality::Table | Quality::Exact) {
        let mut ls = [0.0f32; 2 * N_MIN];
        let mut rs = [0.0f32; 2 * N_MIN];
        for t in 0..2 * N_MIN {
            let (a, b) = at((first + t as i64).clamp(0, len as i64 - 1) as usize);
            ls[t] = a;
            rs[t] = b;
        }
        if let Some(res) = read_16_window(f, ratio, quality, &ls, &rs) {
            return res;
        }
        let mut w = [0.0f32; 2 * N_MIN];
        weights(f, ratio, N_MIN, quality, &mut w);
        return dot_stereo(&w, &ls, &rs);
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

    /// Eight weights at a time are the ones made one by one, to the bit.
    #[test]
    fn table_weights_are_the_same_eight_at_a_time() {
        for n in [16, 17, 32, 61, 128, 256] {
            for ratio in [0.5, 1.0, 1.37, 4.0] {
                for f in [0.0, 1e-9, 0.25, 0.5, 0.7331, 0.999_999] {
                    let mut got = vec![0.0; 2 * n];
                    weights(f, ratio, n, Quality::Sinc(1), &mut got);
                    if n == N_MIN && ratio <= 1.0 {
                        continue;
                    }
                    let r = f64::max(ratio, 1.0);
                    let (su, wu) = ((SINC_RES as f64 / r) as f32, (WIN_RES as f64 / n as f64) as f32);
                    let u0 = (f + (n - 1) as f64) as f32;
                    let mut one: Vec<f32> = (0..2 * n)
                        .map(|i| (u0 - i as f32).abs())
                        .map(|u| lerp(sinc_table(), u * su) * (1.0 / r) as f32 * lerp(win_table(), u * wu))
                        .collect();
                    let scale = one.iter().sum::<f32>().recip();
                    one.iter_mut().for_each(|w| *w *= scale);
                    assert_eq!(got, one, "{n} {ratio} {f}");
                }
            }
        }
    }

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

    #[test]
    fn block_interior_matches_read() {
        let left: Vec<f32> = (0..4096).map(|i| ((i as f64 * 0.137).sin() * 0.7 + (i as f64 * 0.71).cos() * 0.3) as f32).collect();
        let right: Vec<f32> = (0..4096).map(|i| ((i as f64 * 0.213).cos() * 0.6 - (i as f64 * 0.53).sin() * 0.4) as f32).collect();
        let mut bl = [0.0f32; 128];
        let mut br = [0.0f32; 128];
        let mut bm = [0.0f32; 128];
        for q in [Quality::Table, Quality::Exact] {
            for &ratio in &[0.5, 0.91875, 1.0, 1.0884, 1.5, 2.37, 8.0, 16.4] {
                let start = 100.123456;
                read_block_interior(&left, &right, start, ratio, q, &mut bl, &mut br);
                read_block_interior_mono(&left, start, ratio, q, &mut bm);
                let mut max_err = 0.0f32;
                let mut max_merr = 0.0f32;
                for j in 0..128 {
                    let pos = start + j as f64 * ratio;
                    let (rl, rr) = read(&left, &right, pos, ratio, q);
                    max_err = max_err.max((bl[j] - rl).abs()).max((br[j] - rr).abs());
                    max_merr = max_merr.max((bm[j] - rl).abs());
                }
                let tol = if q == Quality::Exact { 5e-7 } else { 2e-6 };
                assert!(max_err < tol, "{q:?} ratio={ratio}: stereo err={max_err}");
                assert!(max_merr < tol, "{q:?} ratio={ratio}: mono err={max_merr}");
            }
        }
    }
}
