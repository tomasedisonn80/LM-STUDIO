// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A linear-phase split of a stereo sound into bands: a short-time Fourier transform whose bins are shared out by one
//! mask per band, so that the bands together are the sound, late by its length ([`Masks::late`]).

use std::f64::consts::PI;

use super::eq::fft::Fft;


pub(crate) struct Masks {
    fft: Fft,
    window: Vec<f64>,
    masks: Vec<Vec<f64>>,
    input: Vec<[f32; 2]>,
    /// The bands' sums of windows yet to come.
    out: Vec<Vec<[f64; 2]>>,
    at: usize,
    re: Vec<f64>,
    im: Vec<f64>,
    scratch: [Vec<f64>; 2],
}

impl Masks {
    /// `n` frames, a power of two, are looked at together.
    pub fn new(bands: usize, n: usize) -> Masks {
        Masks {
            fft: Fft::new(n),
            window: (0..n).map(|i| (PI * (i as f64 + 0.5) / n as f64).sin()).collect(),
            masks: vec![vec![0.0; n / 2 + 1]; bands],
            input: vec![[0.0; 2]; n],
            out: vec![vec![[0.0; 2]; n]; bands],
            at: 0,
            re: vec![0.0; n],
            im: vec![0.0; n],
            scratch: [vec![0.0; n], vec![0.0; n]],
        }
    }

    /// How many frames the bands are late by.
    pub fn late(&self) -> usize {
        self.input.len()
    }

    /// How much of the frequency in Hz each band takes.
    pub fn shape(&mut self, rate: f32, of: impl Fn(usize, f32) -> f32) {
        let n = self.late() as f32;
        for (b, mask) in self.masks.iter_mut().enumerate() {
            for (k, m) in mask.iter_mut().enumerate() {
                *m = f64::from(of(b, k as f32 * rate / n));
            }
        }
    }

    pub fn clear(&mut self) {
        self.input.fill([0.0; 2]);
        self.out.iter_mut().for_each(|o| o.fill([0.0; 2]));
    }

    /// One frame in, each band's frame out.
    #[inline]
    pub fn next(&mut self, x: [f32; 2], bands: &mut [[f32; 2]]) {
        let at = self.at;
        for (o, b) in self.out.iter_mut().zip(bands) {
            let y = std::mem::take(&mut o[at]);
            *b = [y[0] as f32, y[1] as f32];
        }
        self.input[at] = x;
        self.at = (at + 1) % self.late();
        if self.at % (self.late() / 4) == 0 {
            self.transform();
        }
    }

    fn transform(&mut self) {
        let n = self.late();
        // The two sides in one transform: a real mask keeps them apart.
        let (mut re, mut im) = (vec_of(&mut self.re), vec_of(&mut self.im));
        for i in 0..n {
            let [l, r] = self.input[(self.at + i) % n];
            (re[i], im[i]) = (f64::from(l) * self.window[i], f64::from(r) * self.window[i]);
        }
        self.fft.run(&mut re, &mut im, false);
        for (mask, out) in self.masks.iter().zip(&mut self.out) {
            let [a, b] = &mut self.scratch;
            for k in 0..n {
                let m = mask[k.min(n - k)];
                (a[k], b[k]) = (re[k] * m, im[k] * m);
            }
            self.fft.run(a, b, true);
            for i in 0..n {
                // Four overlapping squared sine windows add up to two.
                let w = self.window[i] * 0.5 / n as f64;
                let o = &mut out[(self.at + i) % n];
                *o = [o[0] + a[i] * w, o[1] + b[i] * w];
            }
        }
        (self.re, self.im) = (re, im);
    }
}

/// The buffer itself, left empty while it is in use.
fn vec_of(v: &mut Vec<f64>) -> Vec<f64> {
    std::mem::take(v)
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn the_bands_add_up_to_the_sound_late() {
        let mut m = Masks::new(2, 2048);
        m.shape(RATE as f32, |b, hz| if (hz < 1000.0) == (b == 0) { 1.0 } else { 0.0 });
        let (x, y) = (sine(200.0, 0.5, 24000), sine(5000.0, 0.25, 24000));
        let mut bands = [[0.0; 2]; 2];
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for i in 0..x.len() {
            m.next([x[i] + y[i], y[i]], &mut bands);
            low.push(bands[0]);
            high.push(bands[1]);
        }
        for i in 8000..24000 {
            let j = i - 2048;
            assert!((low[i][0] - x[j]).abs() < 1e-3 && low[i][1].abs() < 1e-3, "{i} {:?} {}", low[i], x[j]);
            assert!((high[i][0] - y[j]).abs() < 1e-3 && (high[i][1] - y[j]).abs() < 1e-3);
        }
    }
}
