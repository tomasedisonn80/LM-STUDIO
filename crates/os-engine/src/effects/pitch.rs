// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The pitch of a stretch of sound with one voice, for a tuner.
//!
//! The normalized square difference (P. McLeod and G. Wyvill, "A smarter way to find pitch", 2005): how alike the sound
//! is to itself some frames later. The first lag nearly as good as the best is the period.

use super::eq::fft::Fft;

/// The pitch of `x` in Hz between `least` and `most`, `None` for noise and silence. The length is a power of two; it has to
/// hold two periods.
pub fn pitch(x: &[f32], rate: f32, least: f32, most: f32) -> Option<f32> {
    let n = x.len();
    let mean = x.iter().map(|v| f64::from(*v)).sum::<f64>() / n as f64;
    let mut re: Vec<f64> = x.iter().map(|v| f64::from(*v) - mean).collect();
    let mut both: f64 = 2.0 * re.iter().map(|v| v * v).sum::<f64>();
    if both / (2.0 * n as f64) < 1e-8 {
        return None;
    }
    let dry = re.clone();
    // The sound against itself at every lag.
    re.resize(2 * n, 0.0);
    let mut im = vec![0.0; 2 * n];
    let fft = Fft::new(2 * n);
    fft.run(&mut re, &mut im, false);
    for (a, b) in re.iter_mut().zip(&mut im) {
        (*a, *b) = (*a * *a + *b * *b, 0.0);
    }
    fft.run(&mut re, &mut im, true);
    let scale = both / 2.0 / re[0].max(1e-30);
    let like: Vec<f64> = (0..n / 2 + 1)
        .map(|lag| {
            if lag > 0 {
                both -= dry[lag - 1] * dry[lag - 1] + dry[n - lag] * dry[n - lag];
            }
            2.0 * re[lag] * scale / both.max(1e-30)
        })
        .collect();
    let peak = |l: usize| like[l] > like[l - 1] && like[l] >= like[l + 1];
    // Where a peak really is: the top of the parabola through it.
    let top = |l: usize| {
        let (a, b, c) = (like[l - 1], like[l], like[l + 1]);
        let bend = a - 2.0 * b + c;
        let off = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-1.0, 1.0) } else { 0.0 };
        (l as f64 + off, b - 0.25 * (a - c) * off)
    };
    let from = (1..n / 2).find(|&l| like[l] < 0.0)?;
    let first = from.max((rate / most) as usize).max(1);
    let last = ((rate / least).ceil() as usize).min(n / 2 - 1);
    let best = (first..=last).filter(|&l| peak(l)).map(|l| top(l).1).fold(0.0, f64::max);
    if best < 0.8 {
        return None;
    }
    let l = (first..=last).find(|&l| peak(l) && top(l).1 >= 0.93 * best)?;
    // Several periods on, the same error of the place is that much smaller.
    let (mut period, mut times) = (top(l).0, 1.0);
    loop {
        let next = times * 2.0;
        let near = (period * next).round() as usize;
        if near + 2 >= n / 2 {
            break;
        }
        let Some(l) = (near - 1..=near + 1).find(|&l| peak(l) && like[l] > 0.8) else { break };
        (period, times) = (top(l).0 / next, next);
    }
    Some(rate / period as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn it_reads_sines_and_rich_tones_within_a_cent() {
        for hz in [43.65f32, 82.41, 110.0, 261.63, 440.0, 1318.5, 3520.0, 8372.0] {
            for rich in [false, true] {
                let x: Vec<f32> = (0..8192)
                    .map(|i| {
                        let p = std::f64::consts::TAU * f64::from(hz) * i as f64 / 48000.0;
                        if rich { (1..8).filter(|k| *k as f32 * hz < 20000.0).map(|k| (p * f64::from(k)).sin() / f64::from(k)).sum::<f64>() as f32 * 0.4 } else { p.sin() as f32 }
                    })
                    .collect();
                let got = pitch(&x, 48000.0, 20.0, 17000.0).unwrap_or_else(|| panic!("{hz}"));
                assert!(cents(got, hz).abs() < 1.0, "{hz} {rich}: {got}");
            }
        }
        assert_eq!(pitch(&[0.0; 2048], 48000.0, 20.0, 17000.0), None);
        let mut s = 1u32;
        let noise: Vec<f32> = (0..4096).map(|_| { s = s.wrapping_mul(1664525).wrapping_add(1013904223); s as f32 / u32::MAX as f32 - 0.5 }).collect();
        assert_eq!(pitch(&noise, 48000.0, 20.0, 17000.0), None);
    }
}
