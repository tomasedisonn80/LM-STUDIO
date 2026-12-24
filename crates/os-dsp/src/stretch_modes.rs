// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The stretch methods that work on a whole sample before it plays, each tuned for one kind of sound. The manual says
//! what each of FL Studio's methods is for (chansettings_sampler.htm, "Time stretching"); how these do it is Lemon
//! Studio's own design on top of Signalsmith Stretch:
//!
//! - [`Method::Mix`]: the general stretcher, for anything.
//! - [`Method::Voice`] and [`Method::Speech`]: shorter windows, which follow a single voice more closely, and formants
//!   that stay where they are when the pitch moves. Speech uses the shortest.
//! - [`Method::Drums`]: every hit's attack is copied as it is and only what rings after it is stretched, so hits stay
//!   sharp. A pitch shift resamples, as tuning a drum does.
//! - [`Method::SliceStretch`]: the hits are cut apart and each slice is stretched by itself.
//! - [`Method::SliceMap`]: the slices only move; none is stretched. They leave gaps when the sample gets longer and
//!   are cut short when it gets shorter.

use signalsmith_stretch::Stretch;

use crate::resample::{self, Quality};
use crate::stretch::{whole, whole_with};
use crate::transients;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Method {
    Mix,
    Voice,
    Speech,
    Drums,
    SliceStretch,
    SliceMap,
}

impl Method {
    /// What plays the stretch method a project stores (event 215 int 27, `os_model::stretch_mode`; spec:
    /// audio/time-stretch.md "Fields"): e3 and e2 generic are the general method, the mono ones the voice, e2
    /// transient the drums. `None` for Auto and values not known, which go by the sound ([`guess`]).
    pub fn of_file(mode: i32) -> Option<Method> {
        match mode {
            1 | 6 => Some(Method::Mix),
            2 | 8 => Some(Method::Voice),
            3 => Some(Method::SliceStretch),
            4 => Some(Method::SliceMap),
            7 => Some(Method::Drums),
            9 => Some(Method::Speech),
            // The realtime methods' whole copies (one per key) are the general method's.
            -2..=0 => Some(Method::Mix),
            _ => None,
        }
    }
}

/// How much of a hit is copied unchanged, and the fades where pieces meet, in seconds.
const ATTACK_S: f64 = 0.03;
const JOIN_S: f64 = 0.008;
const EDGE_S: f64 = 0.002;

/// Stretches a stereo sample to `frames` frames with its pitch multiplied by `transpose`.
pub fn whole_as(method: Method, left: &[f32], right: &[f32], rate: u32, frames: usize, transpose: f64) -> (Vec<f32>, Vec<f32>) {
    let n = left.len().min(right.len());
    let (left, right) = (&left[..n], &right[..n]);
    if n == 0 || frames == 0 {
        return (vec![0.0; frames], vec![0.0; frames]);
    }
    match method {
        Method::Mix => whole(left, right, rate, frames, transpose),
        Method::Voice => voice(left, right, rate, frames, transpose, 0.08),
        Method::Speech => voice(left, right, rate, frames, transpose, 0.05),
        Method::Drums | Method::SliceStretch | Method::SliceMap => {
            if (transpose - 1.0).abs() > 1e-6 {
                let (l, r) = pitched(left, right, transpose);
                sliced(method, &l, &r, rate, frames)
            } else {
                sliced(method, left, right, rate, frames)
            }
        }
    }
}

fn voice(left: &[f32], right: &[f32], rate: u32, frames: usize, transpose: f64, window_s: f64) -> (Vec<f32>, Vec<f32>) {
    let block = ((f64::from(rate.max(1)) * window_s) as usize).max(16);
    let formant = ((transpose - 1.0).abs() > 1e-6).then_some(1.0);
    whole_with(Stretch::new(2, block, block / 5), left, right, frames, transpose, formant)
}

/// `transpose` times as fast: the pitch and the length move together, and a hit keeps its shape.
fn pitched(left: &[f32], right: &[f32], transpose: f64) -> (Vec<f32>, Vec<f32>) {
    let n = ((left.len() as f64 / transpose).round() as usize).max(1);
    (0..n).map(|i| resample::read(left, right, i as f64 * transpose, transpose, Quality::default())).unzip()
}

fn sliced(method: Method, left: &[f32], right: &[f32], rate: u32, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let n = left.len();
    let seconds = |s: f64| (f64::from(rate) * s).round() as usize;
    let (attack, join, edge) = (seconds(ATTACK_S), seconds(JOIN_S).max(1), seconds(EDGE_S).max(1));
    // A slice starts just before its hit, so the fade into it is over when the hit comes.
    let mut starts = transients::detect(left, right, rate, transients::AUTO_DB[2]);
    for s in &mut starts {
        *s = s.saturating_sub(edge);
    }
    starts.dedup();
    let ratio = frames as f64 / n as f64;
    // The hit itself, not the start of the fade, goes where the time map puts it.
    let place = |s: usize| if s == 0 { 0 } else { (((s + edge) as f64 * ratio).round() as usize).saturating_sub(edge).min(frames) };
    let mut out = [vec![0.0f32; frames], vec![0.0f32; frames]];
    for (i, &from) in starts.iter().enumerate() {
        let to = starts.get(i + 1).copied().unwrap_or(n);
        let (at, end) = (place(from), starts.get(i + 1).map_or(frames, |&s| place(s)));
        if end <= at {
            continue;
        }
        // Runs on under the next slice's fade in.
        let len = (end - at + edge).min(frames - at);
        if len == 0 || to <= from {
            continue;
        }
        let input = [&left[from..to], &right[from..to]];
        let piece = match method {
            Method::SliceMap => input.map(|c| copied(c, len, edge)),
            Method::SliceStretch => {
                let (l, r) = whole(input[0], input[1], rate, len, 1.0);
                [l, r]
            }
            _ => ringing(input, len, rate, attack, join, edge),
        };
        let fade_in = if i == 0 { 0 } else { edge.min(len) };
        let next = end < frames;
        for (dest, piece) in out.iter_mut().zip(&piece) {
            for (k, &v) in piece.iter().enumerate() {
                let up = if k < fade_in { (k as f32 + 0.5) / fade_in as f32 } else { 1.0 };
                let past = (at + k + 1).saturating_sub(end);
                let down = if next && past > 0 { 1.0 - (past as f32 - 0.5) / edge as f32 } else { 1.0 };
                dest[at + k] += v * up * down.max(0.0);
            }
        }
    }
    let [l, r] = out;
    (l, r)
}

/// The first `len` frames of `c`, faded out where the slice stops short of its end or runs out.
fn copied(c: &[f32], len: usize, edge: usize) -> Vec<f32> {
    let have = c.len().min(len);
    let mut v = c[..have].to_vec();
    let fade = edge.min(have);
    if have < len {
        for (k, x) in v[have - fade..].iter_mut().enumerate() {
            *x *= 1.0 - (k as f32 + 0.5) / fade as f32;
        }
    }
    v.resize(len, 0.0);
    v
}

/// A hit: its attack as it is, then what follows it stretched to fill `len` frames.
fn ringing(c: [&[f32]; 2], len: usize, rate: u32, attack: usize, join: usize, edge: usize) -> [Vec<f32>; 2] {
    let n = c[0].len();
    if len == n {
        return c.map(<[f32]>::to_vec);
    }
    let head = attack.min(n / 2).min(len / 2);
    let join = join.min(head);
    if head == 0 || n - head < join.max(1) {
        return c.map(|c| copied(c, len, edge));
    }
    // The tail starts `join` frames before the copied attack ends and takes over across them.
    let start = head - join;
    let (l, r) = whole(&c[0][start..], &c[1][start..], rate, len - start, 1.0);
    let mut out = c.map(|c| c[..head].to_vec());
    for (dest, tail) in out.iter_mut().zip([l, r]) {
        for k in 0..join {
            let w = (k as f32 + 0.5) / join as f32;
            dest[start + k] += (tail[k] - dest[start + k]) * w;
        }
        dest.extend_from_slice(&tail[join..]);
    }
    out
}

/// What "Auto" stretches a sample with, from up to 12 s of it: drums when it is mostly hits that die away, a voice
/// when nearly all of it is one pitch at a time, else the general method.
pub fn guess(left: &[f32], right: &[f32], rate: u32) -> Method {
    let n = left.len().min(right.len()).min(rate as usize * 12);
    let (left, right) = (&left[..n], &right[..n]);
    if rate == 0 || n < rate as usize / 4 {
        return Method::Mix;
    }
    let level = |a: usize, b: usize| {
        let e: f64 = left[a..b].iter().chain(&right[a..b]).map(|&v| f64::from(v).powi(2)).sum();
        10.0 * (e / (2 * (b - a).max(1)) as f64 + 1e-12).log10()
    };
    // The fall from the hit to the last quarter of its slice, for slices long enough to tell.
    let mut starts = transients::detect(left, right, rate, transients::AUTO_DB[1]);
    starts.push(n);
    let ms = rate as usize / 1000;
    let mut falls: Vec<f64> = starts.windows(2).filter(|w| w[1] - w[0] >= 80 * ms).map(|w| {
        let len = w[1] - w[0];
        level(w[0], w[0] + 30 * ms) - level(w[1] - len / 4, w[1])
    }).collect();
    falls.sort_by(f64::total_cmp);
    if falls.len() >= 4 && falls.len() as f64 >= n as f64 / f64::from(rate) && falls[falls.len() / 2] > 15.0 {
        return Method::Drums;
    }
    let stride = (rate / 11_025).max(1) as usize;
    let mono: Vec<f32> = left.chunks_exact(stride).zip(right.chunks_exact(stride))
        .map(|(l, r)| l.iter().chain(r).sum::<f32>() / (2 * stride) as f32)
        .collect();
    let low = rate / stride as u32;
    let frame = (low as usize * 46 / 1000).max(8);
    let (mut loud, mut pitched) = (0, 0);
    for f in mono.chunks_exact(frame) {
        if f.iter().map(|v| v * v).sum::<f32>() / frame as f32 > 1e-4 {
            loud += 1;
            pitched += usize::from(crate::pitch::yin(f, low).is_some());
        }
    }
    if loud >= 8 && pitched * 10 >= loud * 7 { Method::Voice } else { Method::Mix }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 44100;

    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / 8_388_608.0 - 1.0
    }

    /// A hit every quarter of a second: a burst of noise over a falling 180 Hz tone.
    fn drums(hits: usize) -> Vec<f32> {
        let mut seed = 7;
        (0..hits * RATE as usize / 4).map(|i| {
            let t = (i % (RATE as usize / 4)) as f64 / f64::from(RATE);
            (0.5 * (TAU * 180.0 * t).sin() * (-t * 25.0).exp()) as f32 + 0.4 * noise(&mut seed) * (-t * 60.0).exp() as f32
        }).collect()
    }

    /// A pulse train through one resonance: a pitch with a formant that does not depend on it.
    fn vowel(hz: f64, formant: f64, secs: f64) -> Vec<f32> {
        let n = (secs * f64::from(RATE)) as usize;
        let mut out = vec![0.0f32; n];
        for h in 1..=(8000.0 / hz) as usize {
            let f = h as f64 * hz;
            let gain = (-((f - formant) / 250.0).powi(2) / 2.0).exp() + 0.02;
            for (i, v) in out.iter_mut().enumerate() {
                *v += (0.2 * gain * (TAU * f * i as f64 / f64::from(RATE)).sin()) as f32;
            }
        }
        out
    }

    fn band(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / x.len() as f64).cos();
            let p = TAU * hz * i as f64 / f64::from(RATE);
            re += w * f64::from(v) * p.cos();
            im += w * f64::from(v) * p.sin();
        }
        re.hypot(im)
    }

    /// The centre of the spectrum's energy across the harmonics of `hz`.
    fn centre(x: &[f32], hz: f64) -> f64 {
        let (mut sum, mut at) = (0.0, 0.0);
        for h in 1..=(4000.0 / hz) as usize {
            let e = band(x, h as f64 * hz).powi(2);
            sum += e;
            at += e * h as f64 * hz;
        }
        at / sum
    }

    /// Share of a hit's energy that comes in the 10 ms before it: what a stretcher smears ahead of an attack.
    fn before_hits(x: &[f32], spacing: usize) -> f64 {
        let e = |a: usize, b: usize| x[a..b].iter().map(|&v| f64::from(v).powi(2)).sum::<f64>();
        let ms = RATE as usize / 1000;
        (1..x.len() / spacing).map(|h| e(h * spacing - 12 * ms, h * spacing - 2 * ms) / e(h * spacing, h * spacing + 10 * ms)).sum::<f64>()
            / (x.len() / spacing - 1) as f64
    }

    #[test]
    fn every_method_gives_the_length_asked_for() {
        let s = drums(4);
        for m in [Method::Mix, Method::Voice, Method::Speech, Method::Drums, Method::SliceStretch, Method::SliceMap] {
            for (n, frames, t) in [(s.len(), 70_000, 1.0), (s.len(), 20_000, 1.5), (300, 1200, 1.0), (1, 5, 1.0), (s.len(), 0, 1.0), (0, 9, 1.0)] {
                let (l, r) = whole_as(m, &s[..n], &s[..n], RATE, frames, t);
                assert_eq!((l.len(), r.len()), (frames, frames), "{m:?}");
                assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 3.0), "{m:?} {n} to {frames}");
            }
        }
    }

    #[test]
    fn drums_keep_their_attacks_where_the_general_method_smears_them() {
        let s = drums(8);
        let spacing = RATE as usize * 3 / 8;
        let frames = spacing * 8;
        let (mix, _) = whole_as(Method::Mix, &s, &s, RATE, frames, 1.0);
        for m in [Method::Drums, Method::SliceMap] {
            let (out, _) = whole_as(m, &s, &s, RATE, frames, 1.0);
            assert!(before_hits(&out, spacing) < 0.01, "{m:?}: {}", before_hits(&out, spacing));
            assert!(before_hits(&out, spacing) * 4.0 < before_hits(&mix, spacing), "mix {}", before_hits(&mix, spacing));
            // The attack itself is the sample's own, to within the rounding of where it goes.
            let at = 3 * spacing;
            let from = 3 * (RATE as usize / 4);
            let off = (0..5).map(|d| (100..1000).map(|i| (out[at + i + d - 2] - s[from + i]).abs()).fold(0.0f32, f32::max)).fold(1.0, f32::min);
            assert!(off < 0.01, "{m:?}: {off}");
        }
    }

    #[test]
    fn drums_ring_on_where_slice_map_leaves_a_gap() {
        let tone: Vec<f32> = drums(8).iter().enumerate().map(|(i, v)| v + (0.1 * (TAU * 220.0 * i as f64 / f64::from(RATE)).sin()) as f32).collect();
        let spacing = RATE as usize / 2;
        let end = |m| {
            let (o, _) = whole_as(m, &tone, &tone, RATE, spacing * 8, 1.0);
            (o[4 * spacing - 6000..4 * spacing - 2000].iter().map(|v| v * v).sum::<f32>() / 4000.0).sqrt()
        };
        assert!(end(Method::Drums) > 0.04, "{}", end(Method::Drums));
        assert!(end(Method::SliceMap) < 0.001, "{}", end(Method::SliceMap));
    }

    #[test]
    fn a_voice_keeps_its_formant_when_its_pitch_moves() {
        let s = vowel(150.0, 1200.0, 1.0);
        let up = 1.5;
        let mid = |x: &[f32]| x[12_000..32_000].to_vec();
        let (voice, _) = whole_as(Method::Voice, &s, &s, RATE, s.len(), up);
        let (mix, _) = whole_as(Method::Mix, &s, &s, RATE, s.len(), up);
        let (dry, voice, mix) = (centre(&mid(&s), 150.0), centre(&mid(&voice), 225.0), centre(&mid(&mix), 225.0));
        assert!((voice / dry - 1.0).abs() < 0.12, "voice {voice} Hz, was {dry}");
        assert!(mix / dry > 1.35, "the general method moves it: {mix}");
    }

    #[test]
    fn auto_tells_drums_voices_and_mixes_apart() {
        let d = drums(12);
        assert_eq!(guess(&d, &d, RATE), Method::Drums);
        let v = vowel(150.0, 900.0, 3.0);
        assert_eq!(guess(&v, &v, RATE), Method::Voice);
        // Three notes no low pitch explains, over noise.
        let mut seed = 3;
        let m: Vec<f32> = (0..3 * RATE as usize).map(|i| {
            let t = i as f64 / f64::from(RATE);
            [233.1, 311.7, 415.3, 587.9].iter().map(|f| 0.12 * (TAU * f * t).sin()).sum::<f64>() as f32 + 0.1 * noise(&mut seed)
        }).collect();
        assert_eq!(guess(&m, &m, RATE), Method::Mix);
    }
}
