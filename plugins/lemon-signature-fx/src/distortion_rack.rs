// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Distortion Rack: four slots in a row, each a distortion, a filter, a chorus or a speaker cabinet. It opens
//! Distructor's slots.
//!
//! The project's bytes: a version, the number of modules, each module, a byte for the soft clipper and what follows. A
//! module is a version, four ints and two bytes (kind, model, oversampling; remove DC, off), the filter's int and
//! byte, the cabinet's int, 49 ints, one more from version 2 on and the chorus's kind from version 4 on.

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_engine::effects::oversample::Oversampler;
use os_ui::Rect;

use crate::kit::{mix, pole, ratio, sine, wrap, Block, Clock, Follow, Noise, Pole, Svf, Tune};
use crate::shapes::{fold, shape, CabinetSide, CabinetTune, Crush, Filter, FilterTune, Glides, Shape, Sweep, Voices, CABINETS, FILTERS};
use crate::state::{self, Layout};
use crate::{kind, setting, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Distortion Rack";

const MODULES: usize = 4;
/// Settings of a module: these, then the 49 ints.
const KIND: usize = 0;
const MODEL: usize = 1;
const OVER: usize = 2;
const DC: usize = 3;
const OFF: usize = 4;
const FILTER: usize = 5;
const CABINET: usize = 6;
const CHORUS: usize = 7;
const Q: usize = 8;
const KNOBS: usize = 49;
const EACH: usize = Q + KNOBS;
const CLIP: usize = MODULES * EACH;

/// Where setting `k` of module `m` is among all: the modules' knobs come first, as the project's automation counts them. A module's
/// kind is its last, as writing it settles whether the module is on.
const fn at(m: usize, k: usize) -> usize {
    if k >= Q { m * KNOBS + k - Q } else { MODULES * KNOBS + m * Q + (k + Q - 1) % Q }
}
/// The module and its setting at place `i`.
const fn owner(i: usize) -> (usize, usize) {
    if i < MODULES * KNOBS { (i / KNOBS, Q + i % KNOBS) } else { ((i - MODULES * KNOBS) / Q, (i - MODULES * KNOBS + 1) % Q) }
}

const KINDS: [&str; 5] = ["Empty", "Distortion", "Filter", "Chorus", "Cabinet"];
const MODELS: [&str; 18] = [
    "Overdrive", "Fast", "Soft clip", "Classic", "Exponential", "Flat", "Cube", "Log", "Soft", "Rubber", "Ribbon", "Sine",
    "Bits", "Bit jam", "Wave folder", "Warp", "Abrasive", "Crusher",
];
const OVERS: [&str; 4] = ["1x", "2x", "4x", "8x"];
const FAST: [&str; 2] = ["A", "B"];
const WARPS: [&str; 2] = ["Fold", "Bend"];
const CHORUSES: [&str; 3] = ["Stereo", "Wide", "Cross"];

const LOW: [i32; KNOBS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 1, 0, 0, 0, 1, 0, 0, -500, 0, -1000, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, -1000, -1000, 0, 0, 0, 0, 0, -3000,
];
const HIGH: [i32; KNOBS] = [
    10000, 10000, 10000, 10000, 10000, 1, 10000, 10000, 10000, 10000, 10000, 10000, 10000, 10000, 10000, 1, 192, 10, 128, 128, 1,
    127, 160, 1000, 500, 2000, 1000, 1100, 10000, 10000, 10000, 10000, 10000, 1, 10000, 10000, 10000, 10000, 10000, 10000, 10000,
    1000, 1000, 768, 6000, 6000, 6000, 6000, 3000,
];
const START: [i32; KNOBS] = [
    0, 5000, 0, 10000, 0, 0, 500, 5000, 5000, 10000, 500, 5000, 5000, 10000, 2000, 0, 128, 10, 128, 128, 0, 100, 128, 500, 0, 1000,
    0, 950, 2000, 5000, 2000, 5000, 8400, 0, 0, 0, 5000, 10000, 5000, 10000, 0, 0, 0, 108, 2880, 1500, 1995, 0, 0,
];

macro_rules! module {
    ($p:literal, $n:literal, $kind:literal) => {{
        const fn q(id: &'static str, name: &'static str, i: usize) -> Setting {
            setting(id, name, LOW[i], HIGH[i], START[i])
        }
        macro_rules! q {
            ($id:literal, $name:literal, $i:literal) => { q(concat!($p, $id), concat!($n, $name), $i) };
        }
        [
            setting(concat!($p, "kind"), concat!($n, "Module"), 0, 4, $kind),
            setting(concat!($p, "model"), concat!($n, "Distortion model"), 0, 17, 3),
            setting(concat!($p, "over"), concat!($n, "Oversampling"), 0, 3, 1),
            setting(concat!($p, "dc"), concat!($n, "Remove DC offset"), 0, 1, 1),
            setting(concat!($p, "off"), concat!($n, "Off"), 0, 1, 0),
            setting(concat!($p, "filter"), concat!($n, "Filter model"), 0, 21, 2),
            setting(concat!($p, "cabinet"), concat!($n, "Cabinet"), 0, 58, 0),
            setting(concat!($p, "chorus"), concat!($n, "Chorus model"), 0, 2, 0),
            q!("od-band", "Overdrive band", 0),
            q!("od-colour", "Overdrive color", 1),
            q!("od-drive", "Overdrive drive", 2),
            q!("od-level", "Overdrive level", 3),
            q!("od-tone", "Overdrive tone", 4),
            q!("od-more", "Overdrive x100", 5),
            q!("fold-drive", "Folder drive", 6),
            q!("fold-split", "Folder split", 7),
            q!("fold-asym", "Folder asymmetry", 8),
            q!("fold-top", "Folder threshold", 9),
            q!("warp-drive", "Warp drive", 10),
            q!("warp-split", "Warp split", 11),
            q!("warp-asym", "Warp asymmetry", 12),
            q!("warp-top", "Warp threshold", 13),
            q!("warp-warp", "Warp amount", 14),
            q!("warp-mode", "Warp mode", 15),
            q!("fast-pre", "Fast pre", 16),
            q!("fast-top", "Fast threshold", 17),
            q!("fast-post", "Fast post", 18),
            q!("fast-mix", "Fast mix", 19),
            q!("fast-type", "Fast type", 20),
            q!("clip-top", "Clip threshold", 21),
            q!("clip-post", "Clip post", 22),
            q!("drive", "Drive", 23),
            q!("asym", "Asymmetry", 24),
            q!("wet", "Wet", 25),
            q!("dry", "Dry", 26),
            q!("tone", "Tone", 27),
            q!("ab-drive", "Abrasive drive", 28),
            q!("ab-gate", "Abrasive gate", 29),
            q!("ab-mix", "Abrasive mix", 30),
            q!("ab-level", "Abrasive level", 31),
            q!("ab-noise", "Abrasive noise", 32),
            q!("ab-filter", "Abrasive filter", 33),
            q!("rate", "Rate crush", 34),
            q!("bits", "Bit crush", 35),
            q!("in", "In", 36),
            q!("mix", "Mix", 37),
            q!("out", "Out", 38),
            q!("cutoff", "Cutoff", 39),
            q!("resonance", "Resonance", 40),
            q!("width-in", "Stereo separation in", 41),
            q!("width-out", "Stereo separation out", 42),
            q!("ch-delay", "Chorus delay", 43),
            q!("ch-feed", "Chorus feedback", 44),
            q!("ch-speed", "Chorus speed", 45),
            q!("ch-depth", "Chorus depth", 46),
            q!("ch-blur", "Chorus blur", 47),
            q!("ch-colour", "Chorus color", 48),
        ]
    }};
}

const SETTINGS: [Setting; CLIP + 1] = {
    let modules: [[Setting; EACH]; MODULES] = [module!("a-", "1 ", 1), module!("b-", "2 ", 0), module!("c-", "3 ", 0), module!("d-", "4 ", 0)];
    let mut all = [const { setting("soft-clip", "Soft clip output", 0, 1, 0) }; CLIP + 1];
    let mut i = 0;
    while i < CLIP {
        let (m, k) = owner(i);
        let s = &modules[m][k];
        all[i] = Setting { id: s.id, name: s.name, range: s.range, start: s.start, magnet: None };
        i += 1;
    }
    all
};

/// The bits of the modules' kinds and of the models with the shared knobs.
const DISTORTION: u64 = 1 << 1;
const SHARED: u64 = 0b11_1111_1111_1000;

macro_rules! rows {
    ($($p:literal $m:literal)*) => { &[
        $(
            Control::List { id: concat!($p, "kind"), rect: Rect::new(20.0, 40.0 + $m * 92.0, 92.0, 18.0), names: &KINDS },
            Control::Switch { id: concat!($p, "off"), x: 20.0, y: 66.0 + $m * 92.0, name: "Off" },
            only!($m, 0, DISTORTION, Control::List { id: concat!($p, "model"), rect: Rect::new(120.0, 40.0 + $m * 92.0, 104.0, 18.0), names: &MODELS }),
            only!($m, 0, DISTORTION, Control::List { id: concat!($p, "over"), rect: Rect::new(120.0, 64.0 + $m * 92.0, 48.0, 18.0), names: &OVERS }),
            only!($m, 0, DISTORTION, Control::Switch { id: concat!($p, "dc"), x: 176.0, y: 66.0 + $m * 92.0, name: "DC" }),
            only!($m, 0, 1 << 2, Control::List { id: concat!($p, "filter"), rect: Rect::new(120.0, 40.0 + $m * 92.0, 104.0, 18.0), names: &FILTERS }),
            only!($m, 0, 1 << 3, Control::List { id: concat!($p, "chorus"), rect: Rect::new(120.0, 40.0 + $m * 92.0, 104.0, 18.0), names: &CHORUSES }),
            turn!($m, 1 << 4, 0, concat!($p, "cabinet"), "CABINET"),
            turn!($m, 1 << 4, 1, concat!($p, "width-in"), "SEP IN"),
            turn!($m, 1 << 4, 2, concat!($p, "width-out"), "SEP OUT"),
            turn!($m, 1 << 2, 0, concat!($p, "cutoff"), "CUTOFF"),
            turn!($m, 1 << 2, 1, concat!($p, "resonance"), "RES"),
            turn!($m, 1 << 3, 0, concat!($p, "ch-delay"), "DELAY"),
            turn!($m, 1 << 3, 1, concat!($p, "ch-feed"), "FEED"),
            turn!($m, 1 << 3, 2, concat!($p, "ch-speed"), "SPEED"),
            turn!($m, 1 << 3, 3, concat!($p, "ch-depth"), "DEPTH"),
            turn!($m, 1 << 3, 4, concat!($p, "ch-blur"), "BLUR"),
            turn!($m, 1 << 3, 5, concat!($p, "ch-colour"), "COLOR"),
            model!($m, 1 << 0, 0, concat!($p, "od-band"), "BAND"),
            model!($m, 1 << 0, 1, concat!($p, "od-colour"), "COLOR"),
            model!($m, 1 << 0, 2, concat!($p, "od-drive"), "DRIVE"),
            model!($m, 1 << 0, 3, concat!($p, "od-tone"), "TONE"),
            model!($m, 1 << 0, 4, concat!($p, "od-level"), "LEVEL"),
            only!($m, 0, DISTORTION, &only!($m, 1, 1 << 0, Control::Switch { id: concat!($p, "od-more"), x: 492.0, y: 56.0 + $m * 92.0, name: "x100" })),
            model!($m, 1 << 1, 0, concat!($p, "fast-pre"), "PRE"),
            model!($m, 1 << 1, 1, concat!($p, "fast-top"), "THRES"),
            model!($m, 1 << 1, 2, concat!($p, "fast-mix"), "MIX"),
            model!($m, 1 << 1, 3, concat!($p, "fast-post"), "POST"),
            only!($m, 0, DISTORTION, &only!($m, 1, 1 << 1, Control::Choice { id: concat!($p, "fast-type"), x: 446.0, top: 48.0 + $m * 92.0, names: &FAST })),
            model!($m, 1 << 2, 0, concat!($p, "clip-top"), "THRES"),
            model!($m, 1 << 2, 1, concat!($p, "clip-post"), "POST"),
            model!($m, SHARED, 0, concat!($p, "drive"), "DRIVE"),
            model!($m, SHARED, 1, concat!($p, "asym"), "ASYM"),
            model!($m, SHARED, 2, concat!($p, "tone"), "TONE"),
            model!($m, SHARED, 3, concat!($p, "wet"), "WET"),
            model!($m, SHARED, 4, concat!($p, "dry"), "DRY"),
            model!($m, 1 << 14, 0, concat!($p, "fold-drive"), "DRIVE"),
            model!($m, 1 << 14, 1, concat!($p, "fold-split"), "SPLIT"),
            model!($m, 1 << 14, 2, concat!($p, "fold-asym"), "ASYM"),
            model!($m, 1 << 14, 3, concat!($p, "fold-top"), "THRES"),
            model!($m, 1 << 15, 0, concat!($p, "warp-drive"), "DRIVE"),
            model!($m, 1 << 15, 1, concat!($p, "warp-split"), "SPLIT"),
            model!($m, 1 << 15, 2, concat!($p, "warp-asym"), "ASYM"),
            model!($m, 1 << 15, 3, concat!($p, "warp-top"), "THRES"),
            model!($m, 1 << 15, 4, concat!($p, "warp-warp"), "WARP"),
            only!($m, 0, DISTORTION, &only!($m, 1, 1 << 15, Control::Choice { id: concat!($p, "warp-mode"), x: 492.0, top: 48.0 + $m * 92.0, names: &WARPS })),
            model!($m, 1 << 16, 0, concat!($p, "ab-drive"), "DRIVE"),
            model!($m, 1 << 16, 1, concat!($p, "ab-gate"), "GATE"),
            model!($m, 1 << 16, 2, concat!($p, "ab-noise"), "NOISE"),
            model!($m, 1 << 16, 3, concat!($p, "ab-mix"), "MIX"),
            model!($m, 1 << 16, 4, concat!($p, "ab-level"), "LEVEL"),
            only!($m, 0, DISTORTION, &only!($m, 1, 1 << 16, Control::Switch { id: concat!($p, "ab-filter"), x: 492.0, y: 56.0 + $m * 92.0, name: "Filter" })),
            model!($m, 1 << 17, 0, concat!($p, "rate"), "RATE"),
            model!($m, 1 << 17, 1, concat!($p, "bits"), "BITS"),
            turn!($m, 0b11110, 7, concat!($p, "in"), "IN"),
            turn!($m, 0b11110, 8, concat!($p, "mix"), "MIX"),
            turn!($m, 0b11110, 9, concat!($p, "out"), "OUT"),
        )*
        Control::Switch { id: "soft-clip", x: 20.0, y: 402.0, name: "Soft clip output" },
    ] };
}
/// `$c` while setting `$k` of module `$m` is one of `$values`.
macro_rules! only {
    ($m:literal, $k:literal, $values:expr, &$c:expr) => { Control::When { setting: at($m as usize, $k), values: $values, control: &$c } };
    ($m:literal, $k:literal, $values:expr, $c:expr) => { Control::When { setting: at($m as usize, $k), values: $values, control: &$c } };
}
macro_rules! turn {
    ($m:literal, $kinds:expr, $i:literal, $id:expr, $name:literal) => {
        only!($m, 0, $kinds, Control::Knob { id: $id, cx: 254.0 + $i as f32 * 46.0, cy: 58.0 + $m * 92.0, r: 16.0, caption: $name, bipolar: false })
    };
}
macro_rules! model {
    ($m:literal, $models:expr, $i:literal, $id:expr, $name:literal) => { only!($m, 0, DISTORTION, &only!($m, 1, $models, Control::Knob {
        id: $id, cx: 254.0 + $i as f32 * 46.0, cy: 58.0 + $m * 92.0, r: 16.0, caption: $name, bipolar: false,
    })) };
}

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "DISTORTION RACK",
    about: "Lemon Studio's four-slot distortion",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (708, 462),
    cards: &[
        Card { x0: 8.0, x1: 700.0, y0: 28.0, y1: 114.0, heading: "MODULES" },
        Card { x0: 8.0, x1: 700.0, y0: 120.0, y1: 206.0, heading: "" },
        Card { x0: 8.0, x1: 700.0, y0: 212.0, y1: 298.0, heading: "" },
        Card { x0: 8.0, x1: 700.0, y0: 304.0, y1: 390.0, heading: "" },
        Card { x0: 8.0, x1: 160.0, y0: 396.0, y1: 422.0, heading: "" },
    ],
    controls: rows!("a-" 0.0 "b-" 1.0 "c-" 2.0 "d-" 3.0),
    display: None,
    mark: Mark { x: 700.0, y: 442.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 430.0, 692.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Rack::new(rate, v)),
    rings: true,
};

fn part(v: i32) -> f32 {
    v as f32 / 10000.0
}
/// The level of In and Out: nothing, as it is in the middle, 12 dB more at the end.
fn level(v: i32) -> f32 {
    (v as f32 / 5000.0).powi(2)
}

fn unit(k: usize) -> Unit {
    if k == CLIP {
        return Unit::Names(&OFF_ON);
    }
    const PERCENT: Unit = Unit::Is(|v| v as f32 / 100.0, 1, "%");
    const TENTHS: Unit = Unit::Is(|v| v as f32 / 10.0, 1, "%");
    match owner(k).1 {
        KIND => Unit::Names(&KINDS),
        MODEL => Unit::Names(&MODELS),
        OVER => Unit::Names(&OVERS),
        FILTER => Unit::Names(&FILTERS),
        // More numbers than cabinets: they go round.
        CABINET => Unit::Is(|v| v as f32 + 1.0, 0, ""),
        CHORUS => Unit::Names(&CHORUSES),
        DC | OFF => Unit::Names(&OFF_ON),
        k => match k - Q {
            5 | 33 => Unit::Names(&OFF_ON),
            15 => Unit::Names(&WARPS),
            20 => Unit::Names(&FAST),
            16 | 18 | 19 | 21 | 22 => Unit::Is(|v| v as f32 / 1.28, 1, "%"),
            17 => Unit::Is(|v| v as f32, 0, ""),
            23..=27 | 41 | 42 => TENTHS,
            36 | 38 => Unit::Is(|v| crate::db(level(v)), 1, " dB"),
            39 => Unit::Hz(|v| ratio(20.0, 20000.0, part(v))),
            43 => Unit::Is(|v| v as f32 / 24.0, 1, " ms"),
            44..=47 => Unit::Is(|v| v as f32 / 60.0, 1, "%"),
            48 => Unit::Is(|v| v as f32 / 30.0, 1, "%"),
            _ => PERCENT,
        },
    }
}
units!(unit);

// ---------------------------------------------------------------------------------------------------------------
// The project's bytes

/// Where a module's fields are from its start: its ints, and the bytes among them.
const FIELDS: [(usize, bool); Q] = [(4, false), (8, false), (12, false), (16, true), (17, true), (18, false), (23, false), (0, false)];
const KNOBS_AT: usize = 27;

struct Found {
    /// Each module's start and version.
    modules: Vec<(usize, i32)>,
    clip: usize,
}

fn module_len(version: i32) -> usize {
    KNOBS_AT + 4 * KNOBS + if version >= 2 { 4 } else { 0 } + if version >= 4 { 4 } else { 0 }
}

fn find(b: &[u8]) -> Option<Found> {
    let n = usize::try_from(state::int(b, 4)).ok().filter(|n| *n <= MODULES && b.len() >= 8)?;
    let mut at = 8;
    let mut modules = Vec::new();
    for _ in 0..n {
        let version = state::int(b, at);
        let end = at + module_len(version);
        if !(0..=64).contains(&version) || b.len() < end || !(0..=3).contains(&state::int(b, at + 4)) {
            return None;
        }
        modules.push((at, version));
        at = end;
    }
    (at < b.len()).then_some(Found { modules, clip: at })
}

fn new_module() -> Vec<u8> {
    let mut m = vec![0; module_len(4)];
    state::put(&mut m, 0, 4);
    for k in MODEL..EACH {
        write_field(&mut m, 0, 4, k, SETTINGS[at(0, k)].start);
    }
    m
}

/// Where setting `k` of the module at `at` is, and whether it is a byte.
fn field(at: usize, version: i32, k: usize) -> Option<(usize, bool)> {
    match k {
        CHORUS => (version >= 4).then_some((at + KNOBS_AT + 4 * KNOBS + 4, false)),
        k if k < Q => Some((at + FIELDS[k].0, FIELDS[k].1)),
        k => Some((at + KNOBS_AT + 4 * (k - Q), false)),
    }
}

fn write_field(b: &mut [u8], at: usize, version: i32, k: usize, v: i32) {
    match field(at, version, k) {
        Some((at, true)) => b[at] = v as u8,
        Some((at, false)) => state::put(b, at, v),
        None => {}
    }
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        let found = find(b)?;
        let mut v: Vec<i32> = SETTINGS.iter().map(|s| s.start).collect();
        for m in 0..MODULES {
            v[at(m, KIND)] = 0;
            if let Some(&(start, version)) = found.modules.get(m) {
                for k in 0..EACH {
                    if let Some((from, byte)) = field(start, version, k) {
                        v[at(m, k)] = if byte { i32::from(b[from] != 0) } else { state::int(b, from) };
                    }
                }
                v[at(m, KIND)] += 1;
            }
        }
        v[CLIP] = i32::from(b[found.clip] != 0);
        Some(v)
    },
    write: |b, k, v| {
        let Some(mut found) = find(b) else { return };
        if k == CLIP {
            b[found.clip] = v as u8;
            return;
        }
        let (m, k) = owner(k);
        if k == KIND {
            // Modules are added up to this one, switched off but for it. One taken out is only switched off.
            while v != 0 && found.modules.len() <= m {
                let mut new = new_module();
                new[FIELDS[OFF].0] = u8::from(found.modules.len() < m);
                let at = found.clip;
                b.splice(at..at, new);
                state::put(b, 4, found.modules.len() as i32 + 1);
                let Some(f) = find(b) else { return };
                found = f;
            }
        }
        let Some(&(start, version)) = found.modules.get(m) else { return };
        match (k, v) {
            (KIND, 0) => write_field(b, start, version, OFF, 1),
            (KIND, v) => write_field(b, start, version, KIND, v - 1),
            _ => write_field(b, start, version, k, v),
        }
    },
    blank: || vec![4, 0, 0, 0, 0, 0, 0, 0, 0],
};

// ---------------------------------------------------------------------------------------------------------------
// The sound

const SHAPES: [Shape; 11] = [
    Shape::Tanh, Shape::Exponential, Shape::Flat, Shape::Cube, Shape::Log, Shape::Soft, Shape::Rubber, Shape::Ribbon, Shape::Sine,
    Shape::Bits, Shape::Jam,
];

struct Module {
    rate: f32,
    v: [i32; EACH],
    over: [Oversampler; 2],
    bands: [Svf; 2],
    tones: [Pole; 2],
    block: [Block; 2],
    crush: Crush,
    noise: Noise,
    level: Follow,
    filters: [Filter; 2],
    filter: FilterTune,
    cabinets: [CabinetSide; 2],
    cabinet: CabinetTune,
    voices: [Voices; 2],
    colour: [Svf; 2],
    phase: f32,
    glides: Glides<3>,
}

impl Module {
    fn new(rate: f32) -> Module {
        let filter = Filter::new(rate);
        let cabinet = CabinetSide::new(rate);
        let voices = Voices::new(0.08 * rate);
        Module {
            rate,
            v: [i32::MIN; EACH],
            over: [Oversampler::default(); 2],
            bands: Default::default(),
            tones: Default::default(),
            block: Default::default(),
            crush: Crush::default(),
            noise: Noise::new(0x51f1_5e2d),
            level: Follow::default(),
            filters: [filter.clone(), filter],
            filter: FilterTune::new(0, 1.0, 0.0, rate),
            cabinets: [cabinet.clone(), cabinet],
            cabinet: CabinetTune::new(&CABINETS[0], rate),
            voices: [voices.clone(), voices],
            colour: Default::default(),
            phase: 0.0,
            glides: Glides::new([1.0; 3]),
        }
    }

    fn q(&self, i: usize) -> f32 {
        part(self.v[Q + i])
    }

    fn set(&mut self, v: &[i32; EACH]) {
        if self.v == *v {
            return;
        }
        let fresh = self.v[0] == i32::MIN;
        self.v = *v;
        self.glides.to([level(self.v[Q + 36]), self.q(37), level(self.v[Q + 38])]);
        if fresh {
            self.glides.jump();
        }
        match self.v[KIND] {
            2 => self.filter = FilterTune::new(self.v[FILTER].clamp(0, 21) as usize, self.q(39), self.q(40), self.rate),
            4 => self.cabinet = CabinetTune::new(&CABINETS[self.v[CABINET].max(0) as usize % CABINETS.len()], self.rate),
            _ => {}
        }
    }

    fn clear(&mut self) {
        self.over = [Oversampler::default(); 2];
        (self.bands, self.tones, self.block, self.colour) = Default::default();
        (self.crush, self.level) = Default::default();
        self.filters.iter_mut().for_each(Filter::clear);
        self.cabinets.iter_mut().for_each(CabinetSide::clear);
        self.voices.iter_mut().for_each(Voices::clear);
        self.glides.jump();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], bpm: f32) {
        if self.v[KIND] == 0 || self.v[OFF] != 0 {
            return;
        }
        let k = pole(0.01, self.rate);
        let kind = self.v[KIND];
        let maker = (kind == 1).then(|| Maker::new(self));
        let [near, far] = [41, 42].map(|i| 1.0 - self.v[Q + i] as f32 / 1000.0);
        // Two beats a cycle in the middle of the speed's range at 120 beats a minute.
        let speed = 8.0 * (self.v[Q + 45] as f32 / 6000.0).powi(2) * bpm / 120.0 / self.rate;
        let sixth = |i: usize| self.v[Q + i] as f32 / 6000.0;
        let sweep = Sweep {
            delay: self.v[Q + 43] as f32 / 24.0 * 0.001 * self.rate,
            depth: sixth(46).powi(2) * 0.02 * self.rate,
            feed: 0.95 * sixth(44),
            voices: 1 + (sixth(47) * 5.0).round() as usize,
        };
        let colour = self.v[Q + 48] as f32 / 3000.0;
        let tint = Tune::new(if colour < 0.0 { ratio(18000.0, 200.0, -colour) } else { ratio(20.0, 6000.0, colour) }, 1.4, self.rate);
        let cross = self.v[CHORUS];
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [gain_in, blend, gain_out] = self.glides.next(k);
            let x = [*l * gain_in, *r * gain_in];
            let y = match kind {
                1 => self.distort(x, maker.as_ref().unwrap()),
                2 => [0, 1].map(|c| self.filters[c].next(x[c], &self.filter)),
                3 => {
                    self.phase = wrap(self.phase + speed);
                    let into = if cross == 2 { [x[1], x[0]] } else { x };
                    let y = [0, 1].map(|c| self.voices[c].next(into[c], sweep, self.phase + 0.25 * c as f32));
                    let y = if colour == 0.0 { y } else {
                        [0, 1].map(|c| {
                            let (low, _, high) = self.colour[c].next(y[c], tint);
                            if colour < 0.0 { low } else { high }
                        })
                    };
                    // Wide: each side hears the difference of both.
                    if cross == 1 { [y[0] - 0.5 * y[1], y[1] - 0.5 * y[0]] } else { y }
                }
                _ => {
                    let x = width(x, near);
                    width([0, 1].map(|c| self.cabinets[c].next(x[c], &self.cabinet)), far)
                }
            };
            *l = mix(x[0], y[0], blend) * gain_out;
            *r = mix(x[1], y[1], blend) * gain_out;
        }
    }

    #[inline]
    fn distort(&mut self, x: [f32; 2], m: &Maker) -> [f32; 2] {
        let doublings = self.v[OVER].clamp(0, 3) as usize;
        let loud = self.level.next(x[0].abs().max(x[1].abs()), m.up, m.down);
        let mut y = if m.model == 17 { self.crush.next(x, m.every, m.bits) } else {
            let noise = self.noise.next();
            [0, 1].map(|c| {
                let mut x = x[c];
                if m.model == 0 {
                    let (_, band, _) = self.bands[c].next(x, m.band);
                    x = mix(x, band, m.q[0]);
                }
                let mut y = self.over[c].next(x, doublings, &mut |x| m.shape(x, loud, noise));
                if m.toned {
                    y = self.tones[c].low(y, m.tone);
                }
                m.last(y, x)
            })
        };
        if self.v[DC] != 0 {
            y = [0, 1].map(|c| self.block[c].next(y[c], self.rate));
        }
        y
    }
}

/// The sides moved apart (`w` over 1) or together.
fn width(x: [f32; 2], w: f32) -> [f32; 2] {
    let (m, s) = (0.5 * (x[0] + x[1]), 0.5 * (x[0] - x[1]) * w);
    [m + s, m - s]
}

/// A distortion's settings worked out for a block.
struct Maker {
    model: usize,
    q: [f32; 6],
    drive: f32,
    band: Tune,
    tone: f32,
    toned: bool,
    every: f32,
    bits: f32,
    up: f32,
    down: f32,
}

impl Maker {
    fn new(m: &Module) -> Maker {
        let model = m.v[MODEL].clamp(0, 17) as usize;
        let raw = |i: usize| m.v[Q + i] as f32;
        let six = |from: usize| std::array::from_fn(|i| m.q(from + i));
        let q = match model {
            0 => six(0),
            1 => [raw(16) / 128.0, raw(17) / 10.0, raw(18) / 128.0, raw(19) / 128.0, raw(20), 0.0],
            2 => [raw(21) / 128.0, raw(22) / 128.0, 0.0, 0.0, 0.0, 0.0],
            3..=13 => [raw(23) / 1000.0, raw(24) / 500.0, raw(25) / 1000.0, raw(26) / 1000.0, raw(27) / 1000.0, 0.0],
            14 => [m.q(6), m.q(7), m.q(8), m.q(9), 0.0, 0.0],
            15 => [m.q(10), m.q(11), m.q(12), m.q(13), m.q(14), raw(15)],
            16 => [m.q(28), m.q(29), m.q(30), m.q(31), m.q(32), raw(33)],
            _ => [m.q(34), m.q(35), 0.0, 0.0, 0.0, 0.0],
        };
        let drive = match model {
            0 => ratio(1.0, 60.0, q[2]) * if raw(5) != 0.0 { 100.0 } else { 1.0 },
            3..=13 => ratio(1.0, 100.0, q[0]),
            14..=16 => ratio(1.0, 40.0, q[0]),
            _ => 1.0,
        };
        // The tone's end is open; 1000 and up leaves it out.
        let (tone, toned) = match model {
            0 => (ratio(20000.0, 800.0, q[4]), q[4] > 0.0),
            3..=13 => (ratio(400.0, 20000.0, (q[4] - 0.5) * 2.0), q[4] < 1.0),
            16 => (5000.0, q[5] != 0.0),
            _ => (20000.0, false),
        };
        Maker {
            model,
            q,
            drive,
            band: Tune::new(ratio(100.0, 8000.0, q[1]), 1.0, m.rate),
            tone: Pole::share(tone, m.rate),
            toned,
            every: ratio(1.0, 64.0, q[0]) * m.rate / 48000.0,
            bits: 16.0 - 14.5 * q[1],
            up: pole(0.001, m.rate),
            down: pole(0.05, m.rate),
        }
    }

    #[inline]
    fn shape(&self, x: f32, loud: f32, noise: f32) -> f32 {
        let q = &self.q;
        match self.model {
            0 => (x * self.drive).tanh(),
            1 => {
                let x = x * q[0];
                let top = q[1];
                let over = x.abs() - top;
                if over <= 0.0 { x } else {
                    // What is over the threshold is held, or let through by an eighth.
                    x.signum() * (top + if q[4] == 0.0 { 0.0 } else { over / 8.0 })
                }
            }
            2 => {
                let (a, top) = (x.abs(), q[0]);
                if a <= top { x } else {
                    let room = (1.0 - top).max(0.004);
                    x.signum() * (top + room * (1.0 - (-(a - top) / room).exp()))
                }
            }
            3..=13 => {
                let lean = 0.5 * q[1];
                shape(SHAPES[self.model - 3], x + lean, self.drive) - shape(SHAPES[self.model - 3], lean, self.drive)
            }
            14 => {
                let y = x * self.drive + 2.0 * (q[2] - 0.5);
                // The split shares the folding out between the halves of the wave.
                let part = if x >= 0.0 { 2.0 * (1.0 - q[1]) } else { 2.0 * q[1] }.min(1.0);
                mix(y.clamp(-1.0, 1.0), fold(y, q[3]), part)
            }
            15 => {
                let y = x * self.drive + 2.0 * (q[2] - 0.5);
                let part = if x >= 0.0 { 2.0 * (1.0 - q[1]) } else { 2.0 * q[1] }.min(1.0);
                let y = if q[5] == 0.0 { fold(y, q[3]) } else { y.clamp(-1.0, 1.0) * q[3] };
                y + part * q[4] * sine(0.5 * y) * (1.0 - y * y).max(0.0)
            }
            16 => {
                let open = if loud > 0.25 * q[1] * q[1] { 1.0 } else { 0.0 };
                let y = (x * self.drive).tanh();
                mix(y, y * (1.0 + q[4] * noise) * 0.5 + 0.5 * q[4] * noise * loud.min(1.0), open)
            }
            _ => x,
        }
    }

    /// The model's own levels.
    #[inline]
    fn last(&self, y: f32, dry: f32) -> f32 {
        let q = &self.q;
        match self.model {
            0 => y * q[3],
            1 => mix(dry, y, q[3]) * q[2],
            2 => y * q[1],
            3..=13 => y * q[2] + dry * q[3],
            16 => mix(dry, y, q[2]) * 2.0 * q[3],
            _ => y,
        }
    }
}

struct Rack {
    modules: Vec<Module>,
    clip: bool,
    clock: Clock,
    quiet: usize,
}

impl Rack {
    fn new(rate: u32, v: &[i32]) -> Rack {
        let mut r = Rack { modules: (0..MODULES).map(|_| Module::new(rate as f32)).collect(), clip: false, clock: Clock::default(), quiet: 0 };
        r.set(v);
        r
    }
}

impl Sound for Rack {
    fn set(&mut self, v: &[i32]) {
        for (n, m) in self.modules.iter_mut().enumerate() {
            m.set(&std::array::from_fn(|k| v[at(n, k)]));
        }
        self.clip = v[CLIP] != 0;
    }

    fn set_sample_rate(&mut self, rate: u32) {
        for m in &mut self.modules {
            if m.rate != rate as f32 {
                let v = m.v;
                *m = Module::new(rate as f32);
                m.set(&v);
            }
        }
    }

    fn reset(&mut self) {
        self.modules.iter_mut().for_each(Module::clear);
    }

    fn is_quiet(&self) -> bool {
        self.quiet as f32 > 0.3 * self.modules[0].rate
    }

    fn follow_transport(&mut self, t: &Transport) {
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let bpm = self.clock.bpm as f32;
        self.modules.iter_mut().for_each(|m| m.process(left, right, bpm));
        let mut top = 0.0f32;
        for x in left.iter_mut().chain(right.iter_mut()) {
            if self.clip {
                // Straight up to half the way, then rounded towards full scale.
                let a = x.abs();
                if a > 0.5 {
                    *x = x.signum() * (0.5 + 0.5 * ((a - 0.5) * 2.0).tanh());
                }
            }
            top = top.max(x.abs());
        }
        self.quiet = if top < 1e-5 { self.quiet + left.len() } else { 0 };
    }
}

kind!(LemonDistortionRack, DistortionRackKind, "lemon-distortion-rack", b"LemonStudioDsRck", Distortion, Distortion);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_added_and_switched_off_in_a_project_slot() {
        let b = (LAYOUT.blank)();
        let mut raw = LAYOUT.open(SPEC, &b);
        let mut v: Vec<i32> = SPEC.start();
        v[at(2, KIND)] = 2;
        v[at(2, Q + 39)] = 1234;
        v[CLIP] = 1;
        for (k, v) in v.iter().enumerate() {
            state::put(&mut raw, 4 * k, *v);
        }
        let saved = LAYOUT.save(SPEC, &raw);
        let back = (LAYOUT.read)(&saved).unwrap();
        assert_eq!((back[at(0, KIND)], back[at(0, OFF)], back[at(2, KIND)], back[at(2, OFF)]), (1, 0, 2, 0));
        assert_eq!((back[at(1, OFF)], back[at(3, KIND)], back[at(2, Q + 39)], back[CLIP]), (1, 0, 1234, 1));
        // Saved again it stays the same.
        assert_eq!(LAYOUT.save(SPEC, &LAYOUT.open(SPEC, &saved)), saved);
        assert!((LAYOUT.read)(&saved[..100]).is_none());
    }

    #[test]
    fn every_model_answers_and_stays_bounded() {
        for (kind, models) in [(1, 18), (2, 22), (3, 3), (4, 10)] {
            for model in 0..models {
                let mut v = SPEC.start();
                (v[at(0, KIND)], v[at(0, [MODEL, FILTER, CHORUS, CABINET][kind as usize - 1])]) = (kind, model);
                // Every knob of the module well up.
                for i in 0..36 {
                    v[at(0, Q + i)] = (LOW[i] + 3 * HIGH[i]) / 4;
                }
                v[at(0, Q + 27)] = 1100;
                v[at(0, Q + 39)] = 5000;
                let mut r = Rack::new(48000, &v);
                let x: Vec<f32> = (0..9600).map(|i| 0.5 * sine(i as f32 * 220.0 / 48000.0)).collect();
                let (mut a, mut b) = (x.clone(), x.clone());
                r.process(&mut a, &mut b);
                let top = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(top > 0.02 && top < 8.0, "{kind} {model} {top}");
                assert!(a.iter().zip(&x).any(|(a, b)| (a - b).abs() > 0.01), "{kind} {model}");
                // Nothing in: nothing out.
                for _ in 0..20 {
                    (a, b) = (vec![0.0; 4800], vec![0.0; 4800]);
                    r.process(&mut a, &mut b);
                }
                assert!(a.iter().all(|v| v.abs() < 1e-3), "{kind} {model} rings on");
            }
        }
    }
}
