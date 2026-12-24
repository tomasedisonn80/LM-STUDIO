// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Loop Cutter: a loop in slices, one to a key, each with settings of its own.
//!
//! It plays the channels of FL's Fruity Slicer 2, whose manual page its controls follow. The first 32 slices have a pad
//! each; those after them share the last pad's settings. The saved state's layout is not public: a file's bytes are kept
//! and its sample is found by its name. Slices are the file's own markers, detected or even; they are not moved by hand.

use std::sync::{Arc, LazyLock};

use super::tape::{self, Tape};
use crate::deep::sides;
use crate::def::{def, line, made, names, sec, switch, tab, Def, Page, Sec, Unit};
use crate::instrument;
use crate::parts::{semitones, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound};

const PADS: usize = 32;

const CUT: usize = 0;
const BPM: usize = 1;
const STRETCH: usize = 2;
const CHROMATIC: usize = 3;
const PAD: usize = 4;
const MONO: usize = 5;
const SEMIS: usize = 6;
const FINE: usize = 7;
const KEY: usize = 8;
const VOLUME: usize = 9;
const OWN: usize = 10;

// A pad's settings, from its first.
const GAIN: usize = 0;
const PAN: usize = 1;
const ATTACK: usize = 2;
const RELEASE: usize = 3;
const PITCH: usize = 4;
const DETUNE: usize = 5;
const FILTER: usize = 6;
const CUTOFF: usize = 7;
const RES: usize = 8;
const TO_END: usize = 9;
const HOLD: usize = 10;
const REVERSE: usize = 11;
const EACH: usize = 12;

const COUNT: usize = OWN + PADS * EACH;

const CUTS: [&str; 10] = ["Built-in", "Dull", "Medium", "Sharp", "1/6", "1/4", "1/3", "1/2", "Beat", "None"];

fn fade(v: i32) -> f64 {
    4.0 * (f64::from(v) / 1000.0).powi(3)
}

const MASTER: [Def; OWN] = [
    def("slicing", "Slicing", "", Unit::Listed(&CUTS), (0, CUTS.len() as i32 - 1), 0),
    def("loop_tempo", "The loop's tempo (0: found)", "BPM", Unit::Tenths, (0, 3000), 0),
    names("stretch", "Time stretch", &["None", "Resample", "Stretch"], 1),
    switch("chromatic", "One slice on all keys", "CHROMATIC", false),
    def("chromatic_pad", "Slice on all keys", "SLICE", Unit::Count, (1, PADS as i32), 1),
    switch("mono", "Monophonic", "MONO", false),
    def("semitones", "Semitones", "SEMI", Unit::Cents(100), (-24, 24), 0),
    def("cents", "Cents", "CENTS", Unit::Cents(1), (-100, 100), 0),
    def("first_key", "First slice's key", "KEY", Unit::Count, (0, 127), 60),
    crate::def::pct("volume", "Volume", "VOLUME", 800),
];

static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    let mut t: Vec<Def> = MASTER.iter().map(|d| Def { ..*d }).collect();
    for p in 1..=PADS {
        let mut put = |id: &str, name: &str, cap: &'static str, unit, range, start| {
            t.push(Def { id: made(format!("pad{p}_{id}")), name: made(format!("Slice {p} {name}")), cap, unit, range, start });
        };
        put("gain", "gain", "GAIN", Unit::Percent(1000), (0, 2000), 1000);
        put("pan", "pan", "PAN", Unit::Signed(1000), (-1000, 1000), 0);
        put("attack", "attack", "ATT", Unit::Time(fade), (0, 1000), 0);
        put("release", "release", "REL", Unit::Time(fade), (0, 1000), 200);
        put("transpose", "transpose", "SEMI", Unit::Cents(100), (-24, 24), 0);
        put("detune", "detune", "CENTS", Unit::Cents(1), (-100, 100), 0);
        put("filter", "filter", "", Unit::Named(&["Off", "LP12", "HP12", "BP"]), (0, 3), 0);
        put("cutoff", "cutoff", "CUTOFF", Unit::Hertz(crate::def::cutoff), (0, 1000), 700);
        put("res", "resonance", "RES", Unit::Percent(1000), (0, 1000), 200);
        put("to_end", "play to end", "TO END", Unit::Switch, (0, 1), 0);
        put("hold", "hold", "HOLD", Unit::Switch, (0, 1), 0);
        put("reverse", "reverse", "REVERSE", Unit::Switch, (0, 1), 0);
    }
    assert_eq!(t.len(), COUNT);
    t
});

const SECS: [Sec; 3 + PADS] = {
    const TABS: [&str; PADS / 4] = ["1 - 4", "5 - 8", "9 - 12", "13 - 16", "17 - 20", "21 - 24", "25 - 28", "29 - 32"];
    const NAMES: [&str; PADS] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
        "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    ];
    let mut all = [const { sec("", 1, 0) }; 3 + PADS];
    all[0] = tab("LOOP", "SLICING", 2, 2);
    all[1] = sec("KEYS", 2, 4);
    all[2] = sec("PITCH AND LEVEL", 2, 4);
    let mut p = 0;
    while p < PADS {
        all[3 + p] = if p % 4 == 0 { tab(TABS[p / 4], NAMES[p], 1, EACH) } else { line(NAMES[p], 1, EACH) };
        p += 1;
    }
    all
};

const PAGE: Page = Page {
    name: "Lemon Loop Cutter",
    word: "CUTTER",
    about: "Lemon Studio's loop slicer with settings for every slice",
    secs: &SECS,
    picture: None,
    text: Some(tape::file_line::<COUNT>()),
};

/// The slices' starts, or how many there are when they are even.
enum Cuts<'a> {
    At(&'a [u32]),
    Even(usize),
}

impl Cuts<'_> {
    fn of(t: &Tape, how: i32, beats: f32) -> Cuts<'_> {
        let even = |per: f32| Cuts::Even(((beats * per).round() as usize).clamp(1, 512));
        match how {
            0 if !t.marks.is_empty() => Cuts::At(&t.marks),
            0 | 2 => Cuts::At(&t.jumps[1]),
            1 => Cuts::At(&t.jumps[0]),
            3 => Cuts::At(&t.jumps[2]),
            4 => even(6.0),
            5 => even(4.0),
            6 => even(3.0),
            7 => even(2.0),
            8 => even(1.0),
            _ => Cuts::Even(1),
        }
    }
    /// Where slice `k` is, in frames.
    fn slice(&self, k: usize, len: usize) -> Option<(f64, f64)> {
        match self {
            Cuts::At(x) => {
                let end = x.get(k + 1).map_or(len as f64, |&x| f64::from(x));
                x.get(k).map(|&x| (f64::from(x), end))
            }
            Cuts::Even(n) => (k < *n).then(|| (k as f64 * len as f64 / *n as f64, (k + 1) as f64 * len as f64 / *n as f64)),
        }
    }
}

pub struct Cutter {
    tape: Option<Arc<Tape>>,
    own: Arc<Tape>,
}

/// One of two windows a stretched slice is read through.
#[derive(Clone, Copy, Default)]
struct Window {
    at: f64,
    t: f32,
    first: bool,
}

pub struct Voice {
    slice: usize,
    /// From where to where it plays, and how far along it is, in frames.
    from: f64,
    to: f64,
    gone: f64,
    windows: [Window; 2],
    begun: bool,
    level: f32,
    gate: f32,
    filters: [Svf; 2],
}

/// How long a window is, seconds. Drums keep their edges, tones their pitch.
const WINDOW: f32 = 0.06;

/// Where a slice's settings start.
fn pad(slice: usize) -> usize {
    OWN + slice.min(PADS - 1) * EACH
}

impl Cutter {
    /// The loop's beats: from the tempo given, or the file's.
    fn beats(t: &Tape, c: &Ctx) -> f32 {
        match c.v[BPM] {
            0 => t.beats,
            bpm => t.len() as f32 / t.rate * bpm as f32 / 600.0,
        }
    }

    fn voice(&self, n: &Note, c: &Ctx) -> Voice {
        let t = self.tape.as_ref().unwrap_or(&self.own);
        let slice = if c.on(CHROMATIC) { Some(c.v[PAD] as usize - 1) } else { usize::try_from(i32::from(n.key) - c.v[KEY]).ok() };
        let cuts = Cuts::of(t, c.v[CUT], Self::beats(t, c));
        let (from, to) = slice.and_then(|k| cuts.slice(k, t.len())).unwrap_or((0.0, 0.0));
        let slice = slice.unwrap_or(0);
        let to = if c.on(pad(slice) + TO_END) && to > from { t.len() as f64 } else { to };
        Voice {
            slice,
            from,
            to,
            gone: 0.0,
            windows: Default::default(),
            begun: false,
            level: 0.0,
            gate: 1.0,
            filters: Default::default(),
        }
    }
}

impl Sound for Cutter {
    type Voice = Voice;
    type Bank = Tape;

    fn new(_rate: f32) -> Cutter {
        LazyLock::force(&TABLE);
        Cutter { tape: None, own: Arc::new(tape::loop_of_drums()) }
    }
    fn load(text: &str) -> Option<Tape> {
        Tape::read(text)
    }
    fn take(&mut self, bank: Option<Arc<Tape>>) -> Option<Arc<Tape>> {
        std::mem::replace(&mut self.tape, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        if c.on(MONO) { Mode::Mono } else { Mode::Poly(24) }
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        self.voice(n, c)
    }

    fn follow(&mut self, v: &mut Voice, n: &Note, c: &Ctx, _legato: bool) {
        *v = self.voice(n, c);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let t = self.tape.as_ref().unwrap_or(&self.own);
        let p = &c.v[pad(v.slice)..][..EACH];
        let len = v.to - v.from;
        if len <= 0.0 {
            return false;
        }
        // Without stretching, everything about pitch is left out, as the manual says.
        let bent = if c.on(CHROMATIC) { n.pitch - c.v[KEY] as f32 } else { n.pitch - f32::from(n.key) };
        let keys = bent + (c.v[SEMIS] + p[PITCH]) as f32 + (c.v[FINE] + p[DETUNE]) as f32 / 100.0;
        let own = f64::from(t.rate / c.rate);
        let pitch = if c.v[STRETCH] == 0 { own } else { own * f64::from(semitones(keys)) };
        let stretched = c.v[STRETCH] == 2;
        // Stretched, the loop lasts as many of the song's beats as it has.
        let speed = if stretched {
            t.len() as f64 / f64::from(c.rate) / (f64::from(Self::beats(t, c)) * 60.0 / f64::from(c.tempo))
        } else {
            pitch
        };
        let back = p[REVERSE] != 0;
        let read = |x: f64| t.at(if back { v.to - 1.0 - x } else { v.from + x });
        let held = n.on || p[HOLD] != 0;
        let (attack, release) = (fade(p[ATTACK]) as f32, fade(p[RELEASE]) as f32);
        let (up, down) = (1.0 / (attack * c.rate).max(1.0), 1.0 / (release.max(0.002) * c.rate));
        let gain = p[GAIN] as f32 / 1000.0 * n.velocity * c.n(VOLUME);
        let (pl, pr) = sides(p[PAN] as f32 / 1000.0);
        let filter = Tuned::new(crate::def::cutoff(p[CUTOFF]) as f32, 0.29 + 0.68 * p[RES] as f32 / 1000.0, c.rate);
        // The last 2 ms fade, so that a slice never ends on an edge.
        let brim = 1.0 / (0.002 * f64::from(c.rate) * speed);
        let dt = 1.0 / (WINDOW * c.rate);
        for (a, b) in l.iter_mut().zip(r) {
            if v.gone >= len || v.gate <= 0.0 {
                return false;
            }
            let (mut x, mut y) = if stretched {
                if !v.begun {
                    v.begun = true;
                    v.windows = [Window { at: 0.0, t: 0.5, first: true }, Window { at: 0.0, t: 0.0, first: false }];
                }
                let (mut x, mut y) = (0.0, 0.0);
                for w in &mut v.windows {
                    // The first window opens at full level: the slice keeps its edge.
                    let g = if w.first && w.t < 0.5 { 1.0 } else { 0.5 - 0.5 * (std::f32::consts::TAU * w.t).cos() };
                    let (p, q) = read(w.at);
                    (x, y) = (x + p * g, y + q * g);
                    w.at += pitch;
                    w.t += dt;
                    if w.t >= 1.0 {
                        // It goes on where the slice is by now.
                        *w = Window { at: v.gone, t: w.t - 1.0, first: false };
                    }
                }
                (x, y)
            } else {
                read(v.gone)
            };
            let e = ((len - v.gone) * brim).min(1.0) as f32;
            v.gone += speed;
            v.level = if attack > 0.0 { (v.level + up).min(1.0) } else { 1.0 };
            if !held {
                v.gate -= down;
            }
            if p[FILTER] > 0 {
                let pick = |o: (f32, f32, f32)| [o.0, o.2, o.1][p[FILTER] as usize - 1];
                (x, y) = (pick(v.filters[0].step(x, &filter)), pick(v.filters[1].step(y, &filter)));
            }
            let g = gain * e * v.level * v.gate.max(0.0);
            *a += x * g * pl;
            *b += y * g * pr;
        }
        true
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(LoopCutter, Cutter, PAGE, defs(), "lemon-loop-cutter", b"LemonStudioCuttr", [Sampler], &["Fruity Slicer 2"],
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
    fn settings_count() {
        // The third slice is the first snare.
        let notes = [(60, 0.6, 0.0, 0.2), (62, 1.0, 0.2, 0.3), (62, 1.0, 0.3, 0.42)];
        let play = |set: &[(&str, i32)]| check::play::<LoopCutter>(set, "", &notes, 0.6, 0.5);
        let one: Vec<(&str, i32)> = vec![("stretch", 2), ("pad3_filter", 1), ("pad3_release", 300)];
        let plain = play(&one);
        assert!((0.1..1.2).contains(&plain.peak()));
        let at = OWN + 2 * EACH;
        for d in TABLE[..OWN].iter().chain(&TABLE[at..at + EACH]) {
            let mut most = 0.0f32;
            for x in [d.range.0, d.range.1, (d.range.0 + d.range.1) / 2] {
                let mut set = one.clone();
                if d.id == "chromatic_pad" {
                    set.push(("chromatic", 1));
                }
                set.push((d.id, x));
                let h = play(&set);
                assert!(h.peak() < 6.0 && h.l.iter().all(|x| x.is_finite()), "{} at {x}", d.id);
                most = h.l.iter().zip(&plain.l).fold(most, |m, (a, b)| m.max((a - b).abs()));
            }
            assert!(most > 1e-4, "{}", d.id);
        }
    }

    #[test]
    fn slices_play_in_order_and_stretch_with_the_song() {
        let own = tape::loop_of_drums();
        // One after another at the loop's own 120 BPM they give the loop again.
        let step = 0.25;
        let notes: Vec<_> = (0..16).map(|k| (60 + k as u8, 1.0, k as f32 * step, (k + 1) as f32 * step)).collect();
        let h = check::play::<LoopCutter>(&[("volume", 1000)], "", &notes, 4.0, 0.0);
        let (each, slice) = (11025, own.marks[1] as usize);
        let off = (0..16 * 10000).filter(|i| {
            let (k, i) = (i / 10000, i % 10000);
            (own.l[k * slice + i] - h.l[k * each + i]).abs() > 0.01
        });
        assert_eq!(off.count(), 0);
        // Stretched, the whole loop lasts its eight beats at the song's tempo.
        let whole = [("slicing", 9), ("stretch", 2), ("pad1_hold", 1)];
        let mut voices = crate::voices::Voices::<LoopCutter>::new(44100.0);
        voices.tempo = 100.0;
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        for (id, x) in whole {
            v[check::place::<LoopCutter>(id)] = x;
        }
        voices.note_on(60, 1.0, None, &v);
        let mut t = 0;
        while voices.has_voices() && t < 20000 {
            voices.render(&mut [0.0; 32], &mut [0.0; 32], &v);
            t += 1;
        }
        let seconds = t as f32 * 32.0 / 44100.0;
        assert!((seconds - 4.8).abs() < 0.02, "{seconds}");
        // A key past the last slice is silent.
        assert_eq!(check::play::<LoopCutter>(&[], "", &[(90, 1.0, 0.0, 0.2)], 0.3, 0.0).peak(), 0.0);
    }
}
