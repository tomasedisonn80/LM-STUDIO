// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Makes the preset map's places (`os_app::preset_map`): the instruments' factory presets on a plane, those that sound
//! alike near each other (t-SNE over what [`crate::presets`] measured). Lemon Sampler's are not on it: they play whatever sample is loaded.

use std::path::Path;

use crate::lab::Lab;
use crate::presets::{self, Sound};

/// How many neighbours a preset is placed by.
const NEIGHBOURS: f64 = 14.0;
const ROUNDS: usize = 1500;
/// What a different kind of sound adds to the distance, in dB: a kind keeps together where the ear cannot tell.
const KIND: f64 = 5.0;
/// The nearest two dots are, on a map of 1000 by 1000.
const APART: f64 = 13.0;

/// Writes the map into the source folder.
pub fn write(lab: &Lab) -> Result<(), String> {
    let mut sounds: Vec<&Sound> = presets::all(lab)?.iter().filter(|s| s.instrument && s.error.is_none() && s.plugin != "Lemon Sampler").collect();
    sounds.sort_by_key(|s| s.title());
    let places = place(&sounds);
    let mut text = String::new();
    for (s, (x, y)) in sounds.iter().zip(places) {
        text += &format!("{}\t{}\t{}\t{x:.0}\t{y:.0}\n", s.plugin, s.category, s.name);
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/os-app/src/preset_map.txt");
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{} presets placed in {}", sounds.len(), path.display());
    Ok(())
}

/// How far apart two presets sound: the mean difference of their bands, each preset at its own loudness.
fn distance(a: &Sound, b: &Sound) -> f64 {
    let top = |s: &Sound| s.shape.iter().copied().fold(-80.0, f64::max);
    let (ta, tb) = (top(a), top(b));
    let sum: f64 = a.shape.iter().zip(&b.shape).map(|(x, y)| ((x - ta).max(-50.0) - (y - tb).max(-50.0)).powi(2)).sum();
    (sum / a.shape.len().max(1) as f64).sqrt() + if a.category == b.category { 0.0 } else { KIND }
}

fn place(sounds: &[&Sound]) -> Vec<(f64, f64)> {
    let n = sounds.len();
    let far: Vec<Vec<f64>> = sounds.iter().map(|a| sounds.iter().map(|b| distance(a, b).powi(2)).collect()).collect();
    let near: Vec<Vec<f64>> = (0..n).map(|i| neighbours(&far[i], i)).collect();
    let p = |i: usize, j: usize| ((near[i][j] + near[j][i]) / (2 * n) as f64).max(1e-12);
    // From a circle, so that the map is the same each time.
    let mut at: Vec<[f64; 2]> = (0..n).map(|i| (i as f64 * 2.399_963).sin_cos()).map(|(s, c)| [s * 1e-2, c * 1e-2]).collect();
    let mut step = vec![[0.0; 2]; n];
    for round in 0..ROUNDS {
        let pull = if round < 250 { 12.0 } else { 1.0 };
        let hold = if round < 250 { 0.5 } else { 0.8 };
        let close: Vec<Vec<f64>> = at.iter().map(|a| at.iter().map(|b| 1.0 / (1.0 + (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2))).collect()).collect();
        let all: f64 = close.iter().flatten().sum::<f64>() - n as f64;
        for i in 0..n {
            let mut force = [0.0; 2];
            for j in (0..n).filter(|&j| j != i) {
                let k = 4.0 * (pull * p(i, j) - close[i][j] / all) * close[i][j];
                force[0] += k * (at[i][0] - at[j][0]);
                force[1] += k * (at[i][1] - at[j][1]);
            }
            for d in 0..2 {
                step[i][d] = hold * step[i][d] - 60.0 * force[d];
            }
        }
        for (a, s) in at.iter_mut().zip(&step) {
            a[0] += s[0];
            a[1] += s[1];
        }
    }
    spread(fit(at))
}

/// How much each other preset is a neighbour of this one: a bell curve over the distances, as wide as gives
/// [`NEIGHBOURS`] of them.
fn neighbours(far: &[f64], own: usize) -> Vec<f64> {
    let (mut low, mut high) = (0.0, f64::INFINITY);
    let mut sharp = 0.01;
    let mut row = Vec::new();
    for _ in 0..60 {
        row = far.iter().enumerate().map(|(j, d)| if j == own { 0.0 } else { (-d * sharp).exp() }).collect::<Vec<f64>>();
        let sum = row.iter().sum::<f64>().max(1e-300);
        row.iter_mut().for_each(|v| *v /= sum);
        let spread: f64 = row.iter().filter(|v| **v > 1e-12).map(|v| -v * v.ln()).sum();
        if spread > NEIGHBOURS.ln() {
            low = sharp;
            sharp = if high.is_finite() { (low + high) / 2.0 } else { sharp * 2.0 };
        } else {
            high = sharp;
            sharp = (low + high) / 2.0;
        }
    }
    row
}

/// The places over 0 to 1000 in both directions.
fn fit(at: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let ends = |d: usize| at.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), a| (l.min(a[d]), h.max(a[d])));
    let ends = [ends(0), ends(1)];
    at.iter().map(|a| [0, 1].map(|d| (a[d] - ends[d].0) / (ends[d].1 - ends[d].0).max(1e-9) * 1000.0)).collect()
}

/// Pushes dots that touch apart.
fn spread(mut at: Vec<[f64; 2]>) -> Vec<(f64, f64)> {
    for _ in 0..300 {
        for i in 0..at.len() {
            for j in 0..i {
                let (dx, dy) = (at[i][0] - at[j][0], at[i][1] - at[j][1]);
                let d = dx.hypot(dy);
                if d < APART {
                    let (ux, uy) = if d > 1e-6 { (dx / d, dy / d) } else { (i as f64).sin_cos() };
                    let half = (APART - d) / 2.0;
                    at[i] = [at[i][0] + ux * half, at[i][1] + uy * half];
                    at[j] = [at[j][0] - ux * half, at[j][1] - uy * half];
                }
            }
        }
    }
    fit(at).iter().map(|a| (a[0], a[1])).collect()
}
