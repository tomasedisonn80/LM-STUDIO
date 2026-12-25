// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the additive synthesizers share: a bank of sine waves, and the partials found in an audio file.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use crate::voices::STEP;

/// `N` sine waves, each a pointer that is turned a little every sample. Levels glide over a stretch.
#[derive(Clone)]
pub(crate) struct Bank<const N: usize> {
    re: [f32; N],
    im: [f32; N],
    turn: [f32; N],
    cos: [f32; N],
    sin: [f32; N],
    left: [f32; N],
    right: [f32; N],
}

const LANES: usize = 8;

impl<const N: usize> Bank<N> {
    pub fn new() -> Bank<N> {
        Bank {
            re: [1.0; N],
            im: [0.0; N],
            turn: [0.0; N],
            cos: [1.0; N],
            sin: [0.0; N],
            left: [0.0; N],
            right: [0.0; N],
        }
    }

    /// Starts wave `k` at phase `t` cycles, silent.
    pub fn place(&mut self, k: usize, t: f32) {
        (self.im[k], self.re[k]) = (TAU * t).sin_cos();
        (self.left[k], self.right[k]) = (0.0, 0.0);
    }

    /// Adds the first `count` waves: `turn` their steps in cycles a sample, `left` and `right` the levels they glide
    /// to. Waves at half the sample rate and above are silent.
    pub fn run(
        &mut self,
        count: usize,
        turn: &[f32; N],
        left: &[f32; N],
        right: &[f32; N],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for (l, r) in l.chunks_mut(STEP).zip(r.chunks_mut(STEP)) {
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: the processor has AVX2.
                unsafe { self.stretch_avx2(count, turn, left, right, l, r) };
                continue;
            }
            self.stretch(count, turn, left, right, l, r);
        }
    }

    /// [`Bank::stretch`] with eight waves in one register.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn stretch_avx2(
        &mut self,
        count: usize,
        turn: &[f32; N],
        left: &[f32; N],
        right: &[f32; N],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.stretch(count, turn, left, right, l, r);
    }

    /// [`Bank::run`] for up to [`STEP`] frames.
    #[inline(always)]
    fn stretch(
        &mut self,
        count: usize,
        turn: &[f32; N],
        left: &[f32; N],
        right: &[f32; N],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len();
        let share = 1.0 / n as f32;
        // Each lane adds up by itself until the end: adding across them for every eight waves takes longer than the waves.
        let (mut sum_l, mut sum_r) = ([[0.0f32; LANES]; STEP], [[0.0f32; LANES]; STEP]);
        for at in (0..count.min(N)).step_by(LANES) {
            let end = (at + LANES).min(N);
            let (mut goal_l, mut goal_r) = ([0.0f32; LANES], [0.0f32; LANES]);
            let mut heard = false;
            for (j, k) in (at..end).enumerate() {
                if turn[k] > 0.0 && turn[k] < 0.47 {
                    (goal_l[j], goal_r[j]) = (left[k], right[k]);
                }
                heard |= goal_l[j].abs() + goal_r[j].abs() + self.left[k].abs() + self.right[k].abs() > 2e-6;
                if turn[k] != self.turn[k] {
                    self.turn[k] = turn[k];
                    (self.sin[k], self.cos[k]) = crate::parts::turned(turn[k].clamp(0.0, 0.5));
                }
            }
            if !heard {
                continue;
            }
            let take =
                |x: &[f32; N]| -> [f32; LANES] { std::array::from_fn(|j| if at + j < N { x[at + j] } else { 0.0 }) };
            let (mut re, mut im, cos, sin) = (take(&self.re), take(&self.im), take(&self.cos), take(&self.sin));
            let (mut a, mut b) = (take(&self.left), take(&self.right));
            let up: [f32; LANES] = std::array::from_fn(|j| (goal_l[j] - a[j]) * share);
            let vp: [f32; LANES] = std::array::from_fn(|j| (goal_r[j] - b[j]) * share);
            for (x, y) in sum_l[..n].iter_mut().zip(&mut sum_r) {
                for j in 0..LANES {
                    a[j] += up[j];
                    b[j] += vp[j];
                    x[j] += im[j] * a[j];
                    y[j] += im[j] * b[j];
                    let next = re[j] * cos[j] - im[j] * sin[j];
                    im[j] = re[j] * sin[j] + im[j] * cos[j];
                    re[j] = next;
                }
            }
            for (j, k) in (at..end).enumerate() {
                // Rounding would let the pointers grow or shrink over minutes.
                let fix = 1.5 - 0.5 * (re[j] * re[j] + im[j] * im[j]);
                (self.re[k], self.im[k]) = (re[j] * fix, im[j] * fix);
                (self.left[k], self.right[k]) = (goal_l[j], goal_r[j]);
            }
        }
        for i in 0..n {
            l[i] += sum_l[i].iter().sum::<f32>();
            r[i] += sum_r[i].iter().sum::<f32>();
        }
    }
}

/// The partials of a sound over time.
pub struct Partials {
    /// Its pitch, Hz.
    pub pitch: f32,
    /// Seconds between frames.
    pub hop: f32,
    /// Partials in a frame.
    pub wide: usize,
    pub frames: usize,
    /// Frame by frame, the loudest partial 1.
    pub levels: Vec<f32>,
    /// Each frame's pitch as a multiple of [`Partials::pitch`].
    pub bend: Vec<f32>,
}

/// The longest stretch of a file that is looked at, seconds.
const LONGEST: f32 = 20.0;

/// How alike `x` is to itself `lag` samples on, 0..1.
fn alike(x: &[f32], lag: usize) -> f32 {
    let (a, b) = (&x[..x.len() - lag], &x[lag..]);
    let (mut ab, mut aa, mut bb) = (0.0f32, 1e-9f32, 1e-9f32);
    for (p, q) in a.iter().zip(b) {
        ab += p * q;
        aa += p * p;
        bb += q * q;
    }
    ab / (aa * bb).sqrt()
}

/// The period of a stretch, samples, between two bounds, and how sure it is.
fn period(x: &[f32], from: usize, to: usize) -> Option<(f32, f32)> {
    let to = to.min(x.len() / 2);
    let scores: Vec<f32> = (from..=to).map(|lag| alike(x, lag)).collect();
    let best = scores.iter().copied().fold(0.0, f32::max);
    // The first peak that is nearly the best one: a later one is a multiple of it.
    let at = (1..scores.len().checked_sub(1)?)
        .find(|&k| scores[k] > 0.93 * best && scores[k] >= scores[k - 1] && scores[k] >= scores[k + 1])?;
    let (a, b, c) = (scores[at - 1], scores[at], scores[at + 1]);
    let bow = a - 2.0 * b + c;
    let off = if bow.abs() > 1e-9 { 0.5 * (a - c) / bow } else { 0.0 };
    Some(((from + at) as f32 + off.clamp(-0.5, 0.5), b))
}

impl Partials {
    /// Finds up to `wide` partials of a mono sound. One with no pitch is taken apart into steps of 43 Hz.
    pub fn of(x: &[f32], rate: f32, wide: usize) -> Option<Partials> {
        let x = &x[..x.len().min((LONGEST * rate) as usize)];
        let peak = x.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        if x.len() < 1024 || peak < 1e-4 {
            return None;
        }
        let (low, high) = ((rate / 1500.0) as usize, (rate / 45.0) as usize);
        let look = (high * 2 + 256).min(x.len());
        // The pitch most of the loud places agree on.
        let mut found: Vec<f32> = (0..24)
            .map(|k| k * (x.len() - look) / 24)
            .map(|at| &x[at..at + look])
            .filter(|w| w.iter().fold(0.0f32, |a, b| a.max(b.abs())) > 0.1 * peak)
            .filter_map(|w| period(w, low, high))
            .filter(|p| p.1 > 0.8)
            .map(|p| rate / p.0)
            .collect();
        found.sort_unstable_by(f32::total_cmp);
        let pitched = !found.is_empty();
        let pitch = if pitched { found[found.len() / 2] } else { 43.0 };
        let wide = wide.min((rate * 0.46 / pitch) as usize).max(1);
        let hop = 0.01f32.max(x.len() as f32 / rate / 1500.0);
        let frames = (x.len() as f32 / rate / hop).ceil() as usize;
        let mut levels = vec![0.0f32; frames * wide];
        let mut bend = vec![1.0f32; frames];
        let mut window: Vec<f32> = Vec::new();
        let mut last = 1.0f32;
        for f in 0..frames {
            let centre = (f as f32 * hop * rate) as isize;
            let sample = |i: isize| if i < 0 { 0.0 } else { x.get(i as usize).copied().unwrap_or(0.0) };
            if pitched {
                // The pitch wanders within two semitones of the last frame's.
                let p = rate / (pitch * last);
                let w: Vec<f32> = (0..(p * 3.0) as isize).map(|i| sample(centre - (p * 1.5) as isize + i)).collect();
                if let Some((p, sure)) = period(&w, ((p * 0.9) as usize).max(2), (p * 1.12) as usize) {
                    let b = rate / p / pitch;
                    if sure > 0.8 && (0.5..2.0).contains(&b) {
                        last = b;
                    }
                }
                bend[f] = last;
            }
            let hz = pitch * bend[f];
            // Four periods under a bell: neighbours of a partial fall on its zeros.
            let len = ((4.0 * rate / hz) as usize).clamp(256, 8192);
            window.clear();
            window.extend((0..len).map(|i| {
                let bell = 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / len as f32).cos();
                sample(centre + i as isize - len as isize / 2) * bell
            }));
            for k in 0..wide {
                let w = TAU * hz * (k + 1) as f32 / rate;
                if w >= PI {
                    break;
                }
                let (sin, cos) = w.sin_cos();
                let (mut re, mut im, mut a, mut b) = (1.0f32, 0.0f32, 0.0f32, 0.0f32);
                for s in &window {
                    a += s * re;
                    b += s * im;
                    (re, im) = (re * cos - im * sin, re * sin + im * cos);
                }
                levels[f * wide + k] = 4.0 * a.hypot(b) / len as f32;
            }
        }
        let most = levels.iter().copied().fold(1e-9, f32::max);
        levels.iter_mut().for_each(|x| *x /= most);
        Some(Partials { pitch, hop, wide, frames, levels, bend })
    }

    pub fn load(path: &str, wide: usize) -> Option<Partials> {
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        let (x, rate) = read_mono(Path::new(path))?;
        Partials::of(&x, rate, wide)
    }

    pub fn seconds(&self) -> f32 {
        self.frames.saturating_sub(1) as f32 * self.hop
    }

    /// The levels `at` seconds in, into `to`, and the pitch's bend there.
    pub fn at(&self, at: f32, to: &mut [f32]) -> f32 {
        let x = (at / self.hop).clamp(0.0, self.frames.saturating_sub(1) as f32);
        let (i, f) = (x as usize, x.fract());
        let j = (i + 1).min(self.frames - 1);
        let n = self.wide.min(to.len());
        let (a, b) = (&self.levels[i * self.wide..][..n], &self.levels[j * self.wide..][..n]);
        for ((to, a), b) in to.iter_mut().zip(a).zip(b) {
            *to = a + (b - a) * f;
        }
        to[n..].fill(0.0);
        self.bend[i] + (self.bend[j] - self.bend[i]) * f
    }
}

fn read_mono(path: &Path) -> Option<(Vec<f32>, f32)> {
    crate::deep::audio(path)
}

#[allow(clippy::assertions_on_constants)]
const _: () = assert!(STEP >= LANES);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_banks_waves_keep_their_pitch_and_level() {
        let mut bank = Bank::<16>::new();
        (0..16).for_each(|k| bank.place(k, 0.0));
        let (mut turn, mut level) = ([0.0f32; 16], [0.0f32; 16]);
        (turn[0], level[0], turn[9], level[9]) = (0.01, 0.5, 0.6, 1.0);
        let mut out = vec![0.0f32; 44100 * 4];
        let mut other = out.clone();
        for (l, r) in out.chunks_mut(32).zip(other.chunks_mut(32)) {
            bank.run(16, &turn, &level, &level, l, r);
        }
        let end = &out[out.len() - 4410..];
        let peak = end.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((peak - 0.5).abs() < 0.005, "{peak}");
        assert_eq!(end.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count(), 44);
    }

    #[test]
    fn a_sounds_partials_are_found() {
        let rate = 44100.0;
        // A slightly rising 196 Hz with partials at 1, a half and a tenth, the second one dying.
        let mut t = 0.0f32;
        let x: Vec<f32> = (0..44100)
            .map(|i| {
                let s = i as f32 / rate;
                t += 196.0 * (1.0 + 0.03 * s) / rate;
                0.6 * ((TAU * t).sin() + 0.5 * (-3.0 * s).exp() * (2.0 * TAU * t).sin() + 0.1 * (5.0 * TAU * t).sin())
            })
            .collect();
        let p = Partials::of(&x, rate, 128).unwrap();
        assert!((p.pitch / 199.0 - 1.0).abs() < 0.02, "{}", p.pitch);
        let mut l = [0.0; 128];
        let bend = p.at(0.9, &mut l);
        assert!((p.pitch * bend / (196.0 * 1.027) - 1.0).abs() < 0.004, "{}", p.pitch * bend);
        assert!(
            l[0] > 0.9 && (0.02..0.06).contains(&l[1]) && l[2] < 0.01 && (0.08..0.12).contains(&l[4]),
            "{:?}",
            &l[..6]
        );
        assert!(Partials::of(&[0.0; 4000], rate, 128).is_none());
    }
}
