// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Oversampling for shapers by 2, 4, 8 or 16: half-band filters made of two chains of all-passes, which add a few frames'
//! phase shift and no delay to report.

/// The chains' coefficients: Dave from Muon Software's order 12 steep filter, published at musicdsp.org ("Polyphase
/// filters"): 104 dB of rejection, a transition of 0.01 of the rate.
const A: [[f64; 6]; 2] = [
    [0.036681502163648017, 0.2746317593794541, 0.56109896978791948, 0.769741833862266, 0.8922608180038789, 0.962094548378084],
    [0.13654762463195771, 0.42313861743656667, 0.6775400499741616, 0.839889624849638, 0.9315419599631839, 0.9878163707328971],
];

/// One chain at the lower rate.
#[derive(Clone, Copy, Default)]
struct Chain {
    /// The input of each all-pass, and the last one's output, one frame ago.
    z: [f64; 7],
}

impl Chain {
    #[inline]
    fn next(&mut self, x: f64, a: &[f64; 6]) -> f64 {
        let mut x = x + 1e-25;
        for (k, a) in a.iter().enumerate() {
            let y = self.z[k] + a * (x - self.z[k + 1]);
            self.z[k] = x;
            x = y;
        }
        self.z[6] = x;
        x
    }
}

#[derive(Clone, Copy, Default)]
struct Stage {
    up: [Chain; 2],
    down: [Chain; 2],
}

/// One channel.
#[derive(Clone, Copy, Default)]
pub struct Oversampler {
    stages: [Stage; 4],
}

impl Oversampler {
    /// `x` through `f` at `2^doublings` times the rate.
    #[inline]
    pub fn next(&mut self, x: f32, doublings: usize, f: &mut impl FnMut(f32) -> f32) -> f32 {
        let n = doublings.min(4);
        if n == 0 { f(x) } else { Oversampler::stage(&mut self.stages[..n], f64::from(x), f) as f32 }
    }

    fn stage(stages: &mut [Stage], x: f64, f: &mut impl FnMut(f32) -> f32) -> f64 {
        let Some((s, rest)) = stages.split_first_mut() else { return f64::from(f(x as f32)) };
        let (a, b) = (s.up[0].next(x, &A[0]), s.up[1].next(x, &A[1]));
        let (a, b) = (Oversampler::stage(rest, a, f), Oversampler::stage(rest, b, f));
        0.5 * (s.down[1].next(a, &A[1]) + s.down[0].next(b, &A[0]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn passes_a_tone_and_keeps_a_clippers_overtones_from_folding() {
        let x = sine(9000.0, 0.8, 48000);
        for n in 0..=3 {
            let mut o = Oversampler::default();
            let y: Vec<f32> = x.iter().map(|&v| o.next(v, n, &mut |v| v)).collect();
            assert!((level(&y[4800..], 9000.0) - 0.8).abs() < 1e-3, "{n}");
        }
        // The third overtone of 9 kHz, 27 kHz, folds down to 21 kHz; at 8 times the rate it does not.
        let folded = |n| {
            let mut o = Oversampler::default();
            let y: Vec<f32> = x.iter().map(|&v| o.next(v, n, &mut |v| v.clamp(-0.3, 0.3))).collect();
            level(&y[4800..], 21000.0)
        };
        assert!(folded(0) > 0.05 && folded(3) < 0.001, "{} {}", folded(0), folded(3));
    }
}
