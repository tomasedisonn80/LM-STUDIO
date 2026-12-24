// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Traveler: each key moves over a sample along a path of its own, as a hand moves a record.
//!
//! It plays the channels of FL's Wave Traveller, whose manual page its controls follow. There every one of the
//! keyboard's notes has a patch whose path has any number of points; here the twelve keys of an octave have one each, the
//! same in every octave, with nine points at even distances joined by the manual's curves, and eight levels where 0 % is
//! a mute. The saved state's layout is not public: a file's bytes are kept, and its patches play as Lemon Studio's own.

use std::sync::{Arc, LazyLock};

use super::tape::{self, Tape};
use crate::def::{made, sec, tab, Def, Page, Sec, Unit};
use crate::instrument;
use crate::parts::smooth;
use crate::voices::{Ctx, Mode, Note, Sound};

const KEYS: usize = 12;
const POINTS: usize = 9;
const LEVELS: usize = 8;

// A patch's settings, from its first.
const FROM: usize = 0;
const TO: usize = 1;
const SPEED: usize = 2;
const STEPS: usize = 3;
const TEMPO: usize = 4;
const ATTACK: usize = 5;
const RELEASE: usize = 6;
const CURVE: usize = 7;
const TENSION: usize = 8;
const POINT: usize = 9;
const LEVEL: usize = POINT + POINTS;
const PATCH: usize = LEVEL + LEVELS;
const COUNT: usize = KEYS * PATCH + 1;

const CURVES: [&str; 5] = ["Half cosine", "Line", "Quarter sine", "Quarter cosine", "Tension"];

/// The patches a new instance has: the curve, the steps, the points (%) and the levels (%).
const KIT: [(i32, i32, [i32; POINTS], [i32; LEVELS]); KEYS] = [
    // Forward, back and there and back
    (1, 80, [0, 12, 25, 37, 50, 62, 75, 87, 100], [100; LEVELS]),
    (1, 40, [100, 87, 75, 62, 50, 37, 25, 12, 0], [100; LEVELS]),
    (0, 40, [0, 25, 50, 75, 100, 75, 50, 25, 0], [100; LEVELS]),
    // Baby, forward (chopped), tear, chirp
    (0, 40, [0, 40, 0, 40, 0, 40, 0, 40, 0], [100; LEVELS]),
    (0, 40, [0, 50, 0, 50, 0, 50, 0, 50, 0], [100, 0, 100, 0, 100, 0, 100, 0]),
    (0, 40, [0, 25, 30, 60, 40, 35, 10, 5, 0], [100; LEVELS]),
    (0, 40, [0, 60, 0, 60, 0, 60, 0, 60, 0], [100, 60, 30, 100, 100, 60, 30, 100]),
    // Transformer, scribble, drag, brake, spin up
    (1, 40, [0, 15, 30, 45, 60, 45, 30, 15, 0], [100, 0, 100, 0, 100, 0, 100, 0]),
    (0, 20, [20, 32, 20, 32, 20, 32, 20, 32, 20], [100; LEVELS]),
    (0, 80, [0, 10, 25, 45, 55, 50, 35, 15, 0], [100; LEVELS]),
    (3, 80, [0, 22, 41, 57, 70, 80, 87, 91, 92], [100, 100, 100, 100, 90, 80, 60, 30]),
    (1, 80, [0, 1, 5, 12, 22, 35, 52, 73, 100], [30, 60, 90, 100, 100, 100, 100, 100]),
];

const NAMES: [&str; KEYS] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn fade(v: i32) -> f64 {
    2.0 * (f64::from(v) / 1000.0).powi(3)
}

static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    let mut t = Vec::with_capacity(COUNT);
    for (k, (curve, steps, points, levels)) in KIT.iter().enumerate() {
        let mut put = |id: String, name: String, cap: &'static str, unit, range, start| {
            t.push(Def {
                id: made(format!("key{}_{id}", k + 1)),
                name: made(format!("{} {name}", NAMES[k])),
                cap,
                unit,
                range,
                start,
            });
        };
        let mut one = |id: &str, name: &str, cap, unit, range, start| put(id.into(), name.into(), cap, unit, range, start);
        one("start", "start", "START", Unit::Percent(1000), (0, 1000), 0);
        one("end", "end", "END", Unit::Percent(1000), (0, 1000), 1000);
        one("speed", "speed", "SPEED", Unit::Percent(100), (5, 800), 100);
        one("steps", "length in steps", "STEPS", Unit::Tenths, (5, 640), *steps);
        one("tempo", "length from the tempo", "TEMPO", Unit::Switch, (0, 1), 1);
        one("attack", "attack", "ATT", Unit::Time(fade), (0, 1000), 60);
        one("release", "release", "REL", Unit::Time(fade), (0, 1000), 220);
        one("curve", "curve", "", Unit::Named(&CURVES), (0, CURVES.len() as i32 - 1), *curve);
        one("tension", "tension", "TENSION", Unit::Signed(1000), (-1000, 1000), 500);
        const P: [&str; POINTS] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
        for (i, x) in points.iter().enumerate() {
            one(&format!("point{}", i + 1), &format!("point {}", i + 1), P[i], Unit::Percent(100), (0, 100), *x);
        }
        for (i, x) in levels.iter().enumerate() {
            one(&format!("level{}", i + 1), &format!("level {}", i + 1), P[i], Unit::Percent(100), (0, 100), *x);
        }
    }
    t.push(crate::def::pct("volume", "Volume", "VOLUME", 800));
    assert_eq!(t.len(), COUNT);
    t
});

const SECS: [Sec; 4 * KEYS + 1] = {
    let mut all = [const { sec("", 1, 0) }; 4 * KEYS + 1];
    let mut k = 0;
    while k < KEYS {
        all[4 * k] = tab(NAMES[k], "REGION AND SPEED", 1, 5);
        all[4 * k + 1] = sec("ENVELOPE AND CURVE", 1, 4);
        all[4 * k + 2] = crate::def::line("WAVE PATH", 1, POINTS);
        all[4 * k + 3] = crate::def::line("VOLUME PATH", 1, LEVELS);
        k += 1;
    }
    all[4 * KEYS] = tab("MASTER", "MASTER", 1, 1);
    all
};

const PAGE: Page = Page {
    name: "Lemon Traveler",
    word: "TRAVELER",
    about: "Lemon Studio's scratching sample player",
    secs: &SECS,
    picture: None,
    text: Some(tape::file_line::<COUNT>()),
};

/// How far between two points the curve is, `t` of the way.
fn between(curve: i32, tension: f32, t: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    match curve {
        0 => 0.5 - 0.5 * (PI * t).cos(),
        1 => t,
        2 => (FRAC_PI_2 * t).sin(),
        3 => 1.0 - (FRAC_PI_2 * t).cos(),
        _ => t.powf(4f32.powf(tension)),
    }
}

/// The path's height `t` (0..1) of the way through the phrase.
fn path(v: &[i32], t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0) * (POINTS - 1) as f32;
    let k = (x as usize).min(POINTS - 2);
    let (a, b) = (v[POINT + k] as f32 / 100.0, v[POINT + k + 1] as f32 / 100.0);
    a + (b - a) * between(v[CURVE], v[TENSION] as f32 / 1000.0, x - k as f32)
}

pub struct Deck {
    tape: Option<Arc<Tape>>,
    own: Arc<Tape>,
}

pub struct Hand {
    t: f32,
    level: f32,
    gate: f32,
    age: f32,
}

impl Sound for Deck {
    type Voice = Hand;
    type Bank = Tape;

    fn new(_rate: f32) -> Deck {
        LazyLock::force(&TABLE);
        Deck { tape: None, own: Arc::new(tape::shout()) }
    }
    fn load(text: &str) -> Option<Tape> {
        Tape::read(text)
    }
    fn take(&mut self, bank: Option<Arc<Tape>>) -> Option<Arc<Tape>> {
        std::mem::replace(&mut self.tape, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(16)
    }

    fn start(&mut self, _n: &Note, _c: &Ctx) -> Hand {
        Hand { t: 0.0, level: 0.0, gate: 1.0, age: 0.0 }
    }

    fn render(&mut self, h: &mut Hand, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let tape = self.tape.as_ref().unwrap_or(&self.own);
        let at = usize::from(n.key % 12) * PATCH;
        let v = &c.v[at..at + PATCH];
        let len = tape.len() as f32;
        let (from, to) = (v[FROM] as f32 / 1000.0 * len, v[TO] as f32 / 1000.0 * len);
        // How long the phrase takes: so many steps, or as long as the region plays at the speed.
        let mut seconds = if v[TEMPO] != 0 {
            v[STEPS] as f32 / 10.0 * 15.0 / c.tempo / (v[SPEED] as f32 / 100.0)
        } else {
            (to - from).abs() / tape.rate / (v[SPEED] as f32 / 100.0)
        };
        // The pitch wheel and slides move the hand's speed.
        seconds = (seconds / crate::parts::semitones(n.pitch - f32::from(n.key))).max(0.01);
        let step = 1.0 / (seconds * c.rate);
        let (attack, release) = (fade(v[ATTACK]) as f32, fade(v[RELEASE]) as f32);
        let slew = smooth(120.0, c.rate);
        let shut = 1.0 / (release.max(0.003) * c.rate);
        let gain = 1.1 * n.velocity * c.n(COUNT - 1);
        for (a, b) in l.iter_mut().zip(r) {
            let place = from + (to - from) * path(v, h.t);
            let (x, y) = tape.at(f64::from(place));
            let k = ((h.t * LEVELS as f32) as usize).min(LEVELS - 1);
            h.level += (v[LEVEL + k] as f32 / 100.0 - h.level) * slew;
            let e = (h.age / attack.max(1e-4)).min(1.0) * h.gate.max(0.0) * h.level * gain;
            *a += x * e;
            *b += y * e;
            h.age += 1.0 / c.rate;
            h.t += step;
            // At the end of the path the hand rests: nothing moves, nothing sounds.
            if !n.on || h.t >= 1.0 {
                h.gate -= shut.max(if h.t >= 1.0 { 1.0 / (0.004 * c.rate) } else { 0.0 });
            }
        }
        h.gate > 0.0
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(Traveler, Deck, PAGE, defs(), "lemon-traveler", b"LemonStudioTravl", [Sampler], &["Wave Traveller", "Wave Traveler"],
    const FILE_SAMPLE: bool = true;,
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = super::tape::sound_file(words);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn a_straight_path_plays_the_sample_as_it_is() {
        let own = tape::shout();
        let set = [("key1_tempo", 0), ("key1_attack", 0)];
        let h = check::play::<Traveler>(&set, "", &[(60, 0.8, 0.0, 2.0)], 1.0, 0.0);
        let g = 1.1 * 0.8 * 0.8;
        for k in (5000..40000).step_by(997) {
            // Between points the hand is right to a hundredth of the way at worst.
            let near = (k - 300..k + 300).map(|i| (own.l[i] * g - h.l[k]).abs()).fold(f32::MAX, f32::min);
            assert!(near < 0.05, "{k}: {near}");
        }
    }

    #[test]
    fn every_setting_of_a_patch_counts() {
        let notes = [(60, 0.8, 0.0, 1.05), (60, 0.8, 1.05, 1.15)];
        let base = [("key1_curve", 4), ("key1_level3", 50)];
        let tempo = [("key1_tempo", 0), ("key1_curve", 0)];
        for (base, skip) in [(&base[..], &[][..]), (&tempo[..], &["key1_tension", "key1_steps"][..])] {
            let plain = check::play::<Traveler>(base, "", &notes, 1.4, 0.0);
            for d in &TABLE[..PATCH] {
                let moved = [d.range.0, d.range.1].iter().any(|&x| {
                    let mut set = base.to_vec();
                    set.push((d.id, x));
                    let h = check::play::<Traveler>(&set, "", &notes, 1.4, 0.0);
                    h.l.iter().zip(&plain.l).any(|(a, b)| (a - b).abs() > 1e-4)
                });
                // Only a length from the tempo has steps, and only one curve a tension.
                assert!(moved || skip.contains(&d.id), "{}", d.id);
            }
        }
    }

    #[test]
    fn every_key_scratches_and_stops() {
        for key in 60..72 {
            let h = check::play::<Traveler>(&[], "", &[(key, 0.8, 0.0, 1.5)], 2.0, 0.0);
            assert!((0.05..1.0).contains(&h.peak()) && !h.rings, "{key}: {}", h.peak());
        }
    }
}
