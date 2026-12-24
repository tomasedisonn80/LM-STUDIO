// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Roulette: a number is a sound. Lemon Studio's additive synthesizer (Smith) with one of its four billion random
//! presets, and an enhancer behind it.
//!
//! It plays the channels of FL's Autogun, which is Ogun's engine with a preset number, as this is Smith's. What sound
//! belongs to which number is Ogun's own and not public, so the same number sounds different here. Nor is the saved
//! state's layout: a file's bytes are kept.

use std::sync::Arc;

use os_engine::effects::planar::Planar;
use os_engine::effects::soundgoodizer::Sweetener;
use smith::ctl::random_preset;
use smith::synth::{NoteOn, Patch, Smith};

use crate::def::{line, names, pct, Def, Line, Page, Unit, NUMBER};
use crate::instrument;
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const VOLUME: usize = 0;
const DUST: usize = 1;
const KIND: usize = 2;
const SIZE: usize = 3;

const DEFS: [Def; SIZE] = [
    crate::def::def("volume", "Volume", "VOLUME", Unit::Percent(1000), (0, 2000), 1000),
    pct("magic_dust", "Magic dust", "DUST", 500),
    names("dust_kind", "Dust kind", &["A", "B", "C", "D"], 0),
];

const PAGE: Page = Page {
    name: "Lemon Roulette",
    word: "ROULETTE",
    about: "Lemon Studio's synthesizer of four billion presets",
    secs: &[line("OUT", 1, 3)],
    picture: None,
    text: Some(Line {
        id: NUMBER,
        heading: "PRESET",
        show: |b| {
            let status = match number(state::text(b, SIZE)) {
                Some(_) => "A preset's number, 1 to 4294967296. Click to type or paste one",
                None => "Not a number from 1 to 4294967296: preset 1 plays",
            };
            let text = state::text(b, SIZE);
            (if text.is_empty() { FIRST.to_string() } else { text.into() }, status.into())
        },
        edit: |b, t| state::with_text(b, SIZE, t),
    }),
};

/// The preset a new instance has.
const FIRST: u64 = 7;
const LAST: u64 = 1 << 32;

fn number(text: &str) -> Option<u64> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    if digits.is_empty() { Some(FIRST) } else { digits.parse().ok().filter(|n| (1..=LAST).contains(n)) }
}

type Act = fn(&[u8], &[i32]) -> Option<Vec<u8>>;

/// The preset `by` further on, round the ends.
fn turned(b: &[u8], by: i64) -> Option<Vec<u8>> {
    let n = number(state::text(b, SIZE)).unwrap_or(1) as i64;
    let n = (n - 1 + by).rem_euclid(LAST as i64) + 1;
    Some(state::with_text(b, SIZE, &n.to_string()))
}

/// The editor's buttons beside the number: id, caption, hint and what each does to the saved state.
pub(crate) fn buttons() -> [(&'static str, &'static str, &'static str, Act); 3] {
    fn random(b: &[u8], _: &[i32]) -> Option<Vec<u8>> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
        let mut noise = crate::parts::Noise::new(now.subsec_nanos() ^ now.as_secs() as u32);
        noise.bits();
        Some(state::with_text(b, SIZE, &(u64::from(noise.bits()) + 1).to_string()))
    }
    [
        ("previous", "Prev", "The preset before this one", |b, _| turned(b, -1)),
        ("next", "Next", "The preset after this one", |b, _| turned(b, 1)),
        ("random", "Random", "Any preset", random),
    ]
}

pub struct Wheel {
    smith: Smith,
    dust: Sweetener,
    bank: Option<Arc<Patch>>,
    first: Arc<Patch>,
    tempo: f32,
}

pub struct Voice {
    id: u64,
    on: bool,
}

fn patch(n: u64) -> Patch {
    Patch::new(random_preset((n - 1) as u32))
}

fn cents(n: &Note) -> f32 {
    (n.pitch - 60.0) * 100.0
}

impl Sound for Wheel {
    type Voice = Voice;
    type Bank = Patch;

    fn new(rate: f32) -> Wheel {
        let first = Arc::new(patch(FIRST));
        let mut smith = Smith::new(rate.round() as u32);
        smith.set_patch_arc(first.clone());
        let dust = Sweetener::new(rate.round() as u32, &[0, 500]);
        Wheel { smith, dust, bank: None, first, tempo: 0.0 }
    }
    fn load(text: &str) -> Option<Patch> {
        Some(patch(number(text).unwrap_or(1)))
    }
    fn take(&mut self, bank: Option<Arc<Patch>>) -> Option<Arc<Patch>> {
        self.smith.set_patch_arc(bank.clone().unwrap_or(self.first.clone()));
        std::mem::replace(&mut self.bank, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(16)
    }

    fn start(&mut self, n: &Note, _c: &Ctx) -> Voice {
        let levels = citrus_levels(cents(n));
        Voice { id: self.smith.note_on(NoteOn { levels, velocity: n.velocity }), on: true }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, _c: &Ctx, _l: &mut [f32], _r: &mut [f32]) -> bool {
        self.smith.bend(v.id, cents(n));
        if v.on && !n.on {
            self.smith.note_off(v.id);
            v.on = false;
        }
        self.smith.sounds(v.id)
    }

    /// The engine renders all notes at once, with its own effects.
    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        if c.tempo != self.tempo {
            self.tempo = c.tempo;
            self.smith.set_tempo(f64::from(c.tempo));
        }
        let (mut x, mut y) = ([0.0; STEP], [0.0; STEP]);
        let n = l.len();
        self.smith.render(&mut x[..n], &mut y[..n]);
        self.dust.set(&[c.v[KIND], c.v[DUST]]);
        self.dust.process(&mut x[..n], &mut y[..n]);
        let gain = c.n(VOLUME) * 0.7;
        for ((a, b), (x, y)) in l.iter_mut().zip(r).zip(x.iter().zip(&y)) {
            *a += x * gain;
            *b += y * gain;
        }
    }

    fn tail(&self, _c: &Ctx) -> f32 {
        4.0
    }

    fn reset(&mut self) {
        self.smith.reset();
        self.dust.reset();
    }
}

fn citrus_levels(pitch: f32) -> citrus::voice::Levels {
    citrus::voice::Levels { vol: 1.0, pan: 0.0, pitch, mod_x: 0.0, mod_y: 0.0 }
}

instrument!(Roulette, Wheel, PAGE, self::DEFS, "lemon-roulette", b"LemonStudioRoult", [Synthesizer], &["Autogun"]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;
    use crate::Instrument;

    #[test]
    fn settings_and_numbers_count() {
        check::every_setting_counts::<Roulette>(&[], &[], 0.4);
        let play = |text: &str| check::play::<Roulette>(&[], text, &[(60, 0.8, 0.0, 0.3)], 0.5, 0.0).l;
        assert!(play("7") == play("") && play("4294967296") != play("7") && play("nonsense") == play("1"));
        for n in ["1", "1000", "123456789", "4294967295"] {
            let h = check::play::<Roulette>(&[], n, &[(60, 0.8, 0.0, 1.0)], 1.2, 0.0);
            assert!((0.01..4.0).contains(&h.peak()), "{n}: {}", h.peak());
        }
    }

    #[test]
    fn the_buttons_turn_the_number() {
        let b = crate::state::blank::<Roulette>();
        assert_eq!(Roulette::defs().len(), SIZE);
        let to = |b: &[u8], k: usize| buttons()[k].3(b, &[]).unwrap();
        let last = state::with_text(&b, SIZE, "4294967296");
        assert_eq!(state::text(&to(&last, 1), SIZE), "1");
        assert_eq!(state::text(&to(&to(&last, 1), 0), SIZE), "4294967296");
        assert!(number(state::text(&to(&b, 2), SIZE)).is_some());
    }
}
