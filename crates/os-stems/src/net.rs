// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The network of one stem: from the magnitudes of the mix to those of the stem, frame by frame. Dense layer, three
//! bidirectional LSTM layers, two dense layers, each dense one normalised.

use crate::weights::OFFSETS;
use crate::{BINS, Cancel, Stem};

/// Bins of the input the network looks at (up to 16 kHz).
const IN: usize = 1487;
const HIDDEN: usize = 512;
const HALF: usize = HIDDEN / 2;
const LAYERS: usize = 3;

/// A dense layer's normalisation, as one gain and offset per value.
struct Norm {
    gain: Vec<f32>,
    offset: Vec<f32>,
}

struct Lstm {
    input: Vec<f32>,
    state: Vec<f32>,
    bias: Vec<f32>,
}

pub(crate) struct Net {
    in_mean: Vec<f32>,
    in_scale: Vec<f32>,
    out_scale: Vec<f32>,
    out_mean: Vec<f32>,
    dense: [Vec<f32>; 3],
    norm: [Norm; 3],
    lstm: Vec<Lstm>,
}

/// Reads values one layer after another.
struct Reader<'a> {
    bytes: &'a [u8],
    offsets: std::slice::Iter<'a, usize>,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Vec<f32> {
        let at = *self.offsets.next().expect("a layer for every offset");
        self.bytes[at..at + 4 * n].chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            // Training left many weights so close to zero that the processor handles them many times slower.
            .map(|v| if v.abs() < 1e-20 { 0.0 } else { v })
            .collect()
    }

    fn norm(&mut self, n: usize) -> Norm {
        let (weight, bias, mean, var) = (self.take(n), self.take(n), self.take(n), self.take(n));
        let gain: Vec<f32> = weight.iter().zip(&var).map(|(w, v)| w / (v + 1e-5).sqrt()).collect();
        let offset = bias.iter().zip(&gain).zip(&mean).map(|((b, g), m)| b - g * m).collect();
        Norm { gain, offset }
    }
}

impl Net {
    /// `bytes`: the stem's file, checked by [`crate::weights`].
    pub fn new(stem: Stem, bytes: &[u8]) -> Net {
        let mut r = Reader { bytes, offsets: OFFSETS[stem as usize].iter() };
        let (in_mean, in_scale, out_scale, out_mean) = (r.take(IN), r.take(IN), r.take(BINS), r.take(BINS));
        let (d1, n1) = (r.take(HIDDEN * 2 * IN), r.norm(HIDDEN));
        let lstm = (0..2 * LAYERS)
            .map(|_| {
                let (input, state) = (r.take(4 * HALF * HIDDEN), r.take(4 * HALF * HALF));
                let bias = r.take(4 * HALF).iter().zip(r.take(4 * HALF)).map(|(a, b)| a + b).collect();
                Lstm { input, state, bias }
            })
            .collect();
        let (d2, n2) = (r.take(HIDDEN * 2 * HIDDEN), r.norm(HIDDEN));
        let (d3, n3) = (r.take(2 * BINS * HIDDEN), r.norm(2 * BINS));
        Net { in_mean, in_scale, out_scale, out_mean, dense: [d1, d2, d3], norm: [n1, n2, n3], lstm }
    }

    /// The stem's magnitudes from the mix's: frames of [`BINS`] values for the left side, then the right.
    pub fn run(&self, mix: &[f32], cancel: &Cancel) -> Option<Vec<f32>> {
        let frames = mix.len() / (2 * BINS);
        let mut x = vec![0.0f32; frames * 2 * IN];
        for (frame, x) in mix.chunks_exact(2 * BINS).zip(x.chunks_exact_mut(2 * IN)) {
            for side in 0..2 {
                for i in 0..IN {
                    x[side * IN + i] = (frame[side * BINS + i] + self.in_mean[i]) * self.in_scale[i];
                }
            }
        }
        let mut first = vec![0.0f32; frames * HIDDEN];
        self.layer(0, &x, 2 * IN, &mut first);
        drop(x);
        first.iter_mut().for_each(|v| *v = v.tanh());
        let mut seq = first.clone();
        for l in 0..LAYERS {
            let mut next = vec![0.0f32; frames * HIDDEN];
            for back in 0..2 {
                self.lstm[2 * l + back].run(&seq, &mut next, back == 1, cancel)?;
            }
            seq = next;
        }
        let mut both = vec![0.0f32; frames * 2 * HIDDEN];
        for (t, both) in both.chunks_exact_mut(2 * HIDDEN).enumerate() {
            both[..HIDDEN].copy_from_slice(&first[t * HIDDEN..(t + 1) * HIDDEN]);
            both[HIDDEN..].copy_from_slice(&seq[t * HIDDEN..(t + 1) * HIDDEN]);
        }
        let mut mid = vec![0.0f32; frames * HIDDEN];
        self.layer(1, &both, 2 * HIDDEN, &mut mid);
        mid.iter_mut().for_each(|v| *v = v.max(0.0));
        let mut out = vec![0.0f32; mix.len()];
        self.layer(2, &mid, HIDDEN, &mut out);
        for (frame, out) in mix.chunks_exact(2 * BINS).zip(out.chunks_exact_mut(2 * BINS)) {
            for (i, v) in out.iter_mut().enumerate() {
                *v = (*v * self.out_scale[i % BINS] + self.out_mean[i % BINS]).max(0.0) * frame[i];
            }
        }
        (!cancel.is_set()).then_some(out)
    }

    /// Dense layer `i` for every frame of `x` (`width` values each).
    fn layer(&self, i: usize, x: &[f32], width: usize, out: &mut [f32]) {
        products(&self.dense[i], x, width, out);
        let Norm { gain, offset } = &self.norm[i];
        for out in out.chunks_exact_mut(gain.len()) {
            for ((v, g), o) in out.iter_mut().zip(gain).zip(offset) {
                *v = *v * g + o;
            }
        }
    }
}

impl Lstm {
    /// One direction of a layer over `seq` (frames of [`HIDDEN`] values) into its half of `out`'s frames.
    fn run(&self, seq: &[f32], out: &mut [f32], back: bool, cancel: &Cancel) -> Option<()> {
        let frames = seq.len() / HIDDEN;
        let (mut h, mut c) = (vec![0.0f32; HALF], vec![0.0f32; HALF]);
        let mut inputs = vec![0.0f32; frames * 4 * HALF];
        products(&self.input, seq, HIDDEN, &mut inputs);
        let mut b = vec![0.0f32; 4 * HALF];
        let sigmoid = |v: f32| 1.0 / (1.0 + (-v).exp());
        for k in 0..frames {
            if k % 64 == 0 && cancel.is_set() {
                return None;
            }
            let t = if back { frames - 1 - k } else { k };
            let a = &mut inputs[t * 4 * HALF..(t + 1) * 4 * HALF];
            product(&self.state, &h, &mut b);
            for ((a, b), bias) in a.iter_mut().zip(&b).zip(&self.bias) {
                *a += b + bias;
            }
            // The gates in order: input, forget, new value, output.
            for i in 0..HALF {
                c[i] = sigmoid(a[HALF + i]) * c[i] + sigmoid(a[i]) * a[2 * HALF + i].tanh();
                h[i] = sigmoid(a[3 * HALF + i]) * c[i].tanh();
            }
            let at = t * HIDDEN + usize::from(back) * HALF;
            out[at..at + HALF].copy_from_slice(&h);
        }
        Some(())
    }
}

/// [`product`] for every frame of `x` (`width` values each) into the frames of `out`. A few rows of `m` at a time meet
/// all the frames, so that the rows stay in the processor's cache.
fn products(m: &[f32], x: &[f32], width: usize, out: &mut [f32]) {
    const CACHED: usize = 16 * 1024;
    let height = m.len() / width;
    let some = (CACHED / width).max(1);
    for (i, m) in m.chunks(some * width).enumerate() {
        let from = i * some;
        for (x, out) in x.chunks_exact(width).zip(out.chunks_exact_mut(height)) {
            product(m, x, &mut out[from..from + m.len() / width]);
        }
    }
}

/// `m` (a row of `x.len()` weights for each value of `out`) times `x`.
fn product(m: &[f32], x: &[f32], out: &mut [f32]) {
    debug_assert_eq!(m.len(), x.len() * out.len());
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
        // SAFETY: the processor has the features the function is compiled for.
        unsafe { product_avx2(m, x, out) };
        return;
    }
    rows::<false>(m, x, out);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn product_avx2(m: &[f32], x: &[f32], out: &mut [f32]) {
    rows::<true>(m, x, out);
}

/// Written so that the compiler makes vector code of it: 32 running sums. `FUSED` only where multiply-add is an
/// instruction (it is a slow library call elsewhere).
#[inline(always)]
fn rows<const FUSED: bool>(m: &[f32], x: &[f32], out: &mut [f32]) {
    const LANES: usize = 32;
    let whole = x.len() / LANES * LANES;
    for (row, out) in m.chunks_exact(x.len()).zip(out) {
        let mut sums = [0.0f32; LANES];
        for (r, v) in row[..whole].chunks_exact(LANES).zip(x[..whole].chunks_exact(LANES)) {
            for i in 0..LANES {
                sums[i] = if FUSED { r[i].mul_add(v[i], sums[i]) } else { sums[i] + r[i] * v[i] };
            }
        }
        *out = sums.iter().sum::<f32>() + row[whole..].iter().zip(&x[whole..]).map(|(a, b)| a * b).sum::<f32>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_are_the_same_with_and_without_the_vector_code() {
        let (n, k) = (75, 9);
        let m: Vec<f32> = (0..n * k).map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0).collect();
        let x: Vec<f32> = (0..n).map(|i| ((i * 53 % 97) as f32 - 48.0) / 48.0).collect();
        let (mut a, mut b) = (vec![0.0; k], vec![0.0; k]);
        product(&m, &x, &mut a);
        rows::<false>(&m, &x, &mut b);
        for (r, (a, b)) in a.iter().zip(&b).enumerate() {
            let want: f64 = (0..n).map(|i| f64::from(m[r * n + i]) * f64::from(x[i])).sum();
            assert!((f64::from(*a) - want).abs() < 1e-4 && (f64::from(*b) - want).abs() < 1e-4);
        }
    }

    #[test]
    fn many_frames_at_once_are_each_frame_by_itself() {
        let (width, height, frames) = (300, 170, 5);
        let m: Vec<f32> = (0..width * height).map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0).collect();
        let x: Vec<f32> = (0..width * frames).map(|i| ((i * 53 % 97) as f32 - 48.0) / 48.0).collect();
        let mut all = vec![0.0; height * frames];
        products(&m, &x, width, &mut all);
        for (x, all) in x.chunks(width).zip(all.chunks(height)) {
            let mut one = vec![0.0; height];
            product(&m, x, &mut one);
            assert_eq!(one, all);
        }
    }
}
