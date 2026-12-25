// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Compares two renders of the same project: how much is left when one is taken from the other, whether that is a
//! delay or a level, and how far their spectra are apart.

/// Stereo audio, left and right as separate channels.
#[derive(Debug, Clone, Default)]
pub struct Audio {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Levels below this count as silence, in dB of full scale.
const FLOOR_DB: f64 = -120.0;
/// The longest delay [`compare`] looks for, in seconds.
const MAX_LAG_S: f64 = 0.05;
/// The stretch of the reference the delay is found on, in frames.
const LAG_WINDOW: usize = 16384;
/// Frames in one spectrum.
const FFT: usize = 4096;

pub fn db(level: f64) -> f64 {
    if level > 0.0 { (20.0 * level.log10()).max(FLOOR_DB) } else { FLOOR_DB }
}

pub fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
}

pub fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0, |m, v| m.max(f64::from(v.abs())))
}

/// The frequency of the fundamental of a steady sound, whatever its shape, by the lag at which it repeats best (the
/// YIN method: de Cheveigné and Kawahara, 2002). `None` for noise and silence, and outside 40 to 4000 Hz.
pub fn fundamental(x: &[f32], rate: u32) -> Option<f64> {
    let longest = rate as usize / 40;
    let window = x.len().checked_sub(longest + 1)?.min(8192);
    if window < longest || rms(x) < 1e-5 {
        return None;
    }
    let mut sum = 0.0;
    // How much the sound differs from itself `lag` later, against the mean of the shorter lags.
    let differs: Vec<f64> = (0..=longest)
        .map(|lag| {
            let d: f64 = (0..window).map(|i| f64::from(x[i] - x[i + lag]).powi(2)).sum();
            sum += d;
            if lag == 0 || sum == 0.0 { 1.0 } else { d * lag as f64 / sum }
        })
        .collect();
    let first = (rate as usize / 4000..longest).find(|&lag| differs[lag] < 0.15)?;
    let lag = (first..longest).find(|&lag| differs[lag + 1] >= differs[lag])?;
    let (a, b, c) = (differs[lag - 1], differs[lag], differs[lag + 1]);
    let bend = a - 2.0 * b + c;
    let place = lag as f64 + if bend > 0.0 { (a - c) / (2.0 * bend) } else { 0.0 };
    Some(f64::from(rate) / place)
}

/// How bright a sound is: the root mean square of its frequencies in Hz, weighted by their power.
pub fn brightness(x: &[f32], rate: u32) -> f64 {
    let slope: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&slope) / rms(x).max(1e-12) * f64::from(rate) / std::f64::consts::TAU
}

/// The level of the partial at `hz`.
pub fn partial(x: &[f32], rate: u32, hz: f64) -> f64 {
    let step = std::f64::consts::TAU * hz / f64::from(rate);
    let n = x.len() as f64;
    let (c, s) = x.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, &v)| {
        let i = i as f64;
        let v = f64::from(v) * (1.0 - (std::f64::consts::TAU * i / n).cos());
        (c + v * (step * i).cos(), s + v * (step * i).sin())
    });
    2.0 * c.hypot(s) / n
}

impl Audio {
    pub fn load(path: &std::path::Path) -> Result<Audio, String> {
        let s = os_engine::sample::load(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (left, right) = s.to_stereo_f32();
        Ok(Audio { rate: s.rate, left, right })
    }

    pub fn frames(&self) -> usize {
        self.left.len()
    }

    fn frame_of(&self, seconds: f64) -> usize {
        ((seconds * f64::from(self.rate)).round() as usize).min(self.frames())
    }

    /// The left channel between two times.
    pub fn left_between(&self, from: f64, to: f64) -> &[f32] {
        &self.left[self.frame_of(from)..self.frame_of(to)]
    }

    pub fn right_between(&self, from: f64, to: f64) -> &[f32] {
        &self.right[self.frame_of(from)..self.frame_of(to)]
    }

    /// When the left channel rises above `level` after at least `quiet` seconds below it, in seconds.
    pub fn onsets(&self, level: f32, quiet: f64) -> Vec<f64> {
        let quiet = (quiet * f64::from(self.rate)) as usize;
        let mut last = None;
        let mut out = Vec::new();
        for (i, v) in self.left.iter().enumerate() {
            if v.abs() > level {
                if last.is_none_or(|l| i - l > quiet) {
                    out.push(i as f64 / f64::from(self.rate));
                }
                last = Some(i);
            }
        }
        out
    }

    /// The frequency of a steady tone on the left channel between two times, from its rising zero crossings; `None`
    /// when there are fewer than three.
    pub fn frequency(&self, from: f64, to: f64) -> Option<f64> {
        let x = self.left_between(from, to);
        let at: Vec<f64> = x
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
            .map(|(i, w)| i as f64 + f64::from(-w[0]) / f64::from(w[1] - w[0]))
            .collect();
        let (first, last) = (at.first()?, at.last()?);
        (at.len() >= 3).then(|| (at.len() - 1) as f64 * f64::from(self.rate) / (last - first))
    }
}

/// What [`compare`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// What is left after subtracting the render from the reference as they are, relative to the reference, in dB.
    pub null_db: f64,
    /// The same with the render's delay and level taken out: what no fader or delay setting can explain.
    pub shape_db: f64,
    /// How much later the render is than the reference, in frames (negative: earlier).
    pub lag: i64,
    /// How much louder the render is than the reference, in dB.
    pub gain_db: f64,
    /// The mean difference of the spectra in third-octave bands, in dB: small for two sounds that differ only in
    /// phase or in randomness, which never null.
    pub spectrum_db: f64,
    /// How much longer the render is than the reference, in seconds.
    pub length_s: f64,
}

/// How close a render has to come to pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Require {
    /// Nulls to -90 dB as it is: the same samples but for rounding.
    Exact,
    /// Nulls to -60 dB as it is: no audible difference.
    Null,
    /// Third-octave spectra within 1 dB on average and the level within 0.5 dB, for sounds with a random part.
    Spectrum,
}

impl Require {
    pub fn parse(s: &str) -> Result<Require, String> {
        match s.trim() {
            "exact" => Ok(Require::Exact),
            "null" => Ok(Require::Null),
            "spectrum" => Ok(Require::Spectrum),
            other => Err(format!("unknown requirement {other:?}: use exact, null or spectrum")),
        }
    }

    pub fn met(self, d: &Difference) -> bool {
        let length = d.length_s.abs() < 0.05;
        match self {
            Require::Exact => length && d.null_db <= -90.0,
            Require::Null => length && d.null_db <= -60.0,
            Require::Spectrum => length && d.spectrum_db <= 1.0 && d.gain_db.abs() <= 0.5,
        }
    }
}

/// Compares `ours` with `reference`. An error when they cannot be compared: another sample rate, or a silent reference
/// (which would pass anything silent).
pub fn compare(reference: &Audio, ours: &Audio) -> Result<Difference, String> {
    if reference.rate != ours.rate {
        return Err(format!("sample rates differ: {} and {} Hz", reference.rate, ours.rate));
    }
    let power = |a: &Audio| ((rms(&a.left).powi(2) + rms(&a.right).powi(2)) / 2.0).sqrt();
    if db(power(reference)) <= -100.0 {
        return Err("the reference is silent".into());
    }
    let lag = find_lag(reference, ours);
    // The least-squares gain of the render on the reference, once lined up.
    let (mut cross, mut own) = (0.0f64, 0.0f64);
    each_pair(reference, ours, lag, |r, o| {
        cross += r * o;
        own += o * o;
    });
    let fit = if own > 0.0 { cross / own } else { 0.0 };
    let residue = |lag: i64, gain: f64| {
        let (mut left, mut whole) = (0.0f64, 0.0f64);
        each_pair(reference, ours, lag, |r, o| {
            left += (r - gain * o).powi(2);
            whole += r * r;
        });
        db((left / whole.max(f64::MIN_POSITIVE)).sqrt())
    };
    Ok(Difference {
        null_db: residue(0, 1.0),
        shape_db: residue(lag, fit),
        lag,
        gain_db: db(power(ours)) - db(power(reference)),
        spectrum_db: spectrum_distance(reference, ours),
        length_s: (ours.frames() as f64 - reference.frames() as f64) / f64::from(reference.rate),
    })
}

/// Calls `f` with every sample of the reference and the render's sample `lag` frames later (0 outside the render).
fn each_pair(reference: &Audio, ours: &Audio, lag: i64, mut f: impl FnMut(f64, f64)) {
    let frames = reference.frames().max(ours.frames());
    for (r, o) in [(&reference.left, &ours.left), (&reference.right, &ours.right)] {
        for i in 0..frames {
            let ours = usize::try_from(i as i64 + lag).ok().and_then(|k| o.get(k)).copied().unwrap_or(0.0);
            f(f64::from(r.get(i).copied().unwrap_or(0.0)), f64::from(ours));
        }
    }
}

/// The delay at which the render follows the reference best, over the reference's loudest stretch.
fn find_lag(reference: &Audio, ours: &Audio) -> i64 {
    let mono = |a: &Audio| a.left.iter().zip(&a.right).map(|(l, r)| l + r).collect::<Vec<f32>>();
    let (r, o) = (mono(reference), mono(ours));
    let window = LAG_WINDOW.min(r.len());
    let start = (0..=(r.len() - window) / (window / 2).max(1))
        .map(|k| k * (window / 2).max(1))
        .max_by(|&a, &b| rms(&r[a..a + window]).total_cmp(&rms(&r[b..b + window])))
        .unwrap_or(0);
    let max = (MAX_LAG_S * f64::from(reference.rate)) as i64;
    let score = |lag: i64| {
        let (mut cross, mut own) = (0.0f64, 0.0f64);
        for i in 0..window {
            let v = usize::try_from((start + i) as i64 + lag).ok().and_then(|k| o.get(k)).copied().unwrap_or(0.0);
            cross += f64::from(r[start + i]) * f64::from(v);
            own += f64::from(v) * f64::from(v);
        }
        if own > 0.0 { cross / own.sqrt() } else { 0.0 }
    };
    // Nearest first, and only a clearly better one replaces it: a steady tone fits again at every period.
    let mut best = (0, score(0));
    for d in 1..=max {
        for lag in [d, -d] {
            let s = score(lag);
            if s > best.1 + best.1.abs() * 1e-6 + 1e-12 {
                best = (lag, s);
            }
        }
    }
    best.0
}

/// The mean absolute difference in dB of the third-octave levels of both channels, over the bands within 60 dB of the
/// reference's loudest.
fn spectrum_distance(reference: &Audio, ours: &Audio) -> f64 {
    let (mut sum, mut count) = (0.0, 0usize);
    for (r, o) in [(&reference.left, &ours.left), (&reference.right, &ours.right)] {
        let (r, o) = (bands(r, reference.rate), bands(o, reference.rate));
        let loudest = r.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for (r, o) in r.iter().zip(&o).filter(|(r, _)| **r > loudest - 60.0 && **r > -100.0) {
            sum += (r - o).abs();
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// Third-octave band levels in dB from 25 Hz up, averaged over the whole sound.
fn bands(x: &[f32], rate: u32) -> Vec<f64> {
    let mut power = vec![0.0f64; FFT / 2];
    let mut blocks = 0usize;
    let mut at = 0;
    while at == 0 || at + FFT / 2 < x.len() {
        let mut re: Vec<f64> = (0..FFT)
            .map(|i| {
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FFT as f64).cos();
                f64::from(x.get(at + i).copied().unwrap_or(0.0)) * window
            })
            .collect();
        let mut im = vec![0.0; FFT];
        fft(&mut re, &mut im);
        for (p, (a, b)) in power.iter_mut().zip(re.iter().zip(&im)) {
            *p += a * a + b * b;
        }
        blocks += 1;
        at += FFT / 2;
    }
    let bin = f64::from(rate) / FFT as f64;
    (0..30)
        .map(|k| 25.0 * 2f64.powf(f64::from(k) / 3.0))
        .take_while(|hz| hz * 2f64.powf(1.0 / 6.0) < f64::from(rate) / 2.0)
        .map(|hz| {
            let low = ((hz * 2f64.powf(-1.0 / 6.0) / bin).round() as usize).max(1);
            let high = ((hz * 2f64.powf(1.0 / 6.0) / bin).round() as usize).clamp(low + 1, FFT / 2);
            let sum: f64 = power[low..high].iter().sum::<f64>() / blocks as f64;
            db((sum * 8.0 / 3.0).sqrt() / FFT as f64)
        })
        .collect()
}

/// An in-place radix-2 FFT; the length is a power of two.
pub(crate) fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        for k in 0..len / 2 {
            let (s, c) = (-std::f64::consts::TAU * k as f64 / len as f64).sin_cos();
            for a in (k..n).step_by(len) {
                let b = a + len / 2;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of a decaying chord with a little noise, so that it has one best delay.
    fn sound() -> Audio {
        let mut seed = 1u32;
        let left: Vec<f32> = (0..44100)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let t = i as f32 / 44100.0;
                let tone: f32 = [220.0f32, 277.0, 331.0].iter().map(|f| (f * t * std::f32::consts::TAU).sin()).sum();
                (tone * 0.2 + (seed >> 16) as f32 / 65536.0 * 0.02) * (-3.0 * t).exp()
            })
            .collect();
        Audio { rate: 44100, right: left.iter().map(|v| v * 0.5).collect(), left }
    }

    fn changed(f: impl Fn(&[f32]) -> Vec<f32>) -> Audio {
        let s = sound();
        Audio { rate: s.rate, left: f(&s.left), right: f(&s.right) }
    }

    #[test]
    fn the_same_sound_is_exact() {
        let d = compare(&sound(), &sound()).unwrap();
        assert_eq!((d.null_db, d.lag, d.length_s), (FLOOR_DB, 0, 0.0));
        assert!(Require::Exact.met(&d));
    }

    #[test]
    fn a_level_change_is_named_and_fails_the_null() {
        let d = compare(&sound(), &changed(|x| x.iter().map(|v| v * 0.5).collect())).unwrap();
        assert!((d.gain_db + 6.02).abs() < 0.01, "{d:?}");
        assert!(d.shape_db < -100.0, "{d:?}");
        assert!(!Require::Null.met(&d) && !Require::Spectrum.met(&d));
    }

    #[test]
    fn a_delay_is_named_and_fails_the_null() {
        let late = changed(|x| std::iter::repeat_n(0.0, 37).chain(x[..x.len() - 37].iter().copied()).collect());
        let d = compare(&sound(), &late).unwrap();
        assert_eq!(d.lag, 37);
        assert!(!Require::Null.met(&d));
        assert_eq!(compare(&late, &sound()).unwrap().lag, -37);
    }

    #[test]
    fn a_spectrum_passes_another_phase_but_not_another_tone() {
        let inverted = compare(&sound(), &changed(|x| x.iter().map(|v| -v).collect())).unwrap();
        assert!(Require::Spectrum.met(&inverted) && !Require::Null.met(&inverted), "{inverted:?}");
        let dull = changed(|x| x.windows(8).map(|w| w.iter().sum::<f32>() / 8.0).chain([0.0; 7]).collect());
        assert!(!Require::Spectrum.met(&compare(&sound(), &dull).unwrap()));
    }

    /// Silence, a missing tail and a silent reference cannot pass.
    #[test]
    fn nothing_to_compare_never_passes() {
        let silent = changed(|x| vec![0.0; x.len()]);
        let d = compare(&sound(), &silent).unwrap();
        assert!([Require::Exact, Require::Null, Require::Spectrum].iter().all(|r| !r.met(&d)), "{d:?}");
        assert!(compare(&silent, &silent).is_err());
        let short = compare(&sound(), &changed(|x| x[..30000].to_vec())).unwrap();
        assert!([Require::Exact, Require::Null, Require::Spectrum].iter().all(|r| !r.met(&short)), "{short:?}");
    }
}
