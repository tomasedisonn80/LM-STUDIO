// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The inverse real FFT that turns a voice's harmonics into one period of its wave, run in passes so a table's work
//! can spread over the blocks before it is needed.
//
// spec: plugins/smith.md ("Rendering")

use std::f64::consts::PI;
use std::sync::Arc;

pub type Cpx = [f32; 2];

#[inline(always)]
fn mul_ri(ar: f32, ai: f32, br: f32, bi: f32) -> (f32, f32) {
    (ar * br - ai * bi, ar * bi + ai * br)
}

/// The tables of one size, shared by the voices using it.
#[derive(Debug)]
pub struct Plan {
    /// The real output's length.
    pub len: usize,
    /// `exp(+2 pi i j / m)` for `j in 0..(m / 4).max(1)` (`m = len / 2`), split real/imag for SIMD;
    /// `w2 = w1^2` and `w3 = w1 * w2` are computed in registers to keep the table in L1 cache.
    tw_re: Vec<f32>,
    tw_im: Vec<f32>,
    /// `i exp(+2 pi i k / len)` for `k in 0..=m/2` (`post[m - k] = (post_re[k], -post_im[k])`).
    post_re: Vec<f32>,
    post_im: Vec<f32>,
}

impl Plan {
    /// The plan for `len` real points, a power of two of at least 4.
    pub fn new(len: usize) -> Arc<Plan> {
        assert!(len.is_power_of_two() && len >= 4);
        let m = len / 2;
        let half = m / 2;
        let qtr = (m / 4).max(1);
        let mut post_re = Vec::with_capacity(half + 1);
        let mut post_im = Vec::with_capacity(half + 1);
        let inv_len = 2.0 * PI / len as f64;
        for k in 0..=half {
            // i * (cos + i sin) = (-sin, cos)
            let (ps, pc) = (inv_len * k as f64).sin_cos();
            post_re.push((-ps) as f32);
            post_im.push(pc as f32);
        }
        // `tw[j] = exp(2 pi i j / m) = exp(2 pi i (2j) / len) = (post_im[2j], -post_re[2j])`, zero extra trig calls.
        let mut tw_re = Vec::with_capacity(qtr);
        let mut tw_im = Vec::with_capacity(qtr);
        for j in 0..qtr {
            tw_re.push(post_im[2 * j]);
            tw_im.push(-post_re[2 * j]);
        }
        Arc::new(Plan { len, tw_re, tw_im, post_re, post_im })
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn load_sparse_avx2(
    spec: &[Cpx],
    post_re: &[f32],
    post_im: &[f32],
    a_re: &mut [f32],
    a_im: &mut [f32],
    m: usize,
    k_lim: usize,
) -> usize {
    use std::arch::x86_64::*;
    let sp = spec.as_ptr() as *const f32;
    let prp = post_re.as_ptr();
    let pip = post_im.as_ptr();
    let arp = a_re.as_mut_ptr();
    let aip = a_im.as_mut_ptr();
    let mut k = 1usize;
    unsafe {
        let rev = _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0);
        while k + 8 <= k_lim {
            let s0 = _mm256_loadu_ps(sp.add(2 * k));
            let s1 = _mm256_loadu_ps(sp.add(2 * k + 8));
            let t0 = _mm256_permute2f128_ps::<0x20>(s0, s1);
            let t1 = _mm256_permute2f128_ps::<0x31>(s0, s1);
            let xr = _mm256_shuffle_ps::<0x88>(t0, t1);
            let xi = _mm256_shuffle_ps::<0xDD>(t0, t1);
            let pr = _mm256_loadu_ps(prp.add(k));
            let pi = _mm256_loadu_ps(pip.add(k));
            let or = _mm256_fnmadd_ps(xi, pi, _mm256_mul_ps(xr, pr));
            let oi = _mm256_fmadd_ps(xi, pr, _mm256_mul_ps(xr, pi));
            _mm256_storeu_ps(arp.add(k), _mm256_add_ps(xr, or));
            _mm256_storeu_ps(aip.add(k), _mm256_add_ps(xi, oi));
            // Mirror `m - k`: `post[m - k] = (pr, -pi)` => `or2 = -or`, `oi2 = oi`.
            let mr = _mm256_permutevar8x32_ps(_mm256_sub_ps(xr, or), rev);
            let mi = _mm256_permutevar8x32_ps(_mm256_sub_ps(oi, xi), rev);
            let dst = m - k - 7;
            _mm256_storeu_ps(arp.add(dst), mr);
            _mm256_storeu_ps(aip.add(dst), mi);
            k += 8;
        }
    }
    k
}

/// One transform in progress: load the spectrum, run passes until it is done, then take the wave.
#[derive(Debug)]
pub struct Ifft {
    plan: Arc<Plan>,
    a_re: Vec<f32>,
    a_im: Vec<f32>,
    b_re: Vec<f32>,
    b_im: Vec<f32>,
    n: usize,
    s: usize,
    in_a: bool,
    /// Non-zero block bound `K`: blocks `[K .. n - K)` are guaranteed zero when `sparse_k > 0`.
    sparse_k: usize,
}

impl Ifft {
    pub fn new(plan: Arc<Plan>) -> Ifft {
        let m = plan.len / 2;
        Ifft {
            plan,
            a_re: vec![0.0; m],
            a_im: vec![0.0; m],
            b_re: vec![0.0; m],
            b_im: vec![0.0; m],
            n: 1,
            s: 1,
            in_a: true,
            sparse_k: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.plan.len
    }

    pub fn capacity(&self) -> usize {
        self.a_re.capacity()
    }

    /// Reuses this transform's scratch buffers for `plan`, growing only if `plan.len / 2` exceeds current capacity.
    pub fn rebind(&mut self, plan: Arc<Plan>) {
        let m = plan.len / 2;
        self.plan = plan;
        self.a_re.resize(m, 0.0);
        self.a_im.resize(m, 0.0);
        self.b_re.resize(m, 0.0);
        self.b_im.resize(m, 0.0);
        self.n = 1;
        self.s = 1;
        self.in_a = true;
        self.sparse_k = 0;
    }

    /// The passes a transform takes.
    pub fn passes(&self) -> usize {
        ((self.plan.len / 2).trailing_zeros() as usize).div_ceil(2)
    }

    /// Loads the spectrum of `x[t] = sum over k of 2 Re(X[k] exp(+2 pi i k t / len))`, from `spec[k]` for `k` in
    /// `0 .. len / 2` (`spec` may be shorter; the rest is 0, and so is `spec[0]`: no constant part).
    pub fn load(&mut self, spec: &[Cpx]) {
        let m = self.plan.len / 2;
        let post_re = &self.plan.post_re;
        let post_im = &self.plan.post_im;
        let k_lim = spec.len().min(m);
        if k_lim <= 1 {
            self.a_re.fill(0.0);
            self.a_im.fill(0.0);
            self.sparse_k = 1;
        } else if k_lim <= m / 2 {
            // Fast sparse load: `k` in `1..k_lim` has `y = 0`, `m - k` has `x = 0`, and `[k_lim ..= m - k_lim]` is zero.
            self.a_re[0] = 0.0;
            self.a_im[0] = 0.0;
            #[cfg(target_arch = "x86_64")]
            let k_start = if k_lim >= 9
                && std::arch::is_x86_feature_detected!("avx2")
                && std::arch::is_x86_feature_detected!("fma")
            {
                // SAFETY: AVX2+FMA checked above; `k_lim <= m / 2`, so `k < k_lim <= post.len()` and mirror writes stay in `(m - k_lim)..m`.
                unsafe { load_sparse_avx2(spec, post_re, post_im, &mut self.a_re, &mut self.a_im, m, k_lim) }
            } else {
                1
            };
            #[cfg(not(target_arch = "x86_64"))]
            let k_start = 1;
            for k in k_start..k_lim {
                let x = spec[k];
                let (pr, pi) = (post_re[k], post_im[k]);
                let (or, oi) = mul_ri(x[0], x[1], pr, pi);
                self.a_re[k] = x[0] + or;
                self.a_im[k] = x[1] + oi;

                let km = m - k;
                // `post[m - k] = (pr, -pi)` => `mul_ri(-x[0], x[1], pr, -pi) = (-or, oi)`.
                self.a_re[km] = x[0] - or;
                self.a_im[km] = oi - x[1];
            }
            let z_end = m - k_lim + 1;
            if k_lim < z_end {
                if m >= 4 && 2 * k_lim <= m / 4 {
                    // `pass_r4_sparse*`'s high band reads `(m - k_lim)..m`, while the loop above only wrote `(m - k_lim + 1)..m`.
                    self.a_re[m - k_lim] = 0.0;
                    self.a_im[m - k_lim] = 0.0;
                } else {
                    self.a_re[k_lim..z_end].fill(0.0);
                    self.a_im[k_lim..z_end].fill(0.0);
                }
            }
            self.sparse_k = k_lim;
        } else {
            let half = m / 2;
            let at = |k: usize| if k > 0 && k < spec.len() { spec[k] } else { [0.0, 0.0] };
            for k in 0..m {
                let x = at(k);
                let y = at(if k == 0 { 0 } else { m - k });
                let (er, ei) = (x[0] + y[0], x[1] - y[1]);
                let (pr, pi) = if k <= half { (post_re[k], post_im[k]) } else { (post_re[m - k], -post_im[m - k]) };
                let (or, oi) = mul_ri(x[0] - y[0], x[1] + y[1], pr, pi);
                self.a_re[k] = er + or;
                self.a_im[k] = ei + oi;
            }
            self.sparse_k = 0;
        }
        self.n = m;
        self.s = 1;
        self.in_a = true;
    }

    /// Whether the transform has finished.
    pub fn done(&self) -> bool {
        self.n <= 1
    }

    /// One pass: a Stockham radix-4 step, a radix-2 one at an odd end. Does nothing when done.
    pub fn pass(&mut self) {
        let (n, s) = (self.n, self.s);
        if n <= 1 {
            return;
        }
        let m = self.plan.len / 2;
        let step = m / n;
        let (xr, xi, yr, yi): (&[f32], &[f32], &mut [f32], &mut [f32]) = if self.in_a {
            (&self.a_re, &self.a_im, &mut self.b_re, &mut self.b_im)
        } else {
            (&self.b_re, &self.b_im, &mut self.a_re, &mut self.a_im)
        };
        let tw_re = &self.plan.tw_re;
        let tw_im = &self.plan.tw_im;
        if n >= 4 {
            let n1 = n / 4;
            let k = self.sparse_k;
            if k > 0 && 2 * k <= n1 {
                let zero_mid = !(n1 >= 4 && 2 * k <= n1 / 4);
                #[cfg(target_arch = "x86_64")]
                {
                    let avx2_fma = std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma");
                    if s >= 8 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; s >= 8 is a multiple of 8, slices have length 4*s*n1.
                        unsafe { pass_r4_sparse_avx2(xr, xi, yr, yi, tw_re, tw_im, n1, s, step, k, zero_mid) };
                    } else if s == 1 && step == 1 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; s == 1, step == 1, slices have length 4*n1.
                        unsafe { pass_r4_sparse_s1_avx2(xr, xi, yr, yi, tw_re, tw_im, n1, k, zero_mid) };
                    } else if s == 4 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; slices have length 16*n1.
                        unsafe { pass_r4_sparse_s4_avx2(xr, xi, yr, yi, tw_re, tw_im, n1, step, k, zero_mid) };
                    } else if s == 4 {
                        // SAFETY: SSE2 is baseline on x86_64; slices have length 16*n1.
                        unsafe { pass_r4_sparse_s4_sse2(xr, xi, yr, yi, tw_re, tw_im, n1, step, k, zero_mid) };
                    } else {
                        pass_r4_sparse(xr, xi, yr, yi, tw_re, tw_im, n1, s, step, k, zero_mid);
                    }
                }
                #[cfg(not(target_arch = "x86_64"))]
                pass_r4_sparse(xr, xi, yr, yi, tw_re, tw_im, n1, s, step, k, zero_mid);
            } else {
                self.sparse_k = 0;
                #[cfg(target_arch = "x86_64")]
                {
                    let avx2_fma = std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma");
                    if s >= 8 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; `s` is a power of 4 >= 16, slices have length `m = 4 * s * n1`.
                        unsafe { pass_r4_avx2(xr, xi, yr, yi, tw_re, tw_im, n1, s, step) };
                    } else if s == 1 && step == 1 && n1 >= 8 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; s == 1, step == 1, n1 is a multiple of 8.
                        unsafe { pass_r4_s1_avx2(xr, xi, yr, yi, tw_re, tw_im, n1) };
                    } else if s == 4 && avx2_fma {
                        // SAFETY: AVX2+FMA checked above; slices have length `m = 16 * n1`.
                        unsafe { pass_r4_s4_avx2(xr, xi, yr, yi, tw_re, tw_im, n1, step) };
                    } else if s == 4 {
                        // SAFETY: SSE2 is baseline on x86_64; slices have length `m = 16 * n1`.
                        unsafe { pass_r4_s4_sse2(xr, xi, yr, yi, tw_re, tw_im, n1, step) };
                    } else {
                        pass_r4_scalar(xr, xi, yr, yi, tw_re, tw_im, n1, s, step);
                    }
                }
                #[cfg(not(target_arch = "x86_64"))]
                pass_r4_scalar(xr, xi, yr, yi, tw_re, tw_im, n1, s, step);
            }
            self.n = n1;
            self.s = s * 4;
        } else {
            // `n == 2`, so `h = 1`, `p = 0`, `w = tw[0] = (1, 0)`: pure add/sub across `0..s`.
            self.sparse_k = 0;
            #[cfg(target_arch = "x86_64")]
            {
                if s >= 8 && std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: AVX2 checked above; `s = m / 2` is a multiple of 8 when `s >= 8`.
                    unsafe { pass_r2_final_avx2(xr, xi, yr, yi, s) };
                } else {
                    pass_r2_final_scalar(xr, xi, yr, yi, s);
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            pass_r2_final_scalar(xr, xi, yr, yi, s);
            self.n = 1;
            self.s = s * 2;
        }
        self.in_a = !self.in_a;
    }

    /// Runs every pass left.
    pub fn finish(&mut self) {
        while !self.done() {
            self.pass();
        }
    }

    /// Copies the finished wave into `out` (`len` points).
    pub fn take(&self, out: &mut [f32]) {
        let (re, im) = if self.in_a { (&self.a_re, &self.a_im) } else { (&self.b_re, &self.b_im) };
        let m = re.len();
        debug_assert!(out.len() >= 2 * m);
        #[cfg(target_arch = "x86_64")]
        if m >= 8 && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked above; `out` has at least `2 * m` floats and `m` is a multiple of 8.
            unsafe { interleave_avx2(re, im, out) };
            return;
        }
        for k in 0..m {
            out[2 * k] = re[k];
            out[2 * k + 1] = im[k];
        }
    }
}

#[inline(always)]
fn tw_powers(w1r: f32, w1i: f32) -> (f32, f32, f32, f32) {
    let w2r = w1r * w1r - w1i * w1i;
    let w2i = (w1r + w1r) * w1i;
    let w3r = w1r * w2r - w1i * w2i;
    let w3i = w1r * w2i + w1i * w2r;
    (w2r, w2i, w3r, w3i)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn bcast2_avx2(p: *const f32, a: usize, b: usize) -> std::arch::x86_64::__m256 {
    use std::arch::x86_64::*;
    unsafe { _mm256_set_m128(_mm_set1_ps(*p.add(b)), _mm_set1_ps(*p.add(a))) }
}

/// Pruned radix-4 pass when only blocks `0..k` and `(4*n1 - k)..4*n1` are non-zero (`2*k <= n1`).
#[allow(clippy::too_many_arguments)]
fn pass_r4_sparse(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, s: usize, step: usize, k: usize, zero_mid: bool,
) {
    // Low band `0..k`: only input `a` is non-zero (`b = c = d = 0`).
    for p in 0..k {
        let idx1 = p * step;
        let (w1r, w1i) = (tw_re[idx1], tw_im[idx1]);
        let (w2r, w2i, w3r, w3i) = tw_powers(w1r, w1i);
        let i0 = s * p;
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        for q in 0..s {
            let (ar, ai) = (xr[i0 + q], xi[i0 + q]);
            yr[o0 + q] = ar;
            yi[o0 + q] = ai;
            let (r1, i1) = mul_ri(w1r, w1i, ar, ai);
            yr[o1 + q] = r1;
            yi[o1 + q] = i1;
            let (r2, i2) = mul_ri(w2r, w2i, ar, ai);
            yr[o2 + q] = r2;
            yi[o2 + q] = i2;
            let (r3, i3) = mul_ri(w3r, w3i, ar, ai);
            yr[o3 + q] = r3;
            yi[o3 + q] = i3;
        }
    }
    // Middle band `k .. n1 - k`: all four inputs are zero (only materialize when the next pass is dense).
    if zero_mid {
        let z0 = s * 4 * k;
        let z1 = s * 4 * (n1 - k);
        if z0 < z1 {
            yr[z0..z1].fill(0.0);
            yi[z0..z1].fill(0.0);
        }
    }
    // High band `n1 - k .. n1`: only input `d` is non-zero (`a = b = c = 0`).
    // `bpd = d`, `jbd = (di, -dr)`, so `t0 = d`, `t1 = (di, -dr)`, `t2 = (-dr, -di)`, `t3 = (-di, dr)`.
    for p in (n1 - k)..n1 {
        let idx1 = p * step;
        let (w1r, w1i) = (tw_re[idx1], tw_im[idx1]);
        let (w2r, w2i, w3r, w3i) = tw_powers(w1r, w1i);
        let i3 = s * (p + 3 * n1);
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        for q in 0..s {
            let (dr, di) = (xr[i3 + q], xi[i3 + q]);
            yr[o0 + q] = dr;
            yi[o0 + q] = di;
            let (r1, i1) = mul_ri(w1r, w1i, di, -dr);
            yr[o1 + q] = r1;
            yi[o1 + q] = i1;
            let (r2, i2) = mul_ri(w2r, w2i, -dr, -di);
            yr[o2 + q] = r2;
            yi[o2 + q] = i2;
            let (r3, i3v) = mul_ri(w3r, w3i, -di, dr);
            yr[o3 + q] = r3;
            yi[o3 + q] = i3v;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn store_transpose4x8_avx2(dst: *mut f32, y0: std::arch::x86_64::__m256, y1: std::arch::x86_64::__m256, y2: std::arch::x86_64::__m256, y3: std::arch::x86_64::__m256) {
    use std::arch::x86_64::*;
    unsafe {
        let t0 = _mm256_unpacklo_ps(y0, y1);
        let t1 = _mm256_unpackhi_ps(y0, y1);
        let t2 = _mm256_unpacklo_ps(y2, y3);
        let t3 = _mm256_unpackhi_ps(y2, y3);
        let u0 = _mm256_shuffle_ps::<0x44>(t0, t2);
        let u1 = _mm256_shuffle_ps::<0xEE>(t0, t2);
        let u2 = _mm256_shuffle_ps::<0x44>(t1, t3);
        let u3 = _mm256_shuffle_ps::<0xEE>(t1, t3);
        _mm256_storeu_ps(dst, _mm256_permute2f128_ps::<0x20>(u0, u1));
        _mm256_storeu_ps(dst.add(8), _mm256_permute2f128_ps::<0x20>(u2, u3));
        _mm256_storeu_ps(dst.add(16), _mm256_permute2f128_ps::<0x31>(u0, u1));
        _mm256_storeu_ps(dst.add(24), _mm256_permute2f128_ps::<0x31>(u2, u3));
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_s1_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize,
) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    debug_assert_eq!(n1 % 8, 0);
    let mut p = 0;
    while p < n1 {
        unsafe {
            let w1r = _mm256_loadu_ps(twrp.add(p));
            let w1i = _mm256_loadu_ps(twip.add(p));
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));

            let ar = _mm256_loadu_ps(xrp.add(p));
            let ai = _mm256_loadu_ps(xip.add(p));
            let br = _mm256_loadu_ps(xrp.add(n1 + p));
            let bi = _mm256_loadu_ps(xip.add(n1 + p));
            let cr = _mm256_loadu_ps(xrp.add(2 * n1 + p));
            let ci = _mm256_loadu_ps(xip.add(2 * n1 + p));
            let dr = _mm256_loadu_ps(xrp.add(3 * n1 + p));
            let di = _mm256_loadu_ps(xip.add(3 * n1 + p));

            let apc_r = _mm256_add_ps(ar, cr);
            let apc_i = _mm256_add_ps(ai, ci);
            let amc_r = _mm256_sub_ps(ar, cr);
            let amc_i = _mm256_sub_ps(ai, ci);
            let bpd_r = _mm256_add_ps(br, dr);
            let bpd_i = _mm256_add_ps(bi, di);
            let jbd_r = _mm256_sub_ps(di, bi);
            let jbd_i = _mm256_sub_ps(br, dr);

            let o0r = _mm256_add_ps(apc_r, bpd_r);
            let o0i = _mm256_add_ps(apc_i, bpd_i);
            let t1r = _mm256_add_ps(amc_r, jbd_r);
            let t1i = _mm256_add_ps(amc_i, jbd_i);
            let o1r = _mm256_fnmadd_ps(w1i, t1i, _mm256_mul_ps(w1r, t1r));
            let o1i = _mm256_fmadd_ps(w1r, t1i, _mm256_mul_ps(w1i, t1r));
            let t2r = _mm256_sub_ps(apc_r, bpd_r);
            let t2i = _mm256_sub_ps(apc_i, bpd_i);
            let o2r = _mm256_fnmadd_ps(w2i, t2i, _mm256_mul_ps(w2r, t2r));
            let o2i = _mm256_fmadd_ps(w2r, t2i, _mm256_mul_ps(w2i, t2r));
            let t3r = _mm256_sub_ps(amc_r, jbd_r);
            let t3i = _mm256_sub_ps(amc_i, jbd_i);
            let o3r = _mm256_fnmadd_ps(w3i, t3i, _mm256_mul_ps(w3r, t3r));
            let o3i = _mm256_fmadd_ps(w3r, t3i, _mm256_mul_ps(w3i, t3r));

            store_transpose4x8_avx2(yrp.add(4 * p), o0r, o1r, o2r, o3r);
            store_transpose4x8_avx2(yip.add(4 * p), o0i, o1i, o2i, o3i);
        }
        p += 8;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_sparse_s1_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, k: usize, zero_mid: bool,
) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    let zero = _mm256_setzero_ps();
    // Low band `0..k`: only input `a` is non-zero.
    let mut p = 0;
    while p + 8 <= k {
        unsafe {
            let w1r = _mm256_loadu_ps(twrp.add(p));
            let w1i = _mm256_loadu_ps(twip.add(p));
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));
            let ar = _mm256_loadu_ps(xrp.add(p));
            let ai = _mm256_loadu_ps(xip.add(p));
            let o1r = _mm256_fnmadd_ps(w1i, ai, _mm256_mul_ps(w1r, ar));
            let o1i = _mm256_fmadd_ps(w1r, ai, _mm256_mul_ps(w1i, ar));
            let o2r = _mm256_fnmadd_ps(w2i, ai, _mm256_mul_ps(w2r, ar));
            let o2i = _mm256_fmadd_ps(w2r, ai, _mm256_mul_ps(w2i, ar));
            let o3r = _mm256_fnmadd_ps(w3i, ai, _mm256_mul_ps(w3r, ar));
            let o3i = _mm256_fmadd_ps(w3r, ai, _mm256_mul_ps(w3i, ar));
            store_transpose4x8_avx2(yrp.add(4 * p), ar, o1r, o2r, o3r);
            store_transpose4x8_avx2(yip.add(4 * p), ai, o1i, o2i, o3i);
        }
        p += 8;
    }
    while p < k {
        let (w1r, w1i) = (tw_re[p], tw_im[p]);
        let (w2r, w2i, w3r, w3i) = tw_powers(w1r, w1i);
        let (ar, ai) = (xr[p], xi[p]);
        let o0 = 4 * p;
        yr[o0] = ar;
        yi[o0] = ai;
        (yr[o0 + 1], yi[o0 + 1]) = mul_ri(w1r, w1i, ar, ai);
        (yr[o0 + 2], yi[o0 + 2]) = mul_ri(w2r, w2i, ar, ai);
        (yr[o0 + 3], yi[o0 + 3]) = mul_ri(w3r, w3i, ar, ai);
        p += 1;
    }
    if zero_mid {
        let z0 = 4 * k;
        let z1 = 4 * (n1 - k);
        if z0 < z1 {
            yr[z0..z1].fill(0.0);
            yi[z0..z1].fill(0.0);
        }
    }
    // High band `(n1 - k)..n1`: only input `d` is non-zero.
    let mut p = n1 - k;
    while p + 8 <= n1 {
        unsafe {
            let w1r = _mm256_loadu_ps(twrp.add(p));
            let w1i = _mm256_loadu_ps(twip.add(p));
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));
            let dr = _mm256_loadu_ps(xrp.add(p + 3 * n1));
            let di = _mm256_loadu_ps(xip.add(p + 3 * n1));
            let ndr = _mm256_sub_ps(zero, dr);
            let ndi = _mm256_sub_ps(zero, di);
            // t1 = (di, -dr), t2 = (-dr, -di), t3 = (-di, dr)
            let o1r = _mm256_fnmadd_ps(w1i, ndr, _mm256_mul_ps(w1r, di));
            let o1i = _mm256_fmadd_ps(w1r, ndr, _mm256_mul_ps(w1i, di));
            let o2r = _mm256_fnmadd_ps(w2i, ndi, _mm256_mul_ps(w2r, ndr));
            let o2i = _mm256_fmadd_ps(w2r, ndi, _mm256_mul_ps(w2i, ndr));
            let o3r = _mm256_fnmadd_ps(w3i, dr, _mm256_mul_ps(w3r, ndi));
            let o3i = _mm256_fmadd_ps(w3r, dr, _mm256_mul_ps(w3i, ndi));
            store_transpose4x8_avx2(yrp.add(4 * p), dr, o1r, o2r, o3r);
            store_transpose4x8_avx2(yip.add(4 * p), di, o1i, o2i, o3i);
        }
        p += 8;
    }
    while p < n1 {
        let (w1r, w1i) = (tw_re[p], tw_im[p]);
        let (w2r, w2i, w3r, w3i) = tw_powers(w1r, w1i);
        let (dr, di) = (xr[p + 3 * n1], xi[p + 3 * n1]);
        let o0 = 4 * p;
        yr[o0] = dr;
        yi[o0] = di;
        (yr[o0 + 1], yi[o0 + 1]) = mul_ri(w1r, w1i, di, -dr);
        (yr[o0 + 2], yi[o0 + 2]) = mul_ri(w2r, w2i, -dr, -di);
        (yr[o0 + 3], yi[o0 + 3]) = mul_ri(w3r, w3i, -di, dr);
        p += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_sparse_s4_sse2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, step: usize, k: usize, zero_mid: bool,
) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    let zero = unsafe { _mm_setzero_ps() };
    for p in 0..k {
        let idx1 = p * step;
        let i0 = 4 * p;
        let o0 = 16 * p;
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let ar = _mm_loadu_ps(xrp.add(i0));
            let ai = _mm_loadu_ps(xip.add(i0));
            _mm_storeu_ps(yrp.add(o0), ar);
            _mm_storeu_ps(yip.add(o0), ai);
            _mm_storeu_ps(yrp.add(o0 + 4), _mm_sub_ps(_mm_mul_ps(w1r, ar), _mm_mul_ps(w1i, ai)));
            _mm_storeu_ps(yip.add(o0 + 4), _mm_add_ps(_mm_mul_ps(w1r, ai), _mm_mul_ps(w1i, ar)));
            _mm_storeu_ps(yrp.add(o0 + 8), _mm_sub_ps(_mm_mul_ps(w2r, ar), _mm_mul_ps(w2i, ai)));
            _mm_storeu_ps(yip.add(o0 + 8), _mm_add_ps(_mm_mul_ps(w2r, ai), _mm_mul_ps(w2i, ar)));
            _mm_storeu_ps(yrp.add(o0 + 12), _mm_sub_ps(_mm_mul_ps(w3r, ar), _mm_mul_ps(w3i, ai)));
            _mm_storeu_ps(yip.add(o0 + 12), _mm_add_ps(_mm_mul_ps(w3r, ai), _mm_mul_ps(w3i, ar)));
        }
    }
    if zero_mid {
        let z0 = 16 * k;
        let z1 = 16 * (n1 - k);
        if z0 < z1 {
            yr[z0..z1].fill(0.0);
            yi[z0..z1].fill(0.0);
        }
    }
    for p in (n1 - k)..n1 {
        let idx1 = p * step;
        let i3 = 4 * (p + 3 * n1);
        let o0 = 16 * p;
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let dr = _mm_loadu_ps(xrp.add(i3));
            let di = _mm_loadu_ps(xip.add(i3));
            let ndr = _mm_sub_ps(zero, dr);
            let ndi = _mm_sub_ps(zero, di);
            _mm_storeu_ps(yrp.add(o0), dr);
            _mm_storeu_ps(yip.add(o0), di);
            _mm_storeu_ps(yrp.add(o0 + 4), _mm_sub_ps(_mm_mul_ps(w1r, di), _mm_mul_ps(w1i, ndr)));
            _mm_storeu_ps(yip.add(o0 + 4), _mm_add_ps(_mm_mul_ps(w1r, ndr), _mm_mul_ps(w1i, di)));
            _mm_storeu_ps(yrp.add(o0 + 8), _mm_sub_ps(_mm_mul_ps(w2r, ndr), _mm_mul_ps(w2i, ndi)));
            _mm_storeu_ps(yip.add(o0 + 8), _mm_add_ps(_mm_mul_ps(w2r, ndi), _mm_mul_ps(w2i, ndr)));
            _mm_storeu_ps(yrp.add(o0 + 12), _mm_sub_ps(_mm_mul_ps(w3r, ndi), _mm_mul_ps(w3i, dr)));
            _mm_storeu_ps(yip.add(o0 + 12), _mm_add_ps(_mm_mul_ps(w3r, dr), _mm_mul_ps(w3i, ndi)));
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_sparse_s4_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, step: usize, k: usize, zero_mid: bool,
) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    let zero = _mm256_setzero_ps();
    let mut p = 0;
    while p + 2 <= k {
        let idx1a = p * step;
        let idx1b = (p + 1) * step;
        let i0 = 4 * p;
        let o0 = 16 * p;
        unsafe {
            let w1r = bcast2_avx2(twrp, idx1a, idx1b);
            let w1i = bcast2_avx2(twip, idx1a, idx1b);
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));
            let ar = _mm256_loadu_ps(xrp.add(i0));
            let ai = _mm256_loadu_ps(xip.add(i0));
            let r1 = _mm256_fnmadd_ps(w1i, ai, _mm256_mul_ps(w1r, ar));
            let i1 = _mm256_fmadd_ps(w1r, ai, _mm256_mul_ps(w1i, ar));
            let r2 = _mm256_fnmadd_ps(w2i, ai, _mm256_mul_ps(w2r, ar));
            let i2 = _mm256_fmadd_ps(w2r, ai, _mm256_mul_ps(w2i, ar));
            let r3 = _mm256_fnmadd_ps(w3i, ai, _mm256_mul_ps(w3r, ar));
            let i3 = _mm256_fmadd_ps(w3r, ai, _mm256_mul_ps(w3i, ar));
            _mm256_storeu_ps(yrp.add(o0), _mm256_permute2f128_ps::<0x20>(ar, r1));
            _mm256_storeu_ps(yip.add(o0), _mm256_permute2f128_ps::<0x20>(ai, i1));
            _mm256_storeu_ps(yrp.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(i2, i3));
            _mm256_storeu_ps(yrp.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(ar, r1));
            _mm256_storeu_ps(yip.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(ai, i1));
            _mm256_storeu_ps(yrp.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(i2, i3));
        }
        p += 2;
    }
    if p < k {
        let idx1 = p * step;
        let i0 = 4 * p;
        let o0 = 16 * p;
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let ar = _mm_loadu_ps(xrp.add(i0));
            let ai = _mm_loadu_ps(xip.add(i0));
            _mm_storeu_ps(yrp.add(o0), ar);
            _mm_storeu_ps(yip.add(o0), ai);
            _mm_storeu_ps(yrp.add(o0 + 4), _mm_fnmadd_ps(w1i, ai, _mm_mul_ps(w1r, ar)));
            _mm_storeu_ps(yip.add(o0 + 4), _mm_fmadd_ps(w1r, ai, _mm_mul_ps(w1i, ar)));
            _mm_storeu_ps(yrp.add(o0 + 8), _mm_fnmadd_ps(w2i, ai, _mm_mul_ps(w2r, ar)));
            _mm_storeu_ps(yip.add(o0 + 8), _mm_fmadd_ps(w2r, ai, _mm_mul_ps(w2i, ar)));
            _mm_storeu_ps(yrp.add(o0 + 12), _mm_fnmadd_ps(w3i, ai, _mm_mul_ps(w3r, ar)));
            _mm_storeu_ps(yip.add(o0 + 12), _mm_fmadd_ps(w3r, ai, _mm_mul_ps(w3i, ar)));
        }
    }
    if zero_mid {
        let z0 = 16 * k;
        let z1 = 16 * (n1 - k);
        if z0 < z1 {
            yr[z0..z1].fill(0.0);
            yi[z0..z1].fill(0.0);
        }
    }
    let mut p = n1 - k;
    while p + 2 <= n1 {
        let idx1a = p * step;
        let idx1b = (p + 1) * step;
        let i3 = 4 * (p + 3 * n1);
        let o0 = 16 * p;
        unsafe {
            let w1r = bcast2_avx2(twrp, idx1a, idx1b);
            let w1i = bcast2_avx2(twip, idx1a, idx1b);
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));
            let dr = _mm256_loadu_ps(xrp.add(i3));
            let di = _mm256_loadu_ps(xip.add(i3));
            let ndr = _mm256_sub_ps(zero, dr);
            let ndi = _mm256_sub_ps(zero, di);
            let r1 = _mm256_fnmadd_ps(w1i, ndr, _mm256_mul_ps(w1r, di));
            let i1 = _mm256_fmadd_ps(w1r, ndr, _mm256_mul_ps(w1i, di));
            let r2 = _mm256_fnmadd_ps(w2i, ndi, _mm256_mul_ps(w2r, ndr));
            let i2 = _mm256_fmadd_ps(w2r, ndi, _mm256_mul_ps(w2i, ndr));
            let r3 = _mm256_fnmadd_ps(w3i, dr, _mm256_mul_ps(w3r, ndi));
            let i3v = _mm256_fmadd_ps(w3r, dr, _mm256_mul_ps(w3i, ndi));
            _mm256_storeu_ps(yrp.add(o0), _mm256_permute2f128_ps::<0x20>(dr, r1));
            _mm256_storeu_ps(yip.add(o0), _mm256_permute2f128_ps::<0x20>(di, i1));
            _mm256_storeu_ps(yrp.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(i2, i3v));
            _mm256_storeu_ps(yrp.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(dr, r1));
            _mm256_storeu_ps(yip.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(di, i1));
            _mm256_storeu_ps(yrp.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(i2, i3v));
        }
        p += 2;
    }
    if p < n1 {
        let idx1 = p * step;
        let i3 = 4 * (p + 3 * n1);
        let o0 = 16 * p;
        let zero128 = _mm_setzero_ps();
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let dr = _mm_loadu_ps(xrp.add(i3));
            let di = _mm_loadu_ps(xip.add(i3));
            let ndr = _mm_sub_ps(zero128, dr);
            let ndi = _mm_sub_ps(zero128, di);
            _mm_storeu_ps(yrp.add(o0), dr);
            _mm_storeu_ps(yip.add(o0), di);
            _mm_storeu_ps(yrp.add(o0 + 4), _mm_fnmadd_ps(w1i, ndr, _mm_mul_ps(w1r, di)));
            _mm_storeu_ps(yip.add(o0 + 4), _mm_fmadd_ps(w1r, ndr, _mm_mul_ps(w1i, di)));
            _mm_storeu_ps(yrp.add(o0 + 8), _mm_fnmadd_ps(w2i, ndi, _mm_mul_ps(w2r, ndr)));
            _mm_storeu_ps(yip.add(o0 + 8), _mm_fmadd_ps(w2r, ndi, _mm_mul_ps(w2i, ndr)));
            _mm_storeu_ps(yrp.add(o0 + 12), _mm_fnmadd_ps(w3i, dr, _mm_mul_ps(w3r, ndi)));
            _mm_storeu_ps(yip.add(o0 + 12), _mm_fmadd_ps(w3r, dr, _mm_mul_ps(w3i, ndi)));
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_sparse_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, s: usize, step: usize, k: usize, zero_mid: bool,
) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    let zero = _mm256_setzero_ps();
    debug_assert_eq!(s % 8, 0);
    for p in 0..k {
        let idx1 = p * step;
        let (s1r, s1i) = unsafe { (*twrp.add(idx1), *twip.add(idx1)) };
        let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
        let (w1r, w1i) = (_mm256_set1_ps(s1r), _mm256_set1_ps(s1i));
        let (w2r, w2i) = (_mm256_set1_ps(s2r), _mm256_set1_ps(s2i));
        let (w3r, w3i) = (_mm256_set1_ps(s3r), _mm256_set1_ps(s3i));
        let i0 = s * p;
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        let mut q = 0;
        while q < s {
            unsafe {
                let ar = _mm256_loadu_ps(xrp.add(i0 + q));
                let ai = _mm256_loadu_ps(xip.add(i0 + q));
                _mm256_storeu_ps(yrp.add(o0 + q), ar);
                _mm256_storeu_ps(yip.add(o0 + q), ai);
                _mm256_storeu_ps(yrp.add(o1 + q), _mm256_fnmadd_ps(w1i, ai, _mm256_mul_ps(w1r, ar)));
                _mm256_storeu_ps(yip.add(o1 + q), _mm256_fmadd_ps(w1r, ai, _mm256_mul_ps(w1i, ar)));
                _mm256_storeu_ps(yrp.add(o2 + q), _mm256_fnmadd_ps(w2i, ai, _mm256_mul_ps(w2r, ar)));
                _mm256_storeu_ps(yip.add(o2 + q), _mm256_fmadd_ps(w2r, ai, _mm256_mul_ps(w2i, ar)));
                _mm256_storeu_ps(yrp.add(o3 + q), _mm256_fnmadd_ps(w3i, ai, _mm256_mul_ps(w3r, ar)));
                _mm256_storeu_ps(yip.add(o3 + q), _mm256_fmadd_ps(w3r, ai, _mm256_mul_ps(w3i, ar)));
            }
            q += 8;
        }
    }
    if zero_mid {
        let z0 = s * 4 * k;
        let z1 = s * 4 * (n1 - k);
        if z0 < z1 {
            yr[z0..z1].fill(0.0);
            yi[z0..z1].fill(0.0);
        }
    }
    for p in (n1 - k)..n1 {
        let idx1 = p * step;
        let (s1r, s1i) = unsafe { (*twrp.add(idx1), *twip.add(idx1)) };
        let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
        let (w1r, w1i) = (_mm256_set1_ps(s1r), _mm256_set1_ps(s1i));
        let (w2r, w2i) = (_mm256_set1_ps(s2r), _mm256_set1_ps(s2i));
        let (w3r, w3i) = (_mm256_set1_ps(s3r), _mm256_set1_ps(s3i));
        let i3 = s * (p + 3 * n1);
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        let mut q = 0;
        while q < s {
            unsafe {
                let dr = _mm256_loadu_ps(xrp.add(i3 + q));
                let di = _mm256_loadu_ps(xip.add(i3 + q));
                let ndr = _mm256_sub_ps(zero, dr);
                let ndi = _mm256_sub_ps(zero, di);
                _mm256_storeu_ps(yrp.add(o0 + q), dr);
                _mm256_storeu_ps(yip.add(o0 + q), di);
                _mm256_storeu_ps(yrp.add(o1 + q), _mm256_fnmadd_ps(w1i, ndr, _mm256_mul_ps(w1r, di)));
                _mm256_storeu_ps(yip.add(o1 + q), _mm256_fmadd_ps(w1r, ndr, _mm256_mul_ps(w1i, di)));
                _mm256_storeu_ps(yrp.add(o2 + q), _mm256_fnmadd_ps(w2i, ndi, _mm256_mul_ps(w2r, ndr)));
                _mm256_storeu_ps(yip.add(o2 + q), _mm256_fmadd_ps(w2r, ndi, _mm256_mul_ps(w2i, ndr)));
                _mm256_storeu_ps(yrp.add(o3 + q), _mm256_fnmadd_ps(w3i, dr, _mm256_mul_ps(w3r, ndi)));
                _mm256_storeu_ps(yip.add(o3 + q), _mm256_fmadd_ps(w3r, dr, _mm256_mul_ps(w3i, ndi)));
            }
            q += 8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pass_r4_scalar(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, s: usize, step: usize,
) {
    let stride = s * n1;
    for p in 0..n1 {
        let idx1 = p * step;
        let (w1r, w1i) = (tw_re[idx1], tw_im[idx1]);
        let (w2r, w2i, w3r, w3i) = tw_powers(w1r, w1i);
        let i0 = s * p;
        let (i1, i2, i3) = (i0 + stride, i0 + 2 * stride, i0 + 3 * stride);
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        for q in 0..s {
            let (ar, ai) = (xr[q + i0], xi[q + i0]);
            let (br, bi) = (xr[q + i1], xi[q + i1]);
            let (cr, ci) = (xr[q + i2], xi[q + i2]);
            let (dr, di) = (xr[q + i3], xi[q + i3]);
            let (apc_r, apc_i) = (ar + cr, ai + ci);
            let (amc_r, amc_i) = (ar - cr, ai - ci);
            let (bpd_r, bpd_i) = (br + dr, bi + di);
            let (jbd_r, jbd_i) = (di - bi, br - dr);
            yr[q + o0] = apc_r + bpd_r;
            yi[q + o0] = apc_i + bpd_i;
            let (r1, v1) = mul_ri(w1r, w1i, amc_r + jbd_r, amc_i + jbd_i);
            yr[q + o1] = r1;
            yi[q + o1] = v1;
            let (r2, v2) = mul_ri(w2r, w2i, apc_r - bpd_r, apc_i - bpd_i);
            yr[q + o2] = r2;
            yi[q + o2] = v2;
            let (r3, v3) = mul_ri(w3r, w3i, amc_r - jbd_r, amc_i - jbd_i);
            yr[q + o3] = r3;
            yi[q + o3] = v3;
        }
    }
}

fn pass_r2_final_scalar(xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32], s: usize) {
    for q in 0..s {
        let (ar, ai) = (xr[q], xi[q]);
        let (br, bi) = (xr[q + s], xi[q + s]);
        yr[q] = ar + br;
        yi[q] = ai + bi;
        yr[q + s] = ar - br;
        yi[q + s] = ai - bi;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, s: usize, step: usize,
) {
    use std::arch::x86_64::*;
    let stride = s * n1;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    debug_assert_eq!(s % 8, 0);
    debug_assert!(xr.len() >= 4 * stride && xi.len() >= 4 * stride);
    debug_assert!(yr.len() >= 4 * stride && yi.len() >= 4 * stride);
    // p == 0: w1 = w2 = w3 = (1, 0), no complex multiplies needed.
    {
        let (i0, i1, i2, i3) = (0, stride, 2 * stride, 3 * stride);
        let (o0, o1, o2, o3) = (0, s, 2 * s, 3 * s);
        let mut q = 0;
        while q < s {
            unsafe {
                let ar = _mm256_loadu_ps(xrp.add(i0 + q));
                let ai = _mm256_loadu_ps(xip.add(i0 + q));
                let br = _mm256_loadu_ps(xrp.add(i1 + q));
                let bi = _mm256_loadu_ps(xip.add(i1 + q));
                let cr = _mm256_loadu_ps(xrp.add(i2 + q));
                let ci = _mm256_loadu_ps(xip.add(i2 + q));
                let dr = _mm256_loadu_ps(xrp.add(i3 + q));
                let di = _mm256_loadu_ps(xip.add(i3 + q));
                let apc_r = _mm256_add_ps(ar, cr);
                let apc_i = _mm256_add_ps(ai, ci);
                let amc_r = _mm256_sub_ps(ar, cr);
                let amc_i = _mm256_sub_ps(ai, ci);
                let bpd_r = _mm256_add_ps(br, dr);
                let bpd_i = _mm256_add_ps(bi, di);
                let jbd_r = _mm256_sub_ps(di, bi);
                let jbd_i = _mm256_sub_ps(br, dr);
                _mm256_storeu_ps(yrp.add(o0 + q), _mm256_add_ps(apc_r, bpd_r));
                _mm256_storeu_ps(yip.add(o0 + q), _mm256_add_ps(apc_i, bpd_i));
                _mm256_storeu_ps(yrp.add(o1 + q), _mm256_add_ps(amc_r, jbd_r));
                _mm256_storeu_ps(yip.add(o1 + q), _mm256_add_ps(amc_i, jbd_i));
                _mm256_storeu_ps(yrp.add(o2 + q), _mm256_sub_ps(apc_r, bpd_r));
                _mm256_storeu_ps(yip.add(o2 + q), _mm256_sub_ps(apc_i, bpd_i));
                _mm256_storeu_ps(yrp.add(o3 + q), _mm256_sub_ps(amc_r, jbd_r));
                _mm256_storeu_ps(yip.add(o3 + q), _mm256_sub_ps(amc_i, jbd_i));
            }
            q += 8;
        }
    }
    for p in 1..n1 {
        let idx1 = p * step;
        let (s1r, s1i) = unsafe { (*twrp.add(idx1), *twip.add(idx1)) };
        let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
        let (w1r, w1i) = (_mm256_set1_ps(s1r), _mm256_set1_ps(s1i));
        let (w2r, w2i) = (_mm256_set1_ps(s2r), _mm256_set1_ps(s2i));
        let (w3r, w3i) = (_mm256_set1_ps(s3r), _mm256_set1_ps(s3i));
        let i0 = s * p;
        let (i1, i2, i3) = (i0 + stride, i0 + 2 * stride, i0 + 3 * stride);
        let o0 = s * 4 * p;
        let (o1, o2, o3) = (o0 + s, o0 + 2 * s, o0 + 3 * s);
        let mut q = 0;
        while q < s {
            unsafe {
                let ar = _mm256_loadu_ps(xrp.add(i0 + q));
                let ai = _mm256_loadu_ps(xip.add(i0 + q));
                let br = _mm256_loadu_ps(xrp.add(i1 + q));
                let bi = _mm256_loadu_ps(xip.add(i1 + q));
                let cr = _mm256_loadu_ps(xrp.add(i2 + q));
                let ci = _mm256_loadu_ps(xip.add(i2 + q));
                let dr = _mm256_loadu_ps(xrp.add(i3 + q));
                let di = _mm256_loadu_ps(xip.add(i3 + q));
                let apc_r = _mm256_add_ps(ar, cr);
                let apc_i = _mm256_add_ps(ai, ci);
                let amc_r = _mm256_sub_ps(ar, cr);
                let amc_i = _mm256_sub_ps(ai, ci);
                let bpd_r = _mm256_add_ps(br, dr);
                let bpd_i = _mm256_add_ps(bi, di);
                let jbd_r = _mm256_sub_ps(di, bi);
                let jbd_i = _mm256_sub_ps(br, dr);

                _mm256_storeu_ps(yrp.add(o0 + q), _mm256_add_ps(apc_r, bpd_r));
                _mm256_storeu_ps(yip.add(o0 + q), _mm256_add_ps(apc_i, bpd_i));

                let t1r = _mm256_add_ps(amc_r, jbd_r);
                let t1i = _mm256_add_ps(amc_i, jbd_i);
                _mm256_storeu_ps(yrp.add(o1 + q), _mm256_fnmadd_ps(w1i, t1i, _mm256_mul_ps(w1r, t1r)));
                _mm256_storeu_ps(yip.add(o1 + q), _mm256_fmadd_ps(w1r, t1i, _mm256_mul_ps(w1i, t1r)));

                let t2r = _mm256_sub_ps(apc_r, bpd_r);
                let t2i = _mm256_sub_ps(apc_i, bpd_i);
                _mm256_storeu_ps(yrp.add(o2 + q), _mm256_fnmadd_ps(w2i, t2i, _mm256_mul_ps(w2r, t2r)));
                _mm256_storeu_ps(yip.add(o2 + q), _mm256_fmadd_ps(w2r, t2i, _mm256_mul_ps(w2i, t2r)));

                let t3r = _mm256_sub_ps(amc_r, jbd_r);
                let t3i = _mm256_sub_ps(amc_i, jbd_i);
                _mm256_storeu_ps(yrp.add(o3 + q), _mm256_fnmadd_ps(w3i, t3i, _mm256_mul_ps(w3r, t3r)));
                _mm256_storeu_ps(yip.add(o3 + q), _mm256_fmadd_ps(w3r, t3i, _mm256_mul_ps(w3i, t3r)));
            }
            q += 8;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_s4_sse2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, step: usize,
) {
    use std::arch::x86_64::*;
    let stride = 4 * n1;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    debug_assert!(xr.len() >= 4 * stride && xi.len() >= 4 * stride);
    debug_assert!(yr.len() >= 4 * stride && yi.len() >= 4 * stride);
    for p in 0..n1 {
        let idx1 = p * step;
        let i0 = 4 * p;
        let (i1, i2, i3) = (i0 + stride, i0 + 2 * stride, i0 + 3 * stride);
        let o0 = 16 * p;
        let (o1, o2, o3) = (o0 + 4, o0 + 8, o0 + 12);
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let ar = _mm_loadu_ps(xrp.add(i0));
            let ai = _mm_loadu_ps(xip.add(i0));
            let br = _mm_loadu_ps(xrp.add(i1));
            let bi = _mm_loadu_ps(xip.add(i1));
            let cr = _mm_loadu_ps(xrp.add(i2));
            let ci = _mm_loadu_ps(xip.add(i2));
            let dr = _mm_loadu_ps(xrp.add(i3));
            let di = _mm_loadu_ps(xip.add(i3));
            let apc_r = _mm_add_ps(ar, cr);
            let apc_i = _mm_add_ps(ai, ci);
            let amc_r = _mm_sub_ps(ar, cr);
            let amc_i = _mm_sub_ps(ai, ci);
            let bpd_r = _mm_add_ps(br, dr);
            let bpd_i = _mm_add_ps(bi, di);
            let jbd_r = _mm_sub_ps(di, bi);
            let jbd_i = _mm_sub_ps(br, dr);
            _mm_storeu_ps(yrp.add(o0), _mm_add_ps(apc_r, bpd_r));
            _mm_storeu_ps(yip.add(o0), _mm_add_ps(apc_i, bpd_i));
            let t1r = _mm_add_ps(amc_r, jbd_r);
            let t1i = _mm_add_ps(amc_i, jbd_i);
            _mm_storeu_ps(yrp.add(o1), _mm_sub_ps(_mm_mul_ps(w1r, t1r), _mm_mul_ps(w1i, t1i)));
            _mm_storeu_ps(yip.add(o1), _mm_add_ps(_mm_mul_ps(w1r, t1i), _mm_mul_ps(w1i, t1r)));
            let t2r = _mm_sub_ps(apc_r, bpd_r);
            let t2i = _mm_sub_ps(apc_i, bpd_i);
            _mm_storeu_ps(yrp.add(o2), _mm_sub_ps(_mm_mul_ps(w2r, t2r), _mm_mul_ps(w2i, t2i)));
            _mm_storeu_ps(yip.add(o2), _mm_add_ps(_mm_mul_ps(w2r, t2i), _mm_mul_ps(w2i, t2r)));
            let t3r = _mm_sub_ps(amc_r, jbd_r);
            let t3i = _mm_sub_ps(amc_i, jbd_i);
            _mm_storeu_ps(yrp.add(o3), _mm_sub_ps(_mm_mul_ps(w3r, t3r), _mm_mul_ps(w3i, t3i)));
            _mm_storeu_ps(yip.add(o3), _mm_add_ps(_mm_mul_ps(w3r, t3i), _mm_mul_ps(w3i, t3r)));
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn pass_r4_s4_avx2(
    xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32],
    tw_re: &[f32], tw_im: &[f32], n1: usize, step: usize,
) {
    use std::arch::x86_64::*;
    let stride = 4 * n1;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    let twrp = tw_re.as_ptr();
    let twip = tw_im.as_ptr();
    debug_assert!(xr.len() >= 4 * stride && xi.len() >= 4 * stride);
    debug_assert!(yr.len() >= 4 * stride && yi.len() >= 4 * stride);
    let mut p = 0;
    while p + 2 <= n1 {
        let idx1a = p * step;
        let idx1b = (p + 1) * step;
        let i0 = 4 * p;
        let (i1, i2, i3) = (i0 + stride, i0 + 2 * stride, i0 + 3 * stride);
        let o0 = 16 * p;
        unsafe {
            let w1r = bcast2_avx2(twrp, idx1a, idx1b);
            let w1i = bcast2_avx2(twip, idx1a, idx1b);
            let w2r = _mm256_fnmadd_ps(w1i, w1i, _mm256_mul_ps(w1r, w1r));
            let w2i = _mm256_mul_ps(_mm256_add_ps(w1r, w1r), w1i);
            let w3r = _mm256_fnmadd_ps(w1i, w2i, _mm256_mul_ps(w1r, w2r));
            let w3i = _mm256_fmadd_ps(w1r, w2i, _mm256_mul_ps(w1i, w2r));
            let ar = _mm256_loadu_ps(xrp.add(i0));
            let ai = _mm256_loadu_ps(xip.add(i0));
            let br = _mm256_loadu_ps(xrp.add(i1));
            let bi = _mm256_loadu_ps(xip.add(i1));
            let cr = _mm256_loadu_ps(xrp.add(i2));
            let ci = _mm256_loadu_ps(xip.add(i2));
            let dr = _mm256_loadu_ps(xrp.add(i3));
            let di = _mm256_loadu_ps(xip.add(i3));
            let apc_r = _mm256_add_ps(ar, cr);
            let apc_i = _mm256_add_ps(ai, ci);
            let amc_r = _mm256_sub_ps(ar, cr);
            let amc_i = _mm256_sub_ps(ai, ci);
            let bpd_r = _mm256_add_ps(br, dr);
            let bpd_i = _mm256_add_ps(bi, di);
            let jbd_r = _mm256_sub_ps(di, bi);
            let jbd_i = _mm256_sub_ps(br, dr);
            let r0 = _mm256_add_ps(apc_r, bpd_r);
            let i0v = _mm256_add_ps(apc_i, bpd_i);
            let t1r = _mm256_add_ps(amc_r, jbd_r);
            let t1i = _mm256_add_ps(amc_i, jbd_i);
            let r1 = _mm256_fnmadd_ps(w1i, t1i, _mm256_mul_ps(w1r, t1r));
            let i1v = _mm256_fmadd_ps(w1r, t1i, _mm256_mul_ps(w1i, t1r));
            let t2r = _mm256_sub_ps(apc_r, bpd_r);
            let t2i = _mm256_sub_ps(apc_i, bpd_i);
            let r2 = _mm256_fnmadd_ps(w2i, t2i, _mm256_mul_ps(w2r, t2r));
            let i2v = _mm256_fmadd_ps(w2r, t2i, _mm256_mul_ps(w2i, t2r));
            let t3r = _mm256_sub_ps(amc_r, jbd_r);
            let t3i = _mm256_sub_ps(amc_i, jbd_i);
            let r3 = _mm256_fnmadd_ps(w3i, t3i, _mm256_mul_ps(w3r, t3r));
            let i3v = _mm256_fmadd_ps(w3r, t3i, _mm256_mul_ps(w3i, t3r));
            _mm256_storeu_ps(yrp.add(o0), _mm256_permute2f128_ps::<0x20>(r0, r1));
            _mm256_storeu_ps(yip.add(o0), _mm256_permute2f128_ps::<0x20>(i0v, i1v));
            _mm256_storeu_ps(yrp.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 8), _mm256_permute2f128_ps::<0x20>(i2v, i3v));
            _mm256_storeu_ps(yrp.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(r0, r1));
            _mm256_storeu_ps(yip.add(o0 + 16), _mm256_permute2f128_ps::<0x31>(i0v, i1v));
            _mm256_storeu_ps(yrp.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(r2, r3));
            _mm256_storeu_ps(yip.add(o0 + 24), _mm256_permute2f128_ps::<0x31>(i2v, i3v));
        }
        p += 2;
    }
    if p < n1 {
        let idx1 = p * step;
        let i0 = 4 * p;
        let (i1, i2, i3) = (i0 + stride, i0 + 2 * stride, i0 + 3 * stride);
        let o0 = 16 * p;
        unsafe {
            let (s1r, s1i) = (*twrp.add(idx1), *twip.add(idx1));
            let (s2r, s2i, s3r, s3i) = tw_powers(s1r, s1i);
            let (w1r, w1i) = (_mm_set1_ps(s1r), _mm_set1_ps(s1i));
            let (w2r, w2i) = (_mm_set1_ps(s2r), _mm_set1_ps(s2i));
            let (w3r, w3i) = (_mm_set1_ps(s3r), _mm_set1_ps(s3i));
            let ar = _mm_loadu_ps(xrp.add(i0));
            let ai = _mm_loadu_ps(xip.add(i0));
            let br = _mm_loadu_ps(xrp.add(i1));
            let bi = _mm_loadu_ps(xip.add(i1));
            let cr = _mm_loadu_ps(xrp.add(i2));
            let ci = _mm_loadu_ps(xip.add(i2));
            let dr = _mm_loadu_ps(xrp.add(i3));
            let di = _mm_loadu_ps(xip.add(i3));
            let apc_r = _mm_add_ps(ar, cr);
            let apc_i = _mm_add_ps(ai, ci);
            let amc_r = _mm_sub_ps(ar, cr);
            let amc_i = _mm_sub_ps(ai, ci);
            let bpd_r = _mm_add_ps(br, dr);
            let bpd_i = _mm_add_ps(bi, di);
            let jbd_r = _mm_sub_ps(di, bi);
            let jbd_i = _mm_sub_ps(br, dr);
            _mm_storeu_ps(yrp.add(o0), _mm_add_ps(apc_r, bpd_r));
            _mm_storeu_ps(yip.add(o0), _mm_add_ps(apc_i, bpd_i));
            let t1r = _mm_add_ps(amc_r, jbd_r);
            let t1i = _mm_add_ps(amc_i, jbd_i);
            _mm_storeu_ps(yrp.add(o0 + 4), _mm_fnmadd_ps(w1i, t1i, _mm_mul_ps(w1r, t1r)));
            _mm_storeu_ps(yip.add(o0 + 4), _mm_fmadd_ps(w1r, t1i, _mm_mul_ps(w1i, t1r)));
            let t2r = _mm_sub_ps(apc_r, bpd_r);
            let t2i = _mm_sub_ps(apc_i, bpd_i);
            _mm_storeu_ps(yrp.add(o0 + 8), _mm_fnmadd_ps(w2i, t2i, _mm_mul_ps(w2r, t2r)));
            _mm_storeu_ps(yip.add(o0 + 8), _mm_fmadd_ps(w2r, t2i, _mm_mul_ps(w2i, t2r)));
            let t3r = _mm_sub_ps(amc_r, jbd_r);
            let t3i = _mm_sub_ps(amc_i, jbd_i);
            _mm_storeu_ps(yrp.add(o0 + 12), _mm_fnmadd_ps(w3i, t3i, _mm_mul_ps(w3r, t3r)));
            _mm_storeu_ps(yip.add(o0 + 12), _mm_fmadd_ps(w3r, t3i, _mm_mul_ps(w3i, t3r)));
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn pass_r2_final_avx2(xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32], s: usize) {
    use std::arch::x86_64::*;
    let xrp = xr.as_ptr();
    let xip = xi.as_ptr();
    let yrp = yr.as_mut_ptr();
    let yip = yi.as_mut_ptr();
    debug_assert_eq!(s % 8, 0);
    debug_assert!(xr.len() >= 2 * s && xi.len() >= 2 * s && yr.len() >= 2 * s && yi.len() >= 2 * s);
    let mut q = 0;
    while q < s {
        unsafe {
            let ar = _mm256_loadu_ps(xrp.add(q));
            let ai = _mm256_loadu_ps(xip.add(q));
            let br = _mm256_loadu_ps(xrp.add(q + s));
            let bi = _mm256_loadu_ps(xip.add(q + s));
            _mm256_storeu_ps(yrp.add(q), _mm256_add_ps(ar, br));
            _mm256_storeu_ps(yip.add(q), _mm256_add_ps(ai, bi));
            _mm256_storeu_ps(yrp.add(q + s), _mm256_sub_ps(ar, br));
            _mm256_storeu_ps(yip.add(q + s), _mm256_sub_ps(ai, bi));
        }
        q += 8;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn interleave_avx2(re: &[f32], im: &[f32], out: &mut [f32]) {
    use std::arch::x86_64::*;
    let m = re.len();
    let rp = re.as_ptr();
    let ip = im.as_ptr();
    let op = out.as_mut_ptr();
    let mut k = 0;
    while k < m {
        unsafe {
            let r = _mm256_loadu_ps(rp.add(k));
            let i = _mm256_loadu_ps(ip.add(k));
            let lo = _mm256_unpacklo_ps(r, i);
            let hi = _mm256_unpackhi_ps(r, i);
            let v0 = _mm256_permute2f128_ps(lo, hi, 0x20);
            let v1 = _mm256_permute2f128_ps(lo, hi, 0x31);
            _mm256_storeu_ps(op.add(2 * k), v0);
            _mm256_storeu_ps(op.add(2 * k + 8), v1);
        }
        k += 8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(len: usize, spec: &[Cpx]) -> Vec<f32> {
        let mut f = Ifft::new(Plan::new(len));
        f.load(spec);
        let mut passes = 0;
        while !f.done() {
            f.pass();
            passes += 1;
        }
        assert_eq!(passes, f.passes());
        let mut out = vec![0.0; len];
        f.take(&mut out);
        out
    }

    /// `2 Re(X e^{i w})` per harmonic, for even and odd powers of two.
    #[test]
    fn it_sums_its_harmonics() {
        for len in [16usize, 32, 64, 128, 1024, 2048, 65536] {
            let mut spec = vec![[0.0f32; 2]; 8];
            spec[1] = [0.5, 0.0];
            spec[3] = [0.0, 0.25];
            spec[7] = [-0.1, 0.1];
            let w = wave(len, &spec);
            for (m, &v) in w.iter().enumerate() {
                let t = 2.0 * PI * m as f64 / len as f64;
                let want = t.cos() - 0.5 * (3.0 * t).sin() - 0.2 * (7.0 * t).cos() - 0.2 * (7.0 * t).sin();
                assert!((f64::from(v) - want).abs() < 1e-4, "{len} at {m}: {v} vs {want}");
            }
        }
    }

    #[test]
    fn reused_ifft_matches_dft_across_sparse_and_dense() {
        for len in [64usize, 128, 1024, 4096] {
            let mut f = Ifft::new(Plan::new(len));
            // Pollute buffers with a loud dense spectrum first, then reuse with various sparse/dense sizes.
            let m = len / 2;
            let dense: Vec<Cpx> = (0..m).map(|k| if k == 0 { [0.0, 0.0] } else { [0.3 / k as f32, -0.2 / k as f32] }).collect();
            f.load(&dense);
            f.finish();
            for &k_lim in &[1usize, 2, 3, 7, 8, 9, 17, 33, m / 8, m / 4, m / 2, m] {
                if k_lim > m {
                    continue;
                }
                let mut spec = vec![[0.0f32; 2]; k_lim];
                for k in 1..k_lim {
                    spec[k] = [((k * 13) % 7) as f32 * 0.05 - 0.15, ((k * 17) % 5) as f32 * 0.04 - 0.08];
                }
                f.load(&spec);
                f.finish();
                let mut out = vec![0.0f32; len];
                f.take(&mut out);
                for &idx in &[0usize, 1, 7, len / 3, len - 1] {
                    let t = 2.0 * PI * idx as f64 / len as f64;
                    let mut want = 0.0f64;
                    for (k, &[re, im]) in spec.iter().enumerate().skip(1) {
                        let (s, c) = (t * k as f64).sin_cos();
                        want += 2.0 * (f64::from(re) * c - f64::from(im) * s);
                    }
                    assert!(
                        (f64::from(out[idx]) - want).abs() < 2e-3,
                        "len={len} k_lim={k_lim} idx={idx}: got {} vs want {want}",
                        out[idx]
                    );
                }
            }
        }
    }
}
