// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Key Envelopes: eight articulators, each a value for controller links made of up to seven sources a note
//! starts or sets: an envelope, an LFO, and curves read by the key, the velocity, modulation X and Y and chance.
//!
//! From the public manual page of Fruity Envelope Controller: the articulators, their sources, key ranges and knobs,
//! and that sources are multiplied when unipolar and added when bipolar. Lemon Studio's own choices: the ranges of the
//! times and speeds, that an articulator without a source leaves its links alone, and that one is let go when the last
//! key in its range is.

use std::sync::Arc;

use lemon_small_fx::notes::KEYS;
use lemon_small_fx::Control;
use os_ui::Rect;

use crate::deep::drawn::{self, Curve, Knee, POINTS};
use crate::def::{def, line, made, mid, sec, tab, Def, Page, Sec, Unit};
use crate::state;
use crate::voices::{Ctx, Note, Sound};

pub const ARTICULATORS: usize = 8;
const SOURCES: usize = 7;

// An articulator's settings, from its first one.
const MODE: usize = 0;
const BASE: usize = 1;
const ENVELOPE: usize = 2;
const LFO: usize = 3;
const LOW: usize = 4;
const HIGH: usize = 5;
/// A switch for each source.
const ON: usize = 6;
const ALWAYS_X: usize = 13;
const ALWAYS_Y: usize = 14;
/// Attack, decay, sustain and release.
const TIMES: usize = 15;
const SPEED: usize = 19;
const TENSION: usize = 20;
const SKEW: usize = 21;
const WIDTH: usize = 22;
const TEMPO: usize = 23;
const GLOBAL: usize = 24;
const SHOWN: usize = 25;
const POINT: usize = 26;
const EACH: usize = 27;
const X: usize = ARTICULATORS * EACH;
const Y: usize = X + 1;
const COUNT: usize = X + 2;

// The sources.
const S_ENVELOPE: usize = 0;
const S_LFO: usize = 1;
const S_KEY: usize = 2;
const S_VELOCITY: usize = 3;
const S_X: usize = 4;
const S_Y: usize = 5;
const S_RANDOM: usize = 6;
const SOURCE_NAMES: [&str; SOURCES] = ["Envelope", "LFO", "Key", "Velocity", "Mod X", "Mod Y", "Random"];

pub const OUTPUTS: [&str; ARTICULATORS] = [
    "Articulator 1", "Articulator 2", "Articulator 3", "Articulator 4", "Articulator 5", "Articulator 6", "Articulator 7",
    "Articulator 8",
];

const POINT_NAMES: [&str; POINTS] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21",
    "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
];

/// An LFO's cycles a second: 0.05 to 50.
fn speed(v: i32) -> f64 {
    0.05 * 1000f64.powf(f64::from(v) / 1000.0)
}

fn defs() -> Vec<Def> {
    let mut t = Vec::with_capacity(COUNT);
    for a in 1..=ARTICULATORS {
        let id = |s: &str| made(format!("{s}{a}"));
        let name = |s: &str| made(format!("Articulator {a} {s}"));
        let on = |i: &str, n: &str, cap, on: bool| def(id(i), name(n), cap, Unit::Switch, (0, 1), i32::from(on));
        t.push(def(id("mode"), name("mode"), "", Unit::Named(&["Unipolar", "Bipolar"]), (0, 1), 0));
        t.push(mid(id("base"), name("base"), "BASE", 0));
        t.push(mid(id("env"), name("envelope amount"), "ENVELOPE", 1000));
        t.push(mid(id("lfo"), name("LFO amount"), "LFO", 1000));
        t.push(def(id("low"), name("lowest key"), "LOWEST", Unit::Named(&KEYS), (0, 127), 0));
        t.push(def(id("high"), name("highest key"), "HIGHEST", Unit::Named(&KEYS), (0, 127), 127));
        for (source, cap) in ["ENVELOPE", "LFO", "KEY", "VELOCITY", "MOD X", "MOD Y", "RANDOM"].into_iter().enumerate() {
            let what = format!("uses {}", SOURCE_NAMES[source]);
            t.push(on(&format!("on{source}_"), &what, cap, a == 1 && source == S_ENVELOPE));
        }
        t.push(on("always_x", "follows X between notes", "X ALWAYS", false));
        t.push(on("always_y", "follows Y between notes", "Y ALWAYS", false));
        t.push(mid(id("attack"), name("attack time"), "ATTACK", 0));
        t.push(mid(id("decay"), name("decay time"), "DECAY", 0));
        t.push(mid(id("sustain"), name("sustain level"), "SUSTAIN", 0));
        t.push(mid(id("release"), name("release time"), "RELEASE", 0));
        t.push(def(id("speed"), name("LFO speed"), "SPEED", Unit::Hertz(speed), (0, 1000), 434));
        t.push(mid(id("tension"), name("LFO tension"), "TENSION", 0));
        t.push(mid(id("skew"), name("LFO skew"), "SKEW", 0));
        t.push(mid(id("width"), name("LFO pulse width"), "WIDTH", 0));
        t.push(on("tempo", "LFO follows the tempo", "TEMPO", false));
        t.push(on("global", "LFO runs on between notes", "GLOBAL", false));
        t.push(def(id("source"), name("curve shown"), "", Unit::Named(&SOURCE_NAMES), (0, SOURCES as i32 - 1), 0));
        t.push(def(id("point"), name("point of the curve"), "", Unit::Named(&POINT_NAMES), (0, POINTS as i32 - 1), 0));
    }
    t.push(def("x", "Modulation X", "X", Unit::Percent(1000), (0, 1000), 500));
    t.push(def("y", "Modulation Y", "Y", Unit::Percent(1000), (0, 1000), 500));
    assert_eq!(t.len(), COUNT);
    t
}

// The curves.

/// The curve's name in the text.
fn name(articulator: usize, source: usize) -> String {
    format!("curve{}_{source}", articulator + 1)
}

/// What a curve is before it is drawn.
fn plain(source: usize) -> Curve {
    match source {
        S_ENVELOPE => Curve { around: Some((2, 2)), ..Curve::of(&[(0.0, 0.0), (0.1, 1.0), (0.5, 0.6), (1.0, 0.0)]) },
        S_LFO => Curve { around: Some((1, 1)), ..Curve::of(&[(0.0, 1.0), (1.0, 1.0)]) },
        _ => Curve::of(&[(0.0, 0.0), (1.0, 1.0)]),
    }
}

fn curve(text: &str, articulator: usize, source: usize) -> Curve {
    Curve::read(state::piece(text, &name(articulator, source))).unwrap_or_else(|| plain(source))
}

/// Whether a source's curve runs over seconds.
fn timed(source: usize) -> bool {
    source <= S_LFO
}

/// The curve articulator `a` shows, and which source's it is.
fn shown(raw: &[u8], v: &[i32], a: usize) -> (usize, Curve) {
    let source = v[a * EACH + SHOWN] as usize;
    (source, curve(state::text(raw, COUNT), a, source))
}

fn kept(raw: &[u8], a: usize, source: usize, curve: &Curve) -> Vec<u8> {
    state::with_piece(raw, COUNT, &name(a, source), &curve.write())
}

/// Another loop for the curve shown, from the one it has and the chosen point.
fn looped(raw: &[u8], v: &[i32], a: usize, f: fn(Option<(usize, usize)>, usize) -> Option<(usize, usize)>) -> Option<Vec<u8>> {
    let (source, mut curve) = shown(raw, v, a);
    if !timed(source) {
        return None;
    }
    curve.around = f(curve.around, (v[a * EACH + POINT] as usize).min(curve.knees.len() - 1));
    Some(kept(raw, a, source, &curve))
}

fn another_line(raw: &[u8], v: &[i32], a: usize) -> Option<Vec<u8>> {
    let (source, mut curve) = shown(raw, v, a);
    // The first point has no line to it.
    let point = (v[a * EACH + POINT] as usize).clamp(1, curve.knees.len().max(2) - 1);
    let knee = curve.knees.get_mut(point)?;
    knee.kind = (knee.kind + 1) % drawn::LINES.len() as u8;
    drawn::with_values(&kept(raw, a, source, &curve), COUNT, &[(a * EACH + POINT, point as i32)])
}

const WIDE: f32 = 640.0;

macro_rules! drawing {
    ($a:literal, $n:literal) => {
        &[
            Control::List { id: concat!("source", $n), rect: Rect::new(0.0, 0.0, 110.0, 20.0), names: &SOURCE_NAMES },
            Control::List { id: concat!("point", $n), rect: Rect::new(116.0, 0.0, 60.0, 20.0), names: &POINT_NAMES },
            Control::Graph {
                id: concat!("curve", $n),
                rect: Rect::new(0.0, 28.0, WIDE, 138.0),
                help: "Drag a point, or a line to bend it; right-click adds or removes a point",
                draw: |c, r, raw, v, _| {
                    let (source, curve) = shown(raw, v, $a);
                    curve.paint(c, r, timed(source), v[$a * EACH + POINT] as usize);
                },
                edit: |raw, v, s| {
                    let (source, mut curve) = shown(raw, v, $a);
                    let (point, changed) = curve.draw_on(s, timed(source))?;
                    let raw = if changed { kept(raw, $a, source, &curve) } else { raw.to_vec() };
                    drawn::with_values(&raw, COUNT, &[($a * EACH + POINT, point as i32)])
                },
            },
            drawing!(button 0, concat!("wait", $n), "HOLD HERE", "The curve waits at the chosen point until the key is let go",
                |_| false, |b, v| looped(b, v, $a, |_, p| Some((p, p)))),
            drawing!(button 1, concat!("from", $n), "LOOP FROM", "The loop of a held note starts at the chosen point",
                |_| false, |b, v| looped(b, v, $a, |a, p| Some((p, a.map_or(p, |a| a.1.max(p)))))),
            drawing!(button 2, concat!("to", $n), "LOOP TO", "The loop of a held note ends at the chosen point",
                |_| false, |b, v| looped(b, v, $a, |a, p| Some((a.map_or(p, |a| a.0.min(p)), p)))),
            drawing!(button 3, concat!("once", $n), "NO LOOP", "The curve runs from start to end, however long the key is held",
                |_| false, |b, v| looped(b, v, $a, |_, _| None)),
            drawing!(button 4, concat!("beats", $n), "IN BEATS", "The ruler's seconds are beats of the song",
                |b| state::Block::read(b, COUNT).is_some_and(|k| shown(b, &k.values, $a).1.beats),
                |b, v| {
                    let (source, curve) = shown(b, v, $a);
                    timed(source).then(|| kept(b, $a, source, &Curve { beats: !curve.beats, ..curve }))
                }),
            drawing!(button 5, concat!("line", $n), "LINE TYPE", "Another kind of line to the chosen point; drag the line to bend it",
                |_| false, |b, v| another_line(b, v, $a)),
            drawing!(button 6, concat!("clear", $n), "CLEAR", "The curve as it was at first",
                |_| false, |b, v| Some(state::with_piece(b, COUNT, &name($a, shown(b, v, $a).0), ""))),
        ]
    };
    (button $at:literal, $id:expr, $caption:literal, $help:literal, $on:expr, $act:expr) => {
        Control::Button { id: $id, rect: Rect::new(92.0 * $at as f32, 174.0, 86.0, 20.0), caption: $caption, help: $help, on: $on, act: $act }
    };
}

const DRAWINGS: [(&str, &[Control]); ARTICULATORS] = [
    ("1", drawing!(0, "1")),
    ("2", drawing!(1, "2")),
    ("3", drawing!(2, "3")),
    ("4", drawing!(3, "4")),
    ("5", drawing!(4, "5")),
    ("6", drawing!(5, "6")),
    ("7", drawing!(6, "7")),
    ("8", drawing!(7, "8")),
];

/// A page of cards for each articulator, then the knobs they share.
const SECS: [Sec; 6 * ARTICULATORS + 1] = {
    let mut all = [const { tab("X AND Y", "MODULATION", 1, 2) }; 6 * ARTICULATORS + 1];
    let mut a = 0;
    while a < ARTICULATORS {
        let (name, drawing) = DRAWINGS[a];
        all[6 * a] = tab(name, "ARTICULATOR", 1, 4);
        all[6 * a + 1] = sec("KEYS", 1, 2);
        all[6 * a + 2] = sec("SOURCES", 1, 9);
        all[6 * a + 3] = line("ENVELOPE", 1, 4);
        all[6 * a + 4] = sec("LFO", 1, 6);
        all[6 * a + 5] = line("CURVE", 3, 2).panel(WIDE, drawing);
        a += 1;
    }
    all
};

const PAGE: Page = Page { name: NAME, word: "KEY ENVELOPES", about: ABOUT, secs: &SECS, picture: None, text: None };

pub const NAME: &str = "Lemon Key Envelopes";
const ABOUT: &str = "Lemon Studio's envelopes, LFOs and curves that notes play on other controls";

// What it plays.

/// Every curve, ready to follow.
pub struct Curves([[Curve; SOURCES]; ARTICULATORS]);

impl Curves {
    fn read(text: &str) -> Curves {
        Curves(std::array::from_fn(|a| std::array::from_fn(|s| curve(text, a, s))))
    }
}

/// How far a note is into a curve over time: its age, and the age and the height it was let go at.
#[derive(Clone, Copy, Default)]
struct Along {
    age: f32,
    gone: Option<(f32, f32)>,
}

impl Along {
    /// The height of the curve now. A key let go before the loop's end goes on with what is after it, from the height
    /// it had.
    fn height(&self, c: &Curve) -> f32 {
        // Its age is in the curve's own time already.
        let Some((at, from)) = self.gone else { return c.over(self.age, None, 60.0) };
        let Some((_, b)) = c.around else { return c.at(self.age) };
        let (start, end) = (c.knees[b], c.knees[c.knees.len() - 1]);
        let y = c.at(start.x + self.age - at);
        let whole = start.y - end.y;
        if whole.abs() < 1e-3 { y } else { end.y + (y - end.y) * (from - end.y) / whole }
    }

    fn step(&mut self, c: &Curve, seconds: f32, tempo: f32) {
        self.age += if c.beats { seconds * tempo / 60.0 } else { seconds };
    }

    fn let_go(&mut self, c: &Curve) {
        if self.gone.is_none() {
            self.gone = Some((self.age, self.height(c)));
        }
    }
}

/// The envelope with its four knobs: into `to`, which keeps its room.
fn shaped(from: &Curve, [attack, decay, sustain, release]: [f32; 4], to: &mut Curve) {
    let longer = |x: f32| 8f32.powf(x);
    let last = from.knees.len() - 1;
    let (a, b) = from.around.unwrap_or((last, last));
    // The attack ends at the highest point before the loop.
    let top = (0..=a).rev().max_by(|&i, &j| from.knees[i].y.total_cmp(&from.knees[j].y)).unwrap_or(0);
    to.knees.clear();
    let mut x = 0.0;
    for (k, n) in from.knees.iter().enumerate() {
        let before = if k == 0 { 0.0 } else { from.knees[k - 1].x };
        let part = if k <= top { attack } else if k <= b { decay } else { release };
        x += (n.x - before) * longer(part);
        let share = if k >= a { 1.0 } else if k <= top { 0.0 } else { (k - top) as f32 / (a - top) as f32 };
        let share = if from.around.is_some() { share } else { 0.0 };
        to.knees.push(Knee { x, y: (n.y * (1.0 + sustain * share)).clamp(0.0, 1.0), ..*n });
    }
    (to.around, to.beats) = (from.around, from.beats);
}

/// An LFO's wave at `phase` of its cycle, -1..1: a triangle that the tension rounds and then squares (or sharpens),
/// whose tops the skew moves, and whose first half lasts longer or shorter.
fn wave(phase: f32, tension: f32, skew: f32, width: f32) -> f32 {
    let half = 0.5 + 0.49 * width;
    let (f, sign) = if phase < half { (phase / half, 1.0) } else { ((phase - half) / (1.0 - half), -1.0) };
    let top = 0.5 + 0.49 * skew;
    let y = (if f < top { f / top } else { (1.0 - f) / (1.0 - top) }).clamp(0.0, 1.0);
    let k = 64f32.powf(tension.abs());
    sign * if tension >= 0.0 { 1.0 - (1.0 - y).powf(k) } else { y.powf(k) }
}

struct Articulator {
    envelope: Along,
    lfo: Along,
    phase: f32,
    /// The newest note's key, velocity, modulation and chance, 0..1.
    key: f32,
    velocity: f32,
    x: f32,
    y: f32,
    chance: f32,
    /// A note has reached it.
    played: bool,
    /// A key in its range is down now.
    held: bool,
    /// The newest note, by number.
    newest: u32,
    shaped: Curve,
}

pub struct Controls {
    curves: Arc<Curves>,
    all: [Articulator; ARTICULATORS],
    values: [Option<f32>; ARTICULATORS],
    chance: u32,
    count: u32,
}

/// A held key; it is `new` until its modulation has been read.
pub struct Key {
    number: u32,
    new: bool,
}

/// The settings of articulator `a`.
struct Of<'a>(&'a [i32]);

impl Of<'_> {
    fn n(&self, k: usize) -> f32 {
        self.0[k] as f32 / 1000.0
    }
    fn on(&self, k: usize) -> bool {
        self.0[k] != 0
    }
    fn has(&self, key: u8) -> bool {
        (self.0[LOW]..=self.0[HIGH]).contains(&i32::from(key))
    }
}

fn of<'a>(v: &'a [i32], a: usize) -> Of<'a> {
    Of(&v[a * EACH..(a + 1) * EACH])
}

impl Sound for Controls {
    type Voice = Key;
    type Bank = Curves;
    const PLAYS_ON: bool = true;

    fn new(_: f32) -> Controls {
        let curves = Arc::new(Curves::read(""));
        let blank = || Articulator {
            envelope: Along::default(),
            lfo: Along::default(),
            phase: 0.0,
            key: 0.0,
            velocity: 0.0,
            x: 0.0,
            y: 0.0,
            chance: 0.0,
            played: false,
            held: false,
            newest: 0,
            shaped: Curve { knees: Vec::with_capacity(POINTS), ..plain(S_ENVELOPE) },
        };
        Controls { curves, all: std::array::from_fn(|_| blank()), values: [None; ARTICULATORS], chance: 0x2545_f491, count: 0 }
    }

    fn load(text: &str) -> Option<Curves> {
        Some(Curves::read(text))
    }
    fn take(&mut self, bank: Option<Arc<Curves>>) -> Option<Arc<Curves>> {
        match bank {
            Some(new) => Some(std::mem::replace(&mut self.curves, new)),
            None => None,
        }
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Key {
        self.count = self.count.wrapping_add(1);
        for (a, art) in self.all.iter_mut().enumerate() {
            let of = of(c.v, a);
            if !of.has(n.key) {
                continue;
            }
            for shift in [13, -17, 5] {
                self.chance ^= if shift > 0 { self.chance << shift } else { self.chance >> -shift };
            }
            (art.envelope, art.lfo) = (Along::default(), Along::default());
            if !of.on(GLOBAL) {
                art.phase = 0.0;
            }
            (art.key, art.velocity) = (f32::from(n.key) / 127.0, n.velocity);
            art.chance = (self.chance >> 8) as f32 / (1 << 24) as f32;
            (art.played, art.held, art.newest) = (true, true, self.count);
        }
        Key { number: self.count, new: true }
    }

    fn render(&mut self, voice: &mut Key, n: &Note, c: &Ctx, _: &mut [f32], _: &mut [f32]) -> bool {
        let new = std::mem::take(&mut voice.new);
        for (a, art) in self.all.iter_mut().enumerate() {
            let of = of(c.v, a);
            art.held |= n.on && of.has(n.key);
            if art.newest == voice.number {
                let input = |knob: usize, own: f32| (c.n(knob) + own / 2.0).clamp(0.0, 1.0);
                if new || of.on(ALWAYS_X) {
                    art.x = input(X, n.x);
                }
                if new || of.on(ALWAYS_Y) {
                    art.y = input(Y, n.y);
                }
            }
        }
        n.on
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], _: &mut [f32]) {
        let seconds = l.len() as f32 / c.rate;
        for (a, art) in self.all.iter_mut().enumerate() {
            let (of, curves) = (of(c.v, a), &self.curves.0[a]);
            // What the keys down in this stretch said; the next one says it anew.
            let held = std::mem::take(&mut art.held);
            shaped(&curves[S_ENVELOPE], std::array::from_fn(|k| of.n(TIMES + k)), &mut art.shaped);
            if !held {
                art.envelope.let_go(&art.shaped);
                art.lfo.let_go(&curves[S_LFO]);
                if of.on(ALWAYS_X) {
                    art.x = c.n(X);
                }
                if of.on(ALWAYS_Y) {
                    art.y = c.n(Y);
                }
            }
            let depth = if of.on(GLOBAL) {
                let line = &curves[S_LFO];
                line.knees[line.around.map_or(line.knees.len() - 1, |a| a.1)].y
            } else {
                art.lfo.height(&curves[S_LFO])
            };
            let bipolar = of.0[MODE] == 1;
            // Each source from 0 to 1 with its knob; around the middle, from -1 to 1, when it is added.
            let one = |x: f32| if bipolar { 2.0 * x - 1.0 } else { x };
            let source = |s: usize| match s {
                S_ENVELOPE => one(art.envelope.height(&art.shaped)) * of.n(ENVELOPE),
                S_LFO => {
                    let x = wave(art.phase, of.n(TENSION), of.n(SKEW), of.n(WIDTH));
                    (if bipolar { x } else { 0.5 + 0.5 * x }) * depth * of.n(LFO)
                }
                S_KEY => one(curves[S_KEY].at(art.key)),
                S_VELOCITY => one(curves[S_VELOCITY].at(art.velocity)),
                S_X => one(curves[S_X].at(art.x)),
                S_Y => one(curves[S_Y].at(art.y)),
                _ => one(curves[S_RANDOM].at(art.chance)),
            };
            let on = (0..SOURCES).filter(|s| of.on(ON + s));
            // Before its first note only what needs none moves anything.
            let ready = art.played
                || (of.on(ON + S_X) && of.on(ALWAYS_X))
                || (of.on(ON + S_Y) && of.on(ALWAYS_Y))
                || (of.on(ON + S_LFO) && of.on(GLOBAL));
            if on.clone().next().is_some() && ready {
                self.values[a] = Some(if bipolar {
                    0.5 + 0.5 * (of.n(BASE) + on.map(source).sum::<f32>()).clamp(-1.0, 1.0)
                } else {
                    (of.n(BASE) + on.map(source).product::<f32>()).clamp(0.0, 1.0)
                });
            }
            let hz = speed(of.0[SPEED]) as f32 * if of.on(TEMPO) { c.tempo / 120.0 } else { 1.0 };
            art.phase = (art.phase + hz * seconds).fract();
            art.envelope.step(&art.shaped, seconds, c.tempo);
            art.lfo.step(&curves[S_LFO], seconds, c.tempo);
        }
    }

    fn controls(&self) -> &[Option<f32>] {
        &self.values
    }
}

crate::instrument!(Envelopes, Controls, PAGE, defs(), "lemon-key-envelopes", b"LemonStudioKeyEn", [Utility],
    &["Fruity Envelope Controller"],
    const CONTROLS: &'static [&'static str] = &OUTPUTS;,
    /// A file's settings can't be read, so nothing of its links is moved until a source is switched on.
    fn guess(_: &[String], v: &mut [i32], _: &mut String) {
        v[ON + S_ENVELOPE] = 0;
    });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;
    use crate::Instrument;

    const RATE: f32 = 48000.0;

    struct Rig {
        voices: Voices<Envelopes>,
        v: Vec<i32>,
    }

    impl Rig {
        fn new(set: &[(usize, i32)]) -> Rig {
            let mut v: Vec<i32> = Envelopes::defs().iter().map(|d| d.start).collect();
            for &(k, x) in set {
                v[k] = x;
            }
            Rig { voices: Voices::new(RATE), v }
        }
        fn text(mut self, text: &str) -> Rig {
            self.voices.sound.take(Controls::load(text).map(Arc::new));
            self
        }
        /// The value of the first articulator after so many seconds more.
        fn after(&mut self, seconds: f32) -> Option<f32> {
            self.all(seconds)[0]
        }
        fn all(&mut self, seconds: f32) -> [Option<f32>; ARTICULATORS] {
            let n = (seconds * RATE) as usize;
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            self.voices.render(&mut l, &mut r, &self.v);
            assert!(l.iter().chain(&r).all(|x| *x == 0.0), "it is silent");
            self.voices.sound.controls().try_into().unwrap()
        }
        fn on(&mut self, key: u8, velocity: f32) {
            self.voices.note_on(key, velocity, Some(i32::from(key)), &self.v);
        }
        fn off(&mut self, key: u8) {
            self.voices.note_off(key, Some(i32::from(key)), &self.v);
        }
    }

    #[track_caller]
    fn near(x: Option<f32>, want: f32) {
        assert!(x.is_some_and(|x| (x - want).abs() < 0.02), "{x:?} is not {want}");
    }

    const OFF: (usize, i32) = (ON + S_ENVELOPE, 0);

    #[test]
    fn an_envelope_rises_waits_and_falls() {
        let mut r = Rig::new(&[]);
        assert_eq!(r.after(0.1), None, "nothing moves before the first note");
        r.on(60, 0.8);
        near(r.after(0.05), 0.5);
        near(r.after(0.05), 1.0);
        near(r.after(0.4), 0.6);
        near(r.after(2.0), 0.6);
        r.off(60);
        near(r.after(0.25), 0.3);
        near(r.after(0.5), 0.0);
        // Let go on its way up: it falls from there.
        r.on(60, 0.8);
        r.after(0.05);
        r.off(60);
        near(r.after(0.25), 0.25);
        // Twice as long, and a lower rest.
        let mut r = Rig::new(&[(TIMES, 333), (TIMES + 2, -500)]);
        r.on(60, 0.8);
        near(r.after(0.1), 0.5);
        near(r.after(1.0), 0.3);
    }

    #[test]
    fn keys_velocity_and_modulation_are_read_through_their_curves() {
        let mut r = Rig::new(&[OFF, (ON + S_KEY, 1)]).text("\ncurve1_2=|0 1|1 0");
        r.on(127, 0.3);
        near(r.after(0.01), 0.0);
        r.on(0, 0.3);
        near(r.after(0.01), 1.0);
        let mut r = Rig::new(&[OFF, (ON + S_VELOCITY, 1)]);
        r.on(60, 0.3);
        near(r.after(0.01), 0.3);
        r.off(60);
        near(r.after(1.0), 0.3);
        // X waits for the next note, or follows its knob.
        for (always, want) in [(0, 0.5), (1, 0.9)] {
            let mut r = Rig::new(&[OFF, (ON + S_X, 1), (ALWAYS_X, always)]);
            r.on(60, 0.3);
            near(r.after(0.01), 0.5);
            r.v[X] = 900;
            near(r.after(0.01), want);
        }
    }

    #[test]
    fn sources_multiply_or_add() {
        let set = [OFF, (ON + S_KEY, 1), (ON + S_VELOCITY, 1)];
        let mut r = Rig::new(&set).text("\ncurve1_2=|0 0.5|1 0.5");
        r.on(60, 0.8);
        near(r.after(0.01), 0.4);
        r.v[BASE] = 200;
        near(r.after(0.01), 0.6);
        // 0 and 0.6 of -1..1, half the way up from the middle being 0.75.
        r.v[MODE] = 1;
        r.v[BASE] = 0;
        near(r.after(0.01), 0.8);
        r.v[BASE] = -1000;
        near(r.after(0.01), 0.3);
    }

    #[test]
    fn each_articulator_has_its_keys() {
        let mut r = Rig::new(&[(HIGH, 59), (EACH + LOW, 60), (EACH + ON + S_VELOCITY, 1)]);
        r.on(72, 0.7);
        let now = r.all(0.1);
        assert_eq!((now[0], now[2]), (None, None));
        near(now[1], 0.7);
        r.on(40, 0.2);
        let now = r.all(0.1);
        near(now[0], 1.0);
        near(now[1], 0.7);
    }

    #[test]
    fn the_lfo_turns_and_chance_stays_under_its_curve() {
        // 1 Hz is at 434 of its range.
        let mut r = Rig::new(&[OFF, (ON + S_LFO, 1)]);
        r.on(60, 1.0);
        near(r.after(0.25), 1.0);
        near(r.after(0.5), 0.0);
        near(r.after(0.25), 0.5);
        // Tempo-bound at 240 BPM: twice as fast.
        r.v[TEMPO] = 1;
        r.voices.tempo = 240.0;
        near(r.after(0.125), 1.0);
        assert!(wave(0.05, 1.0, 0.0, 0.0) > 0.95, "square at full tension");
        assert!(wave(0.6, 0.0, 0.0, 0.5) > 0.0, "the first half is longer");
        let mut r = Rig::new(&[OFF, (ON + S_RANDOM, 1)]).text("\ncurve1_6=|0 0.25|1 0.75");
        let all: Vec<f32> = (0..200)
            .map(|k| {
                r.on(k % 100, 1.0);
                let x = r.after(0.001).unwrap();
                r.off(k % 100);
                r.after(0.001);
                x
            })
            .collect();
        assert!(all.iter().all(|x| (0.25..=0.75).contains(x)));
        assert!(all.iter().any(|x| *x < 0.35) && all.iter().any(|x| *x > 0.65));
    }

    #[test]
    fn a_files_own_leaves_its_links_alone() {
        let entry = crate::for_file("Fruity Envelope Controller").unwrap();
        assert_eq!((entry.name, entry.controls.len()), (NAME, 8));
        let raw = state::from_fl::<Envelopes>(b"something");
        let v = state::Block::read(&raw, COUNT).unwrap().values;
        assert!((0..ARTICULATORS).all(|a| (0..SOURCES).all(|s| v[a * EACH + ON + s] == 0)));
    }
}
