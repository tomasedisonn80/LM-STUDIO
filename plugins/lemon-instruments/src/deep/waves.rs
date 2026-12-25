// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Single-cycle waves kept in ten versions, each with half the partials of the one before, so a note plays the richest
//! one that fits under half the sample rate.

use std::f32::consts::TAU;
use std::sync::LazyLock;

const LEN: usize = 2048;
const PARTIALS: usize = 512;
const LEVELS: usize = 10;

pub(crate) const SHAPES: [&str; 25] = [
    "Sine",
    "Triangle",
    "Saw",
    "Square",
    "Pulse 25",
    "Pulse 10",
    "Half sine",
    "Full sine",
    "Even sine",
    "Soft saw",
    "Hollow",
    "Organ 1",
    "Organ 2",
    "Glass",
    "Reed",
    "Vowel A",
    "Vowel O",
    "Vowel I",
    "Spike",
    "Steps",
    "Gated 1",
    "Gated 2",
    "Gated 3",
    "Gated 4",
    "Custom",
];
/// The shape that is a file's ([`Waves::load`]); a sine without one.
pub(crate) const CUSTOM: usize = 24;

/// The cycle a whole audio file is.
fn cycle(path: &str) -> Option<Vec<f32>> {
    let path = path.trim();
    let (x, _) = if path.is_empty() { None } else { super::audio(std::path::Path::new(path)) }?;
    if x.len() < 2 || x.iter().all(|x| x.abs() < 1e-5) {
        return None;
    }
    // Each point is the mean of the stretch it stands for, or lies between two samples of a short file.
    let step = x.len() as f32 / LEN as f32;
    let at = |t: f32| {
        let i = t as usize;
        let (a, b) = (x[i % x.len()], x[(i + 1) % x.len()]);
        a + (b - a) * t.fract()
    };
    let parts = step.ceil().max(1.0) as usize;
    Some(
        (0..LEN)
            .map(|i| (0..parts).map(|p| at((i as f32 + p as f32 / parts as f32) * step)).sum::<f32>() / parts as f32)
            .collect(),
    )
}

/// A wave's value at phase `t` as it is drawn.
fn drawn(shape: usize, t: f32) -> f32 {
    let s = |n: f32| (TAU * n * t).sin();
    let sum = |list: &[(f32, f32)]| list.iter().map(|&(n, a)| a * s(n)).sum::<f32>();
    // Partials around the resonances of a mouth.
    let vowel = |peaks: [(f32, f32); 3]| {
        (1..40)
            .map(|n| n as f32)
            .map(|n| {
                s(n) * peaks.iter().map(|&(at, a)| a * (-((n - at) / 1.6).powi(2)).exp()).sum::<f32>()
                    + 0.25 * s(n) / (n * n)
            })
            .sum::<f32>()
    };
    let gate = |steps: u16| if steps >> (15 - ((t * 16.0) as u16).min(15)) & 1 == 1 { 1.0 } else { -1.0 };
    match shape {
        0 => s(1.0),
        1 => crate::parts::triangle(t),
        2 => 1.0 - 2.0 * t,
        3 => {
            if t < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        4 => {
            if t < 0.25 {
                1.0
            } else {
                -1.0
            }
        }
        5 => {
            if t < 0.1 {
                1.0
            } else {
                -1.0
            }
        }
        6 => s(1.0).max(0.0),
        7 => s(0.5).abs(),
        8 => {
            if t < 0.5 {
                s(2.0)
            } else {
                0.0
            }
        }
        9 => (1..12).map(|n| s(n as f32) / (n * n) as f32 * 1.5).sum(),
        10 => (0..10).map(|k| (2 * k + 1) as f32).map(|n| s(n) / n.powf(1.5)).sum(),
        11 => sum(&[(1.0, 0.5), (2.0, 0.4), (3.0, 0.3), (4.0, 0.2), (8.0, 0.15)]),
        12 => sum(&[(1.0, 0.5), (3.0, 0.35), (4.0, 0.1), (6.0, 0.3), (12.0, 0.15), (16.0, 0.1)]),
        13 => sum(&[(1.0, 0.5), (5.0, 0.3), (9.0, 0.25), (14.0, 0.15), (21.0, 0.1)]),
        14 => {
            sum(&[(1.0, 0.3), (2.0, 0.2), (3.0, 0.5), (4.0, 0.35), (5.0, 0.45), (6.0, 0.15), (7.0, 0.25), (9.0, 0.12)])
        }
        15 => vowel([(6.0, 0.7), (9.0, 0.5), (20.0, 0.2)]),
        16 => vowel([(3.5, 0.8), (7.0, 0.4), (20.0, 0.1)]),
        17 => vowel([(2.0, 0.8), (19.0, 0.4), (25.0, 0.3)]),
        18 => (1.0 - 12.0 * t).max(0.0) - (1.0 - 12.0 * (1.0 - t)).max(0.0),
        19 => (((1.0 - 2.0 * t) * 4.0).floor() + 0.5) / 4.0,
        20 => gate(0b1010_1010_1010_1010),
        21 => gate(0b1100_1100_1100_1100),
        22 => gate(0b1011_0110_1011_0110),
        23 => gate(0b1001_0010_0100_1010),
        _ => s(1.0),
    }
}

/// How loud each partial of a shape is, a whole one 1.
pub(crate) fn partials(shape: usize) -> [f32; PARTIALS] {
    levels(&(0..LEN).map(|i| drawn(shape, (i as f32 + 0.5) / LEN as f32)).collect::<Vec<_>>())
}

/// The same for the one cycle an audio file holds.
pub(crate) fn file_partials(path: &str) -> Option<[f32; PARTIALS]> {
    cycle(path).map(|x| levels(&x))
}

fn levels(x: &[f32]) -> [f32; PARTIALS] {
    let table: Vec<f32> = (0..LEN).map(|i| (TAU * i as f32 / LEN as f32).sin()).collect();
    let mut all = std::array::from_fn(|k| {
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (i, x) in x.iter().enumerate() {
            a += x * table[(i * (k + 1) + LEN / 4) % LEN];
            b += x * table[i * (k + 1) % LEN];
        }
        a.hypot(b) * 2.0 / LEN as f32
    });
    let whole = all.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    all.iter_mut().for_each(|x| *x /= whole);
    all
}

pub(crate) struct Waves(Vec<f32>);

pub(crate) static WAVES: LazyLock<Waves> = LazyLock::new(|| {
    Waves::of((0..SHAPES.len()).map(|shape| (0..LEN).map(|i| drawn(shape, (i as f32 + 0.5) / LEN as f32)).collect()))
});

impl Waves {
    /// The versions of single cycles, [`LEN`] samples each.
    fn of(cycles: impl Iterator<Item = Vec<f32>>) -> Waves {
        let table: Vec<f32> = (0..LEN).map(|i| (TAU * i as f32 / LEN as f32).sin()).collect();
        let (sin, cos) = (|i: usize| table[i % LEN], |i: usize| table[(i + LEN / 4) % LEN]);
        let mut all = Vec::new();
        for x in cycles {
            let parts: Vec<(f32, f32)> = (1..=PARTIALS)
                .map(|k| {
                    let (mut a, mut b) = (0.0, 0.0);
                    for (i, x) in x.iter().enumerate() {
                        a += x * cos(i * k);
                        b += x * sin(i * k);
                    }
                    (a * 2.0 / LEN as f32, b * 2.0 / LEN as f32)
                })
                .collect();
            let mut peak = 1e-6f32;
            let from = all.len();
            for level in 0..LEVELS {
                let mut y = vec![0.0f32; LEN];
                for (k, &(a, b)) in
                    parts.iter().enumerate().take(PARTIALS >> level).filter(|(_, p)| p.0.abs() + p.1.abs() > 1e-5)
                {
                    for (i, y) in y.iter_mut().enumerate() {
                        *y += a * cos(i * (k + 1)) + b * sin(i * (k + 1));
                    }
                }
                peak = y.iter().fold(peak, |m, y| m.max(y.abs()));
                y.push(y[0]);
                all.extend(y);
            }
            for y in &mut all[from..] {
                *y /= peak;
            }
        }
        Waves(all)
    }

    /// The one cycle an audio file holds, as shape 0.
    pub fn load(path: &str) -> Option<Waves> {
        cycle(path).map(|x| Waves::of(std::iter::once(x)))
    }

    /// The version of a shape for a phase step.
    pub fn pick(&self, shape: usize, step: f32) -> &[f32] {
        let level = (step.max(1e-9) * 2.0 * PARTIALS as f32).log2().ceil().clamp(0.0, (LEVELS - 1) as f32) as usize;
        let at = (shape * LEVELS + level) * (LEN + 1);
        &self.0[at..at + LEN + 1]
    }
}

/// A wave's value at phase `t`, 0..1.
pub(crate) fn read(wave: &[f32], t: f32) -> f32 {
    let x = t * LEN as f32;
    let i = (x as usize).min(LEN - 1);
    wave[i] + (wave[i + 1] - wave[i]) * (x - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_notes_play_a_version_without_what_would_alias() {
        let step = 5000.0 / 44100.0;
        let w = WAVES.pick(2, step);
        // Up to the fourth partial of a saw: smooth between its points.
        let most = w.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
        assert!(most < 0.03, "{most}");
        assert!((read(WAVES.pick(0, step), 0.25) - 1.0).abs() < 0.01);
    }
}
