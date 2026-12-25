// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Time warp maps ordered source frames to destination frames inside a fixed selection.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{env::Envs, sample::Sample};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Marker {
    pub source: usize,
    pub target: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
    pub version: u64,
    pub markers: Vec<Marker>,
    pub previewing: bool,
}

impl Draft {
    pub fn new(version: u64, start: usize, end: usize) -> Option<Self> {
        (end.saturating_sub(start) >= 2).then(|| Self {
            version,
            markers: [start, end].into_iter().map(|p| Marker { source: p, target: p }).collect(),
            previewing: false,
        })
    }

    pub fn bounds(&self) -> (usize, usize) {
        (self.markers[0].source, self.markers[self.markers.len() - 1].source)
    }

    pub fn changed(&self) -> bool {
        self.markers.iter().any(|p| p.source != p.target)
    }

    pub fn map(&self, frame: f64) -> f64 {
        let i = self.markers.partition_point(|p| p.source as f64 <= frame);
        if i == 0 || i == self.markers.len() {
            return frame;
        }
        let [a, b] = [self.markers[i - 1], self.markers[i]];
        a.target as f64 + (frame - a.source as f64) * (b.target - a.target) as f64 / (b.source - a.source) as f64
    }

    pub fn source_at(&self, target: f64) -> f64 {
        let i = self.markers.partition_point(|p| p.target as f64 <= target);
        if i == 0 || i == self.markers.len() {
            return target;
        }
        let [a, b] = [self.markers[i - 1], self.markers[i]];
        a.source as f64 + (target - a.target as f64) * (b.source - a.source) as f64 / (b.target - a.target) as f64
    }

    pub fn insert(&mut self, source: usize) -> bool {
        let i = self.markers.partition_point(|p| p.source < source);
        let target = self.map(source as f64).round() as usize;
        if i == 0 || i == self.markers.len() || self.markers[i].source == source
            || target <= self.markers[i - 1].target || target >= self.markers[i].target
        {
            return false;
        }
        self.markers.insert(i, Marker { source, target });
        true
    }

    pub fn remove(&mut self, i: usize) {
        if i > 0 && i + 1 < self.markers.len() {
            self.markers.remove(i);
        }
    }

    pub fn move_target(&mut self, i: usize, target: usize) {
        if i == 0 || i + 1 >= self.markers.len() {
            return;
        }
        let [prev, here, next] = [self.markers[i - 1], self.markers[i], self.markers[i + 1]];
        let before = here.source - prev.source;
        let after = next.source - here.source;
        // Keep the two adjacent stretch ratios within the editor's existing quarter- to four-times range.
        let min = (prev.target + before.div_ceil(4)).max(next.target.saturating_sub(after.saturating_mul(4)));
        let max = prev.target.saturating_add(before.saturating_mul(4)).min(next.target.saturating_sub(after.div_ceil(4)));
        if min <= max {
            self.markers[i].target = target.clamp(min, max);
        }
    }

    pub fn envelopes(&self, original: &Envs) -> Envs {
        let mut env = original.clone();
        for point in env.e.iter_mut().flatten() {
            point.pos = self.map(point.pos);
        }
        env
    }

    /// Piecewise pitch-preserving stretch. A short raised-cosine blend to the source at each pin preserves the
    /// local waveform and makes the two independently stretched intervals meet at the named event.
    pub fn render(&self, original: &Sample, clickfree: bool) -> Option<Sample> {
        let (start, end) = self.bounds();
        if !self.changed() || start >= end || end > original.frames() {
            return None;
        }
        let mut sample = original.clone();
        let fade = if clickfree { (f64::from(sample.rate) * crate::doc::CLICK_FREE_MS / 1000.0).round() as usize } else { 0 };
        for pair in self.markers.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let source = b.source - a.source;
            let target = b.target - a.target;
            let left = &original.ch[0][a.source..b.source];
            let right = original.ch.get(1).map_or(left, |r| &r[a.source..b.source]);
            if source == target {
                for (dest, input) in sample.ch.iter_mut().zip([left, right]) {
                    dest[a.target..b.target].copy_from_slice(input);
                }
                continue;
            }
            let (left, right) = os_dsp::stretch::whole(left, right, sample.rate, target, 1.0);
            let feather = fade.min(source / 2).min(target / 2);
            for ((dest, input), warped) in sample.ch.iter_mut().zip(&original.ch).zip([left, right]) {
                let dest = &mut dest[a.target..b.target];
                dest.copy_from_slice(&warped);
                for i in 0..feather {
                    let mix = ((1.0 - (std::f64::consts::PI * i as f64 / feather as f64).cos()) * 0.5) as f32;
                    let blend = |dry: f32, wet: f32| dry + (wet - dry) * mix;
                    dest[i] = blend(input[a.source + i], dest[i]);
                    let j = target - 1 - i;
                    dest[j] = blend(input[b.source - 1 - i], dest[j]);
                }
            }
        }
        self.move_marks(&mut sample);
        sample.quantize();
        Some(sample)
    }

    /// The sample's regions, loop and downbeat go where the audio under them goes.
    pub fn move_marks(&self, sample: &mut Sample) {
        let map = |pos: usize| self.map(pos as f64).round() as usize;
        for cue in &mut sample.cues {
            let pos = map(cue.pos);
            cue.len = cue.len.map(|len| map(cue.pos.saturating_add(len)).saturating_sub(pos).max(1));
            cue.pos = pos;
        }
        sample.looped = sample.looped.map(|(a, b)| {
            let start = map(a);
            (start, map(b + 1).saturating_sub(1).max(start))
        });
        sample.downbeat = map(sample.downbeat);
    }

    /// Moves the span between markers `i` and `j` by `by` frames, as far as the sound on both sides can stretch.
    pub fn move_span(&mut self, i: usize, j: usize, by: i64) {
        if i == 0 || j + 1 >= self.markers.len() || i >= j {
            return;
        }
        let gap = |a: Marker, b: Marker| ((b.source - a.source) as i64, (b.target - a.target) as i64);
        let (before, now_before) = gap(self.markers[i - 1], self.markers[i]);
        let (after, now_after) = gap(self.markers[j], self.markers[j + 1]);
        let low = ((before + 3) / 4 - now_before).max(now_after - after * 4);
        let high = (before * 4 - now_before).min(now_after - (after + 3) / 4);
        if low <= high {
            let by = by.clamp(low, high);
            for m in &mut self.markers[i..=j] {
                m.target = (m.target as i64 + by) as usize;
            }
        }
    }

    /// Replaces the markers between the ends by one at each of `frames`.
    pub fn detect(&mut self, frames: &[usize]) {
        self.clear();
        // Closer than this, two markers would only pull at the same hit.
        const NEAR: usize = 256;
        for &frame in frames {
            if self.markers.iter().all(|m| m.source.abs_diff(frame) > NEAR) {
                self.insert(frame);
            }
        }
    }

    pub fn clear(&mut self) {
        let ends = [self.markers[0], self.markers[self.markers.len() - 1]];
        self.markers = ends.to_vec();
    }

    /// Moves every marker `amount` (0 to 1) of the way to the nearest line of a grid of `step` frames through
    /// `origin`, each line shifted by the groove.
    pub fn quantize(&mut self, origin: f64, step: f64, amount: f64, groove: &Groove) {
        let last = self.markers.len() - 1;
        for m in &mut self.markers {
            m.target = m.source;
        }
        if step < 1.0 {
            return;
        }
        for i in 1..last {
            let source = self.markers[i].source as f64;
            let line = ((source - origin) / step).round();
            let goal = origin + (line + groove.shift(line as i64)) * step;
            self.move_target(i, (source + (goal - source) * amount).round().max(0.0) as usize);
        }
    }
}

/// The extension of the piano roll's groove files.
const EXTENSION: &str = "lemon-groove";

/// A groove file, as `os_app::quantize` reads and writes it: hits in a cycle.
#[derive(Serialize, Deserialize)]
struct Kept {
    version: u8,
    ppq: u16,
    cycle_ticks: u32,
    notes: Vec<Hit>,
}

#[derive(Serialize, Deserialize)]
struct Hit {
    tick: u32,
    length: u32,
    velocity: u8,
}

/// How far each quarter-beat step of a bar sits from the straight grid, in steps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Groove {
    pub name: String,
    pub steps: [f64; Groove::STEPS],
}

impl Default for Groove {
    fn default() -> Self {
        Self { name: "Straight".into(), steps: [0.0; Self::STEPS] }
    }
}

impl Groove {
    pub const STEPS: usize = 16;

    /// Straight time, then more and more swing: the share of each pair of steps that the first one lasts.
    pub fn built_in() -> Vec<Groove> {
        [50, 54, 58, 62, 66].into_iter().map(|share| Groove {
            name: if share == 50 { "Straight".into() } else { format!("Swing {share}%") },
            steps: std::array::from_fn(|i| if i % 2 == 1 { f64::from(share) / 50.0 - 1.0 } else { 0.0 }),
        }).collect()
    }

    /// Where grooves are kept: in the user's folder. The piano roll's Quantize opens the same files.
    pub fn folder() -> Option<PathBuf> {
        #[cfg(test)]
        return Some(std::env::temp_dir().join(format!("tesla-grooves-{}", std::process::id())));
        #[cfg(not(test))]
        os_paths::user_file("Grooves")
    }

    /// The grooves kept in `folder`, by name. Files that hold none are passed over.
    pub fn kept(folder: &Path) -> Vec<Groove> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path())
            .filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))).collect();
        files.sort_by(|a, b| a.file_stem().cmp(&b.file_stem()));
        files.iter().filter_map(|f| Self::load(f)).collect()
    }

    fn load(file: &Path) -> Option<Groove> {
        let mut json = Vec::new();
        std::fs::File::open(file).ok()?.take(1 << 20).read_to_end(&mut json).ok()?;
        let kept: Kept = serde_json::from_slice(&json).ok()?;
        if kept.version != 1 || kept.ppq < 4 || kept.cycle_ticks == 0 {
            return None;
        }
        let groove = Self::of(kept.notes.iter().map(|n| n.tick as usize), 0.0, f64::from(kept.ppq) / 4.0)?;
        Some(Groove { name: file.file_stem()?.to_string_lossy().into_owned(), ..groove })
    }

    /// Keeps the groove in `folder` as `name`, or as the first free "`name` 2", "`name` 3"...; as it is kept.
    pub fn keep(&self, folder: &Path, name: &str) -> std::io::Result<Groove> {
        const PPQ: u16 = 9600;
        let (step, cycle) = (f64::from(PPQ) / 4.0, i64::from(PPQ) / 4 * Self::STEPS as i64);
        let mut notes: Vec<Hit> = self.steps.iter().enumerate()
            .map(|(i, shift)| Hit { tick: (((i as f64 + shift) * step).round() as i64).rem_euclid(cycle) as u32, length: 1, velocity: 100 })
            .collect();
        notes.sort_by_key(|n| n.tick);
        let json = serde_json::to_vec(&Kept { version: 1, ppq: PPQ, cycle_ticks: cycle as u32, notes })?;
        std::fs::create_dir_all(folder)?;
        let clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
        let clean = clean.trim_matches([' ', '.']);
        let clean = if clean.is_empty() { "Groove" } else { clean };
        for n in 1.. {
            let file = folder.join(if n == 1 { format!("{clean}.{EXTENSION}") } else { format!("{clean} {n}.{EXTENSION}") });
            match std::fs::File::create_new(&file) {
                Ok(mut f) => f.write_all(&json)?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            return Self::load(&file).ok_or_else(|| std::io::Error::other("the groove could not be read back"));
        }
        unreachable!("some number is free")
    }

    fn shift(&self, line: i64) -> f64 {
        self.steps[line.rem_euclid(Self::STEPS as i64) as usize]
    }

    /// The feel of a performance: the mean distance of its hits from each step of the bar. `step` is a quarter beat.
    pub fn of(hits: impl Iterator<Item = usize>, origin: f64, step: f64) -> Option<Groove> {
        let mut sums = [(0.0, 0u32); Self::STEPS];
        for hit in hits {
            let at = (hit as f64 - origin) / step;
            let line = at.round();
            let slot = &mut sums[(line as i64).rem_euclid(Self::STEPS as i64) as usize];
            slot.0 += at - line;
            slot.1 += 1;
        }
        sums.iter().any(|s| s.1 > 0).then(|| Groove {
            name: "Copied".into(),
            steps: sums.map(|(sum, n)| if n > 0 { sum / f64::from(n) } else { 0.0 }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_moves_detected_hits_to_a_swung_grid() {
        let mut d = Draft::new(0, 0, 96_000).unwrap();
        d.detect(&[0, 6_300, 11_800, 18_200, 18_300, 24_000]);
        assert_eq!(d.markers.len(), 6, "a hit at the edge and a double are dropped: {:?}", d.markers);
        d.quantize(0.0, 6_000.0, 1.0, &Groove::built_in()[0]);
        assert_eq!(d.markers.iter().map(|m| m.target).collect::<Vec<_>>(), [0, 6_000, 12_000, 18_000, 24_000, 96_000]);
        d.quantize(0.0, 6_000.0, 0.5, &Groove::built_in()[0]);
        assert_eq!(d.markers[1].target, 6_150);
        d.quantize(0.0, 6_000.0, 1.0, &Groove::built_in()[4]);
        assert_eq!(d.markers[1].target, 7_920);
        assert_eq!(d.markers[2].target, 12_000);
    }

    #[test]
    fn a_kept_groove_comes_back() {
        let folder = std::env::temp_dir().join(format!("tesla-kept-{}", std::process::id()));
        // The first hit is early, so it wraps to the end of the bar.
        let g = Groove::of([5_800, 12_900].into_iter(), 6_000.0, 6_000.0).unwrap();
        let (a, b) = (g.keep(&folder, "Late: snare").unwrap(), g.keep(&folder, "Late: snare").unwrap());
        assert_eq!([a.name.as_str(), b.name.as_str()], ["Late_ snare", "Late_ snare 2"]);
        assert!(a.steps.iter().zip(g.steps).all(|(a, b)| (a - b).abs() < 0.001), "{a:?} {g:?}");
        std::fs::write(folder.join("Broken.lemon-groove"), "{}").unwrap();
        assert_eq!(Groove::kept(&folder).len(), 2);
        assert_eq!(Groove::kept(&folder)[0], a);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_copied_groove_puts_other_hits_at_the_same_offsets() {
        let g = Groove::of([0, 6_600, 12_000, 18_600].into_iter(), 0.0, 6_000.0).unwrap();
        let mut d = Draft::new(0, 0, 48_000).unwrap();
        d.detect(&[6_000, 12_000, 18_000]);
        d.quantize(0.0, 6_000.0, 1.0, &g);
        assert_eq!(d.markers[1..4].iter().map(|m| m.target).collect::<Vec<_>>(), [6_600, 12_000, 18_600]);
    }

    #[test]
    fn a_span_moves_whole_until_its_neighbours_cannot_stretch() {
        let mut d = Draft::new(0, 0, 40_000).unwrap();
        d.detect(&[10_000, 20_000]);
        d.move_span(1, 2, 3_000);
        assert_eq!(d.markers[1..3].iter().map(|m| m.target).collect::<Vec<_>>(), [13_000, 23_000]);
        d.move_span(1, 2, 90_000);
        assert_eq!(d.markers[2].target, 35_000);
        assert_eq!(d.markers[1].target, 25_000);
    }
}
