// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The spectrogram: overlapping frames under a Hann window, and back.

use std::f64::consts::TAU;

pub(crate) type C = [f32; 2];

pub(crate) struct Stft {
    /// Samples in a frame, a power of two.
    size: usize,
    hop: usize,
    window: Vec<f32>,
    twiddle: Vec<C>,
    order: Vec<u32>,
}

impl Stft {
    pub fn new(size: usize, hop: usize) -> Stft {
        let bits = size.trailing_zeros();
        Stft {
            size,
            hop,
            window: (0..size).map(|i| (0.5 - 0.5 * (TAU * i as f64 / size as f64).cos()) as f32).collect(),
            twiddle: (0..size / 2).map(|i| {
                let a = -TAU * i as f64 / size as f64;
                [a.cos() as f32, a.sin() as f32]
            }).collect(),
            order: (0..size as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
        }
    }

    /// Frames for `n` samples: one centred on every hop from the first sample on.
    pub fn frames(&self, n: usize) -> usize {
        n / self.hop + 1
    }

    fn transform(&self, x: &mut [C]) {
        for i in 0..self.size {
            let j = self.order[i] as usize;
            if i < j {
                x.swap(i, j);
            }
        }
        let mut half = 1;
        while half < self.size {
            let step = self.size / (2 * half);
            for block in x.chunks_exact_mut(2 * half) {
                let (a, b) = block.split_at_mut(half);
                for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let w = self.twiddle[i * step];
                    let v = [b[0] * w[0] - b[1] * w[1], b[0] * w[1] + b[1] * w[0]];
                    *b = [a[0] - v[0], a[1] - v[1]];
                    *a = [a[0] + v[0], a[1] + v[1]];
                }
            }
            half *= 2;
        }
    }

    /// The spectra of `left` and `right`: for each frame, half its samples plus one values of the left side, then of the right. The
    /// sound is mirrored at its ends.
    pub fn forward(&self, left: &[f32], right: &[f32]) -> Vec<C> {
        let (n, bins) = (left.len(), self.size / 2 + 1);
        let at = |c: &[f32], i: isize| {
            let last = n as isize - 1;
            let mut i = i;
            // A sound shorter than half a frame is mirrored more than once.
            while last > 0 && !(0..=last).contains(&i) {
                i = if i < 0 { -i } else { 2 * last - i };
            }
            c[i.clamp(0, last) as usize]
        };
        let mut out = Vec::with_capacity(self.frames(n) * 2 * bins);
        let mut x = vec![[0.0f32; 2]; self.size];
        for f in 0..self.frames(n) {
            let from = (f * self.hop) as isize - (self.size / 2) as isize;
            // Both sides in one transform: the left as the real part, the right as the imaginary one.
            for (i, x) in x.iter_mut().enumerate() {
                let k = from + i as isize;
                *x = [at(left, k) * self.window[i], at(right, k) * self.window[i]];
            }
            self.transform(&mut x);
            for side in 0..2 {
                for k in 0..bins {
                    let (a, b) = (x[k], x[(self.size - k) % self.size]);
                    out.push(if side == 0 {
                        [0.5 * (a[0] + b[0]), 0.5 * (a[1] - b[1])]
                    } else {
                        [0.5 * (a[1] + b[1]), 0.5 * (b[0] - a[0])]
                    });
                }
            }
        }
        out
    }

    /// The sound of `n` samples whose spectra are `spec`.
    pub fn inverse(&self, spec: &[C], n: usize) -> [Vec<f32>; 2] {
        let (pad, bins) = (self.size / 2, self.size / 2 + 1);
        let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
        let mut weight = vec![0.0f32; n];
        let mut x = vec![[0.0f32; 2]; self.size];
        for (f, frame) in spec.chunks_exact(2 * bins).enumerate() {
            let (l, r) = frame.split_at(bins);
            for k in 0..bins {
                // left + i right; conjugated, as the forward transform is used for the way back.
                x[k] = [l[k][0] - r[k][1], -(l[k][1] + r[k][0])];
                if k > 0 && k < self.size / 2 {
                    x[self.size - k] = [l[k][0] + r[k][1], l[k][1] - r[k][0]];
                }
            }
            self.transform(&mut x);
            for i in 0..self.size {
                let Some(at) = (f * self.hop + i).checked_sub(pad).filter(|&at| at < n) else { continue };
                let w = self.window[i];
                out[0][at] += x[i][0] * w / self.size as f32;
                out[1][at] -= x[i][1] * w / self.size as f32;
                weight[at] += w * w;
            }
        }
        for side in &mut out {
            for (v, w) in side.iter_mut().zip(&weight) {
                *v /= w.max(1e-8);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_survives_the_way_there_and_back() {
        for (size, hop, n) in [(4096, 1024, 1usize), (4096, 1024, 700), (4096, 1024, 5000), (4096, 1024, 44_100), (2048, 512, 44_100)] {
            let st = Stft::new(size, hop);
            let l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin() * 0.5 + 0.1).collect();
            let r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.31).cos() * 0.4).collect();
            let [a, b] = st.inverse(&st.forward(&l, &r), n);
            let off = a.iter().zip(&l).chain(b.iter().zip(&r)).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            assert!(off < 1e-4, "{n}: {off}");
        }
    }
}
