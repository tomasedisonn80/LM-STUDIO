// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The stages around the bands when they run at twice the project's rate: HQ Legacy's half-band up- and downsampler
//! (the Waveshaper's stage) and HQ Enhanced's decimation filter. One channel each.
//!
// spec: plugins/fruity-parametric-eq-2.md ("Order of processing", "HQ Enhanced"), plugins/fruity-waveshaper.md
// ("Oversampling")

/// Values below this are cleared at block ends: 2^-24.
pub const TINY: f64 = 5.960464477539063e-8;

const CA: [f64; 3] = [0.1473771136010466, 0.48246854276970014, 0.8830050257693731];
const CB: [f64; 3] = [0.039151597734460045, 0.3026468483284934, 0.6746159185469639];

/// A first-order all-pass `y = x' + c * (x - y')` with its own previous input and output.
#[derive(Clone, Copy, Debug, Default)]
struct AllPass {
    xp: f64,
    yp: f64,
}

fn path(p: &mut [AllPass; 3], c: &[f64; 3], x: f64) -> f64 {
    let mut x = x;
    for (ap, &c) in p.iter_mut().zip(c) {
        let y = ap.xp + c * (x - ap.yp);
        ap.xp = x;
        ap.yp = y;
        x = y;
    }
    x
}

/// HQ Legacy's half-band stage: two paths of three all-passes.
#[derive(Clone, Copy, Debug, Default)]
pub struct HalfBand {
    a: [AllPass; 3],
    b: [AllPass; 3],
}

impl HalfBand {
    /// Up: both paths on `x`, path B's output first.
    pub fn up(&mut self, x: f32) -> [f32; 2] {
        let x = f64::from(x);
        let b = path(&mut self.b, &CB, x);
        let a = path(&mut self.a, &CA, x);
        [b as f32, a as f32]
    }

    /// Down: the first of a pair through path A, the second through path B.
    pub fn down(&mut self, first: f32, second: f32) -> f32 {
        let a = path(&mut self.a, &CA, f64::from(first));
        let b = path(&mut self.b, &CB, f64::from(second));
        ((a + b) * 0.5) as f32
    }

    /// Block end: the previous outputs below 2^-24 are cleared (the previous inputs are not touched).
    pub fn tidy(&mut self) {
        for ap in self.a.iter_mut().chain(self.b.iter_mut()) {
            if ap.yp.abs() < TINY {
                ap.yp = 0.0;
            }
        }
    }

    /// Stereo block upsampler: runs both channels and both all-pass paths (`[L_a, R_a, L_b, R_b]`) in parallel using
    /// bit-exact IEEE-754 non-FMA AVX2 `f64` when available.
    pub fn up_stereo_block(hb: &mut [HalfBand; 2], l: &[f32], r: &[f32], hi_l: &mut [f32], hi_r: &mut [f32]) {
        let n = l.len().min(r.len());
        debug_assert!(hi_l.len() >= 2 * n && hi_r.len() >= 2 * n);
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked above; slice bounds checked by `n`.
            unsafe { halfband_up_stereo_avx2(hb, &l[..n], &r[..n], &mut hi_l[..2 * n], &mut hi_r[..2 * n]) };
            return;
        }
        for i in 0..n {
            [hi_l[2 * i], hi_l[2 * i + 1]] = hb[0].up(l[i]);
            [hi_r[2 * i], hi_r[2 * i + 1]] = hb[1].up(r[i]);
        }
    }

    /// Stereo block downsampler: runs both channels and both all-pass paths (`[L_a, R_a, L_b, R_b]`) in parallel using
    /// bit-exact IEEE-754 non-FMA AVX2 `f64` when available.
    pub fn down_stereo_block(hb: &mut [HalfBand; 2], hi_l: &[f32], hi_r: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        debug_assert!(hi_l.len() >= 2 * n && hi_r.len() >= 2 * n);
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked above; slice bounds checked by `n`.
            unsafe { halfband_down_stereo_avx2(hb, &hi_l[..2 * n], &hi_r[..2 * n], &mut l[..n], &mut r[..n]) };
            return;
        }
        for i in 0..n {
            l[i] = hb[0].down(hi_l[2 * i], hi_l[2 * i + 1]);
            r[i] = hb[1].down(hi_r[2 * i], hi_r[2 * i + 1]);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn halfband_up_stereo_avx2(hb: &mut [HalfBand; 2], l: &[f32], r: &[f32], hi_l: &mut [f32], hi_r: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = l.len();
    unsafe {
        // Lanes: [L_a, R_a, L_b, R_b]
        let c0 = _mm256_set_pd(CB[0], CB[0], CA[0], CA[0]);
        let c1 = _mm256_set_pd(CB[1], CB[1], CA[1], CA[1]);
        let c2 = _mm256_set_pd(CB[2], CB[2], CA[2], CA[2]);
        let mut xp0 = _mm256_set_pd(hb[1].b[0].xp, hb[0].b[0].xp, hb[1].a[0].xp, hb[0].a[0].xp);
        let mut yp0 = _mm256_set_pd(hb[1].b[0].yp, hb[0].b[0].yp, hb[1].a[0].yp, hb[0].a[0].yp);
        let mut xp1 = _mm256_set_pd(hb[1].b[1].xp, hb[0].b[1].xp, hb[1].a[1].xp, hb[0].a[1].xp);
        let mut yp1 = _mm256_set_pd(hb[1].b[1].yp, hb[0].b[1].yp, hb[1].a[1].yp, hb[0].a[1].yp);
        let mut xp2 = _mm256_set_pd(hb[1].b[2].xp, hb[0].b[2].xp, hb[1].a[2].xp, hb[0].a[2].xp);
        let mut yp2 = _mm256_set_pd(hb[1].b[2].yp, hb[0].b[2].yp, hb[1].a[2].yp, hb[0].a[2].yp);

        let lp = l.as_ptr();
        let rp = r.as_ptr();
        let hilp = hi_l.as_mut_ptr();
        let hirp = hi_r.as_mut_ptr();
        let mut out = [0.0f32; 4];
        for i in 0..n {
            let vl = f64::from(*lp.add(i));
            let vr = f64::from(*rp.add(i));
            let x = _mm256_set_pd(vr, vl, vr, vl);

            let y0 = _mm256_add_pd(xp0, _mm256_mul_pd(c0, _mm256_sub_pd(x, yp0)));
            xp0 = x;
            yp0 = y0;

            let y1 = _mm256_add_pd(xp1, _mm256_mul_pd(c1, _mm256_sub_pd(y0, yp1)));
            xp1 = y0;
            yp1 = y1;

            let y2 = _mm256_add_pd(xp2, _mm256_mul_pd(c2, _mm256_sub_pd(y1, yp2)));
            xp2 = y1;
            yp2 = y2;

            _mm_storeu_ps(out.as_mut_ptr(), _mm256_cvtpd_ps(y2));
            *hilp.add(2 * i) = out[2];
            *hilp.add(2 * i + 1) = out[0];
            *hirp.add(2 * i) = out[3];
            *hirp.add(2 * i + 1) = out[1];
        }

        let mut tmp = [0.0f64; 4];
        for (k, (xp, yp)) in [(xp0, yp0), (xp1, yp1), (xp2, yp2)].into_iter().enumerate() {
            _mm256_storeu_pd(tmp.as_mut_ptr(), xp);
            hb[0].a[k].xp = tmp[0];
            hb[1].a[k].xp = tmp[1];
            hb[0].b[k].xp = tmp[2];
            hb[1].b[k].xp = tmp[3];
            _mm256_storeu_pd(tmp.as_mut_ptr(), yp);
            hb[0].a[k].yp = tmp[0];
            hb[1].a[k].yp = tmp[1];
            hb[0].b[k].yp = tmp[2];
            hb[1].b[k].yp = tmp[3];
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn halfband_down_stereo_avx2(hb: &mut [HalfBand; 2], hi_l: &[f32], hi_r: &[f32], l: &mut [f32], r: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = l.len();
    unsafe {
        // Lanes: [L_a, R_a, L_b, R_b]
        let c0 = _mm256_set_pd(CB[0], CB[0], CA[0], CA[0]);
        let c1 = _mm256_set_pd(CB[1], CB[1], CA[1], CA[1]);
        let c2 = _mm256_set_pd(CB[2], CB[2], CA[2], CA[2]);
        let half_v = _mm_set1_pd(0.5);
        let mut xp0 = _mm256_set_pd(hb[1].b[0].xp, hb[0].b[0].xp, hb[1].a[0].xp, hb[0].a[0].xp);
        let mut yp0 = _mm256_set_pd(hb[1].b[0].yp, hb[0].b[0].yp, hb[1].a[0].yp, hb[0].a[0].yp);
        let mut xp1 = _mm256_set_pd(hb[1].b[1].xp, hb[0].b[1].xp, hb[1].a[1].xp, hb[0].a[1].xp);
        let mut yp1 = _mm256_set_pd(hb[1].b[1].yp, hb[0].b[1].yp, hb[1].a[1].yp, hb[0].a[1].yp);
        let mut xp2 = _mm256_set_pd(hb[1].b[2].xp, hb[0].b[2].xp, hb[1].a[2].xp, hb[0].a[2].xp);
        let mut yp2 = _mm256_set_pd(hb[1].b[2].yp, hb[0].b[2].yp, hb[1].a[2].yp, hb[0].a[2].yp);

        let hilp = hi_l.as_ptr();
        let hirp = hi_r.as_ptr();
        let lp = l.as_mut_ptr();
        let rp = r.as_mut_ptr();
        let mut out = [0.0f32; 4];
        for i in 0..n {
            let x = _mm256_set_pd(
                f64::from(*hirp.add(2 * i + 1)),
                f64::from(*hilp.add(2 * i + 1)),
                f64::from(*hirp.add(2 * i)),
                f64::from(*hilp.add(2 * i)),
            );

            let y0 = _mm256_add_pd(xp0, _mm256_mul_pd(c0, _mm256_sub_pd(x, yp0)));
            xp0 = x;
            yp0 = y0;

            let y1 = _mm256_add_pd(xp1, _mm256_mul_pd(c1, _mm256_sub_pd(y0, yp1)));
            xp1 = y0;
            yp1 = y1;

            let y2 = _mm256_add_pd(xp2, _mm256_mul_pd(c2, _mm256_sub_pd(y1, yp2)));
            xp2 = y1;
            yp2 = y2;

            let lo = _mm256_castpd256_pd128(y2);
            let hi = _mm256_extractf128_pd::<1>(y2);
            let avg = _mm_mul_pd(_mm_add_pd(lo, hi), half_v);
            _mm_storeu_ps(out.as_mut_ptr(), _mm_cvtpd_ps(avg));
            *lp.add(i) = out[0];
            *rp.add(i) = out[1];
        }

        let mut tmp = [0.0f64; 4];
        for (k, (xp, yp)) in [(xp0, yp0), (xp1, yp1), (xp2, yp2)].into_iter().enumerate() {
            _mm256_storeu_pd(tmp.as_mut_ptr(), xp);
            hb[0].a[k].xp = tmp[0];
            hb[1].a[k].xp = tmp[1];
            hb[0].b[k].xp = tmp[2];
            hb[1].b[k].xp = tmp[3];
            _mm256_storeu_pd(tmp.as_mut_ptr(), yp);
            hb[0].a[k].yp = tmp[0];
            hb[1].a[k].yp = tmp[1];
            hb[0].b[k].yp = tmp[2];
            hb[1].b[k].yp = tmp[3];
        }
    }
}

pub const TAPS: usize = 176;
const HALF: usize = TAPS / 2;
const ODD_DELAY: usize = 44; // u[89] = first[n - 44]
const ODD_RING: usize = 64; // power of two > ODD_DELAY

/// HQ Enhanced's taps: a half-band sinc centred on tap 89 under a sine window.
pub fn decimator_taps() -> [f32; TAPS] {
    std::array::from_fn(|i| {
        let d = (i as f64 - 89.0) * std::f64::consts::FRAC_PI_2;
        let c = if i == 89 { 1.0 } else { d.sin() / d };
        ((i as f64 * 0.017849958259032916).sin() * f64::from((0.5 * c) as f32)) as f32
    })
}

/// The 88 even taps `h[0], h[2], ..., h[174]` + center odd tap `h[89]`. Every other odd tap is `< 1e-15`.
fn half_band_taps() -> &'static ([f32; HALF], f32) {
    static HB: std::sync::OnceLock<([f32; HALF], f32)> = std::sync::OnceLock::new();
    HB.get_or_init(|| {
        let h = decimator_taps();
        let even = std::array::from_fn(|k| h[2 * k]);
        (even, h[89])
    })
}

/// HQ Enhanced's way down: one output for every two samples at the high rate, summed in FL's order.
#[derive(Clone, Debug)]
pub struct Decimator {
    /// The last 176 samples, newest first from `pos`, written twice so they always lie in one piece (used by `down`).
    #[cfg(test)]
    buf: [f32; 2 * TAPS],
    #[cfg(test)]
    pos: usize,
    /// Half-band split buffers for fast stereo decimation (`down_stereo`):
    /// `even` stores the last 88 `second` samples newest-first (doubled), `odd` stores delayed `first` samples.
    even: [f32; 2 * HALF],
    epos: usize,
    even_zero: usize,
    odd: [f32; ODD_RING],
    opos: usize,
    /// Outputs produced so far (never reset while the effect lives).
    #[cfg(test)]
    count: u64,
}

impl Default for Decimator {
    fn default() -> Self {
        Decimator {
            #[cfg(test)]
            buf: [0.0; 2 * TAPS],
            #[cfg(test)]
            pos: 0,
            even: [0.0; 2 * HALF],
            epos: 0,
            even_zero: HALF,
            odd: [0.0; ODD_RING],
            opos: 0,
            #[cfg(test)]
            count: 0,
        }
    }
}

/// One piece of the sum: four running sums over whole groups of four, joined to `t`, then the products left over.
#[cfg(test)]
fn piece(h: &[f32], u: &[f32], t: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        let whole = h.len() & !3;
        let (hp, up) = (h.as_ptr(), u.as_ptr());
        // SAFETY: SSE2 is baseline on x86-64; non-FMA mul+add preserves bit-exact 4-lane summation order.
        let s = unsafe {
            let mut acc = _mm_setzero_ps();
            let mut i = 0;
            while i < whole {
                acc = _mm_add_ps(acc, _mm_mul_ps(_mm_loadu_ps(hp.add(i)), _mm_loadu_ps(up.add(i))));
                i += 4;
            }
            let mut out = [0f32; 4];
            _mm_storeu_ps(out.as_mut_ptr(), acc);
            out
        };
        let mut t = (((s[0] + t) + s[1]) + s[2]) + s[3];
        for (&h, &u) in h[whole..].iter().zip(&u[whole..]) {
            t += h * u;
        }
        return t;
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut s = [0f32; 4];
        let whole = h.len() / 4 * 4;
        for (hg, ug) in h[..whole].chunks_exact(4).zip(u[..whole].chunks_exact(4)) {
            for k in 0..4 {
                s[k] += hg[k] * ug[k];
            }
        }
        let mut t = (((s[0] + t) + s[1]) + s[2]) + s[3];
        for (&h, &u) in h[whole..].iter().zip(&u[whole..]) {
            t += h * u;
        }
        t
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn down_stereo_avx2(h: &[f32; HALF], dl: &mut Decimator, dr: &mut Decimator, h89: f32, hi_l: &[f32], hi_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = out_l.len().min(out_r.len());
    let hp = h.as_ptr();
    unsafe {
        // Pin all 11 tap vectors (88 taps) in YMM registers across the whole block.
        let h0 = _mm256_loadu_ps(hp.add(0));
        let h1 = _mm256_loadu_ps(hp.add(8));
        let h2 = _mm256_loadu_ps(hp.add(16));
        let h3 = _mm256_loadu_ps(hp.add(24));
        let h4 = _mm256_loadu_ps(hp.add(32));
        let h5 = _mm256_loadu_ps(hp.add(40));
        let h6 = _mm256_loadu_ps(hp.add(48));
        let h7 = _mm256_loadu_ps(hp.add(56));
        let h8 = _mm256_loadu_ps(hp.add(64));
        let h9 = _mm256_loadu_ps(hp.add(72));
        let h10 = _mm256_loadu_ps(hp.add(80));

        let mut el_pos = dl.epos;
        let mut ol_pos = dl.opos;
        let mut er_pos = dr.epos;
        let mut or_pos = dr.opos;
        let el_buf = dl.even.as_mut_ptr();
        let ol_buf = dl.odd.as_mut_ptr();
        let er_buf = dr.even.as_mut_ptr();
        let or_buf = dr.odd.as_mut_ptr();
        let hilp = hi_l.as_ptr();
        let hirp = hi_r.as_ptr();
        let outlp = out_l.as_mut_ptr();
        let outrp = out_r.as_mut_ptr();

        for i in 0..n {
            let l0 = *hilp.add(2 * i);
            let l1 = *hilp.add(2 * i + 1);
            let r0 = *hirp.add(2 * i);
            let r1 = *hirp.add(2 * i + 1);

            el_pos = if el_pos == 0 { HALF - 1 } else { el_pos - 1 };
            *el_buf.add(el_pos) = l1;
            *el_buf.add(el_pos + HALF) = l1;
            *ol_buf.add(ol_pos) = l0;
            let odd_l = *ol_buf.add(ol_pos.wrapping_sub(ODD_DELAY) & (ODD_RING - 1));
            ol_pos = (ol_pos + 1) & (ODD_RING - 1);

            er_pos = if er_pos == 0 { HALF - 1 } else { er_pos - 1 };
            *er_buf.add(er_pos) = r1;
            *er_buf.add(er_pos + HALF) = r1;
            *or_buf.add(or_pos) = r0;
            let odd_r = *or_buf.add(or_pos.wrapping_sub(ODD_DELAY) & (ODD_RING - 1));
            or_pos = (or_pos + 1) & (ODD_RING - 1);

            let ulp = el_buf.add(el_pos);
            let urp = er_buf.add(er_pos);

            let mut al0 = _mm256_mul_ps(h0, _mm256_loadu_ps(ulp.add(0)));
            let mut ar0 = _mm256_mul_ps(h0, _mm256_loadu_ps(urp.add(0)));
            let mut al1 = _mm256_mul_ps(h1, _mm256_loadu_ps(ulp.add(8)));
            let mut ar1 = _mm256_mul_ps(h1, _mm256_loadu_ps(urp.add(8)));

            al0 = _mm256_fmadd_ps(h2, _mm256_loadu_ps(ulp.add(16)), al0);
            ar0 = _mm256_fmadd_ps(h2, _mm256_loadu_ps(urp.add(16)), ar0);
            al1 = _mm256_fmadd_ps(h3, _mm256_loadu_ps(ulp.add(24)), al1);
            ar1 = _mm256_fmadd_ps(h3, _mm256_loadu_ps(urp.add(24)), ar1);

            al0 = _mm256_fmadd_ps(h4, _mm256_loadu_ps(ulp.add(32)), al0);
            ar0 = _mm256_fmadd_ps(h4, _mm256_loadu_ps(urp.add(32)), ar0);
            al1 = _mm256_fmadd_ps(h5, _mm256_loadu_ps(ulp.add(40)), al1);
            ar1 = _mm256_fmadd_ps(h5, _mm256_loadu_ps(urp.add(40)), ar1);

            al0 = _mm256_fmadd_ps(h6, _mm256_loadu_ps(ulp.add(48)), al0);
            ar0 = _mm256_fmadd_ps(h6, _mm256_loadu_ps(urp.add(48)), ar0);
            al1 = _mm256_fmadd_ps(h7, _mm256_loadu_ps(ulp.add(56)), al1);
            ar1 = _mm256_fmadd_ps(h7, _mm256_loadu_ps(urp.add(56)), ar1);

            al0 = _mm256_fmadd_ps(h8, _mm256_loadu_ps(ulp.add(64)), al0);
            ar0 = _mm256_fmadd_ps(h8, _mm256_loadu_ps(urp.add(64)), ar0);
            al1 = _mm256_fmadd_ps(h9, _mm256_loadu_ps(ulp.add(72)), al1);
            ar1 = _mm256_fmadd_ps(h9, _mm256_loadu_ps(urp.add(72)), ar1);

            al0 = _mm256_fmadd_ps(h10, _mm256_loadu_ps(ulp.add(80)), al0);
            ar0 = _mm256_fmadd_ps(h10, _mm256_loadu_ps(urp.add(80)), ar0);

            let al = _mm256_add_ps(al0, al1);
            let ar = _mm256_add_ps(ar0, ar1);
            let hsum = |v: __m256| -> f32 {
                let lo = _mm256_castps256_ps128(v);
                let hi = _mm256_extractf128_ps::<1>(v);
                let s = _mm_add_ps(lo, hi);
                let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
                let s = _mm_add_ss(s, _mm_shuffle_ps::<1>(s, s));
                _mm_cvtss_f32(s)
            };
            *outlp.add(i) = hsum(al) + h89 * odd_l;
            *outrp.add(i) = hsum(ar) + h89 * odd_r;
        }
        dl.epos = el_pos;
        dl.opos = ol_pos;
        dr.epos = er_pos;
        dr.opos = or_pos;
    }
}

impl Decimator {
    #[cfg(test)]
    #[inline]
    fn push(&mut self, x: f32) {
        self.pos = if self.pos == 0 { TAPS - 1 } else { self.pos - 1 };
        self.buf[self.pos] = x;
        self.buf[self.pos + TAPS] = x;
    }

    #[inline]
    fn push_pair_hb(&mut self, first: f32, second: f32) -> f32 {
        self.epos = if self.epos == 0 { HALF - 1 } else { self.epos - 1 };
        self.even[self.epos] = second;
        self.even[self.epos + HALF] = second;
        let p = self.opos;
        self.odd[p] = first;
        let delayed = self.odd[p.wrapping_sub(ODD_DELAY) & (ODD_RING - 1)];
        self.opos = (p + 1) & (ODD_RING - 1);
        delayed
    }

    /// Takes the samples `2n` and `2n + 1` and gives output `n`: `sum h[j] * u[2n + 1 - j]`.
    #[cfg(test)]
    pub fn down(&mut self, h: &[f32; TAPS], first: f32, second: f32) -> f32 {
        self.push(first);
        self.push(second);
        let _ = self.push_pair_hb(first, second);
        let u = &self.buf[self.pos..self.pos + TAPS];
        let p = (self.count % 128) as usize;
        self.count += 1;
        let n1 = (2 * p + 1).min(TAPS);
        let t = piece(&h[..n1], &u[..n1], 0.0);
        if n1 < TAPS { piece(&h[n1..], &u[n1..], t) } else { t }
    }

    /// Stereo lockstep decimation of `hi_l` / `hi_r` (length `2 * n`) into `out_l` / `out_r` (length `n`).
    /// Exploits the half-band symmetry (`h[odd != 89] < 1e-15`): evaluates only the 88 even taps via AVX2+FMA plus
    /// the single center odd tap `h[89]`.
    pub fn down_stereo(_h: &[f32; TAPS], dec: &mut [Decimator; 2], hi_l: &[f32], hi_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        let [dl, dr] = dec;
        dl.even_zero = 0;
        dr.even_zero = 0;
        let (he, h89) = half_band_taps();
        let n = out_l.len().min(out_r.len());
        assert!(hi_l.len() >= 2 * n && hi_r.len() >= 2 * n);
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: AVX2+FMA checked above, hi_l/hi_r have >= 2*n elements, epos < HALF, opos < ODD_RING.
            unsafe { down_stereo_avx2(he, dl, dr, *h89, hi_l, hi_r, out_l, out_r) };
            #[cfg(test)]
            {
                dl.count += n as u64;
                dr.count += n as u64;
            }
            return;
        }
        for (i, (yl, yr)) in out_l[..n].iter_mut().zip(out_r[..n].iter_mut()).enumerate() {
            let odd_l = dl.push_pair_hb(hi_l[2 * i], hi_l[2 * i + 1]);
            let odd_r = dr.push_pair_hb(hi_r[2 * i], hi_r[2 * i + 1]);
            let ul = &dl.even[dl.epos..dl.epos + HALF];
            let ur = &dr.even[dr.epos..dr.epos + HALF];
            let (mut sl, mut sr) = (0.0f32, 0.0f32);
            for ((&hv, &lv), &rv) in he.iter().zip(ul).zip(ur) {
                sl += hv * lv;
                sr += hv * rv;
            }
            *yl = sl + h89 * odd_l;
            *yr = sr + h89 * odd_r;
        }
        #[cfg(test)]
        {
            dl.count += n as u64;
            dr.count += n as u64;
        }
    }

    /// In-place stereo decimation when no bands ran: high-rate inputs are `(2*l[i], 0.0)` and `(2*r[i], 0.0)`.
    /// Once the 88-sample `even` FIR history has drained to all zeros, the half-band FIR reduces identically to the
    /// 44-sample `odd` delay scaled by `h[89]`.
    pub fn down_stereo_zero_second(_h: &[f32; TAPS], dec: &mut [Decimator; 2], l: &mut [f32], r: &mut [f32]) {
        let [dl, dr] = dec;
        let (he, h89) = half_band_taps();
        let n = l.len().min(r.len());
        let mut i = 0;
        while i < n && (dl.even_zero < HALF || dr.even_zero < HALF) {
            let odd_l = dl.push_pair_hb(l[i] + l[i], 0.0);
            let odd_r = dr.push_pair_hb(r[i] + r[i], 0.0);
            let sl = if dl.even_zero < HALF {
                dl.even_zero += 1;
                he.iter().zip(&dl.even[dl.epos..dl.epos + HALF]).map(|(&hv, &lv)| hv * lv).sum::<f32>()
            } else {
                0.0
            };
            let sr = if dr.even_zero < HALF {
                dr.even_zero += 1;
                he.iter().zip(&dr.even[dr.epos..dr.epos + HALF]).map(|(&hv, &rv)| hv * rv).sum::<f32>()
            } else {
                0.0
            };
            l[i] = sl + h89 * odd_l;
            r[i] = sr + h89 * odd_r;
            i += 1;
        }
        if i < n {
            let mut ol_pos = dl.opos;
            let mut or_pos = dr.opos;
            let ol_buf = &mut dl.odd;
            let or_buf = &mut dr.odd;
            for (vl, vr) in l[i..n].iter_mut().zip(&mut r[i..n]) {
                ol_buf[ol_pos] = *vl + *vl;
                let odd_l = ol_buf[ol_pos.wrapping_sub(ODD_DELAY) & (ODD_RING - 1)];
                ol_pos = (ol_pos + 1) & (ODD_RING - 1);
                *vl = h89 * odd_l;

                or_buf[or_pos] = *vr + *vr;
                let odd_r = or_buf[or_pos.wrapping_sub(ODD_DELAY) & (ODD_RING - 1)];
                or_pos = (or_pos + 1) & (ODD_RING - 1);
                *vr = h89 * odd_r;
            }
            dl.opos = ol_pos;
            dr.opos = or_pos;
        }
        #[cfg(test)]
        {
            dl.count += n as u64;
            dr.count += n as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: plugins/fruity-parametric-eq-2.md "HQ Enhanced"
    #[test]
    fn decimator_taps_and_delay() {
        let h = decimator_taps();
        // A sine window: the ends are (nearly) 0, the centre tap half of cos(pi / 176).
        assert_eq!(h[0], 0.0);
        assert_eq!(h[89], ((89.0 * 0.017849958259032916f64).sin() * 0.5) as f32);
        // Every other tap away from the centre is (nearly) 0: a half-band filter.
        assert!((0..TAPS).filter(|&i| i != 89 && (i as i32 - 89) % 2 == 0).all(|i| h[i].abs() < 1e-15));
        // Zero-stuffed doubled samples come back 44 outputs later, scaled by 2 h[89].
        let mut d = Decimator::default();
        let x: Vec<f32> = (0..400).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        let y: Vec<f32> = x.iter().map(|&x| d.down(&h, x + x, 0.0)).collect();
        assert!(y[..44].iter().all(|&v| v.abs() < 1e-6));
        for i in 44..400 {
            // Low frequencies pass: within the filter's ripple of the delayed input.
            assert!((y[i] - x[i - 44] * (2.0 * h[89])).abs() < 2e-3, "{i}: {} {}", y[i], x[i - 44]);
        }
        // An impulse: the output is the taps at the odd positions times 2.
        let mut d = Decimator::default();
        let y: Vec<f32> = (0..100).map(|i| d.down(&h, if i == 0 { 2.0 } else { 0.0 }, 0.0)).collect();
        for (n, &v) in y.iter().enumerate() {
            let j = 2 * n + 1;
            assert_eq!(v, if j < TAPS { h[j] * 2.0 } else { 0.0 });
        }
        // Stereo half-band decimator matches reference `down` to float rounding (~-140 dB).
        let hi_l: Vec<f32> = (0..600).map(|i| ((i * 7919 % 1000) as f32 / 1000.0) - 0.5).collect();
        let hi_r: Vec<f32> = (0..600).map(|i| ((i * 6271 % 1000) as f32 / 1000.0) - 0.5).collect();
        let (mut rl, mut rr) = (Decimator::default(), Decimator::default());
        let mut dec = [Decimator::default(), Decimator::default()];
        let (mut out_l, mut out_r) = (vec![0.0; 300], vec![0.0; 300]);
        Decimator::down_stereo(&h, &mut dec, &hi_l, &hi_r, &mut out_l, &mut out_r);
        for i in 0..300 {
            let wl = rl.down(&h, hi_l[2 * i], hi_l[2 * i + 1]);
            let wr = rr.down(&h, hi_r[2 * i], hi_r[2 * i + 1]);
            assert!((out_l[i] - wl).abs() < 1e-6, "L[{i}]: {} vs {}", out_l[i], wl);
            assert!((out_r[i] - wr).abs() < 1e-6, "R[{i}]: {} vs {}", out_r[i], wr);
        }
    }

    // spec: plugins/fruity-parametric-eq-2.md "HQ Enhanced" (the order of the sum)
    #[test]
    fn decimator_sums_in_pieces() {
        let h = decimator_taps();
        let mut d = Decimator::default();
        let u: Vec<f32> = (0..600).map(|i| ((i * 7919 % 1000) as f32 / 1000.0) - 0.5).collect();
        for (n, pair) in u.chunks_exact(2).enumerate() {
            let y = d.down(&h, pair[0], pair[1]);
            let at = |j: usize| if 2 * n + 1 >= j { u[2 * n + 1 - j] } else { 0.0 };
            let p: Vec<f32> = (0..TAPS).map(|j| h[j] * at(j)).collect();
            let n1 = (2 * (n % 128) + 1).min(TAPS);
            let sum = |ps: &[f32], t: f32| {
                let mut s = [0f32; 4];
                let g = ps.len() / 4;
                for i in 0..g {
                    for k in 0..4 {
                        s[k] += ps[4 * i + k];
                    }
                }
                let mut t = (((s[0] + t) + s[1]) + s[2]) + s[3];
                for &v in &ps[4 * g..] {
                    t += v;
                }
                t
            };
            let t = sum(&p[..n1], 0.0);
            let want = if n1 < TAPS { sum(&p[n1..], t) } else { t };
            assert_eq!(y.to_bits(), want.to_bits(), "output {n}");
        }
    }

    // spec: plugins/fruity-waveshaper.md "Oversampling"
    #[test]
    fn half_band_up_and_down() {
        // Down after up passes a low sine with a small delay and (nearly) unchanged level.
        let (mut up, mut down) = (HalfBand::default(), HalfBand::default());
        let x: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.03).sin()).collect();
        let y: Vec<f32> = x
            .iter()
            .map(|&x| {
                let [a, b] = up.up(x);
                down.down(a, b)
            })
            .collect();
        let peak = y[1000..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 1.0).abs() < 1e-3, "{peak}");
        // The previous outputs are cleared below 2^-24; the inputs are kept.
        let mut h = HalfBand::default();
        h.a[0] = AllPass { xp: 1e-9, yp: 1e-9 };
        h.b[2] = AllPass { xp: 0.5, yp: 0.25 };
        h.tidy();
        assert_eq!((h.a[0].xp, h.a[0].yp, h.b[2].yp), (1e-9, 0.0, 0.25));
    }
}
