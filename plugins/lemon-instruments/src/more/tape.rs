// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A sound file held for the instruments that play one, and the sounds they start with.

use std::path::Path;

use crate::def::Line;
use crate::parts::{saw, semitones, sine, Noise, Phase, Pole, Svf, Tuned};
use crate::state;

/// A sound, and the places in it where something starts.
pub struct Tape {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f32,
    /// The file's own markers, the first at 0; empty when it has none.
    pub marks: Vec<u32>,
    /// The places the sound jumps up in level: few, more and many of them.
    pub jumps: [Vec<u32>; 3],
    /// Its beats, from the file or guessed from its length.
    pub beats: f32,
}

/// The rises that count as a new sound, dB in 5 ms.
const RISES: [f32; 3] = [12.0, 8.0, 5.0];

/// The longest file taken: twenty minutes at 48 kHz.
const MOST: usize = 48000 * 1200;

impl Tape {
    pub fn read(path: &str) -> Option<Tape> {
        let path = Path::new(path.trim());
        let s = os_engine::sample::load_shared(path).ok()?;
        if s.frames() == 0 || s.frames() > MOST {
            return None;
        }
        let (l, r) = s.to_stereo_f32();
        let info = std::fs::read(path).map(|b| lemon_slicer::slicing::wav_info(&b)).unwrap_or_default();
        let marks = lemon_slicer::slicing::builtin(&info, l.len()).iter().map(|s| s.start).collect();
        Some(Tape::new(l, r, s.rate as f32, marks, info.beats))
    }

    pub fn new(l: Vec<f32>, r: Vec<f32>, rate: f32, marks: Vec<u32>, beats: Option<f32>) -> Tape {
        let jumps = RISES.map(|db| {
            let mut at = os_dsp::transients::detect(&l, &r, rate as u32, db);
            os_dsp::transients::zero_cross(&mut at, &l, &r, rate as u32);
            at.dedup();
            at.into_iter().map(|x| x as u32).collect()
        });
        let beats = beats.unwrap_or_else(|| os_dsp::transients::guess_tempo(l.len(), rate as u32).0);
        Tape { l, r, rate, marks, jumps, beats }
    }

    pub fn len(&self) -> usize {
        self.l.len()
    }

    /// The sound at a place between two frames, by a cubic; silence outside.
    #[inline]
    pub fn at(&self, at: f64) -> (f32, f32) {
        let i = at.floor();
        let f = (at - i) as f32;
        let i = i as i64;
        if i < -2 || i > self.l.len() as i64 + 1 {
            return (0.0, 0.0);
        }
        let read = |x: &[f32]| {
            let p = |k: i64| usize::try_from(i + k).ok().and_then(|k| x.get(k)).copied().unwrap_or(0.0);
            let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
            b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)))
        };
        (read(&self.l), read(&self.r))
    }
}

/// The line of an editor that names the file, for an instrument with `SIZE` settings.
pub const fn file_line<const SIZE: usize>() -> Line {
    Line { id: crate::def::FILE, heading: "SAMPLE", show: shown::<SIZE>, edit: |b, t| state::with_text(b, SIZE, t) }
}

pub fn shown<const SIZE: usize>(b: &[u8]) -> (String, String) {
    let text = state::text(b, SIZE).lines().next().unwrap_or_default().trim();
    let status = if text.is_empty() {
        "Its own sound plays. Click to choose a file, or drop one here"
    } else if Path::new(text).is_file() {
        "Click to choose another file, or drop one here"
    } else {
        "This file is not there"
    };
    (text.into(), status.into())
}

const RATE: f32 = 44100.0;

fn made(l: Vec<f32>, r: Vec<f32>, marks: Vec<u32>, beats: f32) -> Tape {
    Tape::new(l, r, RATE, marks, Some(beats))
}

/// Two bars of drums at 120 BPM.
pub fn loop_of_drums() -> Tape {
    let step = (RATE * 0.125) as usize;
    let mut x = vec![0.0f32; step * 32];
    let mut noise = Noise::new(5);
    let kicks = [0, 7, 10, 16, 22, 26];
    let snares = [4, 12, 20, 28, 31];
    for s in 0..32 {
        let mut add = |seconds: f32, f: &mut dyn FnMut(f32) -> f32| {
            for (i, x) in x[s * step..].iter_mut().take((seconds * RATE) as usize).enumerate() {
                *x += f(i as f32 / RATE);
            }
        };
        if kicks.contains(&s) {
            let mut p = Phase(0.0);
            add(0.24, &mut |t| sine(p.step((48.0 + 190.0 * (-t * 38.0).exp()) / RATE)) * (-t * 11.0).exp() * 0.85);
        }
        if snares.contains(&s) {
            let g = if s == 31 { 0.3 } else { 0.5 };
            let mut low = Pole::default();
            add(0.2, &mut |t| {
                let n = noise.next();
                g * ((n - 0.6 * low.step(n, 0.12)) * (-t * 22.0).exp() + sine(t * 196.0) * (-t * 30.0).exp())
            });
        }
        let open = s % 16 == 14;
        let mut low = Pole::default();
        add(0.12, &mut |t| {
            let n = noise.next();
            (n - low.step(n, 0.7)) * (-t * if open { 18.0 } else { 90.0 }).exp() * if s % 2 == 0 { 0.4 } else { 0.22 }
        });
    }
    made(x.clone(), x, (0..16).map(|k| (k * 2 * step) as u32).collect(), 8.0)
}

/// Four seconds of a moving chord on C5, which goes round without a seam.
pub fn chord() -> Tape {
    let n = (RATE * 4.0) as usize;
    let side = |k: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; n];
        for (v, key) in [0.0f32, 7.0, 12.0, 16.0, 24.0].into_iter().enumerate() {
            // A whole number of cycles in the four seconds.
            let hz = (261.63 * semitones(key) * 4.0 + (v as f32 - 2.0) * if k == 0 { 1.0 } else { -1.0 }).round() / 4.0;
            for m in 1..=8usize {
                let level = 0.16 / m as f32 / (1.0 + v as f32 * 0.3);
                for (i, x) in out.iter_mut().enumerate() {
                    let t = i as f64 / f64::from(RATE);
                    let slow = 0.55 + 0.45 * sine((t * 0.25 * ((m + v) % 3 + 1) as f64 + 0.13 * m as f64).fract() as f32);
                    *x += sine((t * f64::from(hz) * m as f64).fract() as f32) * level * slow;
                }
            }
        }
        out
    };
    made(side(0), side(1), Vec::new(), 8.0)
}

/// A second and a half of a voice that opens from "oh" to "ah" over a buzz, for scratching.
pub fn shout() -> Tape {
    let n = (RATE * 1.2) as usize;
    let mut p = Phase(0.0);
    let mut f = [Svf::default(); 3];
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let step = 175.0 * semitones(3.0 * (1.0 - (t * 6.0).min(1.0)) - 4.0 * t) / RATE;
            let y = saw(p.step(step), step);
            let open = (t * 4.0).min(1.0);
            let hz = [400.0 + 330.0 * open, 760.0 + 400.0 * open, 2500.0];
            let sum: f32 = f.iter_mut().zip(hz).zip([1.0, 0.8, 0.35]).map(|((f, hz), g)| f.step(y, &Tuned::new(hz, 0.93, RATE)).1 * g).sum();
            sum * 0.32 * (t * 60.0).min(1.0) * ((1.0 - t) * 5.0).min(1.0)
        })
        .collect();
    made(x.clone(), x, Vec::new(), 2.0)
}

/// The first word of a file's state that names a sound file.
pub fn sound_file(words: &[String]) -> String {
    const ENDS: [&str; 9] = [".wav", ".mp3", ".ogg", ".flac", ".aif", ".aiff", ".wv", ".m4a", ".speech"];
    words.iter().find(|w| ENDS.iter().any(|e| w.to_ascii_lowercase().ends_with(e))).map(|w| w.trim().to_string()).unwrap_or_default()
}

/// A clap: three quick bursts of noise and a longer one.
pub fn clap() -> Tape {
    let mut noise = Noise::new(9);
    let mut f = Svf::default();
    let x: Vec<f32> = (0..(RATE * 0.35) as usize)
        .map(|i| {
            let t = i as f32 / RATE;
            let k = (t / 0.011).floor().min(3.0);
            let e = (-(t - k * 0.011) * if k < 3.0 { 260.0 } else { 26.0 }).exp();
            f.step(noise.next(), &Tuned::new(1300.0, 0.6, RATE)).1 * e * 0.9
        })
        .collect();
    made(x.clone(), x, Vec::new(), 1.0)
}
