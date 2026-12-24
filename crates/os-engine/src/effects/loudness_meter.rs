// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Loudness as ITU-R BS.1770 and EBU R 128 measure it: K-weighting, momentary, short-term and gated integrated values.

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    #[inline]
    fn next(&mut self, c: usize, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[c][0];
        self.z[c][0] = self.b[1] * x - self.a[0] * y + self.z[c][1];
        self.z[c][1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Tenths of a second in the short-term window.
const BLOCKS: usize = 30;
/// Integrated values are sorted into tenths of a unit from -70 up.
const BINS: usize = 800;

pub struct LoudnessMeter {
    shelf: Biquad,
    high: Biquad,
    /// Frames in a tenth of a second.
    block: u32,
    frames: u32,
    sum: f64,
    blocks: [f64; BLOCKS],
    filled: usize,
    bins: Box<[(u32, f64); BINS]>,
}

/// The loudness of a mean square.
fn units(power: f64) -> f64 {
    if power <= 1e-10 { -100.0 } else { -0.691 + 10.0 * power.log10() }
}

impl LoudnessMeter {
    pub fn new(rate: u32) -> LoudnessMeter {
        let rate = f64::from(rate.max(8000));
        // The recommendation's two filters, worked out from their analogue shapes for any rate.
        let (hz, db, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
        let k = (std::f64::consts::PI * hz / rate).tan();
        let vh = 10f64.powf(db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let d = 1.0 + k / q + k * k;
        let shelf = Biquad {
            b: [(vh + vb * k / q + k * k) / d, 2.0 * (k * k - vh) / d, (vh - vb * k / q + k * k) / d],
            a: [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d],
            z: Default::default(),
        };
        let (hz, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (std::f64::consts::PI * hz / rate).tan();
        let d = 1.0 + k / q + k * k;
        let high = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d], z: Default::default() };
        LoudnessMeter {
            shelf,
            high,
            block: (rate / 10.0) as u32,
            frames: 0,
            sum: 0.0,
            blocks: [0.0; BLOCKS],
            filled: 0,
            bins: Box::new([(0, 0.0); BINS]),
        }
    }

    pub fn reset(&mut self) {
        (self.shelf.z, self.high.z) = Default::default();
        (self.frames, self.sum, self.blocks, self.filled) = (0, 0.0, [0.0; BLOCKS], 0);
        self.bins.fill((0, 0.0));
    }

    #[inline]
    pub fn hear(&mut self, l: f32, r: f32) {
        for (c, x) in [l, r].into_iter().enumerate() {
            let y = self.shelf.next(c, f64::from(x) + 1e-20);
            let y = self.high.next(c, y);
            self.sum += y * y;
        }
        self.frames += 1;
        if self.frames < self.block {
            return;
        }
        self.blocks.rotate_right(1);
        self.blocks[0] = self.sum / f64::from(self.frames);
        self.filled = (self.filled + 1).min(BLOCKS);
        (self.frames, self.sum) = (0, 0.0);
        if self.filled >= 4 {
            let power = self.blocks[..4].iter().sum::<f64>() / 4.0;
            let at = (units(power) + 70.0) * 10.0;
            if at >= 0.0 {
                let bin = &mut self.bins[(at as usize).min(BINS - 1)];
                bin.0 += 1;
                bin.1 += power;
            }
        }
    }

    /// Over the last 0.4 seconds.
    pub fn momentary(&self) -> f32 {
        units(self.blocks[..4].iter().sum::<f64>() / 4.0) as f32
    }

    /// Over the last three seconds.
    pub fn short_term(&self) -> f32 {
        units(self.blocks[..self.filled.max(1)].iter().sum::<f64>() / self.filled.max(1) as f64) as f32
    }

    /// Since the reset, without what is more than 10 units below the rest.
    pub fn integrated(&self) -> f32 {
        let over = |from: usize| {
            let (n, p) = self.bins[from..].iter().fold((0u64, 0.0), |(n, p), b| (n + u64::from(b.0), p + b.1));
            if n == 0 { -100.0 } else { units(p / n as f64) }
        };
        let gate = ((over(0) - 10.0 + 70.0) * 10.0).clamp(0.0, BINS as f64 - 1.0);
        over(gate as usize) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn a_full_1_khz_tone_in_one_channel_reads_minus_three() {
        // The recommendation's own check: 997 Hz at 0 dB in one channel is -3.01 LKFS.
        let mut m = LoudnessMeter::new(RATE);
        sine(997.0, 1.0, 5 * RATE as usize).iter().for_each(|x| m.hear(*x, 0.0));
        for v in [m.momentary(), m.short_term(), m.integrated()] {
            assert!((v + 3.01).abs() < 0.05, "{v}");
        }
        // Silence after it does not count.
        (0..10 * RATE).for_each(|_| m.hear(0.0, 0.0));
        assert!((m.integrated() + 3.01).abs() < 0.3 && m.momentary() < -90.0);
    }
}
