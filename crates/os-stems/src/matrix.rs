// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Matrix products, which are nearly all of the networks' work.

/// Rows kept together.
const ROWS: usize = 16;
/// Inputs worked on at once: with two vectors of eight running sums each, they fill the processor's registers.
const INPUTS: usize = 6;

/// A matrix with [`ROWS`] rows at a time interleaved, so that a product needs no sums across a vector.
#[derive(Default)]
pub(crate) struct Matrix {
    panels: Vec<[f32; ROWS]>,
    width: usize,
    height: usize,
}

impl Matrix {
    /// From rows of `width` values.
    pub fn new(rows: &[f32], width: usize) -> Matrix {
        let mut m = Matrix::default();
        m.fill(width, rows.len() / width, |r, k| rows[r * width + k]);
        m
    }

    /// How many values [`Matrix::times`] makes of `x`.
    pub fn outputs(&self, x: &[f32]) -> usize {
        x.len() / self.width * self.height
    }

    /// Makes this a matrix of `value(row, column)`, keeping its memory.
    pub fn fill(&mut self, width: usize, height: usize, value: impl Fn(usize, usize) -> f32) {
        (self.width, self.height) = (width, height);
        self.panels.clear();
        for first in (0..height).step_by(ROWS) {
            self.panels.extend((0..width).map(|k| std::array::from_fn(|r| if first + r < height { value(first + r, k) } else { 0.0 })));
        }
    }

    /// The matrix times every `width` values of `x`, into every `height` values of `out`.
    pub fn times(&self, x: &[f32], out: &mut [f32]) {
        assert_eq!((x.len() % self.width, x.len() / self.width), (0, out.len() / self.height));
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            if std::arch::is_x86_feature_detected!("avx512f") {
                // SAFETY: the processor has the features the function is compiled for.
                unsafe { self.times_avx512(x, out) };
            } else {
                // SAFETY: as above.
                unsafe { self.times_avx2(x, out) };
            }
            return;
        }
        // Multiply-add is an instruction on every ARM processor of 64 bits, and a slow library call elsewhere.
        self.work(x, out, kernel::<{ cfg!(target_arch = "aarch64") }>);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn times_avx2(&self, x: &[f32], out: &mut [f32]) {
        self.work(x, out, |panel, x| kernel_avx2(panel, x));
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx512f,avx2,fma")]
    fn times_avx512(&self, x: &[f32], out: &mut [f32]) {
        self.work(x, out, |panel, x| kernel_avx512(panel, x));
    }

    #[inline(always)]
    fn work(&self, x: &[f32], out: &mut [f32], kernel: impl Fn(&[[f32; ROWS]], [&[f32]; INPUTS]) -> [[f32; ROWS]; INPUTS]) {
        for (p, panel) in self.panels.chunks_exact(self.width).enumerate() {
            let first = p * ROWS;
            let rows = ROWS.min(self.height - first);
            for (x, out) in x.chunks(INPUTS * self.width).zip(out.chunks_mut(INPUTS * self.height)) {
                let some = x.len() / self.width;
                // Fewer inputs at the end: the last one again in the empty places.
                let sums = kernel(panel, std::array::from_fn(|i| &x[i.min(some - 1) * self.width..][..self.width]));
                for (out, sums) in out.chunks_exact_mut(self.height).zip(sums) {
                    out[first..first + rows].copy_from_slice(&sums[..rows]);
                }
            }
        }
    }
}

#[inline(always)]
fn kernel<const FUSED: bool>(panel: &[[f32; ROWS]], x: [&[f32]; INPUTS]) -> [[f32; ROWS]; INPUTS] {
    let mut sums = [[0.0f32; ROWS]; INPUTS];
    for (k, column) in panel.iter().enumerate() {
        for (sums, x) in sums.iter_mut().zip(x) {
            let v = x[k];
            for (sum, m) in sums.iter_mut().zip(column) {
                *sum = if FUSED { m.mul_add(v, *sum) } else { *sum + m * v };
            }
        }
    }
    sums
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
fn kernel_avx2(panel: &[[f32; ROWS]], x: [&[f32]; INPUTS]) -> [[f32; ROWS]; INPUTS] {
    use std::arch::x86_64::{_mm256_fmadd_ps, _mm256_loadu_ps, _mm256_set1_ps, _mm256_setzero_ps, _mm256_storeu_ps};
    let mut sums = [[_mm256_setzero_ps(); 2]; INPUTS];
    let x = x.map(|x| &x[..panel.len()]);
    for (k, column) in panel.iter().enumerate() {
        // SAFETY: a column has sixteen values.
        let (a, b) = unsafe { (_mm256_loadu_ps(column.as_ptr()), _mm256_loadu_ps(column.as_ptr().add(8))) };
        for i in 0..INPUTS {
            let v = _mm256_set1_ps(x[i][k]);
            sums[i] = [_mm256_fmadd_ps(a, v, sums[i][0]), _mm256_fmadd_ps(b, v, sums[i][1])];
        }
    }
    sums.map(|[a, b]| {
        let mut out = [0.0f32; ROWS];
        // SAFETY: `out` has sixteen values.
        unsafe {
            _mm256_storeu_ps(out.as_mut_ptr(), a);
            _mm256_storeu_ps(out.as_mut_ptr().add(8), b);
        }
        out
    })
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
#[inline]
fn kernel_avx512(panel: &[[f32; ROWS]], x: [&[f32]; INPUTS]) -> [[f32; ROWS]; INPUTS] {
    use std::arch::x86_64::{_mm512_fmadd_ps, _mm512_loadu_ps, _mm512_set1_ps, _mm512_setzero_ps, _mm512_storeu_ps};
    // Each input's sum in two halves, so that no multiplication waits for the one before it.
    let mut sums = [[_mm512_setzero_ps(); 2]; INPUTS];
    let x = x.map(|x| &x[..panel.len()]);
    for (p, pair) in panel.chunks(2).enumerate() {
        for (h, column) in pair.iter().enumerate() {
            // SAFETY: a column has sixteen values.
            let m = unsafe { _mm512_loadu_ps(column.as_ptr()) };
            for i in 0..INPUTS {
                sums[i][h] = _mm512_fmadd_ps(m, _mm512_set1_ps(x[i][2 * p + h]), sums[i][h]);
            }
        }
    }
    sums.map(|[a, b]| {
        let mut out = [0.0f32; ROWS];
        // SAFETY: `out` has sixteen values.
        unsafe { _mm512_storeu_ps(out.as_mut_ptr(), std::arch::x86_64::_mm512_add_ps(a, b)) };
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_are_right_in_every_way_the_processor_can_do_them() {
        for (width, height, inputs) in [(75, 9, 1), (300, 170, 14), (64, 48, 6), (1, 1, 7)] {
            let value = |i: usize, a: usize, b: usize| ((i * a % b) as f32 - 0.5 * b as f32) / b as f32;
            let m: Vec<f32> = (0..width * height).map(|i| value(i, 37, 101)).collect();
            let x: Vec<f32> = (0..width * inputs).map(|i| value(i, 53, 97)).collect();
            let packed = Matrix::new(&m, width);
            let check = |out: Vec<f32>| {
                for (i, out) in out.iter().enumerate() {
                    let (x, m) = (&x[i / height * width..], &m[i % height * width..]);
                    let want: f64 = (0..width).map(|k| f64::from(m[k]) * f64::from(x[k])).sum();
                    assert!((f64::from(*out) - want).abs() < 1e-4, "{out} {want}");
                }
            };
            let zeros = || vec![0.0f32; height * inputs];
            let mut out = zeros();
            packed.times(&x, &mut out);
            check(out);
            let mut out = zeros();
            packed.work(&x, &mut out, kernel::<false>);
            check(out);
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                let mut out = zeros();
                // SAFETY: the processor has the features.
                unsafe { packed.times_avx2(&x, &mut out) };
                check(out);
            }
        }
    }
}
