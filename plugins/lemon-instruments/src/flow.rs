// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Flow: a list of finished sounds with eight macros, for getting on with the music. A sound is a sampled
//! instrument of the starter library or two oscillators (waves, frequency modulation), with a filter, envelopes and
//! effects of its own; the edit page bends them.
//!
//! It stands in for FL's FLEX and follows the layout of its manual page. The sounds are Lemon Studio's: FLEX's packs
//! can't be read or included. The saved state of the original has no public layout; a sound is picked by the words in
//! it (a preset called "... Bass" plays a bass), and the file's bytes are kept.

use std::sync::Arc;

use crate::bank::{Bank, Play, Way, LAYERS};
use crate::def::{def, hertz, length, line, mid, names, pct, sec, semis, synced, tab, time, Def, Line, Page, Unit};
use crate::deep::{arpeggio, Run};
use crate::instrument;
use crate::parts::{drive, pulse, saw, semitones, sine, smooth, triangle, Adsr, Chorus, Echo, Env, Line as Delay, Noise, Phase, Phaser, Pole, Room, Svf, Tuned};
use crate::state;
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

const PRESET: usize = 0;
const MACRO: usize = 1;
const PITCH: usize = 9;
const CENTS: usize = 10;
const CUTOFF: usize = 11;
const RES: usize = 12;
const F_AMOUNT: usize = 13;
const F_ENV: usize = 14;
const A_ENV: usize = 19;
const M_TYPE: usize = 24;
const M_CUT: usize = 25;
const M_RES: usize = 26;
const DELAY: usize = 27;
const REVERB: usize = 33;
const LIMIT: usize = 37;
const VOLUME: usize = 40;
const ARP: usize = 41;

/// The macros, the same for every sound.
const TONE: usize = MACRO;
const MOTION: usize = MACRO + 1;
const SPREAD: usize = MACRO + 2;
const BODY: usize = MACRO + 3;
const PUNCH: usize = MACRO + 4;
const GRIT: usize = MACRO + 5;
const SPACE: usize = MACRO + 6;
const AIR: usize = MACRO + 7;

#[derive(Clone, Copy)]
enum Wave {
    Saw,
    Pulse(f32),
    Sine,
    Triangle,
    /// A sine bent by another at this multiple of the key, this much; the filter's envelope fades it.
    Fm(f32, f32),
}
use Wave::*;

#[derive(Clone, Copy)]
struct Osc {
    wave: Wave,
    semis: f32,
    level: f32,
    /// Voices and how far apart they are, in semitones.
    unison: usize,
    detune: f32,
}

const fn osc(wave: Wave, semis: f32, level: f32) -> Osc {
    Osc { wave, semis, level, unison: 1, detune: 0.0 }
}

const fn wide(wave: Wave, semis: f32, level: f32, unison: usize, detune: f32) -> Osc {
    Osc { wave, semis, level, unison, detune }
}

const NONE: Osc = osc(Sine, 0.0, 0.0);

struct Preset {
    name: &'static str,
    /// An instrument of the starter library, instead of the oscillators.
    sampled: Option<&'static str>,
    osc: [Osc; 2],
    noise: f32,
    /// The filter's place (0..1, [`crate::def::cutoff`]), emphasis and envelope amount.
    filter: (f32, f32, f32),
    /// Attack, decay, sustain and release, in the knobs' measure.
    amp: [i32; 4],
    env: [i32; 4],
    glide: f32,
    chorus: f32,
    delay: f32,
    reverb: f32,
    /// Makes the sounds alike in level.
    gain: f32,
}

const BASE: Preset = Preset {
    name: "",
    sampled: None,
    osc: [NONE; 2],
    noise: 0.0,
    filter: (1.0, 0.1, 0.0),
    amp: [0, 500, 1000, 320],
    env: [0, 450, 0, 320],
    glide: 0.0,
    chorus: 0.0,
    delay: 0.0,
    reverb: 0.0,
    gain: 1.0,
};

const fn sampled(name: &'static str, from: &'static str, reverb: f32) -> Preset {
    Preset { name, sampled: Some(from), reverb, gain: 2.0, ..BASE }
}

const PRESETS: [Preset; 40] = [
    sampled("Studio Piano", "Studio Piano", 0.12),
    sampled("Felt Piano", "Felt Piano", 0.25),
    sampled("Tine Keys", "Tine Electric Piano", 0.1),
    sampled("Reed Keys", "Reed Electric Piano", 0.1),
    Preset { name: "Glass Keys", osc: [osc(Fm(1.0, 1.6), 0.0, 0.8), osc(Fm(14.0, 0.8), 0.0, 0.3)], amp: [0, 720, 0, 480], env: [0, 500, 0, 400], chorus: 0.4, reverb: 0.2, ..BASE },
    sampled("Drawbar Organ", "Drawbar Organ", 0.15),
    Preset { name: "Soft Organ", osc: [osc(Fm(2.0, 0.6), 0.0, 0.7), osc(Sine, 19.0, 0.3)], env: [0, 500, 1000, 300], amp: [120, 500, 1000, 250], chorus: 0.5, reverb: 0.2, ..BASE },
    sampled("Vibraphone", "Vibraphone", 0.2),
    sampled("Finger Bass", "Finger Bass", 0.0),
    sampled("Pick Bass", "Pick Bass", 0.0),
    sampled("Upright Bass", "Upright Bass", 0.05),
    sampled("Analog Bass", "Analog Bass", 0.0),
    Preset { name: "Sub Bass", osc: [osc(Sine, -12.0, 1.0), osc(Triangle, 0.0, 0.15)], filter: (0.6, 0.0, 0.0), amp: [60, 500, 1000, 220], gain: 0.9, ..BASE },
    Preset { name: "Reese Bass", osc: [wide(Saw, -12.0, 0.8, 3, 0.35), osc(Sine, -12.0, 0.5)], filter: (0.48, 0.2, 0.1), amp: [60, 500, 1000, 250], gain: 1.4, ..BASE },
    Preset { name: "Pluck Bass", osc: [osc(Pulse(0.35), -12.0, 0.8), osc(Saw, 0.0, 0.3)], filter: (0.36, 0.45, 0.45), amp: [0, 520, 300, 200], env: [0, 330, 0, 200], gain: 1.5, ..BASE },
    Preset { name: "Long 808", osc: [osc(Fm(1.0, 0.9), -12.0, 1.0), NONE], filter: (0.7, 0.0, 0.0), amp: [0, 660, 0, 480], env: [0, 260, 0, 200], glide: 0.05, gain: 1.5, ..BASE },
    Preset { name: "Saw Lead", osc: [wide(Saw, 0.0, 0.7, 3, 0.12), osc(Pulse(0.5), 0.0, 0.3)], filter: (0.78, 0.2, 0.15), glide: 0.04, delay: 0.2, reverb: 0.12, ..BASE },
    Preset { name: "Square Lead", osc: [osc(Pulse(0.5), 0.0, 0.8), osc(Pulse(0.25), 12.0, 0.15)], filter: (0.72, 0.2, 0.1), glide: 0.05, delay: 0.2, reverb: 0.1, ..BASE },
    Preset { name: "Whistle", osc: [osc(Sine, 12.0, 0.8), osc(Triangle, 12.0, 0.15)], noise: 0.03, amp: [200, 500, 1000, 330], glide: 0.06, delay: 0.15, reverb: 0.3, ..BASE },
    Preset { name: "Hyper Saw", osc: [wide(Saw, 0.0, 0.9, 7, 0.28), wide(Saw, 12.0, 0.35, 5, 0.25)], filter: (0.88, 0.1, 0.1), delay: 0.15, reverb: 0.25, ..BASE },
    Preset { name: "Soft Brass", osc: [wide(Saw, 0.0, 0.8, 3, 0.1), NONE], filter: (0.45, 0.15, 0.35), amp: [250, 500, 900, 330], env: [330, 550, 550, 330], reverb: 0.2, gain: 1.4, ..BASE },
    Preset { name: "Bright Brass", osc: [wide(Saw, 0.0, 0.7, 5, 0.14), osc(Saw, -12.0, 0.35)], filter: (0.55, 0.2, 0.4), amp: [160, 500, 900, 300], env: [220, 500, 500, 300], reverb: 0.2, gain: 1.2, ..BASE },
    Preset { name: "Glass Pluck", osc: [osc(Fm(3.0, 1.4), 0.0, 0.8), osc(Triangle, 12.0, 0.25)], amp: [0, 560, 0, 480], env: [0, 380, 0, 300], delay: 0.3, reverb: 0.25, ..BASE },
    Preset { name: "Saw Pluck", osc: [wide(Saw, 0.0, 0.8, 5, 0.18), wide(Saw, 12.0, 0.3, 3, 0.15)], filter: (0.42, 0.25, 0.5), amp: [0, 600, 0, 450], env: [0, 400, 0, 400], delay: 0.25, reverb: 0.25, gain: 1.5, ..BASE },
    sampled("Nylon Guitar", "Nylon Guitar", 0.12),
    sampled("Steel Guitar", "Steel Guitar", 0.12),
    sampled("Marimba", "Marimba", 0.15),
    sampled("Music Box", "Music Box", 0.3),
    Preset { name: "Deep Bell", osc: [osc(Fm(3.5, 2.2), 0.0, 0.8), osc(Fm(1.41, 1.0), 12.0, 0.2)], amp: [0, 780, 0, 680], env: [0, 720, 0, 600], reverb: 0.35, ..BASE },
    sampled("String Ensemble", "String Ensemble", 0.25),
    sampled("Choir", "Choir", 0.3),
    Preset { name: "Synth Strings", osc: [wide(Saw, 0.0, 0.7, 5, 0.2), wide(Pulse(0.3), 12.0, 0.2, 3, 0.15)], filter: (0.66, 0.05, 0.0), amp: [420, 500, 1000, 520], chorus: 0.5, reverb: 0.35, ..BASE },
    Preset { name: "Warm Pad", osc: [wide(Saw, 0.0, 0.7, 5, 0.16), wide(Triangle, -12.0, 0.4, 3, 0.1)], filter: (0.46, 0.1, 0.12), amp: [520, 500, 1000, 640], env: [600, 600, 700, 600], chorus: 0.4, reverb: 0.4, gain: 1.5, ..BASE },
    Preset { name: "Glass Pad", osc: [wide(Fm(2.0, 1.0), 0.0, 0.7, 3, 0.1), wide(Sine, 12.0, 0.25, 3, 0.14)], amp: [560, 500, 1000, 680], env: [600, 650, 500, 600], chorus: 0.3, reverb: 0.5, ..BASE },
    Preset { name: "Air Pad", osc: [wide(Triangle, 0.0, 0.7, 3, 0.12), wide(Pulse(0.2), 0.0, 0.2, 3, 0.2)], noise: 0.08, filter: (0.6, 0.1, 0.0), amp: [580, 500, 1000, 700], chorus: 0.5, reverb: 0.55, ..BASE },
    Preset { name: "Dark Drone", osc: [wide(Saw, -12.0, 0.7, 5, 0.3), osc(Fm(0.5, 1.2), -12.0, 0.4)], filter: (0.32, 0.4, 0.1), amp: [640, 500, 1000, 740], env: [700, 700, 500, 700], reverb: 0.5, gain: 2.0, ..BASE },
    Preset { name: "Trance Saw", osc: [wide(Saw, 0.0, 0.8, 7, 0.22), wide(Pulse(0.5), -12.0, 0.25, 1, 0.0)], filter: (0.75, 0.2, 0.2), amp: [0, 500, 1000, 260], delay: 0.35, reverb: 0.3, ..BASE },
    Preset { name: "Chip", osc: [osc(Pulse(0.125), 0.0, 0.7), osc(Pulse(0.5), 0.0, 0.15)], amp: [0, 500, 800, 120], ..BASE },
    Preset { name: "Noise Rise", osc: [wide(Saw, 0.0, 0.2, 5, 0.6), NONE], noise: 0.7, filter: (0.25, 0.4, 0.65), amp: [520, 500, 1000, 500], env: [600, 500, 1000, 500], reverb: 0.4, gain: 2.2, ..BASE },
    Preset { name: "Impact", osc: [osc(Fm(0.71, 4.0), -24.0, 0.9), NONE], noise: 0.5, filter: (0.4, 0.1, 0.45), amp: [0, 760, 0, 700], env: [0, 480, 0, 400], reverb: 0.6, gain: 1.4, ..BASE },
];

const NAMES: [&str; 40] = {
    let mut n = [""; 40];
    let mut k = 0;
    while k < 40 {
        n[k] = PRESETS[k].name;
        k += 1;
    }
    n
};

const FILTERS: [&str; 16] = [
    "Off", "Low 6", "Low 12", "Low 24", "High 6", "High 12", "High 24", "Band", "Low shelf", "High shelf", "Notch", "Peak", "Phaser", "Vowel", "Comb +", "Comb -",
];

const DEFS: [Def; 45] = [
    def("preset", "Sound", "", Unit::Listed(&NAMES), (0, 39), 0),
    mid("tone", "Macro 1: tone", "TONE", 0),
    pct("motion", "Macro 2: motion", "MOTION", 0),
    mid("spread", "Macro 3: spread", "SPREAD", 0),
    pct("body", "Macro 4: body", "BODY", 0),
    pct("punch", "Macro 5: punch", "PUNCH", 0),
    pct("grit", "Macro 6: grit", "GRIT", 0),
    mid("space", "Macro 7: space", "SPACE", 0),
    pct("air", "Macro 8: air", "AIR", 0),
    semis("pitch", "Pitch", "PITCH", 24, 0),
    def("cents", "Fine pitch", "FINE", Unit::Cents(1), (-100, 100), 0),
    mid("cutoff", "Filter cutoff", "CUTOFF", 0),
    mid("resonance", "Filter resonance", "RES", 0),
    mid("filter_amount", "Filter envelope amount", "ENV AMT", 0),
    mid("filter_attack", "Filter attack", "A", 0),
    time("filter_hold", "Filter hold", "H", 0),
    mid("filter_decay", "Filter decay", "D", 0),
    mid("filter_sustain", "Filter sustain", "S", 0),
    mid("filter_release", "Filter release", "R", 0),
    mid("attack", "Volume attack", "A", 0),
    time("hold", "Volume hold", "H", 0),
    mid("decay", "Volume decay", "D", 0),
    mid("sustain", "Volume sustain", "S", 0),
    mid("release", "Volume release", "R", 0),
    names("master_filter", "Master filter type", &FILTERS, 0),
    hertz("master_cutoff", "Master filter cutoff", "CUTOFF", 600),
    pct("master_resonance", "Master filter resonance", "RES", 200),
    synced("delay_time", "Delay time", 6),
    pct("delay_feedback", "Delay feedback", "FEEDBK", 400),
    mid("delay_mix", "Delay mix", "MIX", 0),
    hertz("delay_color", "Delay color", "COLOR", 800),
    pct("delay_mod", "Delay modulation", "MOD", 0),
    names("delay_type", "Delay type", &["Narrow", "Stereo", "Ping pong"], 2),
    time("reverb_decay", "Reverb decay", "DECAY", 620),
    pct("reverb_size", "Reverb size", "SIZE", 600),
    mid("reverb_mix", "Reverb mix", "MIX", 0),
    hertz("reverb_color", "Reverb color", "COLOR", 850),
    names("limiter", "Limiter type", &["Limiter", "Warming", "Heating", "Distortion"], 0),
    def("limiter_pre", "Limiter gain", "PRE", Unit::Percent(1000), (0, 4000), 1000),
    pct("limiter_mix", "Limiter mix", "MIX", 1000),
    pct("volume", "Master level", "LEVEL", 700),
    names("arpeggio", "Arpeggio", &["Off", "Up", "Down", "Both", "Random"], 0),
    synced("arpeggio_rate", "Arpeggio step", 2),
    def("arpeggio_octaves", "Arpeggio octaves", "OCTAVES", Unit::Count, (1, 4), 1),
    pct("arpeggio_gate", "Arpeggio note length", "GATE", 750),
];

const PAGE: Page = Page {
    name: "Lemon Flow",
    word: "FLOW",
    about: "Lemon Studio's preset instrument",
    secs: &[
        tab("PLAY", "SOUND", 2, 1),
        line("MACROS", 1, 8),
        sec("LEVEL", 1, 1).at(VOLUME),
        line("ARPEGGIO", 1, 4),
        tab("EDIT", "PITCH", 1, 2).at(PITCH),
        sec("FILTER", 1, 3),
        line("FILTER ENVELOPE", 1, 5),
        sec("VOLUME ENVELOPE", 1, 5),
        line("MASTER FILTER", 1, 3),
        sec("DELAY", 1, 6),
        line("REVERB", 1, 4),
        sec("LIMITER", 1, 3),
    ],
    picture: None,
    text: Some(Line {
        id: "search",
        heading: "SEARCH",
        show: |raw| {
            let text = state::text(raw, DEFS.len());
            let all = found(text);
            let status = if text.is_empty() {
                "A sound's name or its kind: bass, keys, pad, lead, soft, bright, plucked, sampled".into()
            } else if all.is_empty() {
                "No sound fits all of these words".into()
            } else {
                format!("Found: {}", all.iter().map(|k| NAMES[*k]).collect::<Vec<_>>().join(", "))
            };
            (text.into(), status)
        },
        edit: |raw, text| {
            let raw = state::with_text(raw, DEFS.len(), text);
            let all = found(state::text(&raw, DEFS.len()));
            let now = state::int(&raw, 4 * PRESET).unwrap_or(0);
            match all.first() {
                // The first sound found plays, unless the one that does is among them.
                Some(&first) if !all.contains(&(now.max(0) as usize)) => crate::deep::drawn::with_values(&raw, DEFS.len(), &[(PRESET, first as i32)]).unwrap_or(raw),
                _ => raw,
            }
        },
    }),
};

/// Words that find each sound beside its name.
const TAGS: [&str; 40] = [
    "keys sampled acoustic plucked", "keys sampled acoustic soft", "keys sampled electric soft rhodes", "keys sampled electric wurlitzer", "keys bright digital", "organ keys sampled held",
    "organ keys held", "mallet bell sampled soft", "bass sampled electric", "bass sampled electric bright", "bass sampled acoustic", "bass sampled synth",
    "bass synth soft dark", "bass synth wide dark", "bass synth plucked short", "bass synth trap long dark", "lead synth bright", "lead synth bright",
    "lead synth soft flute", "lead synth bright wide supersaw", "brass synth soft", "brass synth bright", "plucked synth bright short", "plucked synth bright short wide",
    "guitar plucked sampled acoustic soft", "guitar plucked sampled acoustic bright", "mallet sampled acoustic short", "bell sampled bright", "bell synth dark long", "strings sampled acoustic orchestra held",
    "voice sampled held soft", "strings pad synth held wide", "pad synth soft held", "pad synth bright held", "pad synth soft held", "pad synth dark held",
    "lead synth bright wide", "lead synth bright retro game", "effect fx riser", "effect fx hit cinematic dark",
];

/// The sounds that have every word of a search in their names or tags.
fn found(text: &str) -> Vec<usize> {
    let text = text.to_lowercase();
    if text.trim().is_empty() {
        return Vec::new();
    }
    let has = |k: usize, w: &str| NAMES[k].to_lowercase().contains(w) || TAGS[k].split(' ').any(|t| t.starts_with(w));
    (0..NAMES.len()).filter(|&k| text.split_whitespace().all(|w| has(k, w))).collect()
}

/// The sound that suits a name.
fn suited(name: &str) -> Option<usize> {
    const WORDS: [(&str, &str); 42] = [
        ("808", "Long 808"), ("reese", "Reese Bass"), ("sub bass", "Sub Bass"), ("pluck bass", "Pluck Bass"), ("bass pluck", "Pluck Bass"), ("upright", "Upright Bass"),
        ("synth bass", "Analog Bass"), ("finger bass", "Finger Bass"), ("bass", "Analog Bass"), ("felt", "Felt Piano"), ("rhodes", "Tine Keys"), ("e-piano", "Tine Keys"),
        ("electric piano", "Tine Keys"), ("wurl", "Reed Keys"), ("piano", "Studio Piano"), ("organ", "Drawbar Organ"), ("vibraphone", "Vibraphone"), ("marimba", "Marimba"),
        ("kalimba", "Marimba"), ("music box", "Music Box"), ("bell", "Deep Bell"), ("nylon", "Nylon Guitar"), ("guitar", "Steel Guitar"), ("harp", "Nylon Guitar"),
        ("choir", "Choir"), ("vocal", "Choir"), ("synth string", "Synth Strings"), ("string", "String Ensemble"), ("violin", "String Ensemble"), ("cello", "String Ensemble"),
        ("brass", "Soft Brass"), ("trumpet", "Bright Brass"), ("horn", "Soft Brass"), ("flute", "Whistle"), ("supersaw", "Hyper Saw"), ("pluck", "Saw Pluck"),
        ("arp", "Glass Pluck"), ("lead", "Saw Lead"), ("drone", "Dark Drone"), ("pad", "Warm Pad"), ("riser", "Noise Rise"), ("keys", "Glass Keys"),
    ];
    let name = name.to_lowercase();
    // A whole word, so that a "pad" is not found in "padding".
    let has = |w: &str| {
        name.match_indices(w).any(|(at, _)| {
            let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
            let after = &name[at + w.len()..];
            edge(name[..at].chars().next_back()) && edge(after.strip_prefix('s').unwrap_or(after).chars().next())
        })
    };
    let own = NAMES.iter().position(|n| has(&n.to_lowercase()));
    own.or_else(|| WORDS.iter().find(|w| has(w.0)).and_then(|w| NAMES.iter().position(|n| *n == w.1)))
}

pub struct Synth {
    bank: Option<Arc<Arc<Bank>>>,
    noise: Noise,
    last: [u16; 100],
    count: u32,
    chorus: Chorus,
    echo: Echo,
    room: Room,
    master: [[Svf; 2]; 2],
    poles: [Pole; 2],
    comb: [Delay; 2],
    phaser: Phaser,
    level: f32,
}

pub struct Voice {
    preset: usize,
    phases: [[Phase; 7]; 2],
    bends: [Phase; 2],
    plays: [Option<Play>; LAYERS],
    amp: Env,
    env: Env,
    svf: [Svf; 2],
    sub: Phase,
    noise: Noise,
    t: f32,
    quiet: f32,
}

/// A preset's envelope, its times and level moved by the knobs from `at`.
fn shape(from: &[i32; 4], c: &Ctx, at: usize) -> Adsr {
    let secs = |k: usize, by: f32| (crate::def::seconds(from[k]) as f32 + if by > 0.0 { 0.03 * by } else { 0.0 }) * 16f32.powf(by);
    Adsr { attack: secs(0, c.n(at)), hold: c.secs(at + 1), decay: secs(1, c.n(at + 2)), sustain: (from[2] as f32 / 1000.0 + c.n(at + 3)).clamp(0.0, 1.0), release: secs(3, c.n(at + 4)) }
}

impl Synth {
    fn preset(c: &Ctx) -> usize {
        c.v[PRESET].clamp(0, 39) as usize
    }

    const WAY: Way = Way { hold: None, bounce: false, backward: false, from: 0.0, stretch: None };

    fn strike(&mut self, p: &Preset, n: &Note) -> [Option<Play>; LAYERS] {
        let mut plays = [None; LAYERS];
        if let (Some(bank), true) = (&self.bank, p.sampled.is_some()) {
            let (count, at) = bank.pick(0, n.key, n.velocity, self.count, &mut self.last, &mut self.noise);
            for (o, &z) in plays.iter_mut().zip(&at[..count]) {
                *o = Some(Play::new(z, &bank.programs[0].zones[z], &Self::WAY));
            }
        }
        self.count = self.count.wrapping_add(1);
        plays
    }

    fn master(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let kind = c.v[M_TYPE];
        let (hz, res) = (c.hz(M_CUT), c.n(M_RES));
        if kind == 0 {
            return;
        }
        if kind == 12 {
            // Standing still: the cutoff knob moves it.
            self.phaser.run(l, r, 0.0, hz, 0.0, 0.9 * res, 1.0, c.rate);
            return;
        }
        let t = Tuned::new(hz, res * 0.95, c.rate);
        let pole = smooth(hz, c.rate);
        let vowel = 0.5 * (hz / 600.0).log2().clamp(-1.0, 1.0);
        let humps = (Tuned::new(500.0 * 2f32.powf(vowel), 0.85, c.rate), Tuned::new(1300.0 * 2f32.powf(-1.6 * vowel), 0.88, c.rate));
        for (k, x) in [l, r].into_iter().enumerate() {
            let [one, two] = &mut self.master[k];
            for x in x {
                *x = match kind {
                    1 => self.poles[k].step(*x, pole),
                    4 => *x - self.poles[k].step(*x, pole),
                    2 => one.step(*x, &t).0,
                    3 => two.step(one.step(*x, &t).0, &t).0,
                    5 => one.step(*x, &t).2,
                    6 => two.step(one.step(*x, &t).2, &t).2,
                    7 => one.step(*x, &t).1,
                    8 => *x + (2.5 * res) * self.poles[k].step(*x, pole),
                    9 => {
                        let low = self.poles[k].step(*x, pole);
                        *x + 2.5 * res * (*x - low)
                    }
                    10 => {
                        let (low, _, high) = one.step(*x, &t);
                        low + high
                    }
                    11 => 1.5 * two.step(one.step(*x, &t).1, &t).1,
                    13 => 0.8 * one.step(*x, &humps.0).1 + 0.6 * two.step(*x, &humps.1).1,
                    _ => {
                        let back = self.comb[k].read(c.rate / hz.max(20.0)) * (0.3 + 0.65 * res) * if kind == 14 { 1.0 } else { -1.0 };
                        let y = *x + back;
                        self.comb[k].write(y);
                        y * 0.7
                    }
                };
            }
        }
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = Arc<Bank>;

    fn new(rate: f32) -> Synth {
        Synth {
            bank: None,
            noise: Noise::new(21),
            last: [0; 100],
            count: 0,
            chorus: Chorus::new(rate),
            echo: Echo::new(rate),
            room: Room::new(rate),
            master: Default::default(),
            poles: Default::default(),
            comb: std::array::from_fn(|_| Delay::new((rate / 19.0) as usize)),
            phaser: Phaser::default(),
            level: 0.0,
        }
    }

    /// The samples of the sound whose number is on the first line.
    fn load(text: &str) -> Option<Arc<Bank>> {
        Bank::starter(PRESETS.get(text.lines().next().unwrap_or("").parse().unwrap_or(0))?.sampled?)
    }

    fn take(&mut self, bank: Option<Arc<Arc<Bank>>>) -> Option<Arc<Arc<Bank>>> {
        std::mem::replace(&mut self.bank, bank)
    }

    fn clock(&self, c: &Ctx, _index: u32) -> f32 {
        if c.v[ARP] > 0 { length(c.v[ARP + 1], c.tempo) } else { 0.0 }
    }

    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let run = [Run::Up, Run::Down, Run::Both, Run::Random][(c.v[ARP] - 1).clamp(0, 3) as usize];
        let (key, velocity) = arpeggio(held, run, c.v[ARP + 2].max(1) as usize, index, &mut self.noise);
        Beat::one(key, velocity, c.n(ARP + 3).max(0.05))
    }

    fn mode(&self, c: &Ctx) -> Mode {
        if PRESETS[Self::preset(c)].glide > 0.0 { Mode::Legato } else { Mode::Poly(24) }
    }

    fn glide(&self, c: &Ctx) -> f32 {
        PRESETS[Self::preset(c)].glide
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let preset = Self::preset(c);
        let plays = self.strike(&PRESETS[preset], n);
        let noise = &mut self.noise;
        Voice {
            preset,
            phases: std::array::from_fn(|k| std::array::from_fn(|u| Phase(if PRESETS[preset].osc[k].unison > 1 && u > 0 { noise.unit() } else { 0.0 }))),
            bends: Default::default(),
            plays,
            amp: Env::default(),
            env: Env::default(),
            svf: Default::default(),
            sub: Phase(0.0),
            noise: Noise::new(noise.bits()),
            t: 0.0,
            quiet: 0.0,
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            v.amp.retrigger();
            v.env.retrigger();
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        // A note goes on with the sound it began with.
        let p = &PRESETS[v.preset];
        let (len, dt) = (l.len(), 1.0 / c.rate);
        let motion = c.n(MOTION);
        let (slow, fast) = (sine((c.now() * 0.31).fract() as f32), sine((c.now() * 5.3).fract() as f32));
        let pitch = n.pitch + c.v[PITCH] as f32 + c.v[CENTS] as f32 / 100.0 + (0.25 * motion + 0.4 * c.wheel) * fast;
        let env = shape(&p.env, c, F_ENV);
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        let e = v.env.level();
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        let mut alive = p.sampled.is_none();
        if let (Some(bank), Some(_)) = (&self.bank, p.sampled) {
            for play in v.plays.iter_mut().flatten() {
                if let Some(z) = bank.programs[0].zones.get(play.zone).filter(|_| !play.done()) {
                    play.add(z, &Self::WAY, pitch, n.on, c.rate, &mut a[..len], &mut b[..len]);
                    alive |= !play.done();
                }
            }
        }
        for (k, o) in p.osc.iter().enumerate().filter(|(_, o)| o.level > 0.0) {
            let hz = crate::parts::key_hz(pitch + o.semis);
            let spread = o.detune * 4f32.powf(c.n(SPREAD));
            // Off the middle, a single voice gets a second one.
            let count = if o.unison == 1 && c.v[SPREAD] > 0 { 3 } else { o.unison };
            let spread = if o.unison == 1 { 0.25 * c.n(SPREAD).max(0.0) } else { spread };
            let level = o.level / (count as f32).sqrt();
            for u in 0..count {
                let x = if count == 1 { 0.0 } else { 2.0 * u as f32 / (count - 1) as f32 - 1.0 };
                let d = (hz * semitones(x * spread) * dt).min(0.45);
                let side = if u % 2 == 0 { x } else { -x } * 0.8;
                let (gl, gr) = (level * (1.0 - side).min(1.0), level * (1.0 + side).min(1.0));
                let phase = &mut v.phases[k][u];
                for i in 0..len {
                    let t = phase.step(d);
                    let s = match o.wave {
                        Saw => saw(t, d),
                        Pulse(w) => pulse(t, d, (w + 0.15 * motion * slow).clamp(0.05, 0.95)),
                        Sine => sine(t),
                        Triangle => triangle(t),
                        Fm(ratio, index) => {
                            // Less bend up the keyboard, where it would fold over.
                            let index = index * 2f32.powf(c.n(TONE)) * (0.25 + 0.75 * e) * (0.4 + 0.6 * n.velocity) * (1.0 - 1.6 * d * ratio.max(1.0)).max(0.0);
                            let bend = if u == 0 { v.bends[k].step((d * ratio).min(0.45)) } else { (t * ratio).fract() };
                            sine((t + index * 0.16 * sine(bend)).rem_euclid(1.0))
                        }
                    };
                    a[i] += s * gl;
                    b[i] += s * gr;
                }
            }
        }
        let body = c.n(BODY);
        let sub = (crate::parts::key_hz(pitch - 12.0) * dt).min(0.45);
        let hiss = p.noise + 0.25 * c.n(AIR);
        for (x, y) in a[..len].iter_mut().zip(&mut b[..len]) {
            let low = if body > 0.0 { 0.6 * body * sine(v.sub.step(sub)) } else { 0.0 };
            let (hl, hr) = if hiss > 0.0 { (v.noise.next() * hiss, v.noise.next() * hiss) } else { (0.0, 0.0) };
            *x += low + hl;
            *y += low + hr;
        }
        let fm = matches!(p.osc[0].wave, Fm(..)) && p.osc[0].level > 0.0;
        let tone = if fm { 0.0 } else { 0.35 * c.n(TONE) };
        let cut = p.filter.0 + 0.6 * c.n(CUTOFF) + tone + (p.filter.2 + 0.6 * c.n(F_AMOUNT)) * e * (0.5 + 0.5 * n.velocity) + 0.08 * motion * slow + 0.1 * (n.pitch - 60.0) / 60.0;
        let t = Tuned::new(20.0 * 1000f32.powf(cut.clamp(0.0, 1.0)), (p.filter.1 + 0.8 * c.n(RES)).clamp(0.0, 0.95), c.rate);
        let amp = shape(&p.amp, c, A_ENV);
        let punch = 1.0 + 1.5 * c.n(PUNCH) * (-v.t * 25.0).exp();
        // The samples are as loud as they were played.
        let gain = p.gain * 0.42 * (0.25 + 0.75 * n.velocity) * punch / (1.0 + 0.4 * body);
        let mut loud = 0.0f32;
        for i in 0..len {
            let g = v.amp.step(&amp, dt) * gain;
            let (x, y) = (v.svf[0].step(a[i], &t).0 * g, v.svf[1].step(b[i], &t).0 * g);
            l[i] += x;
            r[i] += y;
            loud = loud.max(x.abs()).max(y.abs());
        }
        let span = len as f32 * dt;
        v.t += span;
        v.quiet = if loud > 1e-5 { 0.0 } else { v.quiet + span };
        (alive || v.quiet < 0.05) && !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let p = &PRESETS[Self::preset(c)];
        let grit = c.n(GRIT);
        if grit > 0.0 {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x = drive(*x, grit);
            }
        }
        self.master(c, l, r);
        let chorus = (p.chorus + 0.6 * c.n(MOTION)).min(1.0);
        if chorus > 0.0 {
            self.chorus.run(l, r, 0.5, 0.5, chorus);
        }
        let space = c.n(SPACE);
        let sent = |own: f32, k: usize| if own + c.n(k) + 0.6 * space > 0.0 { (own * (1.0 + space.min(0.0)) + c.n(k) + 0.6 * space.max(0.0)).clamp(0.0, 1.0) } else { 0.0 };
        let delay = sent(p.delay, DELAY + 2);
        if delay > 0.0 {
            let sway = 1.0 + 0.01 * c.n(DELAY + 4) * sine((c.now() * 0.7).fract() as f32);
            let time = length(c.v[DELAY], c.tempo) * sway;
            if c.v[DELAY + 5] == 0 {
                // One echo for both sides, a little apart.
                let mut both: [f32; STEP] = [0.0; STEP];
                for (m, (x, y)) in both.iter_mut().zip(l.iter().zip(r.iter())) {
                    *m = 0.5 * (x + y);
                }
                let (mut wl, mut wr) = (both, both);
                let n = l.len();
                self.echo.run(&mut wl[..n], &mut wr[..n], time, 0.95 * c.n(DELAY + 1), c.hz(DELAY + 3), delay, false);
                for i in 0..n {
                    l[i] += wl[i] - both[i];
                    r[i] += wr[i] - both[i];
                }
            } else {
                self.echo.run(l, r, time, 0.95 * c.n(DELAY + 1), c.hz(DELAY + 3), delay, c.v[DELAY + 5] == 2);
            }
        }
        let reverb = sent(p.reverb, REVERB + 2);
        if reverb > 0.0 {
            self.room.run(l, r, c.secs(REVERB).max(0.1), 0.3 + 1.7 * c.n(REVERB + 1), c.hz(REVERB + 3), reverb);
        }
        let pre = c.v[LIMIT + 1] as f32 / 1000.0;
        let mix = c.n(LIMIT + 2);
        let (knee, warm) = [(0.95, 0.0), (0.6, 0.12), (0.45, 0.3), (0.5, 0.8)][c.v[LIMIT].clamp(0, 3) as usize];
        let (rise, fall) = (smooth(900.0, c.rate), smooth(3.0, c.rate));
        let out = c.n(VOLUME) * 1.4;
        for (a, b) in l.iter_mut().zip(r) {
            let loud = a.abs().max(b.abs()) * pre;
            self.level += (loud - self.level) * if loud > self.level { rise } else { fall };
            let g = pre * if self.level > knee { knee / self.level } else { 1.0 };
            for x in [a, b] {
                let wet = drive(*x * g, warm).clamp(-1.0, 1.0);
                *x = (*x + (wet - *x) * mix) * out;
            }
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        crate::mini::echo_tail(length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1)).max(c.secs(REVERB) * 1.2) + 0.1
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echo.clear();
        self.room.clear();
        self.comb.iter_mut().for_each(Delay::clear);
        self.master = Default::default();
        self.phaser = Phaser::default();
        self.level = 0.0;
    }
}

instrument!(Flow, Synth, PAGE, DEFS, "lemon-flow", b"LemonStudioFlowS", [Synthesizer], &["FLEX"],
    const WAS: &'static [usize] = &[ARP];,
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        // The first name that says something; long runs are not names.
        if let Some(p) = words.iter().filter(|w| w.len() < 80).find_map(|w| suited(w)) {
            v[PRESET] = p as i32;
        }
    },
    fn choice(v: &[i32]) -> i32 {
        v[PRESET]
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;
    use crate::Instrument;

    #[test]
    fn every_sound_has_its_samples_and_a_like_level() {
        for (k, p) in PRESETS.iter().enumerate() {
            let bank = Synth::load(&k.to_string());
            assert_eq!(bank.is_some(), p.sampled.is_some(), "{}", p.name);
            let mut v: Vec<i32> = Flow::defs().iter().map(|d| d.start).collect();
            v[PRESET] = k as i32;
            let mut s = Voices::<Flow>::new(48000.0);
            s.sound.take(bank.map(Arc::new));
            let mut top = 0.0f32;
            for key in [48, 60, 72] {
                let (mut l, mut r) = (vec![0.0; 72000], vec![0.0; 72000]);
                s.note_on(key, 0.8, None, &v);
                s.render(&mut l, &mut r, &v);
                s.note_off(key, None, &v);
                top = l.iter().chain(&r).fold(top, |m, x| m.max(x.abs()));
            }
            println!("{:16} {top:.3}", p.name);
            assert!((0.15..1.0).contains(&top), "{}: {top}", p.name);
        }
    }

    #[test]
    fn names_find_a_sound() {
        let find = |n: &str| suited(n).map(|k| NAMES[k]);
        assert_eq!(find("Deep Reese 2"), Some("Reese Bass"));
        assert_eq!(find("Dreamy Pads"), Some("Warm Pad"));
        assert_eq!(find("Padding"), None);
        assert_eq!(find("Essential Pianos"), Some("Studio Piano"));
    }

    #[test]
    fn a_search_plays_the_first_sound_it_finds() {
        let search = |raw: &[u8], text| (PAGE.text.as_ref().unwrap().edit)(raw, text);
        let playing = |raw: &[u8]| NAMES[state::int(raw, 0).unwrap() as usize];
        let raw = search(&state::blank::<Flow>(), "Pad dark");
        assert_eq!(playing(&raw), "Dark Drone");
        // One of those found goes on playing.
        assert_eq!(playing(&search(&raw, "pad")), "Dark Drone");
        assert_eq!(playing(&search(&raw, "nothing like it")), "Dark Drone");
        assert_eq!(found("bass").len(), 8);
        assert!((0..40).all(|k| found(NAMES[k]).contains(&k)));
    }

    #[test]
    fn an_arpeggio_runs_over_a_held_chord() {
        let mut v: Vec<i32> = Flow::defs().iter().map(|d| d.start).collect();
        (v[PRESET], v[ARP], v[ARP + 2]) = (37, 1, 2);
        let mut s = Voices::<Flow>::new(48000.0);
        s.tempo = 120.0;
        for key in [60, 64] {
            s.note_on(key, 0.8, None, &v);
        }
        let mut keys = Vec::new();
        // Sixteenths: 6000 frames.
        for _ in 0..4 {
            let (mut l, mut r) = (vec![0.0; 6000], vec![0.0; 6000]);
            s.render(&mut l[..1000], &mut r[..1000], &v);
            keys.extend(s.sounding().max());
            s.render(&mut l[1000..], &mut r[1000..], &v);
        }
        assert_eq!(keys, [60, 64, 72, 76]);
    }
}
