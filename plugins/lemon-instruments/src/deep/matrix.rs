// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Matrix: six oscillators that modulate each other through a matrix, each with its own envelope, into a ladder
//! filter; two LFOs, a 64-step sequencer that follows the chord held, drive, two effects of a choice and an equalizer.
//!
//! It plays the channels of FL's Toxic Biohazard, whose manual pages its controls follow. The waves are Lemon Studio's
//! own, and a wave cannot be loaded from a file. The saved state's layout is not public: a file's bytes are kept, and
//! only the kind of patch is guessed from its name.

use std::sync::{Arc, LazyLock};

use super::waves::{read, Waves, CUSTOM, SHAPES, WAVES};
use super::{
    echo_time, lfo_hz, patch_of, room_time, sides, speed, spread, suit, Crush, Echoes, Echoing, Flanger, Graphic, Hall,
    Ladder, Pass, Patch, Rung, SYNCS,
};
use crate::def::{line, made, sec, tab, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, key_hz, smooth, Adsr, Chorus, Env, Noise, Phaser, Pole};
use crate::state;
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};
use lemon_small_fx::Control;

const OPS: usize = 6;
// An oscillator's settings, from its first.
const ON: usize = 0;
const SHAPE: usize = 1;
const PITCH: usize = 2;
const DETUNE: usize = 3;
const OFFSET: usize = 4;
const PHASE: usize = 5;
const FREE: usize = 6;
const VEL: usize = 7;
const INIT: usize = 8;
const ATT: usize = 9;
const OP: usize = 13;

const FM: usize = OPS * OP;
// A row of the matrix: what modulates the oscillator, then its place, level and the LFOs.
const ROW_PAN: usize = 6;
const ROW_LEVEL: usize = 7;
const ROW_LFO: usize = 8;
const ROW: usize = 10;

const TOP: usize = FM + OPS * ROW;
const P_LFO2: usize = TOP;
const P_ENV: usize = TOP + 1;
const BEND: usize = TOP + 2;
const FILTER: usize = TOP + 3;
const CUT: usize = FILTER + 1;
const RES: usize = FILTER + 2;
const F_KEY: usize = FILTER + 3;
const F_VEL: usize = FILTER + 4;
const F_ENV: usize = FILTER + 5;
const F_LFO1: usize = FILTER + 6;
const F_ATT: usize = FILTER + 7;
const LFO: usize = FILTER + 11;
const L_SHAPE: usize = 0;
const L_SPEED: usize = 1;
const L_SYNC: usize = 2;
const L_FREE: usize = 3;
const MASTER: usize = LFO + 8;
const M_ATT: usize = MASTER;
const CURVE: usize = MASTER + 4;
const DRIVE: usize = MASTER + 5;
const VOLUME: usize = MASTER + 6;
const TRANSPOSE: usize = MASTER + 7;
const POLY: usize = MASTER + 8;
const UNISON: usize = MASTER + 9;
const U_DETUNE: usize = MASTER + 10;
const U_PAN: usize = MASTER + 11;
const GLIDE_MODE: usize = MASTER + 12;
const GLIDE: usize = MASTER + 13;
const SEQ: usize = MASTER + 14;
const STEPS: usize = SEQ + 1;
const SWING: usize = SEQ + 2;
const PING: usize = SEQ + 3;
const RANDOM: usize = SEQ + 4;
const DUAL: usize = SEQ + 5;
const FX: usize = SEQ + 6;
const X_KIND: usize = 0;
const X_TIME: usize = 1;
const X_SYNC: usize = 2;
const X_FEED: usize = 3;
const X_RATE: usize = 4;
const X_DEPTH: usize = 5;
const X_TONE: usize = 6;
const X_BLUR: usize = 7;
const X_MIX: usize = 8;
const X_INV_FEED: usize = 9;
const X_INV_MIX: usize = 10;
const EFFECT: usize = 11;
const SWAP: usize = FX + 2 * EFFECT;
const EQ: usize = SWAP + 1;
const ROUTES: usize = EQ + 9;
const ROUTE_COUNT: usize = 6;
const COUNT: usize = ROUTES + 3 * ROUTE_COUNT;

/// An LFO has every shape but the file's.
const LFO_SHAPES: [&str; CUSTOM] = {
    let mut to = [""; CUSTOM];
    let mut k = 0;
    while k < CUSTOM {
        to[k] = SHAPES[k];
        k += 1;
    }
    to
};

const SOURCES: [&str; 5] = ["None", "Mod wheel", "Pitch wheel", "Velocity", "Key"];
const TARGETS: [&str; 18] = [
    "None",
    "Cutoff",
    "Resonance",
    "Pitch",
    "Volume",
    "LFO 1 depth",
    "LFO 2 depth",
    "FM depth",
    "Level 1",
    "Level 2",
    "Level 3",
    "Level 4",
    "Level 5",
    "Level 6",
    "Pan",
    "Unison detune",
    "Env to cutoff",
    "Drive",
];

static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    let mut t: Vec<Def> = Vec::with_capacity(COUNT);
    let mut add = |id: String, name: String, cap: &'static str, (unit, range, start): (Unit, (i32, i32), i32)| {
        t.push(Def { id: made(id), name: made(name), cap, unit, range, start });
    };
    let pct = |v| (Unit::Percent(1000), (0, 1000), v);
    let mid = |v| (Unit::Signed(1000), (-1000, 1000), v);
    let on = |v| (Unit::Switch, (0, 1), v);
    let time = |v| (Unit::Time(crate::def::seconds), (0, 1000), v);
    let hertz = |v| (Unit::Hertz(crate::def::cutoff), (0, 1000), v);
    let count = |a, b, v| (Unit::Count, (a, b), v);
    let list = |n: &'static [&'static str], v| (Unit::Named(n), (0, n.len() as i32 - 1), v);
    for o in 1..=OPS {
        let id = |s: &str| format!("osc{o}_{s}");
        let name = |s: &str| format!("Oscillator {o} {s}");
        add(id("on"), name("on"), "ON", on(i32::from(o < 3)));
        add(id("shape"), name("wave"), "", list(&SHAPES, 0));
        add(id("pitch"), name("pitch"), "PITCH", count(-99, 99, 0));
        add(id("detune"), name("detune"), "DETUNE", (Unit::Cents(1), (-99, 99), 0));
        add(id("offset"), name("frequency offset"), "OFFSET", (Unit::Hertz(offset), (0, 1000), 0));
        add(id("phase"), name("phase"), "PHASE", (Unit::Percent(1000), (0, 1000), 0));
        add(id("free"), name("free running"), "FREE", on(0));
        add(id("velocity"), name("velocity"), "VEL", pct(0));
        add(id("init"), name("level the attack starts from"), "INIT", pct(0));
        add(id("attack"), name("attack"), "ATK", time(0));
        add(id("decay"), name("decay"), "DEC", time(500));
        add(id("sustain"), name("sustain"), "SUS", pct(if o == 2 { 400 } else { 1000 }));
        add(id("release"), name("release"), "REL", time(400));
    }
    for o in 1..=OPS {
        const FROM: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
        for (k, cap) in FROM.iter().enumerate() {
            add(
                format!("fm{o}_{}", k + 1),
                format!("Oscillator {} modulates {o}", k + 1),
                cap,
                pct(if (o, k) == (1, 1) { 300 } else { 0 }),
            );
        }
        add(format!("osc{o}_pan"), format!("Oscillator {o} panning"), "PAN", mid(0));
        add(format!("osc{o}_level"), format!("Oscillator {o} level"), "LEVEL", pct(if o == 1 { 1000 } else { 0 }));
        add(format!("osc{o}_lfo1"), format!("LFO 1 to oscillator {o}'s level"), "LFO1", pct(0));
        add(format!("osc{o}_lfo2"), format!("LFO 2 to oscillator {o}'s level"), "LFO2", pct(0));
    }
    let s = |s: &str| s.to_string();
    add(s("pitch_lfo2"), s("LFO 2 to pitch"), "LFO2", pct(0));
    add(s("pitch_env"), s("Filter envelope to pitch"), "ENV", mid(0));
    add(s("bend_range"), s("Pitch bend range"), "BEND", count(0, 24, 2));
    add(s("filter_mode"), s("Filter mode"), "", list(&["Off", "LP", "BP", "HP"], 1));
    add(s("filter_cutoff"), s("Cutoff"), "CUTOFF", hertz(850));
    add(s("filter_resonance"), s("Resonance"), "RESO", pct(100));
    add(s("filter_key"), s("Key to cutoff"), "KEYTRK", pct(300));
    add(s("filter_velocity"), s("Velocity to cutoff"), "VELTRK", pct(0));
    add(s("filter_env"), s("Envelope to cutoff"), "EG AMT", mid(0));
    add(s("filter_lfo1"), s("LFO 1 to cutoff"), "LFO1", mid(0));
    add(s("filter_attack"), s("Filter attack"), "ATK", time(0));
    add(s("filter_decay"), s("Filter decay"), "DEC", time(450));
    add(s("filter_sustain"), s("Filter sustain"), "SUS", pct(0));
    add(s("filter_release"), s("Filter release"), "REL", time(300));
    for n in 1..=2 {
        let id = |s: &str| format!("lfo{n}_{s}");
        let name = |s: &str| format!("LFO {n} {s}");
        add(id("shape"), name("wave"), "", list(&LFO_SHAPES, 0));
        add(id("speed"), name("speed"), "SPEED", (Unit::Hertz(lfo_hz), (0, 1000), 700));
        add(id("sync"), name("tempo sync"), "", list(&SYNCS, 0));
        add(id("free"), name("free running"), "FREE", on(0));
    }
    add(s("amp_attack"), s("Volume attack"), "ATK", time(0));
    add(s("amp_decay"), s("Volume decay"), "DEC", time(400));
    add(s("amp_sustain"), s("Volume sustain"), "SUS", pct(1000));
    add(s("amp_release"), s("Volume release"), "REL", time(300));
    add(s("velocity_curve"), s("Velocity curve"), "VEL CURVE", pct(0));
    add(s("drive"), s("Drive"), "DRIVE", pct(0));
    add(s("volume"), s("Volume"), "VOLUME", pct(700));
    add(s("transpose"), s("Transpose"), "TRANSP", count(-24, 24, 0));
    add(s("polyphony"), s("Polyphony"), "POLY", count(1, 32, 16));
    add(s("unison"), s("Unison voices"), "UNISON", count(1, 8, 1));
    add(s("unison_detune"), s("Unison detune"), "DETUNE", pct(250));
    add(s("unison_pan"), s("Unison panning"), "PAN", pct(700));
    add(s("glide_mode"), s("Glide"), "", list(&["Bend VT", "Held VT", "Bend ST", "Held ST"], 2));
    add(s("glide"), s("Glide time"), "GLIDE", time(0));
    add(s("seq_on"), s("Sequencer"), "PLAY", on(0));
    add(s("seq_steps"), s("Sequencer steps"), "STEPS", count(1, 64, 16));
    add(s("seq_swing"), s("Swing"), "SWING", on(0));
    add(s("seq_ping_pong"), s("Ping pong"), "PING PONG", on(0));
    add(s("seq_random"), s("Random order"), "RANDOM", on(0));
    add(s("seq_dual"), s("Two sequences of 32 steps"), "DUAL", on(0));
    for n in 1..=2 {
        let id = |s: &str| format!("fx{n}_{s}");
        let name = |s: &str| format!("Effect {n} {s}");
        add(id("kind"), name("kind"), "", list(&KINDS, 0));
        add(id("time"), name("time: echo, flanger delay, reverb decay"), "TIME", pct(500));
        add(id("sync"), name("tempo sync"), "", list(&SYNCS, 0));
        add(id("feedback"), name("feedback"), "FDBK", pct(350));
        add(id("rate"), name("rate, or samples of lo-fi"), "RATE", pct(350));
        add(id("depth"), name("depth, or bits of lo-fi"), "DEPTH", pct(400));
        add(id("tone"), name("tone: high cut, phaser frequency, lo-fi filter"), "TONE", hertz(800));
        add(id("blur"), name("blur, or reverb damping"), "BLUR", pct(300));
        add(id("mix"), name("mix"), "MIX", pct(350));
        add(id("invert_feedback"), name("inverted feedback"), "INV FDBK", on(0));
        add(id("invert_mix"), name("inverted mix"), "INV MIX", on(0));
    }
    add(s("fx_swap"), s("Effect 2 before effect 1"), "SWAP", on(0));
    add(s("eq_on"), s("Equalizer"), "EQ", on(0));
    for (k, cap) in ["60", "150", "350", "800", "1.8K", "4K", "8K", "14K"].into_iter().enumerate() {
        add(format!("eq{}", k + 1), format!("Equalizer {cap} Hz (18 dB)"), cap, mid(0));
    }
    for n in 1..=ROUTE_COUNT {
        add(format!("route{n}_source"), format!("Route {n} source"), "", list(&SOURCES, i32::from(n == 1)));
        add(format!("route{n}_amount"), format!("Route {n} amount"), "AMNT", mid(0));
        add(format!("route{n}_dest"), format!("Route {n} destination"), "", list(&TARGETS, [5, 0][usize::from(n > 1)]));
    }
    assert_eq!(t.len(), COUNT);
    t
});

const KINDS: [&str; 7] = ["Off", "Delay", "Chorus", "Reverb", "Flanger", "Phaser", "Lo-Fi"];

/// 0 to 500 Hz, fine at the low end.
fn offset(v: i32) -> f64 {
    500.0 * (f64::from(v) / 1000.0).powi(3)
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

const PAGE: Page = Page {
    name: "Lemon Matrix",
    word: "MATRIX",
    about: "Lemon Studio's six-oscillator frequency modulation synthesizer",
    secs: &[
        tab("OSC 1-3", "OSCILLATOR 1", 1, OP),
        line("OSCILLATOR 2", 1, OP),
        line("OSCILLATOR 3", 1, OP),
        tab("OSC 4-6", "OSCILLATOR 4", 1, OP),
        line("OSCILLATOR 5", 1, OP),
        line("OSCILLATOR 6", 1, OP),
        tab("FM", "INTO OSCILLATOR 1", 1, ROW),
        line("INTO OSCILLATOR 2", 1, ROW),
        line("INTO OSCILLATOR 3", 1, ROW),
        line("INTO OSCILLATOR 4", 1, ROW),
        line("INTO OSCILLATOR 5", 1, ROW),
        line("INTO OSCILLATOR 6", 1, ROW),
        tab("FILTER & MASTER", "PITCH", 1, 3),
        sec("FILTER", 1, 11),
        line("LFO 1", 1, 4),
        sec("LFO 2", 1, 4),
        line("MASTER", 1, 7),
        line("VOICES", 1, 7),
        tab("SEQ & FX", "SEQUENCER", 1, 6),
        line("EFFECT 1", 1, EFFECT),
        line("EFFECT 2", 1, EFFECT),
        line("ORDER", 1, 1),
        sec("EQUALIZER", 1, 9),
        tab("ROUTES", "1", 1, 3),
        sec("2", 1, 3),
        line("3", 1, 3),
        sec("4", 1, 3),
        line("5", 1, 3),
        sec("6", 1, 3),
        tab("CUSTOM WAVES", "FILE OF OSCILLATOR 1, 2 AND 3 (WAVE CUSTOM)", 2, 0).panel(560.0, &FILES[0]),
        line("FILE OF OSCILLATOR 4, 5 AND 6", 2, 0).panel(560.0, &FILES[1]),
    ],
    picture: None,
    text: Some(crate::def::Line {
        id: "sequence",
        heading: "SEQUENCE",
        show: |b| {
            let text = state::piece(state::text(b, COUNT), "");
            let status = match parse(text) {
                Some(s) => format!(
                    "{} of 64 steps. A step is semitones from the key held (0, 12, -5), - a rest, _ holds the note before",
                    s.len()
                ),
                None => {
                    "Not a sequence: write numbers from -24 to 24, - (rest) and _ (hold), with spaces between".into()
                }
            };
            (if text.is_empty() { STARTING } else { text }.into(), status)
        },
        edit: |b, t| state::with_piece(b, COUNT, "", t),
    }),
};

/// The file field of an oscillator's custom wave.
macro_rules! wave_of {
    ($id:literal, $row:literal) => {
        Control::File {
            id: $id,
            x0: 0.0,
            y0: 40.0 * $row as f32,
            x1: 560.0,
            y1: 40.0 * $row as f32 + 20.0,
            show: |b| {
                let path = state::piece(state::text(b, COUNT), $id);
                let status = match path {
                    "" => "Click to choose a file that holds one cycle of a wave, or drop one here",
                    p if std::path::Path::new(p).is_file() => "The whole file is one cycle",
                    _ => "The file is not there: the oscillator plays a sine",
                };
                (path.into(), status.into())
            },
            edit: |b, t| state::with_piece(b, COUNT, $id, t),
        }
    };
}
const FILES: [[Control; 3]; 2] = [
    [wave_of!("wave1", 0), wave_of!("wave2", 1), wave_of!("wave3", 2)],
    [wave_of!("wave4", 0), wave_of!("wave5", 1), wave_of!("wave6", 2)],
];

const STARTING: &str = "0 12 0 7 0 12 - 10 0 12 0 7 3 _ 5 7";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Rest,
    Hold,
    Play(i8),
}

fn parse(text: &str) -> Option<Vec<Move>> {
    let text = if text.trim().is_empty() { STARTING } else { text };
    text.split_whitespace()
        .take(64)
        .map(|w| match w {
            "-" | "." => Some(Move::Rest),
            "_" => Some(Move::Hold),
            _ => w.parse::<i8>().ok().filter(|n| (-24..=24).contains(n)).map(Move::Play),
        })
        .collect()
}

struct Effect {
    chorus: Chorus,
    phaser: Phaser,
    flanger: Flanger,
    crush: Crush,
    tone: [Pole; 2],
    /// Three pairs of echoes, their times apart.
    echoes: [Echoes; 3],
    room: Hall,
}

impl Effect {
    fn new(rate: f32) -> Effect {
        Effect {
            chorus: Chorus::new(rate),
            phaser: Phaser::default(),
            flanger: Flanger::new(rate),
            crush: Crush::default(),
            tone: Default::default(),
            echoes: std::array::from_fn(|_| Echoes::new(rate)),
            room: Hall::new(rate),
        }
    }
    fn clear(&mut self) {
        self.chorus.clear();
        self.flanger.clear();
        self.echoes.iter_mut().for_each(Echoes::clear);
        self.room.clear();
    }
    fn echo(c: &Ctx, at: usize) -> f32 {
        match c.v[at + X_SYNC] {
            0 => echo_time(c.v[at + X_TIME]) as f32,
            k => (1.0 / speed(0, k, c.tempo)).min(Echoes::LONGEST),
        }
    }
    fn run(&mut self, c: &Ctx, at: usize, l: &mut [f32], r: &mut [f32]) {
        let n = |k: usize| c.n(at + k);
        let hz = lfo_hz(c.v[at + X_RATE]) as f32;
        let turn = |k: usize| if c.on(at + k) { -1.0 } else { 1.0 };
        let (feed, mix, tone) = (n(X_FEED) * 0.95 * turn(X_INV_FEED), n(X_MIX) * turn(X_INV_MIX), c.hz(at + X_TONE));
        let len = l.len();
        match c.v[at + X_KIND] {
            1 => {
                let time = Self::echo(c, at);
                let blur = n(X_BLUR);
                let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
                for (k, e) in self.echoes.iter_mut().enumerate() {
                    // The first pair keeps time; blur brings in the others, close around it.
                    let level = if k == 0 { 1.0 } else { blur };
                    let apart = 1.0 + blur * 0.13 * k as f32;
                    let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
                    x[..len].copy_from_slice(l);
                    y[..len].copy_from_slice(r);
                    let t = time * apart;
                    let how = Echoing {
                        time: [t, t * (1.0 + 0.05 * blur)],
                        feedback: n(X_FEED) * 0.95,
                        depth: n(X_DEPTH) * (0.2 + n(X_RATE)),
                        low_cut: 20.0,
                        high_cut: tone,
                        mix: mix * level,
                        cross: true,
                    };
                    e.run(&mut x[..len], &mut y[..len], &how);
                    for i in 0..len {
                        a[i] += x[i] - l[i];
                        b[i] += y[i] - r[i];
                    }
                }
                for i in 0..len {
                    l[i] += a[i];
                    r[i] += b[i];
                }
            }
            2 => self.chorus.run(l, r, hz, n(X_DEPTH), mix),
            3 => self.room.run(
                l,
                r,
                room_time(c.v[at + X_TIME]) as f32,
                1.1,
                tone,
                tone * (1.0 - 0.9 * n(X_BLUR)),
                1.0,
                mix,
            ),
            4 => self.flanger.run(l, r, 0.2 + 9.0 * n(X_TIME), n(X_DEPTH), hz, feed, mix),
            5 => self.phaser.run(l, r, hz, tone.min(6000.0), 2.5 * n(X_DEPTH), feed, mix * 2.0, c.rate),
            6 => {
                let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
                x[..len].copy_from_slice(l);
                y[..len].copy_from_slice(r);
                // From nine bits to two, from the full rate to a fiftieth of it.
                self.crush.run(
                    &mut x[..len],
                    &mut y[..len],
                    9.0 - 7.0 * n(X_DEPTH),
                    c.rate * 0.02f32.powf(n(X_RATE)),
                    1.0,
                    c.rate,
                );
                let cut = smooth(tone, c.rate);
                for i in 0..len {
                    l[i] += (self.tone[0].step(x[i], cut) - l[i]) * mix;
                    r[i] += (self.tone[1].step(y[i], cut) - r[i]) * mix;
                }
            }
            _ => {}
        }
    }
    fn tail(c: &Ctx, at: usize) -> f32 {
        match c.v[at + X_KIND] {
            1 => 1.0 + Self::echo(c, at) * (1.0 + 6.9 / (1.02 - 0.95 * c.n(at + X_FEED)).max(0.05)).min(60.0),
            3 => room_time(c.v[at + X_TIME]) as f32,
            _ => 0.1,
        }
    }
}

const MOST: usize = 8;

/// What the text holds: the sequence, and the oscillators' own waves.
pub struct Loaded {
    steps: Option<Vec<Move>>,
    waves: [Option<Waves>; OPS],
}

pub struct Synth {
    noise: Noise,
    bank: Option<Arc<Loaded>>,
    starting: Vec<Move>,
    fx: [Effect; 2],
    eq: Graphic,
}

pub struct Voice {
    phase: [[f32; OPS]; MOST],
    out: [[f32; OPS]; MOST],
    env: [Env; OPS],
    filter_env: Env,
    amp: Env,
    lfo: [f32; 2],
    ladder: [Ladder; 2],
}

impl Synth {
    fn steps(&self) -> &[Move] {
        self.bank.as_ref().and_then(|b| b.steps.as_ref()).unwrap_or(&self.starting)
    }

    fn voice(&mut self, c: &Ctx) -> Voice {
        let now = c.now();
        let mut v = Voice {
            phase: [[0.0; OPS]; MOST],
            out: [[0.0; OPS]; MOST],
            env: std::array::from_fn(|o| Env::from(c.n(o * OP + INIT))),
            filter_env: Env::default(),
            amp: Env::default(),
            lfo: std::array::from_fn(|k| {
                let at = LFO + 4 * k;
                if c.on(at + L_FREE) {
                    (now * f64::from(speed(c.v[at + L_SPEED], c.v[at + L_SYNC], c.tempo))).fract() as f32
                } else {
                    0.0
                }
            }),
            ladder: Default::default(),
        };
        for (u, phases) in v.phase.iter_mut().enumerate() {
            for (o, p) in phases.iter_mut().enumerate() {
                let free = c.on(o * OP + FREE) || u > 0;
                *p = (c.n(o * OP + PHASE) + if free { self.noise.unit() } else { 0.0 }).fract();
            }
        }
        v
    }
}

fn envelope(c: &Ctx, at: usize) -> Adsr {
    super::adsr(c, at)
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = Loaded;
    const PLAYS_ON: bool = true;

    fn new(rate: f32) -> Synth {
        // The tables are made here, not by the first note.
        LazyLock::force(&WAVES);
        Synth {
            noise: Noise::new(41),
            bank: None,
            starting: parse("").unwrap_or_default(),
            fx: std::array::from_fn(|_| Effect::new(rate)),
            eq: Graphic::default(),
        }
    }

    fn load(text: &str) -> Option<Loaded> {
        Some(Loaded {
            steps: parse(state::piece(text, "")),
            waves: std::array::from_fn(|o| Waves::load(state::piece(text, &format!("wave{}", o + 1)))),
        })
    }
    fn take(&mut self, bank: Option<Arc<Loaded>>) -> Option<Arc<Loaded>> {
        std::mem::replace(&mut self.bank, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        match (c.v[POLY], c.v[GLIDE_MODE] & 1) {
            (1, 1) => Mode::Legato,
            (1, _) => Mode::Mono,
            (n, _) => Mode::Poly(n as usize),
        }
    }
    fn bend(&self, c: &Ctx) -> f32 {
        c.v[BEND] as f32
    }
    fn glide(&self, c: &Ctx) -> f32 {
        c.secs(GLIDE)
    }
    fn slides_tied_only(&self, c: &Ctx) -> bool {
        c.v[GLIDE_MODE] & 1 == 1
    }
    fn slides_evenly(&self, c: &Ctx) -> bool {
        c.v[GLIDE_MODE] < 2
    }

    fn clock(&self, c: &Ctx, index: u32) -> f32 {
        let swing = if c.on(SWING) { [1.25, 0.75][index as usize % 2] } else { 1.0 };
        if c.on(SEQ) { 15.0 / c.tempo * swing } else { 0.0 }
    }

    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let dual = c.on(DUAL);
        let count = (c.v[STEPS] as usize).min(if dual { 32 } else { 64 }).max(1);
        let place = |i: usize| match (c.on(PING), count) {
            (true, n) if n > 1 => {
                let k = i % (2 * n - 2);
                if k < n { k } else { 2 * n - 2 - k }
            }
            (_, n) => i % n,
        };
        let i = index as usize;
        let (at, next) =
            if c.on(RANDOM) { (self.noise.bits() as usize % count, usize::MAX) } else { (place(i), place(i + 1)) };
        let steps = self.steps();
        let get = |k: usize| steps.get(k).copied().unwrap_or(Move::Rest);
        // What a holding step holds: the last note before it.
        let sounding = |line: usize| {
            (0..=at).rev().map(|k| get(line + k)).find_map(|m| match m {
                Move::Hold => None,
                Move::Rest => Some(None),
                Move::Play(n) => Some(Some(n)),
            })
        };
        let Some(low) = held.iter().min_by_key(|h| h.0) else { return Beat::REST };
        let mut beat = Beat::REST;
        let mut tied = false;
        for line in if dual { &[0usize, 32][..] } else { &[0][..] } {
            let Some(Some(n)) = sounding(*line) else { continue };
            let mut key = i32::from(low.0) + i32::from(n);
            if held.len() > 1 {
                // The pattern bends to the chord: each of its notes plays the nearest one that is in it.
                let near = |k: i32| held.iter().any(|h| (i32::from(h.0) - k).rem_euclid(12) == 0);
                key = (0..7).flat_map(|d| [key + d, key - d]).find(|&k| near(k)).unwrap_or(key);
            }
            beat.add(key.clamp(0, 127) as u8, low.1);
            tied |= next < 64 && get(line + next) == Move::Hold;
        }
        beat.gate = if tied { 1.0 } else { 0.6 };
        beat
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        self.voice(c)
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            v.env.iter_mut().chain([&mut v.amp, &mut v.filter_env]).for_each(Env::retrigger);
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.env.iter_mut().chain([&mut v.amp, &mut v.filter_env]).for_each(Env::release);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let dt = 1.0 / c.rate;
        let len = l.len();
        let from = [0.0, c.wheel, c.pitch, n.velocity, (n.pitch - 60.0) / 60.0];
        let mut add = [0.0f32; TARGETS.len()];
        for k in 0..ROUTE_COUNT {
            let at = ROUTES + 3 * k;
            add[c.v[at + 2] as usize] += from[c.v[at] as usize] * c.n(at + 1);
        }
        let mut lfo = [0.0f32; 2];
        for (k, x) in lfo.iter_mut().enumerate() {
            let at = LFO + 4 * k;
            let step = speed(c.v[at + L_SPEED], c.v[at + L_SYNC], c.tempo) * dt * len as f32;
            *x = read(WAVES.pick(c.v[at + L_SHAPE] as usize, 0.0), v.lfo[k]).clamp(-1.0, 1.0);
            v.lfo[k] = (v.lfo[k] + step).fract();
        }
        // The wheels scale an LFO's depth up from what its knobs ask for.
        let deep = [5, 6].map(|k| (1.0 + 2.0 * add[k]).max(0.0));
        let fe = envelope(c, F_ATT);
        for _ in 0..len {
            v.filter_env.step(&fe, dt);
        }
        let e = v.filter_env.level();
        let base = n.pitch
            + c.v[TRANSPOSE] as f32
            + 12.0 * c.n(P_LFO2).powi(2) * lfo[1] * deep[1]
            + 24.0 * c.n(P_ENV) * e
            + 24.0 * add[3];

        // Each oscillator's level now and at the end of the stretch.
        let on: [bool; OPS] = std::array::from_fn(|o| c.on(o * OP + ON));
        let (mut from, mut more) = ([0.0f32; OPS], [0.0f32; OPS]);
        for o in 0..OPS {
            let at = o * OP;
            let e = envelope(c, at + ATT);
            let gain = |level: f32| {
                let feel = 1.0 - c.n(at + VEL) * (1.0 - n.velocity);
                let row = FM + o * ROW + ROW_LFO;
                let sway: f32 =
                    (0..2).map(|k| 1.0 - (c.n(row + k) * deep[k]).min(1.0) * (0.5 - 0.5 * lfo[k])).product();
                level * feel * sway
            };
            from[o] = gain(v.env[o].level());
            for _ in 0..len {
                v.env[o].step(&e, dt);
            }
            more[o] = (gain(v.env[o].level()) - from[o]) / len as f32;
        }
        let fm = (1.0 + add[7]).max(0.0);
        let index: [[f32; OPS]; OPS] = std::array::from_fn(|o| {
            std::array::from_fn(|k| if on[k] { 2.0 * c.n(FM + o * ROW + k).powi(2) * fm } else { 0.0 })
        });
        let busy: [f32; OPS] = std::array::from_fn(|o| index[o].iter().sum::<f32>());
        let level: [f32; OPS] = std::array::from_fn(|o| (c.n(FM + o * ROW + ROW_LEVEL) + add[8 + o]).clamp(0.0, 1.0));
        let place: [(f32, f32); OPS] = std::array::from_fn(|o| sides(c.n(FM + o * ROW + ROW_PAN)));
        let count = (c.v[UNISON] as usize).clamp(1, MOST);
        let detune = (c.n(U_DETUNE) + add[15]).clamp(0.0, 1.0).powi(2);
        let share = 0.42 / (count as f32).sqrt();
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        for u in 0..count {
            let s = spread(u, count);
            let (ul, ur) = sides(s * c.n(U_PAN));
            let step: [f32; OPS] = std::array::from_fn(|o| {
                let at = o * OP;
                let hz = key_hz(base + s * detune + c.v[at + PITCH] as f32 + c.v[at + DETUNE] as f32 / 100.0)
                    + offset(c.v[at + OFFSET]) as f32;
                (hz * dt).min(0.49)
            });
            let wave: [&[f32]; OPS] = std::array::from_fn(|o| {
                let (shape, step) = (c.v[o * OP + SHAPE] as usize, step[o] * (1.0 + 2.0 * busy[o]));
                match self.bank.as_ref().and_then(|b| b.waves[o].as_ref()).filter(|_| shape == CUSTOM) {
                    Some(own) => own.pick(0, step),
                    None => WAVES.pick(shape, step),
                }
            });
            let (phase, out) = (&mut v.phase[u], &mut v.out[u]);
            for i in 0..len {
                let was = *out;
                for o in 0..OPS {
                    if !on[o] {
                        continue;
                    }
                    let mut t = phase[o];
                    if busy[o] > 0.0 {
                        let bent: f32 = was.iter().zip(&index[o]).map(|(w, k)| w * k).sum();
                        t = (t + bent).rem_euclid(1.0);
                    }
                    let z = read(wave[o], t) * (from[o] + more[o] * i as f32);
                    out[o] = z;
                    phase[o] = (phase[o] + step[o]).fract();
                    x[i] += z * level[o] * place[o].0 * ul * share;
                    y[i] += z * level[o] * place[o].1 * ur * share;
                }
            }
        }
        let mode = c.v[FILTER];
        if mode > 0 {
            let res = (c.n(RES) + add[2]).clamp(0.0, 1.0);
            let away = 7.0 * (c.n(F_ENV) + add[16]) * e
                + 4.0 * c.n(F_LFO1) * lfo[0] * deep[0]
                + c.n(F_KEY) * (base - 60.0) / 12.0
                + 4.0 * c.n(F_VEL) * (n.velocity - 1.0)
                + 6.0 * add[1];
            let rung = Rung::new(c.hz(CUT) * 2f32.powf(away), res, c.rate);
            let pass = [Pass::Low24, Pass::Band, Pass::High][mode as usize - 1];
            for i in 0..len {
                x[i] = v.ladder[0].step(x[i], &rung, pass);
                y[i] = v.ladder[1].step(y[i], &rung, pass);
            }
        }
        let a = envelope(c, M_ATT);
        let gain = 0.9 * (c.n(VOLUME) + add[4]).clamp(0.0, 1.0) * n.velocity.powf(1.0 + 3.0 * c.n(CURVE));
        let (gl, gr) = sides(add[14]);
        for i in 0..len {
            let g = v.amp.step(&a, dt) * gain;
            l[i] += x[i] * g * gl;
            r[i] += y[i] * g * gr;
        }
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        // What belongs to no note: the wheels.
        let wheels = [0.0, c.wheel, c.pitch, 0.0, 0.0];
        let more: f32 = (0..ROUTE_COUNT)
            .map(|k| ROUTES + 3 * k)
            .filter(|&at| c.v[at + 2] == 17)
            .map(|at| wheels[c.v[at] as usize] * c.n(at + 1))
            .sum();
        let d = (c.n(DRIVE) + more).clamp(0.0, 1.0);
        if d > 0.0 {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x = drive(*x, d);
            }
        }
        for k in if c.on(SWAP) { [1, 0] } else { [0, 1] } {
            self.fx[k].run(c, FX + k * EFFECT, l, r);
        }
        if c.on(EQ) {
            self.eq.run(l, r, std::array::from_fn(|k| 18.0 * c.n(EQ + 1 + k)), c.rate);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        Effect::tail(c, FX) + Effect::tail(c, FX + EFFECT)
    }

    fn reset(&mut self) {
        self.fx.iter_mut().for_each(Effect::clear);
        self.eq.clear();
    }
}

instrument!(
    Matrix,
    Synth,
    PAGE,
    defs(),
    "lemon-matrix",
    b"LemonStudioMatrx",
    [Synthesizer],
    &["Toxic Biohazard", "Toxic Biohazard_x64"],
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        let kind = patch_of(words);
        suit(kind, v, M_ATT);
        match kind {
            Patch::Bass => (v[POLY], v[OP + PITCH], v[OP + ATT + 1], v[OP + ATT + 2]) = (1, 0, 420, 100),
            Patch::Pad => (v[UNISON], v[FM + 1]) = (5, 200),
            Patch::Lead => (v[SHAPE], v[UNISON]) = (2, 5),
            Patch::Pluck | Patch::Keys => (v[OP + PITCH], v[OP + ATT + 1], v[OP + ATT + 2]) = (12, 450, 0),
            _ => {}
        }
    }
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    #[test]
    fn every_setting_counts() {
        let mut on: Vec<(String, i32)> = (1..=6)
            .flat_map(|o| {
                [
                    (format!("osc{o}_on"), 1),
                    (format!("osc{o}_level"), 300),
                    (format!("osc{o}_pitch"), o),
                    (format!("osc{o}_decay"), 300),
                    (format!("osc{o}_sustain"), 500),
                ]
            })
            .collect();
        on.extend((1..=6).map(|o| (format!("fm{o}_{}", o % 6 + 1), 200)));
        for (id, x) in [
            ("filter_env", 200),
            ("filter_lfo1", 200),
            ("osc1_lfo2", 300),
            ("pitch_lfo2", 200),
            ("lfo1_speed", 900),
            ("lfo2_speed", 900),
            ("unison", 2),
            ("glide", 300),
            ("eq_on", 1),
            ("eq3", 500),
            ("amp_sustain", 700),
            ("fx1_kind", 4),
            ("fx2_kind", 1),
            ("fx2_time", 200),
            ("route1_amount", 300),
            ("route2_source", 3),
            ("route2_amount", 300),
            ("route2_dest", 1),
            ("route3_source", 4),
            ("route3_amount", 500),
            ("route3_dest", 14),
            ("route4_source", 1),
            ("route4_amount", 300),
            ("route4_dest", 17),
            ("route5_source", 3),
            ("route5_amount", 300),
            ("route5_dest", 7),
            ("route6_source", 1),
            ("route6_amount", 300),
            ("route6_dest", 3),
        ] {
            on.push((id.into(), x));
        }
        let on: Vec<(&str, i32)> = on.iter().map(|(id, x)| (id.as_str(), *x)).collect();
        let silent = [
            "bend_range",
            "seq_steps",
            "seq_swing",
            "seq_ping_pong",
            "seq_random",
            "seq_dual",
            "fx1_tone",
            "fx1_blur",
            "fx1_sync",
            "fx2_invert_feedback",
        ];
        check::every_setting_counts::<Matrix>(&on, &silent, 0.5);
        for kind in 1..=6 {
            let set = [("fx1_kind", kind), ("fx1_mix", 1000)];
            let (wet, dry) = (
                check::play::<Matrix>(&set, "", &[(48, 0.8, 0.0, 0.5)], 1.0, 0.0),
                check::play::<Matrix>(&[], "", &[(48, 0.8, 0.0, 0.5)], 1.0, 0.0),
            );
            assert!(wet.peak() < 3.0 && wet.l != dry.l, "{}", KINDS[kind as usize]);
        }
    }

    #[test]
    fn a_modulator_adds_side_tones_and_a_ratio_moves_them() {
        let note = [(69, 1.0, 0.0, 1.0)];
        let level = |set: &[(&str, i32)], hz| check::play::<Matrix>(set, "", &note, 1.0, 0.0).tone(hz, 0.2, 1.0);
        let still = [("fm1_2", 0), ("filter_mode", 0)];
        assert!(level(&still, 440.0) > 0.1 && level(&still, 1320.0) < 1e-3);
        // An octave up and steady: partials at 1, 3, 5.
        let set = [("fm1_2", 400), ("filter_mode", 0), ("osc2_pitch", 12), ("osc2_sustain", 1000)];
        assert!(level(&set, 1320.0) > 0.02 && level(&set, 880.0) < 2e-3);
    }

    #[test]
    fn an_oscillator_plays_a_files_wave() {
        // Three waves in the file: the third partial of the note.
        let x: Vec<f32> = (0..600).map(|i| 0.6 * (std::f32::consts::TAU * i as f32 / 200.0).sin()).collect();
        let file = check::wav(&x);
        let path = file.path();
        let text = state::put_piece("0 _ -", "wave1", path.to_str().unwrap());
        assert_eq!(state::piece(&text, ""), "0 _ -");
        let set = [("osc1_shape", CUSTOM as i32), ("fm1_2", 0), ("filter_mode", 0)];
        let play = |text: &str| {
            let h = check::play::<Matrix>(&set, text, &[(57, 1.0, 0.0, 1.0)], 1.0, 0.0);
            (h.tone(220.0, 0.2, 1.0), h.tone(660.0, 0.2, 1.0))
        };
        let (own, sine) = (play(&text), play(""));
        assert!(own.1 > 0.1 && own.0 < 1e-3, "{own:?}");
        assert!(sine.0 > 0.1 && sine.1 < 1e-3, "{sine:?}");
    }

    #[test]
    fn the_sequence_bends_to_the_chord_and_holds() {
        assert_eq!(parse("0 -5 - _"), Some(vec![Move::Play(0), Move::Play(-5), Move::Rest, Move::Hold]));
        assert!(parse("30").is_none() && parse("x").is_none());
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        (v[SEQ], v[STEPS]) = (1, 4);
        let c = Ctx { v: &v, rate: 44100.0, tempo: 120.0, time: 0, wheel: 0.0, pitch: 0.0 };
        let mut s = Synth::new(44100.0);
        s.take(Synth::load("0 4 _ -").map(Arc::new));
        let mut keys = |held: &[(u8, f32)]| {
            (0..4).map(|i| s.beat(&c, held, i)).map(|b| (b.count, b.keys[0].0, b.gate == 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(keys(&[(60, 1.0)]), [(1, 60, false), (1, 64, true), (1, 64, false), (0, 0, false)]);
        // Over a minor chord the major third becomes the minor one.
        assert_eq!(keys(&[(60, 1.0), (63, 1.0), (67, 1.0)])[1].1, 63);
    }
}
