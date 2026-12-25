// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Held-note analysis and duration-preserving correction for monophonic audio.

use crate::sample::Sample;
use crate::warp::{Draft as Warp, Marker};
use os_dsp::stretch::Shape;
use os_ui::Rect;

/// A detected note and what is asked of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Region {
    pub start: usize,
    pub end: usize,
    /// Median pitch in fractional MIDI semitones.
    pub measured: f64,
    pub target: Option<u8>,
    /// On top of `target`.
    pub cents: f64,
    /// How much of the performance's own pitch movement stays: 1 = as sung, 0 = a flat line.
    pub variation: f64,
    /// Glides from the note before and to the note after, in seconds.
    pub ramp_in: f64,
    pub ramp_out: f64,
    /// Semitones.
    pub formant: f64,
    pub gain_db: f64,
    pub vibrato_hz: f64,
    /// Depth at the note's start and end, in semitones.
    pub vibrato: (f64, f64),
}

impl Region {
    pub fn new(start: usize, end: usize, measured: f64) -> Self {
        Self { start, end, measured, target: None, cents: 0.0, variation: 1.0, ramp_in: 0.0, ramp_out: 0.0, formant: 0.0,
            gain_db: 0.0, vibrato_hz: 5.5, vibrato: (0.0, 0.0) }
    }

    pub fn nearest(self) -> u8 {
        self.measured.round().clamp(0.0, 127.0) as u8
    }

    /// The note's centre after the edit.
    pub fn pitch(self) -> f64 {
        self.target.map_or(self.measured, |target| f64::from(target) + self.cents / 100.0)
    }

    pub fn set_pitch(&mut self, pitch: f64) {
        let key = pitch.round().clamp(0.0, 127.0);
        self.target = Some(key as u8);
        self.cents = ((pitch - key) * 100.0).clamp(-50.0, 50.0);
    }

    fn shift(self) -> f64 {
        self.pitch() - self.measured
    }

    /// Whether anything but one constant shift is asked for.
    fn shaped(self) -> bool {
        self.variation != 1.0 || self.ramp_in > 0.0 || self.ramp_out > 0.0 || self.formant != 0.0 || self.vibrato != (0.0, 0.0)
    }

    fn tuned(self) -> bool {
        self.shift().abs() > 0.001 || self.shaped()
    }
}

/// The controls under the notes. With no note picked they set every note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// All notes: how far they go to the scale's nearest note. One note: its cents.
    Center,
    Variation,
    RampIn,
    RampOut,
    Formant,
    Volume,
    VibratoRate,
    VibratoStart,
    VibratoEnd,
}

impl Param {
    pub const ALL: [Param; 9] = [Param::Center, Param::Variation, Param::RampIn, Param::RampOut, Param::Formant, Param::Volume,
        Param::VibratoRate, Param::VibratoStart, Param::VibratoEnd];

    pub fn name(self, one: bool) -> &'static str {
        match self {
            Param::Center if one => "Fine tune",
            Param::Center => "Center",
            Param::Variation => "Variation",
            Param::RampIn => "Glide in",
            Param::RampOut => "Glide out",
            Param::Formant => "Formant",
            Param::Volume => "Volume",
            Param::VibratoRate => "Vib. speed",
            Param::VibratoStart => "Vib. start",
            Param::VibratoEnd => "Vib. end",
        }
    }

    pub fn range(self, one: bool) -> (f64, f64) {
        match self {
            Param::Center if one => (-50.0, 50.0),
            Param::Center => (0.0, 1.0),
            Param::Variation => (0.0, 2.0),
            Param::RampIn | Param::RampOut => (0.0, 0.3),
            Param::Formant => (-12.0, 12.0),
            Param::Volume => (-24.0, 12.0),
            Param::VibratoRate => (0.5, 12.0),
            Param::VibratoStart | Param::VibratoEnd => (0.0, 2.0),
        }
    }

    pub fn default(self) -> f64 {
        match self {
            Param::Variation => 1.0,
            Param::VibratoRate => 5.5,
            _ => 0.0,
        }
    }

    pub fn text(self, one: bool, v: f64) -> String {
        match self {
            Param::Center if one => format!("{v:+.0} cents"),
            Param::Center | Param::Variation => format!("{:.0}%", v * 100.0),
            Param::RampIn | Param::RampOut => format!("{:.0} ms", v * 1000.0),
            Param::Formant => format!("{v:+.1} st"),
            Param::Volume => format!("{v:+.1} dB"),
            Param::VibratoRate => format!("{v:.1} Hz"),
            Param::VibratoStart | Param::VibratoEnd => format!("{:.0} cents", v * 100.0),
        }
    }
}

/// The notes that snapping lands on.
pub(crate) const SCALES: [(&str, u16); 7] = [
    ("Chromatic", 0xfff),
    ("Major", 0b1010_1011_0101),
    ("Minor", 0b0101_1010_1101),
    ("Harmonic minor", 0b1001_1010_1101),
    ("Dorian", 0b0110_1010_1101),
    ("Major pentatonic", 0b0010_1001_0101),
    ("Minor pentatonic", 0b0100_1010_1001),
];

/// The pitch as sung, every `hop` frames from `first`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Track {
    pub first: usize,
    pub hop: usize,
    pub pitches: Vec<Option<f64>>,
}

impl Track {
    pub fn at(&self, frame: f64) -> Option<f64> {
        let x = (frame - self.first as f64) / self.hop as f64;
        let i = x.floor().max(0.0) as usize;
        let a = self.pitches.get(i).copied().flatten();
        let b = self.pitches.get(i + 1).copied().flatten();
        match (a, b) {
            (Some(a), Some(b)) => Some(a + (b - a) * (x - i as f64).clamp(0.0, 1.0)),
            (a, b) => a.or(b),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
    pub version: u64,
    pub start: usize,
    pub end: usize,
    pub regions: Vec<Region>,
    pub previewing: bool,
    /// Where the notes' edges go in time: a marker at every edge.
    pub time: Warp,
    pub track: Track,
    pub picked: Option<usize>,
    pub center: f64,
    /// The key's root, 0 = C, and its place in [`SCALES`].
    pub root: u8,
    pub scale: usize,
    /// The frames in view.
    pub shown: (usize, usize),
    /// The sample's frames per second.
    rate: f64,
    undo: Vec<(Vec<Region>, Warp, f64)>,
}

impl Draft {
    pub fn analyze(version: u64, sample: &Sample, start: usize, end: usize) -> Self {
        let left = &sample.ch[0][start..end];
        let right = sample.ch.get(1).map_or(left, |c| &c[start..end]);
        // Centered vocals use the mid signal. A very low mid relative to the channels indicates opposing phase;
        // track the stronger channel in that case instead of losing the note to cancellation.
        let energy = |c: &[f32]| c.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>();
        let (left_energy, right_energy) = (energy(left), energy(right));
        let mid_energy = left.iter().zip(right).map(|(&l, &r)| (0.5 * f64::from(l + r)).powi(2)).sum::<f64>();
        let (l, r) = if mid_energy < 0.05 * left_energy.max(right_energy) {
            let stronger = if left_energy >= right_energy { left } else { right };
            (stronger, stronger)
        } else {
            (left, right)
        };
        // The detector needs the vocal fundamental, not the original high-frequency bandwidth. Average before
        // decimation and map the resulting frame boundaries back to the untouched source rate.
        let stride = (sample.rate / 12_000).max(1) as usize;
        let analysis: Vec<f32> = l.chunks_exact(stride).zip(r.chunks_exact(stride))
            .map(|(l, r)| l.iter().zip(r).map(|(&l, &r)| 0.5 * (l + r)).sum::<f32>() / stride as f32)
            .collect();
        let rate = sample.rate / stride as u32;
        let mut regions: Vec<_> = os_dsp::pitch::tuning_regions(&analysis, rate).into_iter()
            .map(|(at, len, measured)| Region::new(start + at * stride, start + (at + len) * stride, measured))
            .collect();
        // The detector splits by pitch alone, so two pieces that touch at one pitch are one note.
        regions.dedup_by(|b, a| {
            let same = a.end >= b.start && (a.measured - b.measured).abs() < 0.3;
            if same {
                let (x, y) = ((a.end - a.start) as f64, (b.end - b.start) as f64);
                a.measured = (a.measured * x + b.measured * y) / (x + y);
                a.end = b.end;
            }
            same
        });
        // Adjacent detector windows can overlap at a change of pitch. Give each frame a single owner.
        for i in 1..regions.len() {
            if regions[i - 1].end > regions[i].start {
                let split = regions[i].start + (regions[i - 1].end - regions[i].start) / 2;
                regions[i - 1].end = split;
                regions[i].start = split;
            }
        }
        let hop = (rate as usize / 170).max(1);
        let (frame, pitches) = os_dsp::pitch::track(&analysis, rate, hop);
        let track = Track { first: start + frame / 2 * stride, hop: hop * stride, pitches };
        let mut time = Warp { version, markers: [start, end].map(|p| Marker { source: p, target: p }).to_vec(), previewing: false };
        for region in &regions {
            time.insert(region.start);
            time.insert(region.end);
        }
        Self { version, start, end, regions, previewing: false, time, track, picked: None, center: 0.0, root: 0, scale: 0,
            shown: (start, end), rate: f64::from(sample.rate), undo: Vec::new() }
    }

    /// Where a frame is across `grid`.
    pub fn x(&self, grid: Rect, frame: usize) -> f32 {
        let (from, to) = self.shown;
        grid.x + ((frame as f64 - from as f64) / (to - from) as f64) as f32 * grid.w
    }

    /// The frame that is `share` of the way across the view, from 0 to 1.
    pub fn frame(&self, share: f64) -> usize {
        let (from, to) = self.shown;
        from + (share.clamp(0.0, 1.0) * (to - from) as f64) as usize
    }

    /// Shows `factor` times as much, and what is `share` of the way across the view stays there. Down to 50 ms.
    pub fn zoom(&mut self, factor: f64, share: f64) {
        let whole = self.end - self.start;
        let at = self.frame(share);
        let now = (self.shown.1 - self.shown.0) as f64;
        let width = ((now * factor).round().max(self.rate / 20.0) as usize).min(whole);
        self.show(at as i64 - (share.clamp(0.0, 1.0) * width as f64) as i64, width);
    }

    /// Moves the view by a share of its width.
    pub fn scroll(&mut self, share: f64) {
        let width = self.shown.1 - self.shown.0;
        self.show(self.shown.0 as i64 + (share * width as f64) as i64, width);
    }

    fn show(&mut self, from: i64, width: usize) {
        let from = from.clamp(self.start as i64, (self.end - width) as i64) as usize;
        self.shown = (from, from + width);
    }

    /// The notes for the piano roll, in seconds from the sample's first downbeat; those that start before it are left
    /// out. As loud as the sample is there.
    pub fn notes(&self, sample: &Sample) -> Vec<os_hostlink::NoteOut> {
        let second = |frame: usize| (frame - sample.downbeat) as f64 / self.rate;
        self.regions.iter().enumerate().filter_map(|(i, r)| {
            let (from, to) = self.placed(i);
            if from < sample.downbeat || to <= from {
                return None;
            }
            let peak = sample.ch.iter().flat_map(|c| &c[r.start..r.end]).fold(0.0f32, |m, v| m.max(v.abs()));
            Some(os_hostlink::NoteOut {
                start: second(from),
                end: second(to),
                key: r.target.unwrap_or_else(|| r.nearest()),
                velocity: (127.0 * peak.min(1.0).sqrt()).round().clamp(1.0, 127.0) as u8,
                cents: if r.target.is_some() { r.cents.round() as i16 } else { 0 },
                ..Default::default()
            })
        }).collect()
    }

    /// The nearest note of the chosen key.
    pub fn snap(&self, pitch: f64) -> u8 {
        let mask = SCALES[self.scale].1;
        (0..=127u8).filter(|&k| mask >> ((k + 12 - self.root) % 12) & 1 == 1)
            .min_by(|&a, &b| (f64::from(a) - pitch).abs().total_cmp(&(f64::from(b) - pitch).abs()))
            .unwrap_or(60)
    }

    /// Call before an edit: [`undo`](Self::undo) comes back here.
    pub fn remember(&mut self) {
        let now = (self.regions.clone(), self.time.clone(), self.center);
        if self.undo.last() != Some(&now) {
            self.undo.push(now);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) {
        while let Some((regions, time, center)) = self.undo.pop() {
            if regions != self.regions || time != self.time || center != self.center {
                (self.regions, self.time, self.center) = (regions, time, center);
                self.picked = self.picked.filter(|&i| i < self.regions.len());
                return;
            }
        }
    }

    pub fn snap_all(&mut self) {
        self.set(Param::Center, None, 1.0);
    }

    pub fn get(&self, p: Param, note: Option<usize>) -> f64 {
        let Some(r) = note.or(Some(0)).and_then(|i| self.regions.get(i)) else { return p.default() };
        match p {
            Param::Center if note.is_some() => r.cents,
            Param::Center => self.center,
            Param::Variation => r.variation,
            Param::RampIn => r.ramp_in,
            Param::RampOut => r.ramp_out,
            Param::Formant => r.formant,
            Param::Volume => r.gain_db,
            Param::VibratoRate => r.vibrato_hz,
            Param::VibratoStart => r.vibrato.0,
            Param::VibratoEnd => r.vibrato.1,
        }
    }

    pub fn set(&mut self, p: Param, note: Option<usize>, v: f64) {
        let (low, high) = p.range(note.is_some());
        let v = v.clamp(low, high);
        if p == Param::Center && note.is_none() {
            self.center = v;
            for i in 0..self.regions.len() {
                let r = self.regions[i];
                if v == 0.0 {
                    (self.regions[i].target, self.regions[i].cents) = (None, 0.0);
                } else {
                    let to = f64::from(self.snap(r.measured));
                    self.regions[i].set_pitch(r.measured + (to - r.measured) * v);
                }
            }
            return;
        }
        let range = note.map_or(0..self.regions.len(), |i| i..i + 1);
        for r in self.regions.get_mut(range).into_iter().flatten() {
            match p {
                Param::Center => {
                    r.target.get_or_insert(r.nearest());
                    r.cents = v;
                }
                Param::Variation => r.variation = v,
                Param::RampIn => r.ramp_in = v,
                Param::RampOut => r.ramp_out = v,
                Param::Formant => r.formant = v,
                Param::Volume => r.gain_db = v,
                Param::VibratoRate => r.vibrato_hz = v,
                Param::VibratoStart => r.vibrato.0 = v,
                Param::VibratoEnd => r.vibrato.1 = v,
            }
        }
    }

    fn marker(&self, source: usize) -> Option<usize> {
        self.time.markers.iter().position(|m| m.source == source)
    }

    /// Where a note is after the edit.
    pub fn placed(&self, i: usize) -> (usize, usize) {
        let r = self.regions[i];
        (self.time.map(r.start as f64).round() as usize, self.time.map(r.end as f64).round() as usize)
    }

    /// Moves a note's start or end to a place in time; the sound on the other side of the edge gives way.
    pub fn move_edge(&mut self, i: usize, end: bool, to: usize) {
        let r = self.regions[i];
        if let Some(m) = self.marker(if end { r.end } else { r.start }) {
            self.time.move_target(m, to);
        }
    }

    pub fn move_note(&mut self, i: usize, by: i64) {
        let r = self.regions[i];
        if let (Some(a), Some(b)) = (self.marker(r.start), self.marker(r.end)) {
            self.time.move_span(a, b, by);
        }
    }

    fn median(&self, start: usize, end: usize) -> Option<f64> {
        let t = &self.track;
        let mut v: Vec<f64> = t.pitches.iter().enumerate()
            .filter(|(k, _)| (start..end).contains(&(t.first + k * t.hop)))
            .filter_map(|(_, p)| *p).collect();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    }

    /// Cuts the note under a place of the edited sound in two. False when a piece would be too short to tune.
    pub fn cut(&mut self, at: usize) -> bool {
        let source = self.time.source_at(at as f64).round() as usize;
        let least = self.track.hop * 6;
        let Some(i) = self.regions.iter().position(|r| source >= r.start + least && source + least <= r.end) else { return false };
        if !self.time.insert(source) {
            return false;
        }
        let r = self.regions[i];
        let piece = |start, end| Region { start, end, measured: self.median(start, end).unwrap_or(r.measured), ..r };
        let (a, b) = (piece(r.start, source), piece(source, r.end));
        self.regions.splice(i..=i, [a, b]);
        true
    }

    /// Joins a note with the one after it; it keeps the first note's edits.
    pub fn join(&mut self, i: usize) -> bool {
        if i + 1 >= self.regions.len() {
            return false;
        }
        let next = self.regions.remove(i + 1);
        let r = self.regions[i];
        for edge in [r.end, next.start] {
            if let Some(m) = self.marker(edge) {
                self.time.remove(m);
            }
        }
        let measured = self.median(r.start, next.end).unwrap_or(r.measured);
        self.regions[i] = Region { end: next.end, measured, ..r };
        true
    }

    /// Back to the note as sung, its place in time included.
    pub fn reset(&mut self, i: usize) {
        let r = self.regions[i];
        self.regions[i] = Region::new(r.start, r.end, r.measured);
        for edge in [r.start, r.end] {
            if let Some(m) = self.marker(edge) {
                self.time.move_target(m, edge);
            }
        }
    }

    pub fn changed(&self) -> bool {
        self.time.changed() || self.regions.iter().any(|r| r.tuned() || r.gain_db != 0.0)
    }

    /// The pitch heard at a frame of the edited sound inside note `i`.
    pub fn pitch_at(&self, i: usize, frame: f64) -> f64 {
        let r = self.regions[i];
        let sung = self.track.at(self.time.source_at(frame)).filter(|p| (p - r.measured).abs() < 6.0).unwrap_or(r.measured);
        r.pitch() + (sung - r.measured) * r.variation + self.moves(i, frame)
    }

    /// Glides and added vibrato, in semitones.
    fn moves(&self, i: usize, frame: f64) -> f64 {
        let r = self.regions[i];
        let (a, b) = self.placed(i);
        let rate = self.rate;
        let (since, left, len) = ((frame - a as f64) / rate, (b as f64 - frame) / rate, (b - a) as f64 / rate);
        let mut v = 0.0;
        let ease = |x: f64| 0.5 + 0.5 * (std::f64::consts::PI * x.clamp(0.0, 1.0)).cos();
        // The two notes of a change each take half of the way.
        if i > 0 && r.ramp_in > 0.0 {
            v += 0.5 * (self.regions[i - 1].pitch() - r.pitch()) * ease(since / r.ramp_in.min(len / 2.0));
        }
        if let Some(next) = self.regions.get(i + 1).filter(|_| r.ramp_out > 0.0) {
            v += 0.5 * (next.pitch() - r.pitch()) * ease(left / r.ramp_out.min(len / 2.0));
        }
        let depth = r.vibrato.0 + (r.vibrato.1 - r.vibrato.0) * (since / len.max(1e-9)).clamp(0.0, 1.0);
        v + depth * (std::f64::consts::TAU * r.vibrato_hz * since.max(0.0)).sin()
    }

    /// The edited sound, or `None` with nothing to do.
    pub fn render(&self, original: &Sample, clickfree: bool) -> Option<Sample> {
        if !self.changed() || self.end > original.frames() {
            return None;
        }
        let mut sample = if self.time.changed() || self.regions.iter().any(|r| r.shaped()) {
            self.render_shaped(original, clickfree)
        } else if self.regions.iter().any(|r| r.tuned()) {
            self.render_shifted(original, clickfree)
        } else {
            original.clone()
        };
        self.gains(&mut sample);
        self.time.move_marks(&mut sample);
        sample.quantize();
        Some(sample)
    }

    /// One pass over the whole range, so that notes that touch stay joined. Whatever isn't edited stays the recording.
    fn render_shaped(&self, original: &Sample, clickfree: bool) -> Sample {
        let mut sample = original.clone();
        let left = &original.ch[0][..];
        let right = original.ch.get(1).map_or(left, |c| &c[..]);
        let frames = self.end - self.start;
        let shape = |t: f64| {
            let source = self.time.source_at(self.start as f64 + t);
            let i = self.regions.partition_point(|r| r.end as f64 <= source);
            match self.regions.get(i).filter(|r| r.start as f64 <= source && r.tuned()) {
                Some(r) => {
                    let sung = self.track.at(source).filter(|p| (p - r.measured).abs() < 6.0).unwrap_or(r.measured);
                    let shift = self.pitch_at(i, self.start as f64 + t) - sung;
                    Shape { transpose: 2f64.powf(shift / 12.0), formant: 2f64.powf(r.formant / 12.0) }
                }
                None => Shape { transpose: 1.0, formant: 1.0 },
            }
        };
        let (left, right) = os_dsp::stretch::shaped(left, right, original.rate, frames,
            |t| if t < frames as f64 { self.time.source_at(self.start as f64 + t) } else { self.start as f64 + t }, shape);
        // The stretches of the result that are not the recording any more.
        let mut wet: Vec<(usize, usize)> = Vec::new();
        for pair in self.time.markers.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let moved = a.source != a.target || b.source != b.target;
            if moved || self.regions.iter().any(|r| r.tuned() && r.start < b.source && r.end > a.source) {
                match wet.last_mut() {
                    Some(last) if last.1 == a.target => last.1 = b.target,
                    _ => wet.push((a.target, b.target)),
                }
            }
        }
        let feather = if clickfree { (f64::from(sample.rate) * crate::doc::CLICK_FREE_MS / 1000.0).round() as usize } else { 0 };
        for (a, b) in wet {
            for (dest, tuned) in sample.ch.iter_mut().zip([&left, &right]) {
                blend(&mut dest[a..b], &tuned[a - self.start..b - self.start], feather);
            }
        }
        sample
    }

    fn gains(&self, sample: &mut Sample) {
        let fade = (self.rate * 0.005).max(1.0);
        for (i, r) in self.regions.iter().enumerate().filter(|(_, r)| r.gain_db != 0.0) {
            let (a, b) = self.placed(i);
            let gain = 10f64.powf(r.gain_db / 20.0);
            for ch in &mut sample.ch {
                for (k, v) in ch[a..b].iter_mut().enumerate() {
                    let edge = (k.min(b - a - 1 - k) as f64 / fade).min(1.0);
                    *v *= (1.0 + (gain - 1.0) * edge) as f32;
                }
            }
        }
    }

    /// Every note moved by one interval of its own.
    fn render_shifted(&self, original: &Sample, clickfree: bool) -> Sample {
        let mut sample = original.clone();
        let feather = if clickfree { (f64::from(sample.rate) * crate::doc::CLICK_FREE_MS / 1000.0).round() as usize } else { 0 };
        for &region in &self.regions {
            let shift = region.shift();
            if shift.abs() <= 0.001 {
                continue;
            }
            let range = region.start..region.end;
            let left = &original.ch[0][range.clone()];
            let right = original.ch.get(1).map_or(left, |c| &c[range.clone()]);
            let factor = 2f64.powf(shift / 12.0);
            let (left, right) = os_dsp::stretch::whole_formant(left, right, sample.rate, range.len(), factor, Some(1.0));
            for (dest, tuned) in sample.ch.iter_mut().zip([left, right]) {
                blend(&mut dest[range.clone()], &tuned, feather);
            }
        }
        sample
    }
}

/// Puts `wet` over `dry`, faded in and out over `feather` frames.
fn blend(dry: &mut [f32], wet: &[f32], feather: usize) {
    let n = dry.len();
    let edge = feather.min(n / 2);
    for (i, (dry, wet)) in dry.iter_mut().zip(wet).enumerate() {
        let d = i.min(n - 1 - i);
        let weight = if d < edge {
            ((1.0 - (std::f64::consts::PI * d as f64 / edge as f64).cos()) * 0.5) as f32
        } else {
            1.0
        };
        *dry += (wet - *dry) * weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Format;

    const RATE: u32 = 48_000;

    /// Two touching sung notes, 57 and 60, each with 40 cents of vibrato, after a rest.
    fn sung() -> Sample {
        let mut phase = 0.0;
        let x: Vec<f32> = (0..96_000).map(|i| {
            if !(12_000..84_000).contains(&i) {
                return 0.0;
            }
            let note = if i < 48_000 { 57.0 } else { 60.0 };
            let t = i as f64 / f64::from(RATE);
            let midi: f64 = note + 0.4 * (std::f64::consts::TAU * 5.0 * t).sin();
            phase += std::f64::consts::TAU * 440.0 * 2f64.powf((midi - 69.0) / 12.0) / f64::from(RATE);
            (1..6).map(|h| (phase * f64::from(h)).sin() / f64::from(h)).sum::<f64>() as f32 * 0.2
        }).collect();
        Sample::from_channels(RATE, vec![x.clone(), x], Format::Float32)
    }

    fn draft(s: &Sample) -> Draft {
        let d = Draft::analyze(0, s, 0, s.frames());
        assert_eq!(d.regions.len(), 2, "{:?}", d.regions);
        d
    }

    fn pitches(s: &Sample, a: usize, b: usize) -> Vec<f64> {
        let (_, p) = os_dsp::pitch::track(&s.ch[0][a..b], RATE, 480);
        p.into_iter().flatten().collect()
    }

    fn extent(p: &[f64]) -> f64 {
        p.iter().copied().fold(f64::MIN, f64::max) - p.iter().copied().fold(f64::MAX, f64::min)
    }

    #[test]
    fn variation_flattens_only_the_picked_note() {
        let s = sung();
        let mut d = draft(&s);
        d.set(Param::Variation, Some(0), 0.0);
        let out = d.render(&s, true).unwrap();
        let (was, now) = (extent(&pitches(&s, 18_000, 42_000)), extent(&pitches(&out, 18_000, 42_000)));
        assert!(was > 0.6 && now < 0.3 * was, "{was} then {now}");
        assert_eq!(out.ch[0][52_000..], s.ch[0][52_000..], "the other note is the recording");
    }

    #[test]
    fn added_vibrato_grows_over_the_note() {
        let s = sung();
        let mut d = draft(&s);
        d.set(Param::Variation, Some(1), 0.0);
        d.set(Param::VibratoEnd, Some(1), 1.0);
        let out = d.render(&s, true).unwrap();
        let (early, late) = (extent(&pitches(&out, 50_000, 60_000)), extent(&pitches(&out, 70_000, 82_000)));
        assert!(late > 0.9 && early < 0.6 * late, "{early} then {late}");
    }

    #[test]
    fn an_edge_moves_in_time_and_the_pitch_stays() {
        let s = sung();
        let mut d = draft(&s);
        let edge = d.regions[0].end;
        d.move_edge(0, true, edge + 9_000);
        assert_eq!(d.placed(0).1, edge + 9_000);
        assert_eq!(d.placed(1).0, edge + 9_000, "the note that touches it starts later");
        let out = d.render(&s, true).unwrap();
        assert_eq!(out.frames(), s.frames());
        let mean = |p: Vec<f64>| p.iter().sum::<f64>() / p.len() as f64;
        assert!((mean(pitches(&out, 44_000, 54_000)) - 57.0).abs() < 0.2, "still the first note");
        assert!((mean(pitches(&out, 61_000, 80_000)) - 60.0).abs() < 0.2);
    }

    #[test]
    fn cut_pieces_tune_apart_and_join_back() {
        let s = sung();
        let mut d = draft(&s);
        assert!(d.cut(30_000));
        assert_eq!(d.regions.len(), 3);
        assert_eq!((d.regions[0].end, d.regions[1].start), (30_000, 30_000));
        d.regions[1].set_pitch(59.0);
        let out = d.render(&s, true).unwrap();
        let mean = |p: Vec<f64>| p.iter().sum::<f64>() / p.len() as f64;
        assert!((mean(pitches(&out, 16_000, 26_000)) - 57.0).abs() < 0.2);
        assert!((mean(pitches(&out, 33_000, 45_000)) - 59.0).abs() < 0.2);
        assert!(d.join(0));
        assert_eq!(d.regions.len(), 2);
        assert!(!d.cut(12_500), "too short a piece");
    }

    #[test]
    fn center_and_scale_choose_the_notes_and_undo_returns() {
        let s = sung();
        let mut d = draft(&s);
        d.regions[0].measured = 57.6;
        d.remember();
        d.set(Param::Center, None, 0.5);
        assert!((d.regions[0].pitch() - 57.8).abs() < 1e-6);
        // C major has no 58.
        d.scale = 1;
        d.set(Param::Center, None, 1.0);
        assert_eq!(d.regions[0].target, Some(57));
        d.undo();
        assert!(!d.changed());
    }

    #[test]
    fn volume_alone_leaves_the_rest_of_the_wave() {
        let s = sung();
        let mut d = draft(&s);
        d.set(Param::Volume, Some(0), -6.0);
        let out = d.render(&s, true).unwrap();
        assert!((out.ch[0][30_000] - s.ch[0][30_000] * 0.501_187).abs() < 1e-4);
        assert_eq!(out.ch[0][60_000..], s.ch[0][60_000..]);
    }

    #[test]
    fn glides_meet_between_two_notes() {
        let s = sung();
        let mut d = draft(&s);
        d.set(Param::RampOut, Some(0), 0.1);
        d.set(Param::RampIn, Some(1), 0.1);
        d.set(Param::Variation, None, 0.0);
        let edge = d.placed(0).1 as f64;
        let mid = (d.regions[0].pitch() + d.regions[1].pitch()) / 2.0;
        assert!((d.pitch_at(0, edge - 1.0) - mid).abs() < 0.05 && (d.pitch_at(1, edge + 1.0) - mid).abs() < 0.05);
    }
}
