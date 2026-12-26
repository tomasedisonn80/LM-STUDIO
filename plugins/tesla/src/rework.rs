// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Tools that take a sample apart along its beats, regions or loop: the Claw machine, Tune loop, Lossy normalize and
//! the files Export regions writes. What each control is for comes from FL Studio's public manual; the numbers behind
//! them are Lemon Studio's.

use std::io;
use std::path::{Path, PathBuf};

use crate::sample::Sample;
use crate::spectrum::Fft;
use crate::wav::{self, Depth};

/// Claw machine's Period: beats and name (the piano roll's Claw machine has the same).
pub const PERIODS: [(f64, &str); 5] = [(1.0, "BEAT"), (2.0, "2 BEATS"), (4.0, "4 BEATS"), (8.0, "8 BEATS"), (16.0, "16 BEATS")];
/// Trash every: the k-th of n parts of each period.
pub const TRASH: [(usize, usize); 9] = [(1, 4), (2, 4), (3, 4), (4, 4), (1, 3), (2, 3), (3, 3), (1, 2), (2, 2)];

/// Claw machine... settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Claw {
    /// Index into [`PERIODS`].
    pub period: usize,
    /// Index into [`TRASH`].
    pub trash: usize,
    /// Cuts move to a marker or a region's edge near them.
    pub snap: bool,
    /// How much of the gap the rest is stretched over, 0 to 1.
    pub amount: f32,
    /// Stretching keeps the pitch (off: resampled, the pitch falls).
    pub keep_pitch: bool,
}

impl Default for Claw {
    fn default() -> Self {
        Claw { period: 2, trash: 3, snap: false, amount: 0.0, keep_pitch: true }
    }
}

/// A kept part of the range: its frames in the sample (`from..to`) and in the result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    pub from: usize,
    pub to: usize,
    pub at: usize,
    pub len: usize,
}

impl Claw {
    /// The parts of `a..=b` that stay, with periods counted from the first downbeat at tempo `bpm`.
    pub fn parts(&self, s: &Sample, a: usize, b: usize, bpm: f64) -> Vec<Kept> {
        let end = b + 1;
        let p = PERIODS[self.period.min(PERIODS.len() - 1)].0 * 60.0 / bpm.max(1.0) * f64::from(s.rate);
        let (k, n) = TRASH[self.trash.min(TRASH.len() - 1)];
        let w = p / n as f64;
        let edges: Vec<usize> = s.cues.iter().flat_map(|c| [Some(c.pos), c.len.map(|l| c.pos + l)]).flatten().collect();
        let snap = |x: f64| {
            let near = edges.iter().copied().min_by(|p, q| (*p as f64 - x).abs().total_cmp(&(*q as f64 - x).abs()));
            near.filter(|&e| self.snap && (e as f64 - x).abs() <= w / 2.0).unwrap_or(x.round().max(0.0) as usize)
        };
        let origin = s.downbeat as f64;
        let mut kept = Vec::new();
        let (mut from, mut at) = (a, 0);
        let mut q = ((a as f64 - origin) / p).floor();
        while from < end {
            let cut = origin + q * p + w * (k - 1) as f64;
            let cut = (snap(cut).clamp(from, end), snap(cut + w).clamp(from, end));
            let len = cut.0 - from;
            if len > 0 {
                let ratio = 1.0 + f64::from(self.amount.clamp(0.0, 1.0)) / (n - 1) as f64;
                // The last part has no gap after it to fill when the range ends first.
                let out = if cut.1 > cut.0 { (len as f64 * ratio).round() as usize } else { len };
                kept.push(Kept { from, to: cut.0, at, len: out });
                at += out;
            }
            if cut.1 >= end {
                break;
            }
            from = cut.1.max(from);
            q += 1.0;
        }
        kept
    }
}

/// The audio of `parts` one after another, each start crossfaded over `fade` frames with what followed the part before.
pub fn claw(s: &Sample, parts: &[Kept], keep_pitch: bool, fade: usize) -> Vec<Vec<f32>> {
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); s.channels()];
    for (i, p) in parts.iter().enumerate() {
        let l = &s.ch[0][p.from..p.to];
        let r = s.ch.get(1).map_or(l, |c| &c[p.from..p.to]);
        let part = if p.len == p.to - p.from {
            [l.to_vec(), r.to_vec()]
        } else if keep_pitch {
            let (l, r) = os_dsp::stretch::whole(l, r, s.rate, p.len, 1.0);
            [l, r]
        } else {
            [l, r].map(|x| (0..p.len).map(|j| read(x, j as f64 * x.len() as f64 / p.len as f64)).collect())
        };
        for ((o, src), part) in out.iter_mut().zip(&s.ch).zip(part) {
            let start = o.len();
            o.extend_from_slice(&part);
            if let Some(before) = i.checked_sub(1).map(|i| parts[i].to) {
                let k = fade.min(part.len() / 2).min(src.len() - before);
                for j in 0..k {
                    let t = (j as f32 + 0.5) / k as f32;
                    o[start + j] = part[j] * t + src[before + j] * (1.0 - t);
                }
            }
        }
    }
    out
}

fn read(x: &[f32], at: f64) -> f32 {
    let i = at as usize;
    let f = (at - i as f64) as f32;
    let v = |i: usize| x[i.min(x.len() - 1)];
    v(i) * (1.0 - f) + v(i + 1) * f
}

/// Tune loop... settings, each as its knob has it (−1 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopTune {
    /// The crossfade's length: none to half the loop.
    pub fade: f32,
    pub tension: f32,
    /// Lengths snap to this many pitch periods (0 to 16).
    pub snap: f32,
    /// How many echoes the blur has (0 to 16).
    pub blur: f32,
    pub scale: f32,
    /// The loop's level, silent to twice as loud.
    pub amp: f32,
}

impl Default for LoopTune {
    fn default() -> Self {
        LoopTune { fade: -0.8, tension: 0.0, snap: -0.875, blur: -1.0, scale: 0.0, amp: 0.0 }
    }
}

impl LoopTune {
    pub fn share(&self) -> f64 {
        f64::from(self.fade + 1.0) / 4.0
    }

    pub fn periods(&self) -> usize {
        ((self.snap + 1.0) * 8.0).round() as usize
    }

    pub fn order(&self) -> usize {
        ((self.blur + 1.0) * 8.0).round() as usize
    }

    pub fn gain(&self) -> f32 {
        self.amp + 1.0
    }
}

/// The loop `a..=b` smoothed: its last part fades into what leads up to its start, then the blur mixes the loop with
/// echoes of itself that run around the loop. Returns the loop's first frame, which moves later when there is too little
/// audio before it for the crossfade, and the new audio from there to `b`.
pub fn tune_loop(s: &Sample, a: usize, b: usize, t: &LoopTune) -> (usize, Vec<Vec<f32>>) {
    let n = b + 1 - a;
    let mono: Vec<f32> = (a..=b).take(8192).map(|i| s.ch.iter().map(|c| c[i]).sum::<f32>() / s.channels() as f32).collect();
    let period = os_dsp::pitch::yin(&mono, s.rate).map(|hz| f64::from(s.rate) / hz);
    let snap = |x: f64| match period.map(|p| p * t.periods() as f64).filter(|&p| p > 0.0) {
        Some(p) => (x / p).round() * p,
        None => x,
    };
    let fade = (snap(n as f64 * t.share()).round() as usize).min(n / 2);
    let start = a.max(fade);
    let n = b + 1 - start;
    let bend = 4f64.powf(f64::from(t.tension));
    let ch = s.ch.iter().map(|c| {
        let mut x = c[start..=b].to_vec();
        for j in 0..fade {
            let w = ((j as f64 + 0.5) / fade as f64).powf(bend) as f32;
            let i = n - fade + j;
            x[i] = x[i] * (1.0 - w) + c[start - fade + j] * w;
        }
        let order = t.order();
        if order > 0 {
            // Half the loop's length on either side, shared out between the echoes.
            let step = snap(n as f64 / (2 * order + 1) as f64).max(1.0);
            let power = 4f64.powf(f64::from(t.scale));
            let weights: Vec<f32> = (0..=order).map(|k| (1.0 - k as f64 / (order + 1) as f64).powf(power) as f32).collect();
            let level = |x: &[f32]| (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
            let mut y = vec![0f32; n];
            for (k, w) in weights.iter().enumerate() {
                let d = (step * k as f64).round() as usize % n;
                for (i, v) in y.iter_mut().enumerate() {
                    *v += w * if k == 0 { x[i] } else { x[(i + d) % n] + x[(i + n - d) % n] };
                }
            }
            let (was, now) = (level(&x), level(&y));
            let g = if now > 1e-9 { (was / now) as f32 } else { 0.0 };
            x = y.iter().map(|v| v * g).collect();
        }
        x.iter().map(|v| v * t.gain()).collect()
    }).collect();
    (start, ch)
}

/// Lossy normalize over `a..=b`: every partial's phase is turned by the angle that lowers the peak most (all channels
/// alike), then the peak is brought to full scale. The angle in degrees.
pub fn lossy_normalize(s: &mut Sample, a: usize, b: usize) -> f64 {
    let n = b + 1 - a;
    // The signal a quarter turn behind, by one transform over the range with silence after it.
    let size = (n + n / 8 + 64).next_power_of_two();
    let fft = Fft::new(size);
    let turned: Vec<Vec<f32>> = s.ch.iter().map(|c| {
        let mut re = c[a..=b].to_vec();
        re.resize(size, 0.0);
        let mut im = vec![0f32; size];
        fft.run(&mut re, &mut im);
        for k in 0..size {
            let sign = if k == 0 || k == size / 2 { 0.0 } else if k < size / 2 { 1.0 } else { -1.0 };
            (re[k], im[k]) = (im[k] * sign, -re[k] * sign);
        }
        // The inverse by the forward transform: conjugate in and out.
        im.iter_mut().for_each(|v| *v = -*v);
        fft.run(&mut re, &mut im);
        re.truncate(n);
        re.iter_mut().for_each(|v| *v /= size as f32);
        re
    }).collect();
    let peak = |deg: f64| {
        let (sin, cos) = deg.to_radians().sin_cos();
        let (sin, cos) = (sin as f32, cos as f32);
        s.ch.iter().zip(&turned).flat_map(|(c, h)| c[a..=b].iter().zip(h)).fold(0f32, |m, (x, h)| m.max((x * cos + h * sin).abs()))
    };
    let (mut deg, mut low) = (0.0, peak(0.0));
    for d in (5..180).step_by(5) {
        let p = peak(f64::from(d));
        if p < low {
            (deg, low) = (f64::from(d), p);
        }
    }
    if low > 0.0 {
        let (sin, cos) = deg.to_radians().sin_cos();
        let (sin, cos) = (sin as f32 / low, cos as f32 / low);
        for (c, h) in s.ch.iter_mut().zip(&turned) {
            for (x, h) in c[a..=b].iter_mut().zip(h) {
                *x = *x * cos + h * sin;
            }
        }
    }
    deg
}

/// What Export regions writes: every region, and from every marker to the next marker or region (or the sample's end),
/// with its name and trigger note.
pub fn spans(s: &Sample) -> Vec<(String, usize, usize, Option<u8>)> {
    let cues = s.cues_by_pos();
    cues.iter()
        .filter_map(|c| {
            let end = match c.len {
                Some(l) => c.pos + l,
                None => cues.iter().map(|q| q.pos).filter(|&p| p > c.pos).min().unwrap_or(s.frames()),
            };
            let end = end.min(s.frames());
            (end > c.pos).then(|| (c.name.clone(), c.pos, end, c.note))
        })
        .collect()
}

/// Makes a new folder beside `requested`, named after it and `kind` ("Loop regions", "Loop regions 2").
pub fn new_folder(requested: &Path, kind: &str) -> io::Result<PathBuf> {
    let parent = requested.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = requested.file_stem().and_then(|s| s.to_str()).unwrap_or("Sample");
    let mut i = 1;
    loop {
        let suffix = if i == 1 { format!(" {kind}") } else { format!(" {kind} {i}") };
        let mut end = name.len().min(255 - suffix.len());
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        let target = parent.join(format!("{}{suffix}", &name[..end]));
        match std::fs::create_dir(&target) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => i += 1,
            Err(e) => return Err(e),
            Ok(()) => return Ok(target),
        }
    }
}

/// Export regions: a WAV per span in a new folder beside `requested`. For a sampler each file also holds its note (the
/// trigger note, else the pitch heard in it, else the sample's middle note) and has it at the end of its name. The
/// folder and the number of files.
pub fn export_regions(s: &Sample, requested: &Path, sampler: bool) -> io::Result<(PathBuf, usize)> {
    let spans = spans(s);
    if spans.is_empty() {
        return Err(io::Error::other("the sample has no regions or markers"));
    }
    let folder = new_folder(requested, "regions")?;
    let mut used = std::collections::HashSet::new();
    let write = |(name, from, end, note): &(String, usize, usize, Option<u8>)| {
        let mut part = Sample::from_channels(s.rate, s.ch.iter().map(|c| c[*from..*end].to_vec()).collect(), s.format);
        let mut name: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(80).collect();
        if sampler {
            part.note = note.or_else(|| heard(&part)).unwrap_or(s.note);
            name = format!("{} {}", name.trim(), os_dsp::pitch::note_name(i32::from(part.note)));
        }
        let name = match name.trim().trim_end_matches('.') {
            "" => "Region",
            n => n,
        };
        let file = (1..).map(|i| if i == 1 { name.to_string() } else { format!("{name} ({i})") }).find(|n| used.insert(n.to_lowercase())).unwrap();
        std::fs::write(folder.join(format!("{file}.wav")), wav::write(&part, Depth::Own))
    };
    if let Err(e) = spans.iter().try_for_each(write) {
        let _ = std::fs::remove_dir_all(&folder);
        return Err(e);
    }
    Ok((folder, spans.len()))
}

/// The note of a part's longest held pitch.
fn heard(s: &Sample) -> Option<u8> {
    let (l, r) = (&s.ch[0], &s.ch[s.channels() - 1]);
    os_dsp::pitch::regions(l, r, s.rate).into_iter().max_by_key(|&(_, len, _)| len).and_then(|(_, _, note)| u8::try_from(note).ok()).filter(|&n| n < 128)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Format;

    fn beats() -> Sample {
        // Eight beats of 100 frames at 60 BPM and 100 Hz, each at its own level.
        let mut s = Sample::from_channels(100, vec![(0..800).map(|i| (i / 100 + 1) as f32 / 10.0).collect()], Format::Float32);
        s.tempo = 60.0;
        s
    }

    #[test]
    fn claw_drops_a_beat_of_every_bar() {
        let s = beats();
        let c = Claw::default();
        let parts = c.parts(&s, 0, 799, 60.0);
        let out = claw(&s, &parts, true, 0);
        assert_eq!(out[0].len(), 600);
        assert_eq!([out[0][50], out[0][250], out[0][350], out[0][550]], [0.1, 0.3, 0.5, 0.7]);
        // Stretched over the gap the length stays.
        let c = Claw { amount: 1.0, keep_pitch: false, ..c };
        let parts = c.parts(&s, 0, 799, 60.0);
        assert_eq!(claw(&s, &parts, false, 0)[0].len(), 800);
    }

    #[test]
    fn claw_snaps_to_markers_and_counts_from_the_downbeat() {
        let mut s = beats();
        s.add_cue("", 320, None);
        let c = Claw { snap: true, ..Claw::default() };
        assert_eq!(c.parts(&s, 0, 399, 60.0), [Kept { from: 0, to: 320, at: 0, len: 320 }]);
        s.cues.clear();
        s.downbeat = 100;
        let parts = Claw::default().parts(&s, 0, 799, 60.0);
        assert_eq!(parts.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>(), [(100, 400), (500, 800)]);
    }

    #[test]
    fn tune_loop_joins_its_ends() {
        let ramp: Vec<f32> = (0..4000).map(|i| (i as f32 / 4000.0) - 0.5).collect();
        let s = Sample::from_channels(8000, vec![ramp], Format::Float32);
        let jump = |start: usize, x: &[f32]| (x[x.len() - 1] - s.ch[0][start]).abs();
        let none = LoopTune { fade: -1.0, ..LoopTune::default() };
        let (at, x) = tune_loop(&s, 1000, 2999, &none);
        assert!(at == 1000 && jump(at, &x[0]) > 0.4 && x[0][..] == s.ch[0][1000..3000]);
        let (at, x) = tune_loop(&s, 1000, 2999, &LoopTune::default());
        assert!(at == 1000 && jump(at, &x[0]) < 0.01);
        // With nothing before it the loop's start moves.
        let (at, x) = tune_loop(&s, 0, 1999, &LoopTune::default());
        assert!(at > 0 && x[0].len() == 2000 - at && jump(at, &x[0]) < 0.01);
        let (_, loud) = tune_loop(&s, 1000, 2999, &LoopTune { amp: 1.0, ..none });
        assert_eq!(loud[0][10], 2.0 * s.ch[0][1010]);
        // A tone that swells once in the loop comes out steadier with the blur.
        let swell: Vec<f32> = (0..4000).map(|i| (i as f32 * std::f32::consts::TAU / 40.0).sin() * (0.5 + 0.4 * (i as f32 * std::f32::consts::TAU / 2000.0).sin())).collect();
        let s = Sample::from_channels(8000, vec![swell], Format::Float32);
        let (_, blurred) = tune_loop(&s, 1000, 2999, &LoopTune { blur: 1.0, ..none });
        let range = |x: &[f32]| {
            let peaks: Vec<f32> = x.chunks(80).map(|c| c.iter().fold(0f32, |m, v| m.max(v.abs()))).collect();
            peaks.iter().fold(0f32, |m, v| m.max(*v)) / peaks.iter().fold(f32::MAX, |m, v| m.min(*v))
        };
        assert!(range(&s.ch[0][1000..3000]) > 5.0 && range(&blurred[0]) < 2.5, "{}", range(&blurred[0]));
    }

    #[test]
    fn lossy_normalize_is_louder_than_plain() {
        // Partials that peak together: turning their phase lowers the crest.
        let x: Vec<f32> = (0..8000).map(|i| (1..8).map(|k| (std::f32::consts::TAU * 100.0 * k as f32 * i as f32 / 8000.0).cos()).sum::<f32>() * 0.05).collect();
        let level = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let (mut plain, mut lossy) = (Sample::from_channels(8000, vec![x.clone()], Format::Float32), Sample::from_channels(8000, vec![x], Format::Float32));
        crate::tools::normalize(&mut plain, 0, 7999);
        assert!(lossy_normalize(&mut lossy, 0, 7999) > 0.0);
        assert!((lossy.peak(0, 7999) - 1.0).abs() < 1e-3);
        assert!(level(&lossy.ch[0]) > 1.2 * level(&plain.ch[0]), "{} {}", level(&lossy.ch[0]), level(&plain.ch[0]));
    }

    #[test]
    fn regions_become_files() {
        let dir = std::env::temp_dir().join(format!("tesla-regions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = beats();
        s.add_cue("Kick", 0, Some(100));
        s.add_cue("Kick", 200, Some(100));
        s.add_cue("a/b", 500, None);
        s.cues[1].note = Some(36);
        let (folder, n) = export_regions(&s, &dir.join("Loop.wav"), true).unwrap();
        assert_eq!(n, 3);
        let read = |f: &str| wav::read(&std::fs::read(folder.join(f)).unwrap()).unwrap();
        assert_eq!((read("Kick C3.wav").note, read("Kick C3.wav").ch[0][0]), (36, 0.3));
        assert_eq!(read("Kick C5.wav").frames(), 100);
        assert_eq!(read("a_b C5.wav").frames(), 300);
        let (again, _) = export_regions(&s, &dir.join("Loop.wav"), false).unwrap();
        assert_ne!(folder, again);
        assert!(again.join("Kick (2).wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
