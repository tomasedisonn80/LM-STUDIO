// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Drumpad: one struck membrane, played in tune over the keyboard.
//!
//! It plays the channels of FL's Drumpad, which is one pad of Drumaxx, as this is one pad of
//! [`crate::deep::drumhead`]: the model and the settings are the same. Middle C plays the drum as it is set. The saved
//! state's layout is not public, so a file's bytes are kept and the drum starts as Lemon Studio's own.

use std::sync::LazyLock;

use crate::deep::drumhead::{Drum, M_RETRIG, PAD, TABLE as KIT};
use crate::def::{line, sec, Def, Page};
use crate::instrument;
use crate::voices::{Ctx, Mode, Note, Sound};

/// Muting, solo, the cut group and the key belong to a pad in a kit.
const LEFT_OUT: std::ops::Range<usize> = 2..6;
const COUNT: usize = PAD - 4;

/// The first pad of the kit with the settings of a middle tom, softer as chords add up.
static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    const LIKE: usize = 8;
    (0..PAD)
        .filter(|k| !LEFT_OUT.contains(k))
        .map(|k| {
            let d = &KIT[k];
            let name = d.name.trim_start_matches("Pad 1 ");
            let name = crate::def::made(name[..1].to_uppercase() + &name[1..]);
            Def { id: d.id.trim_start_matches("pad1_"), name, start: if k == 0 { 330 } else { KIT[LIKE * PAD + k].start }, ..*d }
        })
        .collect()
});

const PAGE: Page = Page {
    name: "Lemon Drumpad",
    word: "DRUMPAD",
    about: "Lemon Studio's modelled drum",
    secs: &[
        line("DRUM", 1, 2),
        sec("MALLET", 1, 5),
        line("MEMBRANE", 1, 7),
        sec("LOW", 1, 2),
        line("SWEEP", 1, 3),
        sec("MID", 1, 7),
        line("HIGH", 1, 3),
        sec("OUT", 1, 3),
        line("VELOCITY", 1, 8),
    ],
    picture: None,
    text: None,
};

const DRUMS: usize = 10;

pub struct Pads {
    drums: Vec<(Drum, u8)>,
    strokes: u64,
}

pub struct Voice(usize, u64);

impl Sound for Pads {
    type Voice = Voice;
    type Bank = ();

    fn new(_rate: f32) -> Pads {
        LazyLock::force(&TABLE);
        Pads { drums: (0..DRUMS as u32).map(|k| (Drum::new(k), 0)).collect(), strokes: 0 }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(24)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        self.strokes += 1;
        // The key's own drum if it still rings, else a silent one, else the one struck longest ago.
        let k = (0..DRUMS)
            .find(|&k| self.drums[k].0.owner != 0 && self.drums[k].1 == n.key)
            .or_else(|| (0..DRUMS).min_by_key(|&k| self.drums[k].0.owner))
            .unwrap_or(0);
        let (drum, key) = &mut self.drums[k];
        if *key != n.key {
            drum.owner = 0;
            *key = n.key;
        }
        drum.struck(c.on(M_RETRIG - LEFT_OUT.end + LEFT_OUT.start), 1, n.velocity, self.strokes);
        Voice(k, self.strokes)
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let drum = &mut self.drums[v.0].0;
        if drum.owner != v.1 {
            return false;
        }
        let mut s = [0; PAD];
        s[..LEFT_OUT.start].copy_from_slice(&c.v[..LEFT_OUT.start]);
        s[LEFT_OUT.end..].copy_from_slice(&c.v[LEFT_OUT.start..COUNT]);
        drum.beat(&s, n.pitch - 60.0, c, l, r)
    }

    fn reset(&mut self) {
        for (d, _) in &mut self.drums {
            d.owner = 0;
            d.still();
        }
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(Drumpad, Pads, PAGE, defs(), "lemon-drumpad", b"LemonStudioDrPad", [Drum], &["Drumpad"]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        let base = [
            ("sweep_level", 300),
            ("mid_level", 300),
            ("mid_eq_level", 300),
            ("high_level", 300),
            ("mallet_noise", 400),
            ("velocity2_target", 10),
            ("velocity3_target", 25),
            ("velocity4_target", 11),
        ];
        check::every_setting_counts::<Drumpad>(&base, &[], 0.5);
    }

    #[test]
    fn keys_tune_the_drum() {
        let play = |key| check::play::<Drumpad>(&[("sweep_level", 0)], "", &[(key, 0.8, 0.0, 0.1)], 8.0, 0.0);
        let (a, b) = (play(60), play(72));
        assert!((0.1..1.1).contains(&a.peak()) && !a.rings && !b.rings, "{}", a.peak());
        // The lowest mode is where the tension and the size put it, an octave apart.
        let best = |h: &check::Heard, from: u32| {
            (from..2 * from).map(|k| k as f32).max_by(|x, y| h.tone(*x, 0.05, 0.6).total_cmp(&h.tone(*y, 0.05, 0.6))).unwrap()
        };
        let (low, high) = (best(&a, 68), best(&b, 136));
        assert!((90.0..101.0).contains(&low) && (180.0..202.0).contains(&high), "{low} {high}");
    }
}
