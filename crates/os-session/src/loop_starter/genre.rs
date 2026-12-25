// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A Loop Starter draft from a genre: loops and drum sounds that suit it, step patterns for the drums, a tempo and a
//! key (FL Studio manual: Channel Rack, Loop Starter). FL draws from its online catalogue; this draws from the starter
//! library and the user's own folders. The patterns and the choice of loops for a genre are ours.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::Source;
use crate::perform::Rng;
use crate::sounds::{Instrument, Sound};

/// Sixteenths in the two bars a generated pattern covers.
pub const STEPS: u8 = 32;

pub struct Genre {
    pub name: &'static str,
    pub tempo: f64,
    /// Loops may be this much slower and faster than `tempo` and still be stretched well.
    around: f32,
    /// Words of loops that suit it, whatever their tempo.
    words: &'static [&'static str],
    /// Where kick, snare or clap, closed hat and open hat or shaker fall in two bars: `x` always, `o` now and then.
    kick: &'static str,
    snare: &'static str,
    hat: &'static str,
    open: &'static str,
}

const fn g(name: &'static str, tempo: f64, words: &'static [&'static str], [kick, snare, hat, open]: [&'static str; 4]) -> Genre {
    Genre { name, tempo, around: 8.0, words, kick, snare, hat, open }
}

pub const GENRES: &[Genre] = &[
    g("House", 124.0, &["house", "disco"], ["x---x---x---x---x---x---x---x-o-", "----x-------x-------x-------x--o", "x-o-x-o-x-o-x-o-x-o-x-o-x-o-x-oo", "--x---x---x---x---x---x---x---x-"]),
    g("Deep house", 120.0, &["deep", "house"], ["x---x---x---x---x---x---x---x---", "----x-------x-------x-------x-o-", "--o---x---o---x---o---x---o---x-", "--x---o---x---o---x---o---x---o-"]),
    g("Techno", 134.0, &["techno", "acid"], ["x---x---x---x---x---x---x---x---", "----o-------x-------o-------x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-xo", "--x---x---x---x---x---x---x---x-"]),
    g("Trance", 138.0, &["trance"], ["x---x---x---x---x---x---x---x---", "----x-------x-------x-------x---", "x-xxx-xxx-xxx-xxx-xxx-xxx-xxx-xx", "--x---x---x---x---x---x---x---x-"]),
    g("UK garage", 130.0, &["garage", "bounce"], ["x---------x-----x-----o---x-----", "----x-------x-------x-------x---", "--x---xo--x---x---x---xo--x---x-", "------x-------o-------x-------x-"]),
    g("Hip hop", 90.0, &["hip hop", "boom bap", "dusty", "swing"], ["x------x--x-----x--o---x--x-----", "----x-------x-------x-------x--o", "x-x-x-x-x-x-x-x-x-x-x-xox-x-x-x-", "--------------o---------------x-"]),
    g("Lo-fi", 80.0, &["lo-fi", "swing", "garden"], ["x------o--x-----x------x--x-----", "----x-------x-------x-------x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "--------------o---------------o-"]),
    g("Trap", 140.0, &["trap", "808"], ["x-----x-------o-x---------x-----", "--------x---------------x-------", "x-x-x-x-x-xxx-x-x-x-xxxxx-x-x-xx", "--------------o---------------x-"]),
    g("Drill", 142.0, &["drill", "808"], ["x-----x---o-----x--x------x-----", "------x-------x-------x-----x---", "x--x--x-x--x--x-x--x--x-x--x-xxx", "----------------------o---------"]),
    g("Drum and bass", 174.0, &["drum and bass", "jungle", "reese", "break"], ["x---------x-----x---------x--o--", "----x-------x-------x-------x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "------o-------x-------o-------x-"]),
    g("Dubstep", 140.0, &["dubstep", "wobble"], ["x---------o-----x-----x---o-----", "--------x---------------x-------", "x---x---x-x-x---x---x-x-x---x-xx", "------o-----------------------x-"]),
    g("Breakbeat", 134.0, &["break", "electro"], ["x-x-------x-----x-x-------x--x--", "----x--o-x--x-------x--o-x--x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "--------------x---------------x-"]),
    g("Pop", 110.0, &["pop", "funk", "piano"], ["x-------x-o-----x-------x-x-----", "----x-------x-------x-------x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "--------------o---------------x-"]),
    g("Rock", 118.0, &["rock"], ["x-------x-x-----x------ox-x-----", "----x-------x-------x-------x---", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "------------------------------x-"]),
    g("Afrobeats", 108.0, &["afro", "congas", "djembe", "island"], ["x-----x---x-----x-----x---x-----", "---x--x---x-x------x--x---x-x---", "x-xxx-xxx-xxx-xxx-xxx-xxx-xxx-xx", "--x---x---x---x---x---x---x---x-"]),
    g("Latin", 98.0, &["latin", "clave", "bongos", "congas"], ["x---x---x---x---x---x---x---x---", "---x--x----x--x----x--x----x--x-", "x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-x-", "--o---x---o---x---o---x---o---x-"]),
];

/// A part of the draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Drums,
    Melodic,
    Element,
    Kick,
    Snare,
    Hat,
    Open,
    Percussion,
    Ride,
}

impl Part {
    /// What a sound is in a draft.
    pub fn of(s: &Sound) -> Part {
        use Instrument as I;
        match (s.is_loop, s.instrument) {
            (true, I::Tom | I::ClosedHat | I::OpenHat | I::Cymbal | I::Effect | I::Other) => Part::Element,
            (true, I::Drums | I::Kick | I::Snare) if s.name.to_lowercase().starts_with("tops") => Part::Element,
            (true, I::Drums | I::Kick | I::Snare) => Part::Drums,
            (true, _) => Part::Melodic,
            (_, I::Kick) => Part::Kick,
            (_, I::Snare) => Part::Snare,
            (_, I::ClosedHat) => Part::Hat,
            (_, I::OpenHat) => Part::Open,
            (_, I::Cymbal) => Part::Ride,
            _ => Part::Percussion,
        }
    }
}

impl Genre {
    fn suits(&self, s: &Sound) -> bool {
        let text = format!("{} ", s.name.to_lowercase());
        self.words.iter().any(|w| text.contains(w))
    }

    /// New steps for `part`: the genre's own, with the ones that come now and then drawn by `rng`.
    pub fn steps(&self, part: Part, rng: &mut Rng) -> Vec<u8> {
        let line = match part {
            Part::Kick => self.kick,
            Part::Snare => self.snare,
            Part::Hat | Part::Ride => self.hat,
            Part::Open => self.open,
            // Percussion answers the snare: a few steps off the beat, the same in both bars.
            _ => {
                let bar: Vec<u8> = (0..16).filter(|k| k % 4 != 0 && rng.below(4) == 0).collect();
                let bar = if bar.is_empty() { vec![3, 10] } else { bar };
                return bar.iter().copied().chain(bar.iter().map(|k| k + 16)).collect();
            }
        };
        let mut v: Vec<u8> = line.bytes().zip(0u8..).filter(|(c, _)| *c == b'x' || (*c == b'o' && rng.below(2) == 0)).map(|(_, k)| k).collect();
        // A turn at the end, now and then.
        if part != Part::Open && rng.below(3) == 0 && !v.contains(&(STEPS - 1)) {
            v.push(STEPS - 1);
        }
        v
    }
}

/// How well a loop suits: its words, else a tempo near enough. `None`: not at all.
fn fit(g: &Genre, s: &Sound, rng: &mut Rng) -> Option<u32> {
    let near = s.bpm.is_some_and(|b| (b - g.tempo as f32).abs() <= g.around);
    let score = match (g.suits(s), near) {
        (true, true) => 3,
        (true, false) => 2,
        (false, true) => 1,
        (false, false) => return None,
    };
    Some(score * 10 + rng.below(16) as u32)
}

/// Up to two drum and bass or melodic loops, an element and four drum sounds for `genre`, picked out of `all`. Each
/// comes with the part it plays; `keep` are parts that stay as they are, so nothing is picked for them.
pub fn pick(genre: &Genre, all: &[Arc<Sound>], keep: &[PathBuf], rng: &mut Rng) -> Vec<(PathBuf, Part)> {
    let mut out: Vec<(PathBuf, Part)> = Vec::new();
    let kept: Vec<Part> = all.iter().filter(|s| keep.contains(&s.path)).map(|s| Part::of(s)).collect();
    for (part, count) in [(Part::Drums, 1), (Part::Melodic, 2), (Part::Element, 1), (Part::Kick, 1), (Part::Snare, 1), (Part::Hat, 1), (Part::Open, 1)] {
        let left = usize::saturating_sub(count, kept.iter().filter(|p| **p == part).count());
        let mut found: Vec<(u32, &Arc<Sound>)> = all
            .iter()
            .filter(|s| Part::of(s) == part && !keep.contains(&s.path))
            .filter_map(|s| {
                // Any drum sound serves; one named for the genre serves better.
                let score = if s.is_loop { fit(genre, s, rng) } else { Some(u32::from(genre.suits(s)) * 6 + rng.below(16) as u32) };
                score.map(|n| (n, s))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        out.extend(found.into_iter().take(left).map(|(_, s)| (s.path.clone(), part)));
    }
    out
}

/// The part file `path` plays, from its name alone.
pub fn part_of(source: &Source) -> Part {
    match Instrument::of(Path::new(source.path())) {
        Instrument::Kick => Part::Kick,
        Instrument::Snare => Part::Snare,
        Instrument::ClosedHat => Part::Hat,
        Instrument::OpenHat => Part::Open,
        Instrument::Cymbal => Part::Ride,
        _ => Part::Percussion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_genre_has_two_bars_and_a_beat() {
        for g in GENRES {
            for l in [g.kick, g.snare, g.hat, g.open] {
                assert_eq!(l.len(), usize::from(STEPS), "{}", g.name);
            }
            let mut rng = Rng(7);
            for part in [Part::Kick, Part::Snare, Part::Hat, Part::Open, Part::Percussion] {
                let v = g.steps(part, &mut rng);
                assert!(!v.is_empty() || part == Part::Open, "{} {part:?}", g.name);
                assert!(v.iter().all(|k| *k < STEPS) && v.windows(2).all(|w| w[0] < w[1]), "{} {part:?}", g.name);
            }
        }
    }
}
