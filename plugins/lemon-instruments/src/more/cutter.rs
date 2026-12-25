// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Loop Cutter: a loop in slices, one to a key, each with settings of its own.
//!
//! It plays the channels of FL's Fruity Slicer 2, whose manual page its controls follow. Every slice has a pad.
//! The saved state's layout is not public: a file's bytes are kept and its sample is found by its name. Slices are the file's own markers, detected or even, until one is moved, added or
//! removed in the editor: then they are kept, in frames of the file, on a line after its path. They go with the choice of
//! slicing they were made from, so that another choice slices anew.

use std::sync::{Arc, LazyLock};

use lemon_small_fx::waves::{Got, Peaks, Store};
use lemon_slicer::dump;
use lemon_small_fx::{view, Picked, Stroke};
use os_hostlink::NoteOut;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use super::tape::{self, Tape};
use crate::deep::sides;
use crate::state;
use crate::def::{def, line, made, names, sec, switch, tab, Def, Page, Sec, Unit};
use crate::instrument;
use crate::parts::{semitones, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound};

const PADS: usize = MOST;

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
/// It had 32 pads, and slices after them shared the last.
const BEFORE: usize = OWN + 32 * EACH;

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
    const TABS: [&str; PADS / 4] = [
        "1 - 4", "5 - 8", "9 - 12", "13 - 16", "17 - 20", "21 - 24", "25 - 28", "29 - 32",
        "33 - 36", "37 - 40", "41 - 44", "45 - 48", "49 - 52", "53 - 56", "57 - 60", "61 - 64",
        "65 - 68", "69 - 72", "73 - 76", "77 - 80", "81 - 84", "85 - 88", "89 - 92", "93 - 96",
        "97 - 100", "101 - 104", "105 - 108", "109 - 112", "113 - 116", "117 - 120", "121 - 124", "125 - 128",
    ];
    const NAMES: [&str; PADS] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
        "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48",
        "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63", "64",
        "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79", "80",
        "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95", "96",
        "97", "98", "99", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111", "112",
        "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124", "125", "126", "127", "128",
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
    text: Some(crate::def::Line { edit: with_file, ..tape::file_line::<COUNT>() }),
};

/// A loop, and its picture.
pub struct Sample {
    tape: Tape,
    peaks: Peaks,
}

impl Sample {
    fn new(tape: Tape) -> Sample {
        Sample { peaks: Peaks::new(&tape.l, &tape.r), tape }
    }
}

/// The loops that play or are pictured. The one of its own has no name.
static SAMPLES: Store<Sample> = Store::new(|path| {
    let tape = if path.is_empty() { tape::loop_of_drums() } else { Tape::read(path)? };
    Some(Sample::new(tape))
});

/// Slices moved by hand: the choice of slicing they were made from, and their starts in frames.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    slicing: i32,
    starts: Vec<u32>,
}

/// The most slices: one for every key.
const MOST: usize = 128;

/// The line's first word.
const WORD: &str = "slices";

impl Own {
    /// The path and the slices in an instrument's text.
    fn read(text: &str) -> (&str, Option<Own>) {
        let (path, rest) = text.split_once('\n').unwrap_or((text, ""));
        let own = || {
            let mut words = rest.lines().find_map(|l| l.strip_prefix(WORD))?.split_whitespace().map(|w| w.parse::<u32>().ok());
            let slicing = words.next()?? as i32;
            let mut starts = words.take(MOST).collect::<Option<Vec<_>>>()?;
            starts.sort_unstable();
            starts.dedup();
            (!starts.is_empty()).then_some(Own { slicing, starts })
        };
        (path.trim(), own())
    }

    fn text(&self, path: &str) -> String {
        let starts: String = self.starts.iter().map(|x| format!(" {x}")).collect();
        format!("{path}\n{WORD} {}{starts}", self.slicing)
    }
}

/// The line there when a loop that is loaded does not go to the piano roll.
const NO_DUMP: &str = "no dump";

/// Whether a loop goes to the piano roll once it is loaded.
fn dumps(text: &str) -> bool {
    !text.lines().skip(1).any(|l| l == NO_DUMP)
}

/// The text with or without the line [`NO_DUMP`].
fn set_dumps(text: &str, on: bool) -> String {
    let (path, rest) = text.split_once('\n').unwrap_or((text, ""));
    let mut lines: Vec<&str> = std::iter::once(path).chain(rest.lines().filter(|l| *l != NO_DUMP)).collect();
    if !on {
        lines.push(NO_DUMP);
    }
    lines.join("\n")
}

/// Another file: its slices are its own, the choice about the piano roll stays.
fn with_file(raw: &[u8], path: &str) -> Vec<u8> {
    let on = dumps(state::text(raw, COUNT));
    let raw = state::with_text(raw, COUNT, path);
    let text = set_dumps(state::text(&raw, COUNT), on);
    kept(&raw, text)
}

/// What the loader hands to the sound: a loop, and the slices moved by hand.
pub struct Bank {
    sample: Arc<Sample>,
    own: Option<Own>,
}

/// The slices' starts, or how many there are when they are even.
enum Cuts<'a> {
    At(&'a [u32]),
    Even(usize),
}

impl Cuts<'_> {
    fn of<'a>(t: &'a Tape, own: Option<&'a Own>, how: i32, beats: f32) -> Cuts<'a> {
        if let Some(own) = own.filter(|o| o.slicing == how) {
            return Cuts::At(&own.starts);
        }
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
    fn starts(&self, len: usize) -> Vec<u32> {
        (0..MOST).map_while(|k| self.slice(k, len)).map(|(a, _)| a.round() as u32).collect()
    }

    /// Where slice `k` is, in frames.
    fn slice(&self, k: usize, len: usize) -> Option<(f64, f64)> {
        match self {
            Cuts::At(x) => {
                let end = x.get(k + 1).map_or(len as f64, |&x| f64::from(x).min(len as f64));
                x.get(k).map(|&x| (f64::from(x).min(end), end))
            }
            Cuts::Even(n) => (k < *n).then(|| (k as f64 * len as f64 / *n as f64, (k + 1) as f64 * len as f64 / *n as f64)),
        }
    }
}

pub struct Cutter {
    bank: Option<Arc<Bank>>,
    /// What plays without one.
    plain: Arc<Sample>,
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
    fn tape(&self) -> &Tape {
        &self.bank.as_ref().map_or(&self.plain, |b| &b.sample).tape
    }

    /// The loop's beats: from the tempo given, or the file's.
    fn beats(t: &Tape, bpm: i32) -> f32 {
        match bpm {
            0 => t.beats,
            bpm => t.len() as f32 / t.rate * bpm as f32 / 600.0,
        }
    }

    fn voice(&self, n: &Note, c: &Ctx) -> Voice {
        let t = self.tape();
        let own = self.bank.as_ref().and_then(|b| b.own.as_ref());
        let slice = if c.on(CHROMATIC) { Some(c.v[PAD] as usize - 1) } else { usize::try_from(i32::from(n.key) - c.v[KEY]).ok() };
        let cuts = Cuts::of(t, own, c.v[CUT], Self::beats(t, c.v[BPM]));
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
    type Bank = Bank;

    fn new(_rate: f32) -> Cutter {
        LazyLock::force(&TABLE);
        Cutter { bank: None, plain: SAMPLES.wait("").expect("the loop made here") }
    }
    fn load(text: &str) -> Option<Bank> {
        let (path, own) = Own::read(text);
        Some(Bank { sample: SAMPLES.wait(path)?, own })
    }
    fn take(&mut self, bank: Option<Arc<Bank>>) -> Option<Arc<Bank>> {
        std::mem::replace(&mut self.bank, bank)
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
        let t = &self.bank.as_ref().map_or(&self.plain, |b| &b.sample).tape;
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
            t.len() as f64 / f64::from(c.rate) / (f64::from(Self::beats(t, c.v[BPM])) * 60.0 / f64::from(c.tempo))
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

const LOADING: &str = "Loading...";

/// The slices the editor shows: their starts as shares of the loop.
struct Shown {
    path: String,
    sample: Arc<Sample>,
    starts: Vec<u32>,
}

impl Shown {
    fn of(raw: &[u8], v: &[i32]) -> Result<Shown, &'static str> {
        let (path, own) = Own::read(state::text(raw, COUNT));
        let sample = match SAMPLES.get(path) {
            Got::Here(s) => s,
            Got::Loading => return Err(LOADING),
            Got::Missing => return Err("This file cannot be read"),
        };
        let t = &sample.tape;
        let starts = Cuts::of(t, own.as_ref(), v[CUT], Cutter::beats(t, v[BPM])).starts(t.len());
        Ok(Shown { path: path.into(), starts, sample })
    }

    fn place(&self, k: usize) -> f32 {
        self.starts.get(k).map_or(1.0, |&x| x as f32 / self.sample.tape.len() as f32)
    }

    /// The slice at a place.
    fn at(&self, x: f32) -> Option<usize> {
        (0..self.starts.len()).rev().find(|&k| self.place(k) <= x)
    }

    /// The marker within `near` of a place.
    fn marker(&self, x: f32, near: f32) -> Option<usize> {
        let far = |k: usize| (self.place(k) - x).abs();
        (0..self.starts.len()).min_by(|&a, &b| far(a).total_cmp(&far(b))).filter(|&k| far(k) <= near)
    }
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], window: (f32, f32), mouse: Option<(f32, f32)>) {
    const FONT: Font = Font::new(10).bold();
    let lh = c.line_height(FONT);
    let s = match Shown::of(raw, v) {
        Ok(s) => s,
        Err(say) => return c.text_center(FONT, Rect::new(r.x, (r.cy() - lh / 2.0).round(), r.w, lh), plug::DIM, os_ui::lang::t(say)),
    };
    let lemon = os_theme::design::lemon::MAIN;
    let over = mouse.and_then(|(x, _)| s.at(x));
    // Slices are light and dark by turns, the one under the pointer lemon.
    let col = |x: f32| match s.at(x) {
        k if k.is_some() && k == over => lemon,
        Some(k) if k % 2 == 0 => plug::DIM,
        Some(_) => plug::FAINT,
        None => plug::TRACK,
    };
    view::waveform(c, r, window, col, |a, b| s.sample.peaks.between(a, b));
    let mut free = f32::MIN;
    for k in 0..s.starts.len() {
        let Some(x) = view::wave_x(r, window, s.place(k)) else { continue };
        c.fill_rect(Rect::new(x.round(), r.y + 3.0, 1.0, r.h - 6.0), lemon.with_alpha(150));
        c.fill_rect(Rect::new(x.round(), r.y + 3.0, 5.0, 6.0), lemon);
        // Its number, where there is room for it.
        let name = (k + 1).to_string();
        if x > free {
            c.text(FONT, x + 8.0, r.y + 2.0, os_theme::design::lemon::TEXT, &name);
            free = x + 12.0 + c.text_width(FONT, &name);
        }
    }
}

/// The state with this text as it is, a line without a path included.
fn kept(raw: &[u8], text: String) -> Vec<u8> {
    state::Block::read(raw, COUNT).map_or_else(|| raw.to_vec(), |b| state::Block { text, ..b }.to_bytes())
}

/// Left moves a marker, or adds one with Ctrl or a double click; right takes one away. Elsewhere either plays the slice.
fn edit(raw: &[u8], v: &[i32], stroke: &mut Stroke) -> Option<Vec<u8>> {
    let mut s = Shown::of(raw, v).ok()?;
    let len = s.sample.tape.len();
    let frame = |x: f32| (f64::from(x) * len as f64).round() as u32;
    let x = stroke.to.0;
    if stroke.first {
        stroke.held = s.marker(x, stroke.near.0).unwrap_or(usize::MAX);
        match stroke.held {
            usize::MAX if stroke.add && s.starts.len() < MOST => {
                let k = s.starts.partition_point(|&a| a < frame(x));
                s.starts.insert(k, frame(x).min(len as u32 - 1));
                stroke.held = k;
            }
            usize::MAX => {
                let key = s.at(x).map(|k| v[KEY] + k as i32).filter(|k| *k < 128 && v[CHROMATIC] == 0);
                stroke.play = key.map(|k| k as u8);
                return None;
            }
            // The last one stays.
            k if stroke.right => {
                stroke.held = usize::MAX;
                if s.starts.len() == 1 {
                    return None;
                }
                s.starts.remove(k);
            }
            // Pressed, not yet moved.
            _ => return None,
        }
    } else {
        let k = stroke.held;
        // Between its neighbours, a millisecond from either.
        let room = (s.sample.tape.rate / 1000.0) as u32;
        let low = if k == 0 { 0 } else { s.starts.get(k.checked_sub(1)?)? + room };
        let high = s.starts.get(k + 1).map_or(len as u32, |&x| x).saturating_sub(room);
        *s.starts.get_mut(k)? = frame(x).min(high).max(low);
    }
    let own = Own { slicing: v[CUT], starts: s.starts };
    Some(kept(raw, set_dumps(&own.text(&s.path), dumps(state::text(raw, COUNT)))))
}

/// The slices as notes, one after another on their keys, each as long as its share of `beats`.
fn normal(s: &Shown, v: &[i32], beats: f64) -> Vec<NoteOut> {
    let at = |k: usize| f64::from(s.place(k)) * beats;
    let key = |k: usize| u8::try_from(v[KEY] + k as i32).ok().filter(|k| *k < 128);
    (0..s.starts.len()).map_while(|k| Some(NoteOut { start: at(k), end: at(k + 1), key: key(k)?, velocity: dump::VELOCITY, ..Default::default() })).collect()
}

fn sent(notes: Vec<NoteOut>) -> Picked {
    if notes.is_empty() { Picked::Nothing } else { Picked::Notes(notes) }
}

const AUTO: &str = "Dump when a loop is loaded";

fn items(raw: &[u8]) -> Vec<(&'static str, Option<bool>)> {
    let modes = dump::Mode::MENU.iter().map(|(name, _)| (*name, None));
    modes.chain([(AUTO, Some(dumps(state::text(raw, COUNT))))]).collect()
}

fn pick(raw: &[u8], v: &[i32], line: usize, tempo: f64) -> Picked {
    let Some(&(_, mode)) = dump::Mode::MENU.get(line) else {
        let text = state::text(raw, COUNT);
        return Picked::State(kept(raw, set_dumps(text, !dumps(text))));
    };
    let s = match Shown::of(raw, v) {
        Ok(s) => s,
        Err(LOADING) => return Picked::Wait,
        Err(_) => return Picked::Nothing,
    };
    let t = &s.sample.tape;
    let beats = match mode {
        dump::Mode::Original => t.len() as f64 / f64::from(t.rate) * tempo / 60.0,
        _ => f64::from(Cutter::beats(t, v[BPM])),
    };
    let seed = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), ());
    sent(dump::arrange(normal(&s, v, beats), mode, seed))
}

/// A loop that was just chosen goes to the piano roll as it is.
fn auto(raw: &[u8], v: &[i32]) -> Picked {
    if dumps(state::text(raw, COUNT)) { pick(raw, v, 0, 120.0) } else { Picked::Nothing }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(LoopCutter, Cutter, PAGE, defs(), "lemon-loop-cutter", b"LemonStudioCuttr", [Sampler], &["Fruity Slicer 2"],
    const WAS: &'static [usize] = &[BEFORE];,
    const FILE_SAMPLE: bool = true;,
    const WAVE: Option<crate::def::Wave> = Some(crate::def::Wave {
        id: "slices",
        heading: "SLICES",
        help: "Drag a marker; Ctrl-click adds one, right-click removes it; click a slice to hear it; the wheel zooms",
        draw,
        edit,
        menu: Some(crate::def::Menu {
            id: "dump",
            caption: "TO PIANO ROLL",
            help: "Send the slices to the piano roll, as they are or changed",
            items,
            pick,
            auto: Some(auto),
        }),
    });,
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

    fn stroke(raw: &[u8], v: &[i32], right: bool, add: bool, path: &[f32]) -> (Vec<u8>, Option<u8>) {
        let mut s = Stroke { first: true, right, add, near: (0.01, 0.05), held: usize::MAX, ..Default::default() };
        let mut raw = raw.to_vec();
        for &x in path {
            s.to = (x, 0.5);
            raw = edit(&raw, v, &mut s).unwrap_or(raw);
            s.first = false;
        }
        (raw, s.play)
    }

    #[test]
    fn slices_are_moved_added_and_removed_by_hand() {
        // Made now, so that the editor does not find it loading.
        let len = SAMPLES.wait("").unwrap().tape.len() as f32;
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        let blank = state::blank::<LoopCutter>();
        let starts = |raw: &[u8], v: &[i32]| Shown::of(raw, v).unwrap().starts.iter().map(|&x| x as f32 / len).collect::<Vec<_>>();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert_eq!(starts(&blank, &v).len(), 16);
        // A press on a marker or beside one changes nothing; beside one the slice is heard.
        assert_eq!(stroke(&blank, &v, false, false, &[0.125]), (blank.clone(), None));
        assert_eq!(stroke(&blank, &v, false, false, &[0.16, 0.3]), (blank.clone(), Some(62)));
        // The third marker moves, and stops before the fourth.
        let (moved, _) = stroke(&blank, &v, false, false, &[0.125, 0.14, 0.15]);
        assert!(near(starts(&moved, &v)[2], 0.15) && starts(&moved, &v).len() == 16);
        let far = starts(&stroke(&blank, &v, false, false, &[0.125, 0.9]).0, &v);
        assert!(far[2] < far[3] && near(far[2], 0.1875), "{far:?}");
        let (added, _) = stroke(&moved, &v, false, true, &[0.4]);
        assert!(starts(&added, &v).len() == 17 && near(starts(&added, &v)[7], 0.4));
        let (fewer, _) = stroke(&added, &v, true, false, &[0.15]);
        assert!(starts(&fewer, &v).len() == 16 && starts(&fewer, &v).iter().all(|x| !near(*x, 0.15)));
        // They play: the third slice from where its marker is now.
        let sample = SAMPLES.wait("").unwrap();
        let mut c = Cutter::new(44100.0);
        c.take(Cutter::load(state::text(&moved, COUNT)).map(Arc::new));
        let ctx = Ctx { v: &v, rate: 44100.0, tempo: 120.0, time: 0, wheel: 0.0, pitch: 0.0 };
        let own = c.bank.as_ref().unwrap().own.as_ref();
        let (from, to) = Cuts::of(&sample.tape, own, 0, Cutter::beats(&sample.tape, ctx.v[BPM])).slice(2, sample.tape.len()).unwrap();
        assert!(near(from as f32 / len, 0.15) && near(to as f32 / len, 0.1875));
        // Another choice of slicing starts anew, and coming back brings them back.
        v[CUT] = 8;
        assert_eq!(starts(&moved, &v).len(), 8);
        v[CUT] = 0;
        assert!(near(starts(&moved, &v)[2], 0.15));
    }

    #[test]
    fn the_file_keeps_its_name_beside_the_slices() {
        let own = Own { slicing: 2, starts: vec![0, 500, 900] };
        let text = own.text("/a b/loop.wav");
        assert_eq!(Own::read(&text), ("/a b/loop.wav", Some(own.clone())));
        assert_eq!(Own::read("/a b/loop.wav"), ("/a b/loop.wav", None));
        assert_eq!(Own::read("x.wav\nslices 1 a b").1, None);
        let raw = state::with_text(&state::blank::<LoopCutter>(), COUNT, &own.text("loop.wav"));
        assert_eq!(tape::shown::<COUNT>(&raw).0, "loop.wav");
        // Without a file, the slices are of the loop made here.
        let raw = kept(&raw, own.text(""));
        assert_eq!(Own::read(state::text(&raw, COUNT)), ("", Some(own)));
    }

    #[test]
    fn the_slices_go_to_the_piano_roll() {
        let tape = &SAMPLES.wait("").unwrap().tape;
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        let blank = state::blank::<LoopCutter>();
        let line = |name: &str| dump::Mode::MENU.iter().position(|m| m.0 == name).unwrap();
        let notes = |raw: &[u8], v: &[i32], name: &str, tempo| match pick(raw, v, line(name), tempo) {
            Picked::Notes(n) => n,
            p => panic!("{p:?}"),
        };
        // Sixteen slices over the loop's eight beats, from the first key.
        let plain = notes(&blank, &v, "Normal", 99.0);
        assert_eq!(plain.iter().map(|n| n.key).collect::<Vec<_>>(), (60..76).collect::<Vec<_>>());
        assert!(plain.iter().enumerate().all(|(k, n)| (n.start - k as f64 / 2.0).abs() < 1e-3 && (n.end - n.start - 0.5).abs() < 1e-3));
        assert_eq!(notes(&blank, &v, "Reverse", 99.0)[0].key, 75);
        assert_eq!(notes(&blank, &v, "Stutter (half)", 99.0).len(), 32);
        let own = notes(&blank, &v, "Original length", 90.0);
        assert!((own.last().unwrap().end - tape.len() as f64 / f64::from(tape.rate) * 1.5).abs() < 1e-3);
        // No slice goes past the last key.
        v[KEY] = 120;
        assert_eq!(notes(&blank, &v, "Normal", 99.0).len(), 8);
        // Loading a loop sends it, until that is turned off, which another file and moved slices leave as it is.
        assert!(matches!(auto(&blank, &v), Picked::Notes(_)));
        let last = dump::Mode::MENU.len();
        let Picked::State(off) = pick(&blank, &v, last, 99.0) else { panic!("a choice is kept") };
        assert_eq!((auto(&off, &v), items(&off)[last]), (Picked::Nothing, (AUTO, Some(false))));
        let other = with_file(&stroke(&off, &v, true, false, &[0.125]).0, " /x/loop.wav ");
        assert_eq!(Own::read(state::text(&other, COUNT)), ("/x/loop.wav", None));
        assert!(!dumps(state::text(&other, COUNT)));
        let Picked::State(on) = pick(&other, &v, last, 99.0) else { panic!("a choice is kept") };
        assert_eq!(state::text(&on, COUNT), "/x/loop.wav");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_chosen_loop_goes_to_the_piano_roll_once_with_its_edit() {
        use lemon_small_fx::editor::{Act, Cmd, Logic, MenuReq};
        use lemon_small_fx::params::FxParams;

        let dir = std::env::temp_dir().join(format!("lemon-cutter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("loop.wav");
        let t = tape::loop_of_drums();
        let sound: Vec<f32> = t.l.iter().zip(&t.r).flat_map(|(l, r)| [*l, *r]).collect();
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), t.rate as u32, &sound).unwrap();
        let spec = <LoopCutter as crate::Instrument>::spec();
        let mut l = Logic::new(spec, Arc::new(FxParams::new(spec)), Arc::default(), None);
        l.hosted = true;
        l.typed(crate::def::FILE, path.to_str().unwrap());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let acts = loop {
            let acts = l.tick();
            if !acts.is_empty() {
                break acts;
            }
            // The host hears of the file and its notes at once.
            assert!(!l.take_edit() && std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        let [Act::Notes { notes, automatic: true }] = &acts[..] else { panic!("{acts:?}") };
        assert!(notes.len() > 4 && notes[0].key == 60);
        l.send_notes(notes.clone(), true, |cmd, token| {
            assert_eq!(cmd, os_hostlink::Cmd::Notes);
            let batch = os_hostlink::take_note_batch(token).unwrap();
            assert!(batch.editor_edit && batch.notes == *notes);
            1
        });
        assert!(l.tick().is_empty() && !l.take_edit());
        // Turned off in the menu, the next loop leaves the piano roll alone; the menu still sends it.
        let req = MenuReq::Lines("dump".into());
        let off = l.menu(&req).find(AUTO).unwrap();
        l.pick(&req, off, 0.0, 0.0);
        l.typed(crate::def::FILE, path.to_str().unwrap());
        assert!(l.tick().is_empty() && l.take_edit());
        let normal: Cmd = l.menu(&req).find("Normal").unwrap();
        assert!(matches!(&l.pick(&req, normal, 0.0, 0.0)[..], [Act::Notes { automatic: false, .. }]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
