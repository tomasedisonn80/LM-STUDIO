// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Drumhead: sixteen drums, each a mallet on a membrane (a mesh of points that pull on their neighbours) with a
//! falling tone and three filters behind it; a sequence that one key starts, an equalizer and a limiter.
//!
//! It plays the channels of FL's Drumaxx, whose manual page its controls follow. An instance holds one sequence, a line
//! of text, instead of sixteen for every pad, and all pads leave through the instrument's own output. The saved state's
//! layout is not public, so a file's bytes are kept and the kit stays Lemon Studio's own.

use std::sync::{Arc, LazyLock};

use super::{sides, Graphic};
use crate::def::{made, sec, tab, Def, Page, Sec, Unit};
use crate::instrument;
use crate::parts::{semitones, sine, smooth, Noise, Phase, Pole, Svf, Tuned};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};
use lemon_small_fx::{Control, Stroke};
use nih_plug::prelude::{new_nonzero_u32, AudioIOLayout};
use os_ui::{Canvas, Rect};
use std::num::NonZeroU32;

const PADS: usize = 16;

// A pad's settings, from its first.
const VOLUME: usize = 0;
const PAN: usize = 1;
const MUTE: usize = 2;
const SOLO: usize = 3;
const CUT: usize = 4;
const KEY: usize = 5;
const FORCE: usize = 6;
const M_DECAY: usize = 7;
const M_NOISE: usize = 8;
const M_PHASE: usize = 9;
pub(crate) const M_RETRIG: usize = 10;
const DECAY: usize = 11;
const TENSION: usize = 12;
const MATERIAL: usize = 13;
const CUTOFF: usize = 14;
const SPOT: usize = 15;
const SIZE: usize = 16;
const SHAPE: usize = 17;
const L_FREQ: usize = 18;
const L_RES: usize = 19;
const F_FREQ: usize = 20;
const F_DECAY: usize = 21;
const F_LEVEL: usize = 22;
const B_FREQ: usize = 23;
const B_MOVE: usize = 24;
const B_LEVEL: usize = 25;
const B_KICK: usize = 26;
const B_RES: usize = 27;
const B_DECAY: usize = 28;
const B_RETRIG: usize = 29;
const H_FREQ: usize = 30;
const H_LEVEL: usize = 31;
const H_RES: usize = 32;
const HOLD: usize = 33;
const LOFI: usize = 34;
const PITCH: usize = 35;
const VEL: usize = 36;
pub(crate) const PAD: usize = 44;

const SEQ: usize = PADS * PAD;
const SEQ_ON: usize = SEQ;
const SEQ_KEY: usize = SEQ + 1;
const SWING: usize = SEQ + 2;
const EQ: usize = SEQ + 3;
const LIMIT: usize = EQ + 9;
const MASTER: usize = LIMIT + 3;
// Then two settings of every pad: the pattern the sequence plays, and the output.
const PLAYS: usize = MASTER + 1;
const COUNT: usize = PLAYS + 2 * PADS;

/// A pad's patterns, and the outputs beside the main one.
const PATTERNS: usize = 16;
const OUTPUTS: usize = 10;

/// What velocity can move, and which of a pad's settings each is.
const TARGETS: [&str; 26] = [
    "None",
    "Volume",
    "Pan",
    "Mallet amplitude",
    "Mallet decay",
    "Mallet noise",
    "Mallet phase",
    "Membrane decay",
    "Tension",
    "Material",
    "Cutoff",
    "Membrane phase",
    "Size",
    "Low cut",
    "Sweep freq",
    "Sweep decay",
    "Sweep level",
    "Mid freq",
    "Mid EQ freq",
    "Mid level",
    "Mid EQ level",
    "Mid decay",
    "High freq",
    "High level",
    "Hold",
    "Pitch",
];
const PLACES: [usize; 26] = [
    usize::MAX,
    VOLUME,
    PAN,
    FORCE,
    M_DECAY,
    M_NOISE,
    M_PHASE,
    DECAY,
    TENSION,
    MATERIAL,
    CUTOFF,
    SPOT,
    SIZE,
    L_FREQ,
    F_FREQ,
    F_DECAY,
    F_LEVEL,
    B_FREQ,
    B_MOVE,
    B_LEVEL,
    B_KICK,
    B_DECAY,
    H_FREQ,
    H_LEVEL,
    HOLD,
    PITCH,
];

/// 0.5 to 200 ms.
fn strike(v: i32) -> f64 {
    0.0005 * 400f64.powf(f64::from(v) / 1000.0)
}

/// 0.04 to 10 s.
fn ring(v: i32) -> f64 {
    0.04 * 250f64.powf(f64::from(v) / 1000.0)
}

/// 5 ms to 1 s.
fn sweep(v: i32) -> f64 {
    0.005 * 200f64.powf(f64::from(v) / 1000.0)
}

/// The kit a new instance has: what each pad sets apart from the plain drum.
const KIT: [&[(usize, i32)]; PADS] = [
    // Kick
    &[
        (TENSION, 130),
        (SIZE, 900),
        (DECAY, 380),
        (MATERIAL, 250),
        (CUTOFF, 520),
        (F_FREQ, 500),
        (F_DECAY, 330),
        (F_LEVEL, 800),
        (M_NOISE, 60),
        (VOLUME, 750),
    ],
    // Snare
    &[
        (TENSION, 420),
        (SIZE, 550),
        (DECAY, 330),
        (M_NOISE, 780),
        (M_DECAY, 800),
        (F_FREQ, 420),
        (F_DECAY, 260),
        (F_LEVEL, 350),
        (H_LEVEL, 500),
        (B_FREQ, 640),
        (B_LEVEL, 250),
        (VOLUME, 1000),
    ],
    // Clap
    &[
        (TENSION, 750),
        (SIZE, 300),
        (DECAY, 150),
        (M_NOISE, 1000),
        (M_DECAY, 760),
        (B_FREQ, 590),
        (B_LEVEL, 100),
        (B_KICK, 400),
        (B_DECAY, 260),
        (B_RETRIG, 3),
        (B_RES, 300),
        (L_FREQ, 520),
        (VOLUME, 500),
    ],
    // Rim
    &[
        (TENSION, 820),
        (SIZE, 200),
        (DECAY, 230),
        (MATERIAL, 800),
        (M_NOISE, 100),
        (M_DECAY, 100),
        (L_FREQ, 450),
        (SHAPE, 0),
        (H_LEVEL, 500),
        (VOLUME, 1000),
    ],
    // Closed, pedal and open hat
    &[
        (TENSION, 1000),
        (SIZE, 900),
        (DECAY, 230),
        (MATERIAL, 1000),
        (M_NOISE, 900),
        (M_DECAY, 480),
        (L_FREQ, 850),
        (H_LEVEL, 700),
        (SHAPE, 200),
        (HOLD, 300),
        (CUT, 1),
        (CUTOFF, 1000),
        (VOLUME, 1000),
    ],
    &[
        (TENSION, 1000),
        (SIZE, 850),
        (DECAY, 180),
        (MATERIAL, 900),
        (M_NOISE, 950),
        (M_DECAY, 400),
        (L_FREQ, 800),
        (H_LEVEL, 500),
        (SHAPE, 200),
        (HOLD, 250),
        (CUT, 1),
        (CUTOFF, 1000),
        (VOLUME, 1000),
    ],
    &[
        (TENSION, 1000),
        (SIZE, 950),
        (DECAY, 520),
        (MATERIAL, 1000),
        (M_NOISE, 900),
        (M_DECAY, 850),
        (L_FREQ, 840),
        (H_LEVEL, 700),
        (SHAPE, 200),
        (HOLD, 620),
        (CUT, 1),
        (CUTOFF, 1000),
        (VOLUME, 900),
    ],
    // Toms
    &[
        (TENSION, 230),
        (SIZE, 850),
        (DECAY, 520),
        (MATERIAL, 400),
        (F_FREQ, 380),
        (F_DECAY, 330),
        (F_LEVEL, 200),
        (VOLUME, 480),
    ],
    &[
        (TENSION, 320),
        (SIZE, 750),
        (DECAY, 500),
        (MATERIAL, 400),
        (F_FREQ, 420),
        (F_DECAY, 320),
        (F_LEVEL, 200),
        (VOLUME, 450),
    ],
    &[
        (TENSION, 410),
        (SIZE, 650),
        (DECAY, 480),
        (MATERIAL, 400),
        (F_FREQ, 460),
        (F_DECAY, 300),
        (F_LEVEL, 200),
        (VOLUME, 520),
    ],
    // Congas
    &[
        (TENSION, 480),
        (SIZE, 450),
        (DECAY, 400),
        (MATERIAL, 600),
        (M_DECAY, 150),
        (SPOT, 600),
        (PAN, -200),
        (VOLUME, 650),
    ],
    &[
        (TENSION, 560),
        (SIZE, 420),
        (DECAY, 360),
        (MATERIAL, 650),
        (M_DECAY, 130),
        (SPOT, 700),
        (PAN, 200),
        (VOLUME, 750),
    ],
    // Bell, block, shaker, crash
    &[
        (TENSION, 880),
        (SIZE, 1000),
        (DECAY, 640),
        (MATERIAL, 1000),
        (SHAPE, 0),
        (M_DECAY, 60),
        (L_FREQ, 500),
        (CUTOFF, 1000),
        (VOLUME, 1000),
    ],
    &[(TENSION, 900), (SIZE, 150), (DECAY, 200), (MATERIAL, 900), (M_DECAY, 80), (L_FREQ, 500), (VOLUME, 1000)],
    &[
        (TENSION, 1000),
        (SIZE, 600),
        (DECAY, 100),
        (M_NOISE, 1000),
        (M_DECAY, 720),
        (L_FREQ, 820),
        (H_LEVEL, 500),
        (CUTOFF, 1000),
        (VOLUME, 1000),
    ],
    &[
        (TENSION, 950),
        (SIZE, 1000),
        (DECAY, 800),
        (MATERIAL, 1000),
        (M_NOISE, 950),
        (M_DECAY, 950),
        (L_FREQ, 700),
        (H_LEVEL, 700),
        (SHAPE, 300),
        (HOLD, 850),
        (CUTOFF, 1000),
        (VOLUME, 450),
    ],
];

pub(crate) static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    let mut t: Vec<Def> = Vec::with_capacity(COUNT);
    let mut add = |id: String, name: String, cap: &'static str, (unit, range, start): (Unit, (i32, i32), i32)| {
        t.push(Def { id: made(id), name: made(name), cap, unit, range, start });
    };
    let pct = |v| (Unit::Percent(1000), (0, 1000), v);
    let mid = |v| (Unit::Signed(1000), (-1000, 1000), v);
    let on = |v| (Unit::Switch, (0, 1), v);
    let hertz = |v| (Unit::Hertz(crate::def::cutoff), (0, 1000), v);
    let time = |law, v| (Unit::Time(law), (0, 1000), v);
    let count = |a, b, v| (Unit::Count, (a, b), v);
    for (p, kit) in KIT.iter().enumerate() {
        let n = p + 1;
        let start = |k: usize, plain: i32| kit.iter().find(|(at, _)| *at == k).map_or(plain, |x| x.1);
        let mut put = |id: &str, name: &str, cap: &'static str, what| {
            add(format!("pad{n}_{id}"), format!("Pad {n} {name}"), cap, what)
        };
        put("volume", "volume", "VOLUME", pct(start(VOLUME, 800)));
        put("pan", "panning", "PAN", mid(start(PAN, 0)));
        put("mute", "mute", "M", on(0));
        put("solo", "solo", "S", on(0));
        put("cut", "cut group (0: none)", "CUT", count(0, 16, start(CUT, 0)));
        put("key", "key", "KEY", count(0, 127, 36 + p as i32));
        put("mallet_amplitude", "mallet amplitude", "AMP", pct(300));
        put("mallet_decay", "mallet decay", "DECAY", time(strike, start(M_DECAY, 250)));
        put("mallet_noise", "mallet noise", "NOISE", pct(start(M_NOISE, 200)));
        put("mallet_phase", "mallet noise phase", "PHASE", pct(300));
        put("mallet_retrigger", "mallet noise the same each time", "RETRIG", on(0));
        put("decay", "membrane decay", "DECAY", time(ring, start(DECAY, 450)));
        put("tension", "tension", "TENSION", pct(start(TENSION, 400)));
        put("material", "material", "MATERIAL", pct(start(MATERIAL, 500)));
        put("cutoff", "membrane cutoff", "CUTOFF", hertz(start(CUTOFF, 850)));
        put("phase", "place of the stroke", "PHASE", pct(start(SPOT, 300)));
        put("size", "size", "SIZE", pct(start(SIZE, 500)));
        put("shape", "shape, square to round", "SHAPE", pct(start(SHAPE, 1000)));
        put("low_freq", "low cut", "FREQ", hertz(start(L_FREQ, 100)));
        put("low_res", "low cut resonance", "RES", pct(0));
        put("sweep_freq", "sweep start", "FREQ", hertz(start(F_FREQ, 400)));
        put("sweep_decay", "sweep decay", "DECAY", time(sweep, start(F_DECAY, 300)));
        put("sweep_level", "sweep level", "LEVEL", pct(start(F_LEVEL, 0)));
        put("mid_freq", "mid frequency", "FREQ", hertz(start(B_FREQ, 500)));
        put("mid_eq_freq", "mid frequency's move after the stroke", "EQ FREQ", mid(0));
        put("mid_level", "mid level", "LEVEL", mid(start(B_LEVEL, 0)));
        put("mid_eq_level", "mid level's move after the stroke", "EQ LEVEL", mid(start(B_KICK, 0)));
        put("mid_res", "mid resonance", "RES", pct(start(B_RES, 200)));
        put("mid_decay", "mid decay", "DECAY", time(sweep, start(B_DECAY, 400)));
        put("mid_retrigger", "mid strokes after the first", "RETRIG", count(0, 3, start(B_RETRIG, 0)));
        put("high_freq", "high frequency", "FREQ", hertz(800));
        put("high_level", "high level", "LEVEL", mid(start(H_LEVEL, 0)));
        put("high_res", "high resonance", "RES", pct(0));
        put("hold", "hold", "HOLD", time(ring, start(HOLD, 1000)));
        put("lofi", "lo-fi", "LO FI", pct(0));
        put("pitch", "pitch", "PITCH", (Unit::Cents(100), (-24, 24), 0));
        for v in 1..=4 {
            put(
                &format!("velocity{v}_target"),
                &format!("velocity target {v}"),
                "",
                (Unit::Named(&TARGETS), (0, TARGETS.len() as i32 - 1), if v == 1 { 3 } else { 0 }),
            );
            put(&format!("velocity{v}_value"), &format!("velocity target {v} at full velocity"), "VALUE", pct(1000));
        }
    }
    let s = |s: &str| s.to_string();
    add(s("seq_on"), s("Sequence"), "ON", on(0));
    add(s("seq_key"), s("Key that plays the sequence"), "KEY", count(0, 127, 84));
    add(s("seq_swing"), s("Swing"), "SWING", pct(0));
    add(s("eq_on"), s("Equalizer"), "ON", on(0));
    for (k, cap) in ["60", "150", "350", "800", "1.8K", "4K", "8K", "14K"].into_iter().enumerate() {
        add(format!("eq{}", k + 1), format!("Equalizer {cap} Hz (6 dB)"), cap, mid(0));
    }
    add(s("limiter_on"), s("Limiter"), "ON", on(0));
    add(s("limiter_gain"), s("Limiter gain (24 dB)"), "GAIN", pct(250));
    add(s("limiter_release"), s("Limiter release"), "RELEASE", time(sweep, 500));
    add(s("volume"), s("Master volume"), "VOLUME", pct(800));
    for n in 1..=PADS {
        add(format!("pad{n}_pattern"), format!("Pad {n} pattern"), "PATTERN", count(1, PATTERNS as i32, 1));
        add(format!("pad{n}_output"), format!("Pad {n} output (0: main)"), "OUTPUT", count(0, OUTPUTS as i32, 0));
    }
    assert_eq!(t.len(), COUNT);
    t
});

/// Cards on a pad's page, and on the last one.
const CARDS: usize = 10;
const REST: usize = 5;

const fn pages() -> [Sec; CARDS * PADS + REST] {
    const NAMES: [&str; PADS] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];
    let mut all = [const { sec("", 1, 0) }; CARDS * PADS + REST];
    let mut p = 0;
    while p < PADS {
        let at = CARDS * p;
        all[at] = tab(NAMES[p], "PAD", 1, 6).at(p * PAD);
        all[at + 1] = sec("MALLET", 1, 5);
        all[at + 2] = crate::def::line("MEMBRANE", 1, 7);
        all[at + 3] = sec("LOW", 1, 2);
        all[at + 4] = sec("SWEEP", 1, 3);
        all[at + 5] = crate::def::line("MID", 1, 7);
        all[at + 6] = sec("HIGH", 1, 3);
        all[at + 7] = sec("OUT", 1, 3);
        all[at + 8] = crate::def::line("VELOCITY", 1, 8);
        all[at + 9] = sec("PLAYS", 1, 2).at(PLAYS + 2 * p);
        p += 1;
    }
    let at = CARDS * PADS;
    all[at] = tab("MASTER", "SEQUENCE", 1, 3).at(SEQ);
    all[at + 1] = sec("LIMITER", 1, 3).at(LIMIT);
    all[at + 2] = sec("MASTER", 1, 1);
    all[at + 3] = crate::def::line("STEPS OF THE PADS' PATTERNS", 3, 0).panel(GRID.0, &STEPS);
    all[at + 4] = crate::def::line("EQUALIZER", 1, 9).at(EQ);
    all
}

const SECS: [Sec; CARDS * PADS + REST] = pages();

const GRID: (f32, f32) = (672.0, 194.0);
const STEPS: [Control; 1] = [Control::Graph {
    id: "steps",
    rect: Rect::new(0.0, 0.0, GRID.0, GRID.1),
    help: "Click to set or clear a step, right-click for its loudness; a row is a pad, 4 bars long at most",
    draw,
    edit,
}];

/// The pattern a pad shows and plays.
fn shown(v: &[i32], pad: usize) -> usize {
    v[PLAYS + 2 * pad] as usize - 1
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let lemon = os_theme::design::lemon::MAIN;
    let lines = parse(state::text(raw, COUNT)).unwrap_or_default();
    let (w, h) = (r.w / LONGEST as f32, r.h / PADS as f32);
    let over = mouse.map(|m| spot(m));
    for pad in 0..PADS {
        let line = lines.iter().find(|l| (l.pad, l.pattern) == (pad, shown(v, pad)));
        let len = line.map_or(0, |l| l.steps.len());
        for step in 0..LONGEST {
            let level = line.and_then(|l| l.steps.get(step)).copied().unwrap_or(0.0);
            let light = if step / 4 % 2 == 0 { 26 } else { 14 };
            let col = match level {
                x if x > 0.0 => lemon.with_alpha((60.0 + 195.0 * x) as u8),
                _ if over == Some((pad, step)) => lemon.with_alpha(60),
                _ => os_theme::Color::rgb(0xffffff).with_alpha(if step < len { light + 16 } else { light / 2 }),
            };
            let (x, y) = (r.x + step as f32 * w, r.y + pad as f32 * h);
            c.fill_rect(Rect::span(x + 1.0, x + w - 0.5, y + 1.0, y + h - 0.5), col);
        }
    }
}

/// The pad and the step under a place of the grid.
fn spot((x, y): (f32, f32)) -> (usize, usize) {
    let at = |t: f32, n: usize| ((t.clamp(0.0, 1.0) * n as f32) as usize).min(n - 1);
    (at(1.0 - y, PADS), at(x, LONGEST))
}

/// The press decides what the stroke writes, along the row it started in.
fn edit(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let mut lines = parse(state::text(raw, COUNT))?;
    let (pad, step) = spot(s.to);
    let pad = if s.first { pad } else { s.held / 4 };
    let pattern = shown(v, pad);
    let k = lines.iter().position(|l| (l.pad, l.pattern) == (pad, pattern)).unwrap_or_else(|| {
        lines.push(Line { pad, pattern, key: None, steps: Vec::new() });
        lines.len() - 1
    });
    let steps = &mut lines[k].steps;
    let now = LEVELS.iter().position(|l| Some(&l.1) == steps.get(step)).unwrap_or(0);
    if s.first {
        let next = match (s.right, now) {
            (false, 0) => 2,
            (false, _) => 0,
            // Loud, plain, soft.
            (true, 3) => 2,
            (true, 2) => 1,
            (true, _) => 3,
        };
        s.held = pad * 4 + next;
    }
    if step >= steps.len() {
        if s.held % 4 == 0 {
            return None;
        }
        steps.resize((step / 16 + 1) * 16, 0.0);
    }
    if steps[step] == LEVELS[s.held % 4].1 {
        return None;
    }
    steps[step] = LEVELS[s.held % 4].1;
    Some(state::with_text(raw, COUNT, &write(&lines)))
}

const PAGE: Page = Page {
    name: "Lemon Drumhead",
    word: "DRUMHEAD",
    about: "Lemon Studio's modelled drums: sixteen struck membranes",
    secs: &SECS,
    picture: None,
    text: Some(crate::def::Line {
        id: "sequence",
        heading: "SEQUENCE",
        show: |b| {
            let text = state::text(b, COUNT);
            let status = match parse(text) {
                Some(s) => format!(
                    "{} patterns. 1:x-X-o- is pad 1 (x plays, X loud, o soft, - rests); 1.2@60:x- its pattern 2, played by key 60",
                    s.len()
                ),
                None => "Not a sequence: write pads like 1:x---x--- 2:----X--- with spaces between".into(),
            };
            (if text.is_empty() { STARTING } else { text }.into(), status)
        },
        edit: |b, t| state::with_text(b, COUNT, t),
    }),
};

const STARTING: &str = "1:X-----x-X------- 2:----X-------X--o 5:x-o-x-o-x-o-x-o- 7:--------------x-";

/// The most steps of a pattern: four bars.
const LONGEST: usize = 64;
/// How steps are written, from a rest up.
const LEVELS: [(char, f32); 4] = [('-', 0.0), ('o', 0.4), ('x', 0.75), ('X', 1.0)];

/// A pattern of a pad.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pad: usize,
    pattern: usize,
    /// The key that plays it alone.
    key: Option<u8>,
    /// The velocity of each step.
    steps: Vec<f32>,
}

fn parse(text: &str) -> Option<Vec<Line>> {
    let text = if text.trim().is_empty() { STARTING } else { text };
    let place = |s: &str, most: usize| s.parse::<usize>().ok().filter(|p| (1..=most).contains(p)).map(|p| p - 1);
    text.split_whitespace()
        .map(|w| {
            let (name, steps) = w.split_once(':')?;
            let (name, key) = match name.split_once('@') {
                Some((name, key)) => (name, Some(key.parse::<u8>().ok().filter(|k| *k < 128)?)),
                None => (name, None),
            };
            let (pad, pattern) = name.split_once('.').unwrap_or((name, "1"));
            let steps: Vec<f32> = steps
                .chars()
                .take(LONGEST)
                .map(|c| LEVELS.iter().find(|l| l.0 == if c == '.' { '-' } else { c }).map(|l| l.1))
                .collect::<Option<_>>()?;
            let (pad, pattern) = (place(pad, PADS)?, place(pattern, PATTERNS)?);
            (!steps.is_empty()).then_some(Line { pad, pattern, key, steps })
        })
        .collect()
}

fn write(lines: &[Line]) -> String {
    let word = |l: &Line| {
        let pattern = if l.pattern > 0 { format!(".{}", l.pattern + 1) } else { String::new() };
        let key = l.key.map_or(String::new(), |k| format!("@{k}"));
        let steps: String = l.steps.iter().map(|s| LEVELS.iter().find(|v| v.1 == *s).map_or('-', |v| v.0)).collect();
        format!("{}{pattern}{key}:{steps}", l.pad + 1)
    };
    lines.iter().map(word).collect::<Vec<_>>().join(" ")
}

/// The most points across, and the row that holds them and the rim.
const ACROSS: usize = 20;
const ROW: usize = ACROSS + 2;

pub(crate) struct Drum {
    /// The points now, one step ago, and what pulls on them.
    now: [f32; ROW * ROW],
    before: [f32; ROW * ROW],
    pull: [f32; ROW * ROW],
    /// 1 where the skin is, 0 beyond the rim.
    skin: [f32; ROW * ROW],
    across: usize,
    shaped: i32,
    /// The stroke that owns the drum, 0: none.
    pub(crate) owner: u64,
    velocity: f32,
    t: f32,
    noise: Noise,
    grain: Pole,
    sweep: Phase,
    out: [Pole; 2],
    low: Svf,
    mid: Svf,
    high: Svf,
    crush: super::Crush,
    /// 1, falling once the drum is cut.
    cut: f32,
    cutting: bool,
    quiet: u32,
}

impl Drum {
    pub(crate) fn new(k: u32) -> Drum {
        Drum {
            now: [0.0; ROW * ROW],
            before: [0.0; ROW * ROW],
            pull: [0.0; ROW * ROW],
            skin: [0.0; ROW * ROW],
            across: 0,
            shaped: -1,
            owner: 0,
            velocity: 0.0,
            t: 0.0,
            noise: Noise::new(61 + k),
            grain: Pole::default(),
            sweep: Phase(0.0),
            out: Default::default(),
            low: Svf::default(),
            mid: Svf::default(),
            high: Svf::default(),
            crush: super::Crush::default(),
            cut: 1.0,
            cutting: false,
            quiet: 0,
        }
    }

    pub(crate) fn still(&mut self) {
        (self.now, self.before) = ([0.0; ROW * ROW], [0.0; ROW * ROW]);
    }

    /// A skin of `across` points from side to side: `shape` 0 a square, 1000 a disc.
    fn cut_out(&mut self, across: usize, shape: i32) {
        if (across, shape) == (self.across, self.shaped) {
            return;
        }
        if across != self.across {
            self.still();
        }
        (self.across, self.shaped) = (across, shape);
        let power = 2.0 + 14.0 * (1.0 - shape as f32 / 1000.0).powi(2);
        let half = (across + 1) as f32 / 2.0;
        self.skin = [0.0; ROW * ROW];
        for y in 1..=across {
            for x in 1..=across {
                let [a, b] = [x, y].map(|p| ((p as f32 - half) / half).abs().powf(power));
                self.skin[y * ROW + x] = if a + b < 1.0 { 1.0 } else { 0.0 };
            }
        }
        for (k, s) in self.skin.iter().enumerate() {
            self.now[k] *= s;
            self.before[k] *= s;
        }
    }

    /// One step of the skin's wave equation: `speed` squared, a loss everywhere, and one that grows with the bending.
    fn vibrate(&mut self, speed: f32, keep: f32, inner: f32) {
        let rows = (self.across + 2) * ROW;
        for ((w, u), p) in self.pull[..rows].iter_mut().zip(&self.now[..rows]).zip(&self.before[..rows]) {
            *w = speed * u + inner * (u - p);
        }
        for y in 1..=self.across {
            let at = y * ROW + 1;
            let n = self.across;
            let up = &self.pull[at - ROW..at - ROW + n];
            let down = &self.pull[at + ROW..at + ROW + n];
            let row = &self.pull[at - 1..at + n + 1];
            let now = &self.now[at..at + n];
            let before = &mut self.before[at..at + n];
            let skin = &self.skin[at..at + n];
            for x in 0..n {
                let pull = up[x] + down[x] + row[x] + row[x + 2] - 4.0 * row[x + 1];
                before[x] = (now[x] + (now[x] - before[x]) * keep + pull) * skin[x];
            }
        }
        std::mem::swap(&mut self.now, &mut self.before);
    }

    /// A stroke that owns the drum from now on. A drum that still rings keeps ringing under it.
    pub(crate) fn struck(&mut self, again: bool, seed: u32, velocity: f32, token: u64) {
        if self.owner == 0 || self.cutting {
            self.still();
            (self.low, self.mid, self.high, self.out) = Default::default();
        }
        if again {
            self.noise = Noise::new(seed);
        }
        (self.owner, self.velocity, self.t, self.sweep, self.cut, self.cutting, self.quiet) =
            (token, velocity, 0.0, Phase(0.0), 1.0, false, 0);
    }

    /// Adds the drum's sound with a pad's settings `s`; whether it still sounds.
    pub(crate) fn beat(&mut self, s: &[i32], tuning: f32, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let d = self;
        let mut v = [0i32; VEL];
        v.copy_from_slice(&s[..VEL]);
        // Velocity leads a setting from where it is to the value given.
        for k in 0..4 {
            let place = PLACES[s[VEL + 2 * k] as usize];
            if place < VEL {
                let (low, high) = TABLE[place].range;
                let goal = low as f32 + (high - low) as f32 * s[VEL + 2 * k + 1] as f32 / 1000.0;
                v[place] = (v[place] as f32 + (goal - v[place] as f32) * d.velocity).round() as i32;
            }
        }
        let n = |k: usize| v[k] as f32 / 1000.0;
        let hz = |k: usize| crate::def::cutoff(v[k]) as f32;
        let dt = 1.0 / c.rate;
        let bend = semitones(v[PITCH] as f32 + tuning);

        // Tension sets the note, 30 Hz to 1.9 kHz; a smaller head sounds up to an octave higher.
        let note = (30.0 * 64f32.powf(n(TENSION)) * 2f32.powf(0.5 - n(SIZE)) * bend).clamp(16.0, 6000.0);
        // A disc sounds a little higher than the square around it.
        let square = note / (1.0 + 0.083 * n(SHAPE));
        let goal = (std::f32::consts::PI * square * dt).sin().powi(2);
        let speed = |across: usize| goal / (2.0 * (std::f32::consts::PI / (2.0 * (across + 1) as f32)).sin().powi(2));
        // As many points as the size asks for and the note allows: too many and the wave outruns the mesh.
        let mut across = 6 + (n(SIZE) * (ACROSS - 6) as f32) as usize;
        while across > 3 && speed(across) > 0.42 {
            across -= 1;
        }
        d.cut_out(across, v[SHAPE]);
        let speed = speed(across).min(0.42);
        let keep = (-2.0 * 6.9 * dt / ring(v[DECAY]) as f32).exp();
        // Heavy materials lose their high modes first, up to two and a half times the lowest one's loss for every
        // time a mode bends more than it.
        let bending = 8.0 * (std::f32::consts::PI / (2.0 * (across + 1) as f32)).sin().powi(2);
        let inner = ((1.0 - keep) * (2.5 * (1.0 - n(MATERIAL)).powi(3) + 0.003) / bending).min((0.49 - speed) * 0.5);

        let strike = strike(v[M_DECAY]) as f32;
        let fall = (-dt / strike).exp();
        let mut force = (-d.t / strike).exp();
        let noise = n(M_NOISE);
        let half = (across + 1) as f32 / 2.0;
        // From the middle towards the rim, along a line that is no axis of symmetry.
        let away = 0.75 * half * n(SPOT);
        let spot = |a: f32, b: f32| {
            ((half + b).round() as usize).clamp(1, across) * ROW + ((half + a).round() as usize).clamp(1, across)
        };
        let hit = spot(away * 0.92, away * 0.39);
        let ears = [spot(-0.31 * half, 0.17 * half), spot(0.23 * half, -0.36 * half)];
        // The same loudness whatever the mesh and the note: what one point's push does to the whole.
        let push = n(FORCE) * (across * across) as f32 * 0.25 * (std::f32::consts::TAU * note * dt).sin();
        let click = push * (1.0 - noise) * (dt / strike).min(1.0).sqrt() * 1.4;
        let hiss = push * noise * 0.13;
        let tone = smooth(300.0 * 60f32.powf(n(M_PHASE)), c.rate);

        let cut = smooth(hz(CUTOFF) * bend.max(0.1), c.rate);
        let low = Tuned::new(hz(L_FREQ), 0.29 + 0.68 * n(L_RES), c.rate);
        let sweep = sweep(v[F_DECAY]) as f32;
        let from = hz(F_FREQ) * bend;
        let tail = ring(v[HOLD]) as f32;
        let env_time = self::sweep(v[B_DECAY]) as f32;
        // Later strokes of the mid filter come 11 ms apart.
        let since = d.t - (d.t / 0.011).floor().min(v[B_RETRIG] as f32) * 0.011;
        let env = (-since / env_time).exp();
        let mid = Tuned::new(hz(B_FREQ) * 2f32.powf(4.0 * n(B_MOVE) * env), 0.4 + 0.58 * n(B_RES), c.rate);
        let boost = |x: f32| if x >= 0.0 { 5.0 * x } else { x };
        let body = boost(n(B_LEVEL)) + 5.0 * n(B_KICK) * env;
        let high = Tuned::new(hz(H_FREQ), 0.29 + 0.68 * n(H_RES), c.rate);
        let air = boost(n(H_LEVEL));
        let hold = if v[HOLD] >= 1000 { 0.0 } else { 6.9 / tail };
        let volume = n(VOLUME) * 0.33;
        let (pl, pr) = sides(n(PAN));
        let gone = smooth(60.0, c.rate);
        let mut loud = 0.0f32;
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        for i in 0..l.len() {
            force *= fall;
            let grain = d.grain.step(d.noise.next(), tone);
            d.vibrate(speed, keep, inner);
            d.now[hit] += force * (click + hiss * grain * 3.0) * d.skin[hit];
            let skin = d.now[ears[0]] + 0.6 * d.now[ears[1]];
            // The mallet's own noise is heard beside the skin's.
            let direct = grain * force * noise * n(FORCE) * 0.9;
            let z = d.out[0].step(skin + direct, cut);
            let mut z = d.out[1].step(z, cut);
            if v[F_LEVEL] > 0 {
                let f = 20.0 + (from - 20.0) * (-d.t / sweep).exp();
                z += sine(d.sweep.step(f * dt))
                    * (-d.t / (sweep * 4.0)).exp()
                    * n(F_LEVEL)
                    * n(FORCE)
                    * (d.t * 2000.0).min(1.0);
            }
            z = d.low.step(z, &low).2;
            z += d.mid.step(z, &mid).1 * body;
            z += d.high.step(z, &high).2 * air;
            if d.cutting {
                d.cut -= d.cut * gone * 4.0;
            }
            z *= (-hold * d.t).exp() * d.cut;
            (x[i], y[i]) = (z, z);
            loud = loud.max(z.abs());
            d.t += dt;
        }
        let len = l.len();
        if v[LOFI] > 0 {
            d.crush.run(
                &mut x[..len],
                &mut y[..len],
                12.0 - 9.5 * n(LOFI),
                c.rate * 0.06f32.powf(n(LOFI)),
                1.0,
                c.rate,
            );
        }
        for i in 0..len {
            l[i] += x[i] * volume * pl;
            r[i] += y[i] * volume * pr;
        }
        d.quiet = if loud < 3e-5 { d.quiet + len as u32 } else { 0 };
        if d.quiet as f32 > 0.06 * c.rate || !loud.is_finite() {
            d.owner = 0;
            d.still();
            return false;
        }
        true
    }
}

pub struct Kit {
    drums: Vec<Drum>,
    strokes: u64,
    lines: Option<Arc<Vec<Line>>>,
    starting: Arc<Vec<Line>>,
    /// The stroke whose key plays each pad's pattern now.
    leader: [u64; PADS],
    /// What the pads put on the outputs beside the main one, and which of them have something.
    ports: [[[f32; STEP]; 2]; OUTPUTS],
    used: [bool; OUTPUTS],
    eq: Graphic,
    gain: f32,
}

pub struct Voice {
    token: u64,
    /// Plays the sequence: the next step and the seconds until it.
    leads: Option<(usize, f32)>,
    /// The pattern of each pad its key plays; `None`: those the pads show.
    plays: Option<[Option<usize>; PADS]>,
}

impl Kit {
    fn strike(&mut self, pad: usize, velocity: f32, token: u64, c: &Ctx) {
        let at = pad * PAD;
        let solo = (0..PADS).any(|p| c.on(p * PAD + SOLO));
        if c.on(at + MUTE) || (solo && !c.on(at + SOLO)) {
            return;
        }
        let group = c.v[at + CUT];
        if group > 0 {
            for p in (0..PADS).filter(|&p| p != pad && c.v[p * PAD + CUT] == group) {
                self.drums[p].cutting = true;
            }
        }
        self.drums[pad].struck(c.on(at + M_RETRIG), pad as u32 + 1, velocity, token);
    }
}

impl Sound for Kit {
    type Voice = Voice;
    type Bank = Vec<Line>;
    const PLAYS_ON: bool = true;

    fn new(_rate: f32) -> Kit {
        LazyLock::force(&TABLE);
        Kit {
            drums: (0..PADS as u32).map(Drum::new).collect(),
            strokes: 0,
            lines: None,
            starting: Arc::new(parse("").unwrap_or_default()),
            leader: [0; PADS],
            ports: [[[0.0; STEP]; 2]; OUTPUTS],
            used: [false; OUTPUTS],
            eq: Graphic::default(),
            gain: 1.0,
        }
    }

    fn load(text: &str) -> Option<Vec<Line>> {
        parse(text)
    }
    fn take(&mut self, bank: Option<Arc<Vec<Line>>>) -> Option<Arc<Vec<Line>>> {
        std::mem::replace(&mut self.lines, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(40)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        self.strokes += 1;
        let token = self.strokes;
        if c.on(SEQ_ON) && i32::from(n.key) == c.v[SEQ_KEY] {
            self.leader = [token; PADS];
            return Voice { token, leads: Some((0, 0.0)), plays: None };
        }
        if c.on(SEQ_ON) {
            let mut plays = [None; PADS];
            for l in self.lines.as_ref().unwrap_or(&self.starting).iter().filter(|l| l.key == Some(n.key)) {
                plays[l.pad] = Some(l.pattern);
                self.leader[l.pad] = token;
            }
            if plays.iter().any(Option::is_some) {
                return Voice { token, leads: Some((0, 0.0)), plays: Some(plays) };
            }
        }
        for pad in (0..PADS).filter(|p| c.v[p * PAD + KEY] == i32::from(n.key)) {
            self.strike(pad, n.velocity, token, c);
        }
        Voice { token, leads: None, plays: None }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        if !n.on {
            v.leads = None;
        }
        if let Some((step, due)) = &mut v.leads {
            if *due <= 0.0 {
                let lines = self.lines.as_ref().unwrap_or(&self.starting).clone();
                for l in lines.iter() {
                    let plays = v.plays.map_or(Some(shown(c.v, l.pad)), |p| p[l.pad]);
                    let velocity = l.steps[*step % l.steps.len()];
                    // A pad goes over to the newest key that plays it.
                    if plays == Some(l.pattern) && velocity > 0.0 && self.leader[l.pad] == v.token {
                        self.strike(l.pad, velocity, v.token, c);
                    }
                }
                let swing = 1.0 + 0.5 * c.n(SWING) * if *step % 2 == 0 { 1.0 } else { -1.0 };
                *due += 15.0 / c.tempo * swing;
                *step += 1;
            }
            *due -= l.len() as f32 / c.rate;
        }
        let mut alive = v.leads.is_some();
        for pad in 0..PADS {
            if self.drums[pad].owner == v.token {
                let (s, tuning) = (&c.v[pad * PAD..(pad + 1) * PAD], n.pitch - f32::from(n.key));
                let (l, r) = match (c.v[PLAYS + 2 * pad + 1] as usize).checked_sub(1) {
                    Some(k) => {
                        self.used[k] = true;
                        let [a, b] = &mut self.ports[k];
                        (&mut a[..l.len()], &mut b[..r.len()])
                    }
                    None => (&mut *l, &mut *r),
                };
                alive |= self.drums[pad].beat(s, tuning, c, l, r);
            }
        }
        alive
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let volume = c.n(MASTER);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= volume;
        }
        if c.on(EQ) {
            self.eq.run(l, r, std::array::from_fn(|k| 6.0 * c.n(EQ + 1 + k)), c.rate);
        }
        if c.on(LIMIT) {
            let push = 10f32.powf(1.2 * c.n(LIMIT + 1));
            let back = 1.0 - (-1.0 / (sweep(c.v[LIMIT + 2]) as f32 * c.rate)).exp();
            for (a, b) in l.iter_mut().zip(r) {
                let peak = a.abs().max(b.abs()) * push;
                let want = if peak > 1.0 { 1.0 / peak } else { 1.0 };
                self.gain = if want < self.gain { want } else { self.gain + (want - self.gain) * back };
                *a *= push * self.gain;
                *b *= push * self.gain;
            }
        }
    }

    fn outputs(&mut self, n: usize, to: &mut dyn FnMut(usize, &[f32], &[f32])) {
        for (k, used) in self.used.iter_mut().enumerate().filter(|(_, u)| **u) {
            to(k, &self.ports[k][0][..n], &self.ports[k][1][..n]);
            self.ports[k] = [[0.0; STEP]; 2];
            *used = false;
        }
    }

    fn reset(&mut self) {
        for d in &mut self.drums {
            d.owner = 0;
            d.still();
        }
        self.eq.clear();
        self.gain = 1.0;
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(
    Drumhead,
    Kit,
    PAGE,
    defs(),
    "lemon-drumhead",
    b"LemonStudioDrmHd",
    [Drum],
    &["Drumaxx"],
    const WAS: Option<usize> = Some(PLAYS);,
    const LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        aux_output_ports: &[new_nonzero_u32(2); OUTPUTS],
        ..AudioIOLayout::const_default()
    }];
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    /// The first pad's settings, all pads being alike, and the master's.
    #[test]
    fn a_pads_settings_count() {
        let base = [
            ("pad1_sweep_level", 300),
            ("pad1_mid_level", 300),
            ("pad1_mid_eq_level", 300),
            ("pad1_high_level", 300),
            ("pad1_mallet_noise", 400),
            ("eq_on", 1),
            ("eq2", 500),
            ("limiter_on", 1),
            ("limiter_gain", 700),
            ("pad1_velocity2_target", 10),
            ("pad1_velocity3_target", 25),
            ("pad1_velocity4_target", 11),
        ];
        let play = |set: &[(&str, i32)]| {
            check::play::<Drumhead>(set, "", &[(36, 0.6, 0.0, 0.1), (36, 0.9, 0.2, 0.3)], 0.5, 0.0)
        };
        let plain = play(&base);
        let mut dead = Vec::new();
        for d in TABLE[..PAD].iter().chain(&TABLE[EQ..PLAYS]) {
            let mut most = 0.0f32;
            for x in [d.range.0, d.range.1, (d.range.0 + d.range.1) / 2] {
                let mut set = base.to_vec();
                set.push((d.id, x));
                let h = play(&set);
                assert!(h.peak() < 10.0 && h.l.iter().all(|x| x.is_finite()), "{} at {x}: {}", d.id, h.peak());
                most = h.l.iter().zip(&plain.l).fold(most, |m, (a, b)| m.max((a - b).abs()));
            }
            if most < 1e-5 {
                dead.push(d.id);
            }
        }
        // Alone, a pad does not show what sets it apart from others.
        dead.retain(|id| !["pad1_solo", "pad1_cut"].contains(id));
        assert!(dead.is_empty(), "{dead:?}");
    }

    #[test]
    fn the_grid_is_drawn_on() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        v[PLAYS + 2] = 3;
        let raw = state::with_text(&state::blank::<Drumhead>(), COUNT, "1:x---");
        let at = |pad: usize, step: usize| ((step as f32 + 0.5) / 64.0, 1.0 - (pad as f32 + 0.5) / 16.0);
        let mut s = Stroke { from: at(1, 17), to: at(1, 17), first: true, right: false, held: 0, ..Default::default() };
        let raw = edit(&raw, &v, &mut s).unwrap();
        // The stroke stays in its row.
        (s.first, s.to) = (false, at(4, 18));
        let raw = edit(&raw, &v, &mut s).unwrap();
        assert_eq!(state::text(&raw, COUNT), format!("1:x--- 2.3:{}-xx{}", "-".repeat(16), "-".repeat(13)));
        let mut s = Stroke { from: at(0, 0), to: at(0, 0), first: true, right: true, held: 0, ..Default::default() };
        let raw = edit(&raw, &v, &mut s).unwrap();
        assert!(state::text(&raw, COUNT).starts_with("1:o---"));
    }

    #[test]
    fn a_pad_goes_to_its_own_output() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        v[PLAYS + 1] = 4;
        let mut p = crate::voices::Voices::<Drumhead>::new(44100.0);
        p.note_on(36, 0.9, None, &v);
        let (mut l, mut r, mut out) = (vec![0.0; 4410], vec![0.0; 4410], 0.0f32);
        p.render_ports(&mut l, &mut r, &v, &mut |k, at, x, _| {
            assert!(k == 3 && at + x.len() <= 4410);
            out = x.iter().fold(out, |m, x| m.max(x.abs()));
            true
        });
        assert!(out > 0.05 && l.iter().all(|x| *x == 0.0), "{out}");
        // A host without that output hears it in the main one.
        p.note_on(36, 0.9, None, &v);
        p.render(&mut l, &mut r, &v);
        assert!(l.iter().any(|x| x.abs() > 0.05));
    }

    #[test]
    fn every_pad_sounds_and_ends() {
        for p in 0..PADS as u8 {
            let h = check::play::<Drumhead>(&[], "", &[(36 + p, 0.8, 0.0, 0.1)], 12.0, 0.0);
            assert!((0.1..1.1).contains(&h.peak()) && !h.rings, "pad {}: {} {}", p + 1, h.peak(), h.rings);
        }
        assert_eq!(check::play::<Drumhead>(&[], "", &[(20, 0.8, 0.0, 0.1)], 0.2, 0.0).peak(), 0.0);
    }

    #[test]
    fn the_skin_sounds_the_note_its_tension_sets() {
        for (tension, size) in [(200, 500), (500, 800), (700, 300)] {
            let note = 30.0 * 64f32.powf(tension as f32 / 1000.0) * 2f32.powf(0.5 - size as f32 / 1000.0);
            let set = [
                ("pad1_tension", tension),
                ("pad1_size", size),
                ("pad1_sweep_level", 0),
                ("pad1_mallet_noise", 0),
                ("pad1_phase", 0),
                ("pad1_decay", 700),
                ("pad1_shape", 0),
            ];
            let h = check::play::<Drumhead>(&set, "", &[(36, 0.8, 0.0, 0.1)], 1.0, 0.0);
            let near = (-60..=60)
                .map(|k| note * 2f32.powf(k as f32 / 240.0))
                .max_by(|a, b| h.tone(*a, 0.0, 1.0).total_cmp(&h.tone(*b, 0.0, 1.0)))
                .unwrap();
            assert!((near / note - 1.0).abs() < 0.03, "{near} for {note}");
        }
    }

    #[test]
    fn a_closed_hat_cuts_the_open_one_and_the_sequence_plays() {
        let ring = |notes: &[check::Played]| check::play::<Drumhead>(&[], "", notes, 0.5, 0.0).rms(0.3, 0.4);
        assert!(ring(&[(42, 0.8, 0.0, 0.1), (40, 0.8, 0.1, 0.2)]) < 0.3 * ring(&[(42, 0.8, 0.0, 0.1)]));
        let set = [("seq_on", 1)];
        let held = check::play::<Drumhead>(&set, "1:x--- 2:--x-", &[(84, 1.0, 0.0, 1.0)], 1.0, 0.0);
        assert!(held.rms(0.0, 0.1) > 0.02 && held.rms(0.22, 0.3) > 0.02);
        // The second pattern plays instead when it is the pad's, and with its own key alone.
        let text = "1:---- 1.2@90:x--- 2:x--- 3@90:--x-";
        let play = |set: &[(&str, i32)], key| check::play::<Drumhead>(set, text, &[(key, 1.0, 0.0, 1.0)], 0.3, 0.0);
        let mut off = vec![("seq_on", 1), ("pad2_mute", 1), ("pad3_mute", 1)];
        assert_eq!(play(&off, 84).peak(), 0.0);
        assert!(play(&off, 90).peak() > 0.05);
        off.push(("pad1_pattern", 2));
        assert!(play(&off, 84).peak() > 0.05);
        assert_eq!(write(&parse(text).unwrap()), text);
        assert!(parse("1.17:x").is_none() && parse("1@200:x").is_none());
        assert!(parse("17:x").is_none() && parse("1:y").is_none() && parse("kick").is_none());
    }
}
