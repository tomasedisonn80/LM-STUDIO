// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Morph: four generators, each a spectrum of 128 partials that moves from snapshot to snapshot, mixed by a path
//! over a square; a noise generator, four envelopes with a modulation matrix, and effects.
//!
//! It plays the channels of FL's Morphine, whose manual page its controls follow. A generator picks one of Lemon
//! Studio's spectra or the partials found in one audio file, named in the text line, or snapshots drawn by hand in key
//! zones. The saved state's layout is not public: a file's bytes are kept, and only the
//! kind of patch is guessed from its name.

use std::sync::{Arc, LazyLock};

use super::drawn;
use super::partials::{Bank, Partials};
use super::{adsr, patch_of, room_time, sides, suit, Echoes, Echoing, Graphic, Hall, Ladder, Pass, Patch, Rung};
use crate::def::{line, made, sec, tab, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, key_hz, Chorus, Env, Noise};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};
use lemon_small_fx::{Control, Stroke};
use os_ui::{Canvas, Rect};

const GENS: usize = 4;
const WIDE: usize = 128;

// A generator's settings, from its first.
const SPECTRUM: usize = 0;
const MIX: usize = 1;
const PAN: usize = 2;
const MUTE: usize = 3;
const RATE: usize = 4;
const LOOP: usize = 7;
const SYNC: usize = 8;
const RELEASE: usize = 9;
const DETUNE: usize = 10;
const PANNING: usize = 11;
const PWM: usize = 12;
const PWM_RATE: usize = 13;
const PWM_PHASE: usize = 14;
const PWM_FREE: usize = 15;
const GEN: usize = 16;

const PATH: usize = GENS * GEN;
// Four places, x and y, and the time from each to the next.
const TIMES: usize = PATH + 8;
const P_LOOP: usize = TIMES + 3;
const P_SYNC: usize = P_LOOP + 1;
const P_RATE: usize = P_LOOP + 2;
const HISS: usize = P_RATE + 3;
const H_MIX: usize = HISS;
const H_PAN: usize = HISS + 1;
const H_DECAY: usize = HISS + 2;
const H_LEVEL: usize = HISS + 3;
const H_VEL: usize = HISS + 4;
const H_FILTER: usize = HISS + 5;
const H_CUT: usize = HISS + 6;
const H_RES: usize = HISS + 7;
const H_KEY: usize = HISS + 8;
const EGS: usize = HISS + 9;
const MASTER: usize = EGS + 16;
const M_ATT: usize = MASTER;
const CURVE: usize = MASTER + 4;
const DRIVE: usize = MASTER + 5;
const LEVEL: usize = MASTER + 6;
const POLY: usize = MASTER + 7;
const TRANSPOSE: usize = MASTER + 8;
const FINE: usize = MASTER + 9;
const BEND: usize = MASTER + 10;
const GLIDE_MODE: usize = MASTER + 11;
const GLIDE: usize = MASTER + 12;
const CHORUS: usize = MASTER + 13;
const DELAY: usize = CHORUS + 4;
const REVERB: usize = DELAY + 6;
const EQ: usize = REVERB + 4;
const ROUTES: usize = EQ + 9;
// What the drawing page shows.
const E_GEN: usize = ROUTES + 3 * 12;
const E_ZONE: usize = E_GEN + 1;
const E_POINT: usize = E_GEN + 2;
const E_KIND: usize = E_GEN + 3;
const E_TOOL: usize = E_GEN + 4;
const E_MODEL: usize = E_GEN + 5;
const N_RATIO: usize = E_GEN + 6;
const N_LOOP: usize = N_RATIO + 1;
const N_MONO: usize = N_RATIO + 2;
const COUNT: usize = N_RATIO + 3;

/// The most zones of a generator, and the most breakpoints of a zone.
const ZONES: usize = 16;
const POINTS: usize = 32;
/// What is drawn of the partials: the first three for each breakpoint, the others for the whole zone.
const KINDS: [&str; 5] = ["Level", "Detune", "Pan", "Velocity", "Window"];
/// Which partials a stroke draws beside the one under the pointer.
const TOOLS: [&str; 11] = ["One", "Odd", "Even", "3rds", "4ths", "5ths", "All", "Narrow", "Medium", "Wide", "Widest"];
/// How many partials the last four tools lift around the one that is drawn.
const REACH: [f32; 4] = [2.0, 5.0, 12.0, 28.0];

const SPECTRA: [&str; 22] = [
    "Sine",
    "Saw",
    "Square",
    "Pulse",
    "Organ",
    "Soft pad",
    "Bright pad",
    "Brass",
    "Bowed",
    "Reed",
    "Flute",
    "Voice ah",
    "Voice ooh",
    "Vowels",
    "Sweep",
    "Bell",
    "Glass",
    "Mallet",
    "Piano",
    "Metal",
    "File",
    "Drawn",
];
const FILE: usize = 20;
const DRAWN: usize = 21;
/// The spectra a drawn one can start from.
const MODELS: [&str; FILE] = {
    let mut to = [""; FILE];
    let mut k = 0;
    while k < FILE {
        to[k] = SPECTRA[k];
        k += 1;
    }
    to
};
const LOOPS: [&str; 4] = ["Off", "Forward", "Backward", "Ping-Pong"];
const SOURCES: [&str; 9] =
    ["None", "Mod wheel", "Pitch wheel", "Velocity", "Key", "Envelope 1", "Envelope 2", "Envelope 3", "Envelope 4"];
const TARGETS: [&str; 17] = [
    "None",
    "Morph X",
    "Morph Y",
    "Mix A",
    "Mix B",
    "Mix C",
    "Mix D",
    "Rate A",
    "Rate B",
    "Rate C",
    "Rate D",
    "Path rate",
    "Noise mix",
    "Noise cutoff",
    "Pitch",
    "Volume",
    "Pan",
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
    for (g, start) in [("a", 5), ("b", 1), ("c", 11), ("d", 15)] {
        let id = |s: &str| format!("{g}_{s}");
        let up = g.to_uppercase();
        let name = |s: &str| format!("Generator {up} {s}");
        add(id("spectrum"), name("spectrum"), "", list(&SPECTRA, start));
        add(id("mix"), name("mix"), "MIX", pct(800));
        add(id("pan"), name("panning"), "PAN", mid(0));
        add(id("mute"), name("mute"), "MUTE", on(0));
        add(id("rate"), name("rate"), "RATE", mid(0));
        add(id("rate_key"), name("key to rate"), "K-TRK", mid(0));
        add(id("rate_velocity"), name("velocity to rate"), "V-TRK", mid(0));
        add(id("loop"), name("loop"), "", list(&LOOPS, 0));
        add(id("sync"), name("time in beats"), "SYNC", on(0));
        add(id("release_loop"), name("leaves its loop when the key is let go"), "REL LOOP", on(0));
        add(id("detune"), name("range of the partials' detuning"), "DETUNE", pct(1000));
        add(id("panning"), name("range of the partials' panning"), "PANNING", pct(500));
        add(id("pwm"), name("PWM filter"), "", list(&["Off", "+", "-"], 0));
        add(id("pwm_rate"), name("PWM rate"), "PWM RATE", (Unit::Hertz(super::lfo_hz), (0, 1000), 350));
        add(id("pwm_phase"), name("PWM phase"), "PHASE", pct(200));
        add(id("pwm_free"), name("PWM free running"), "FREE", on(0));
    }
    for (n, (x, y)) in [(0, 1000), (1000, 1000), (0, 0), (1000, 0)].into_iter().enumerate() {
        add(
            format!("path{}_x", n + 1),
            format!("Path place {} across", n + 1),
            "X",
            pct(if n == 0 { x } else { 500 * (x / 1000) }),
        );
        add(
            format!("path{}_y", n + 1),
            format!("Path place {} up", n + 1),
            "Y",
            pct(if n == 0 { y } else { 500 + y / 2 }),
        );
    }
    for n in 1..=3 {
        add(format!("path{n}_time"), format!("Time from place {n} to {}", n + 1), "TIME", time(550));
    }
    let s = |s: &str| s.to_string();
    add(s("path_loop"), s("Path loop"), "", list(&LOOPS, 0));
    add(s("path_sync"), s("Path time in beats"), "SYNC", on(0));
    add(s("path_rate"), s("Path rate"), "RATE", mid(0));
    add(s("path_rate_key"), s("Key to path rate"), "K-TRK", mid(0));
    add(s("path_rate_velocity"), s("Velocity to path rate"), "V-TRK", mid(0));
    add(s("noise_mix"), s("Noise mix"), "MIX", pct(0));
    add(s("noise_pan"), s("Noise panning"), "PAN", mid(0));
    add(s("noise_decay"), s("Noise decay"), "DECAY", time(350));
    add(s("noise_level"), s("Noise level after the decay"), "LEVEL", pct(100));
    add(s("noise_velocity"), s("Velocity to noise"), "VEL", pct(500));
    add(s("noise_filter"), s("Noise filter"), "", list(&["Off", "LP", "BP", "HP"], 1));
    add(s("noise_cutoff"), s("Noise cutoff"), "CUTOFF", hertz(750));
    add(s("noise_resonance"), s("Noise resonance"), "RESO", pct(0));
    add(s("noise_key"), s("Key to noise cutoff"), "K-TRK", pct(0));
    for n in 1..=4 {
        let id = |s: &str| format!("env{n}_{s}");
        let name = |s: &str| format!("Envelope {n} {s}");
        add(id("attack"), name("attack"), "A", time(200));
        add(id("decay"), name("decay"), "D", time(500));
        add(id("sustain"), name("sustain"), "S", pct(500));
        add(id("release"), name("release"), "R", time(400));
    }
    add(s("amp_attack"), s("Attack"), "ATTACK", time(150));
    add(s("amp_decay"), s("Decay"), "DECAY", time(500));
    add(s("amp_sustain"), s("Sustain"), "SUSTAIN", pct(1000));
    add(s("amp_release"), s("Release"), "RELEASE", time(380));
    add(s("velocity_curve"), s("Velocity curve"), "VEL CRV", pct(500));
    add(s("drive"), s("Drive"), "DRIVE", pct(0));
    add(s("level"), s("Level"), "LEVEL", pct(700));
    add(s("polyphony"), s("Polyphony"), "POLY", count(1, 32, 12));
    add(s("transpose"), s("Transpose"), "TRANSP", count(-24, 24, 0));
    add(s("fine"), s("Fine tune"), "FINE", (Unit::Cents(1), (-100, 100), 0));
    add(s("bend_range"), s("Pitch bend range"), "BEND", count(0, 24, 2));
    add(s("glide_mode"), s("Glide"), "", list(&["Bend VT", "Held VT", "Bend ST", "Held ST"], 2));
    add(s("glide"), s("Glide time"), "GLIDE", time(0));
    let rate = |v| (Unit::Hertz(super::lfo_hz), (0, 1000), v);
    add(s("chorus_on"), s("Chorus"), "ON", on(0));
    add(s("chorus_depth"), s("Chorus depth"), "DEPTH", pct(400));
    add(s("chorus_rate"), s("Chorus rate"), "RATE", rate(400));
    add(s("chorus_mix"), s("Chorus mix"), "MIX", pct(500));
    add(s("delay_on"), s("Delay"), "ON", on(0));
    add(s("delay_time"), s("Delay time"), "TIME", (Unit::Time(echo), (0, 1000), 350));
    add(s("delay_stereo"), s("Delay ping-pong, to the left or right first"), "STEREO", mid(500));
    add(s("delay_feedback"), s("Delay feedback"), "FDBK", pct(350));
    add(s("delay_depth"), s("Delay time modulation"), "MOD", pct(0));
    add(s("delay_mix"), s("Delay mix"), "MIX", pct(300));
    add(s("reverb_on"), s("Reverb"), "ON", on(1));
    add(s("reverb_decay"), s("Reverb decay"), "DECAY", (Unit::Time(room_time), (0, 1000), 550));
    add(s("reverb_high_cut"), s("Reverb high cut"), "HI-CUT", hertz(800));
    add(s("reverb_mix"), s("Reverb mix"), "MIX", pct(200));
    add(s("eq_on"), s("Equalizer"), "ON", on(0));
    for (k, cap) in ["60", "150", "350", "800", "1.8K", "4K", "8K", "14K"].into_iter().enumerate() {
        add(format!("eq{}", k + 1), format!("Equalizer {cap} Hz (12 dB)"), cap, mid(0));
    }
    for n in 1..=12 {
        add(format!("route{n}_source"), format!("Route {n} source"), "", list(&SOURCES, [1, 0][usize::from(n > 1)]));
        add(format!("route{n}_amount"), format!("Route {n} amount"), "AMNT", mid(if n == 1 { 1000 } else { 0 }));
        add(format!("route{n}_dest"), format!("Route {n} destination"), "", list(&TARGETS, [1, 0][usize::from(n > 1)]));
    }
    add(s("draw_generator"), s("Generator to draw"), "", list(&GEN_NAMES, 0));
    add(s("draw_zone"), s("Zone to draw"), "", list(&NUMBERS.1, 0));
    add(s("draw_point"), s("Breakpoint to draw"), "", list(&NUMBERS.0, 0));
    add(s("draw_kind"), s("What is drawn"), "", list(&KINDS, 0));
    add(s("draw_tool"), s("Partials drawn together"), "", list(&TOOLS, 0));
    add(s("draw_model"), s("Spectrum to start from"), "", list(&MODELS, 5));
    add(s("noise_ratio"), s("Noise sample's speed"), "RATIO", (Unit::Percent(1000), (250, 4000), 1000));
    add(s("noise_loop"), s("Noise sample's loop"), "", list(&LOOPS, 0));
    add(s("noise_mono"), s("Noise sample in mono"), "MONO", on(0));
    assert_eq!(t.len(), COUNT);
    t
});

/// 2 to 999 ms.
fn echo(v: i32) -> f64 {
    0.002 + 0.997 * f64::from(v) / 1000.0
}

const PAGE: Page = Page {
    name: "Lemon Morph",
    word: "MORPH",
    about: "Lemon Studio's additive synthesizer of four morphing spectra",
    secs: &[
        tab("GENERATORS", "GENERATOR A", 1, GEN),
        line("GENERATOR B", 1, GEN),
        line("GENERATOR C", 1, GEN),
        line("GENERATOR D", 1, GEN),
        tab("MORPH", "PATH", 1, 8),
        line("PATH TIME", 1, 8),
        line("NOISE", 1, 9),
        sec("NOISE SAMPLE", 1, 3).at(N_RATIO),
        line("SAMPLE IN PLACE OF THE NOISE", 1, 0).panel(WIDTH, &HISSED),
        tab("MODULATION", "ENVELOPE 1", 1, 4).at(EGS),
        sec("ENVELOPE 2", 1, 4),
        line("ENVELOPE 3", 1, 4),
        sec("ENVELOPE 4", 1, 4),
        tab("MASTER & FX", "MASTER", 1, 7),
        line("VOICES", 1, 6),
        line("CHORUS", 1, 4),
        sec("DELAY", 1, 6),
        line("REVERB", 1, 4),
        sec("EQUALIZER", 1, 9),
        tab("MATRIX", "1-4", 1, 12),
        line("5-8", 1, 12),
        line("9-12", 1, 12),
        tab("DRAWN", "ZONES, BREAKPOINTS AND PARTIALS OF A GENERATOR SET TO DRAWN", 6, 6)
            .at(E_GEN)
            .panel(WIDTH, &DRAWING),
    ],
    picture: None,
    text: Some(crate::def::Line {
        id: "file",
        heading: "SOUND FILE",
        show: |b| {
            let text = state::piece(state::text(b, COUNT), "");
            let status = if text.is_empty() {
                "The path of an audio file: a generator set to File plays its partials".into()
            } else if std::path::Path::new(text).is_file() {
                "Played by the generators set to File".into()
            } else {
                "There is no such file".into()
            };
            (text.into(), status)
        },
        edit: |b, t| state::with_piece(b, COUNT, "", t),
    }),
};

const GEN_NAMES: [&str; GENS] = ["A", "B", "C", "D"];
/// Numbers for the breakpoints, and the first of them for the zones.
const NUMBERS: ([&str; POINTS], [&str; ZONES]) = {
    const ALL: [&str; POINTS] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
        "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    ];
    let mut few = [""; ZONES];
    let mut k = 0;
    while k < ZONES {
        few[k] = ALL[k];
        k += 1;
    }
    (ALL, few)
};

/// A snapshot of the partials as it is drawn: steps of [`drawn`]'s rows.
#[derive(Clone, Debug, PartialEq)]
struct Point {
    t: f32,
    /// Its own volume, 0..1.
    volume: f32,
    /// By the first three of [`KINDS`].
    rows: [[u8; WIDE]; 3],
}

/// What partials a generator plays from a key up to the next zone's.
#[derive(Clone, Debug, PartialEq)]
struct Zone {
    from: u8,
    volume: f32,
    /// The points the loop runs between.
    around: (usize, usize),
    points: Vec<Point>,
    /// How much each partial answers to velocity, and how much of it is left.
    velocity: [u8; WIDE],
    window: [u8; WIDE],
}

impl Point {
    const RESTS: [u8; 3] = [0, drawn::MIDDLE, drawn::MIDDLE];

    /// Between two points.
    fn between(a: &Point, b: &Point, t: f32) -> Point {
        let f = ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
        Point {
            t,
            volume: a.volume + (b.volume - a.volume) * f,
            rows: std::array::from_fn(|r| std::array::from_fn(|k| mix(a.rows[r][k], b.rows[r][k]))),
        }
    }
}

impl Zone {
    /// One that plays a spectrum there is.
    fn of(from: u8, volume: f32, which: usize) -> Zone {
        let s = &BUILT[which];
        let points: Vec<Point> = (0..s.times.len())
            .map(|p| Point {
                t: s.times[p],
                volume: 1.0,
                rows: std::array::from_fn(|r| {
                    std::array::from_fn(|k| match r {
                        0 => drawn::step(s.levels[p][k]),
                        1 => {
                            let d = s.detune[0][k];
                            let far = neighbour(k, d.signum());
                            drawn::share_step(if far == 0.0 { 0.0 } else { d / far.abs() })
                        }
                        _ => drawn::share_step(s.pan[0][k]),
                    })
                }),
            })
            .collect();
        let place = |t: f32| points.iter().position(|p| p.t >= t).unwrap_or(points.len() - 1);
        let around = (place(s.around.0), place(s.around.1));
        Zone { from, volume, around, points, velocity: [0; WIDE], window: [drawn::TOP; WIDE] }
    }

    fn read(line: &str) -> Option<Zone> {
        let mut parts = line.split('|');
        let mut head = parts.next()?.split_whitespace();
        let mut next = || head.next()?.parse::<f32>().ok().filter(|x| x.is_finite());
        let (from, volume, a, b) = (next()?, next()?, next()?, next()?);
        let mut whole = head.next().unwrap_or("").split('/');
        let velocity = drawn::row(whole.next().unwrap_or(""), Self::REST[3]);
        let window = drawn::row(whole.next().unwrap_or(""), Self::REST[4]);
        let mut points: Vec<Point> = parts
            .take(POINTS)
            .map(|p| {
                let mut words = p.split_whitespace();
                let mut next = || words.next()?.parse::<f32>().ok().filter(|x| x.is_finite());
                let (t, volume) = (next()?.clamp(0.0, drawn::LONGEST), next()?.clamp(0.0, 1.0));
                let mut rows = words.next().unwrap_or("").split('/');
                Some(Point {
                    t,
                    volume,
                    rows: std::array::from_fn(|r| drawn::row(rows.next().unwrap_or(""), Self::REST[r])),
                })
            })
            .collect::<Option<_>>()?;
        points.sort_by(|a, b| a.t.total_cmp(&b.t));
        let last = points.len().checked_sub(1)?;
        let (a, b) = ((a.max(0.0) as usize).min(last), (b.max(0.0) as usize).min(last));
        Some(Zone {
            from: from.clamp(0.0, 127.0) as u8,
            volume: volume.clamp(0.0, 1.0),
            around: (a.min(b), a.max(b)),
            points,
            velocity,
            window,
        })
    }
    /// What a right click gives back, by [`KINDS`].
    const REST: [u8; 5] = [0, drawn::MIDDLE, drawn::MIDDLE, 0, drawn::TOP];

    fn row(&mut self, point: usize, kind: usize) -> &mut [u8; WIDE] {
        match kind {
            3 => &mut self.velocity,
            4 => &mut self.window,
            k => &mut self.points[point].rows[k],
        }
    }

    fn write(&self) -> String {
        let mut out = format!("{} {:.3} {} {}", self.from, self.volume, self.around.0, self.around.1);
        let whole = [drawn::letters(&self.velocity, Self::REST[3]), drawn::letters(&self.window, Self::REST[4])];
        if whole.iter().any(|w| !w.is_empty()) {
            out.push_str(&format!(" {}", whole.join("/")));
        }
        for p in &self.points {
            let rows: Vec<String> = (0..3).map(|r| drawn::letters(&p.rows[r], Self::REST[r])).collect();
            out.push_str(&format!("|{:.3} {:.3} {}", p.t, p.volume, rows.join("/")));
        }
        out
    }

    fn spectrum(&self) -> Spectrum {
        let mut levels: Vec<[f32; WIDE]> =
            self.points.iter().map(|p| std::array::from_fn(|k| drawn::level(p.rows[0][k]) * p.volume)).collect();
        // Many loud partials together are not louder than a whole spectrum.
        let most = levels.iter().map(|l| l.iter().map(|x| x * x).sum::<f32>().sqrt()).fold(1.0, f32::max);
        for row in &mut levels {
            row.iter_mut().zip(&self.window).for_each(|(x, w)| *x *= self.volume / most * drawn::level(*w));
        }
        Spectrum {
            velocity: self.velocity.map(|x| f32::from(x) / f32::from(drawn::TOP)),
            times: self.points.iter().map(|p| p.t).collect(),
            levels,
            detune: self
                .points
                .iter()
                .map(|p| {
                    std::array::from_fn(|k| {
                        let x = drawn::share(p.rows[1][k]);
                        neighbour(k, x) * x.abs()
                    })
                })
                .collect(),
            pan: self.points.iter().map(|p| std::array::from_fn(|k| drawn::share(p.rows[2][k]))).collect(),
            around: (self.points[self.around.0].t, self.points[self.around.1].t),
        }
    }
}

/// Semitones from partial `k` (from 0) to the one above or below it; the lowest goes down an octave.
fn neighbour(k: usize, way: f32) -> f32 {
    let m = (k + 1) as f32;
    match way {
        w if w > 0.0 => 12.0 * ((m + 1.0) / m).log2(),
        w if w < 0.0 && k == 0 => -12.0,
        w if w < 0.0 => 12.0 * ((m - 1.0) / m).log2(),
        _ => 0.0,
    }
}

/// The zones of generator `g`, by key, the first from the lowest; one that was never drawn has a saw's partials.
fn zones(text: &str, g: usize) -> Vec<Zone> {
    let name = |z: usize| format!("zone_{}{z}", GEN_NAMES[g].to_lowercase());
    let mut all: Vec<Zone> = (1..=ZONES).filter_map(|z| Zone::read(state::piece(text, &name(z)))).collect();
    if all.is_empty() {
        all.push(Zone::of(0, 1.0, 1));
    }
    all.sort_by_key(|z| z.from);
    all[0].from = 0;
    all
}

fn with_zones(raw: &[u8], g: usize, all: &[Zone]) -> Vec<u8> {
    (0..ZONES).fold(raw.to_vec(), |raw, z| {
        let line = all.get(z).map_or(String::new(), Zone::write);
        state::with_piece(&raw, COUNT, &format!("zone_{}{}", GEN_NAMES[g].to_lowercase(), z + 1), &line)
    })
}

/// What the page shows: the generator, its zones, and the chosen zone and point.
fn shown(raw: &[u8], v: &[i32]) -> (usize, Vec<Zone>, usize, usize) {
    let g = v[E_GEN] as usize;
    let all = zones(state::text(raw, COUNT), g);
    let z = (v[E_ZONE] as usize).min(all.len() - 1);
    let p = (v[E_POINT] as usize).min(all[z].points.len() - 1);
    (g, all, z, p)
}

fn chosen(raw: &[u8], zone: usize, point: usize) -> Option<Vec<u8>> {
    drawn::with_values(raw, COUNT, &[(E_ZONE, zone as i32), (E_POINT, point as i32)])
}

const WIDTH: f32 = 700.0;

const HISS_FILE: &str = "noise";
const HISSED: [Control; 1] = [Control::File {
    id: HISS_FILE,
    x0: 0.0,
    y0: 8.0,
    x1: WIDTH,
    y1: 28.0,
    show: |b| {
        let path = state::piece(state::text(b, COUNT), HISS_FILE);
        let status = match path {
            "" => "An audio file each note starts, at its own pitch on every key; without one the noise is white",
            p if std::path::Path::new(p).is_file() => "Played at the start of each note",
            _ => "There is no such file",
        };
        (path.into(), status.into())
    },
    edit: |b, t| state::with_piece(b, COUNT, HISS_FILE, t),
}];

macro_rules! button {
    ($at:literal, $id:literal, $caption:literal, $help:literal, $act:expr) => {
        Control::Button {
            id: $id,
            rect: Rect::new(100.0 * $at as f32, 376.0, 94.0, 20.0),
            caption: $caption,
            help: $help,
            on: |_| false,
            act: $act,
        }
    };
}

const DRAWING: [Control; 17] = [
    Control::List { id: "draw_generator", rect: Rect::new(0.0, 0.0, 60.0, 20.0), names: &GEN_NAMES },
    Control::List { id: "draw_zone", rect: Rect::new(66.0, 0.0, 60.0, 20.0), names: &NUMBERS.1 },
    Control::List { id: "draw_point", rect: Rect::new(132.0, 0.0, 60.0, 20.0), names: &NUMBERS.0 },
    Control::List { id: "draw_kind", rect: Rect::new(210.0, 0.0, 90.0, 20.0), names: &KINDS },
    Control::List { id: "draw_tool", rect: Rect::new(306.0, 0.0, 90.0, 20.0), names: &TOOLS },
    Control::List { id: "draw_model", rect: Rect::new(414.0, 0.0, 130.0, 20.0), names: &MODELS },
    Control::Button {
        id: "copy_model",
        rect: Rect::new(550.0, 0.0, 150.0, 20.0),
        caption: "COPY INTO ZONE",
        help: "Give the zone the partials of the spectrum chosen beside this",
        on: |_| false,
        act: |b, v| {
            let (g, mut all, z, _) = shown(b, v);
            all[z] = Zone::of(all[z].from, all[z].volume, v[E_MODEL] as usize);
            chosen(&with_zones(b, g, &all), z, 0)
        },
    },
    Control::Graph {
        id: "zones",
        rect: Rect::new(0.0, 28.0, WIDTH, 50.0),
        help: "Zones over the keys: drag a zone's start and volume, right-click to add a zone or remove one at its start",
        draw: draw_zones,
        edit: edit_zones,
    },
    Control::Graph {
        id: "points",
        rect: Rect::new(0.0, 84.0, WIDTH, 90.0),
        help: "Breakpoints over 20 seconds: drag one to its time and level, right-click to add or remove one",
        draw: draw_points,
        edit: edit_points,
    },
    Control::Graph {
        id: "partials",
        rect: Rect::new(0.0, 180.0, WIDTH, 188.0),
        help: "The breakpoint's 128 partials: draw their levels, detuning or panning, or how the zone's answer to velocity and are filtered; right-click resets",
        draw: draw_partials,
        edit: edit_partials,
    },
    button!(0, "loop_from", "LOOP FROM", "The loop starts at the chosen breakpoint", |b, v| looped(b, v, true)),
    button!(1, "loop_to", "LOOP TO", "The loop ends at the chosen breakpoint", |b, v| looped(b, v, false)),
    button!(2, "normalize", "NORMALIZE", "Make the zone's loudest partial as loud as it goes", |b, v| {
        let (g, mut all, z, p) = shown(b, v);
        let points = &mut all[z].points;
        let most =
            points.iter().flat_map(|p| p.rows[0].iter().map(|x| drawn::level(*x) * p.volume)).fold(0.0, f32::max);
        if most <= 0.0 {
            return None;
        }
        for x in points.iter_mut().flat_map(|p| {
            let gain = p.volume / most;
            p.volume = 1.0;
            p.rows[0].iter_mut().map(move |x| (x, gain))
        }) {
            *x.0 = drawn::step(drawn::level(*x.0) * x.1);
        }
        chosen(&with_zones(b, g, &all), z, p)
    }),
    button!(3, "clear_point", "CLEAR POINT", "Silence the chosen breakpoint", |b, v| {
        let (g, mut all, z, p) = shown(b, v);
        (0..3).for_each(|r| all[z].points[p].rows[r] = [Zone::REST[r]; WIDE]);
        chosen(&with_zones(b, g, &all), z, p)
    }),
    button!(4, "copy_zones", "COPY TO NEXT", "Give the generator after this one the same zones", |b, v| {
        let (g, all, ..) = shown(b, v);
        Some(with_zones(b, (g + 1) % GENS, &all))
    }),
    button!(5, "reset_zones", "RESET", "One zone with one breakpoint again", |b, v| {
        let g = v[E_GEN] as usize;
        chosen(&with_zones(b, g, &[]), 0, 0)
    }),
    button!(6, "copy_to_points", "COPY TO ALL", "Give every breakpoint of the zone what is shown of this one", |b, v| {
        let (g, mut all, z, p) = shown(b, v);
        // The answers to velocity and the filter are the zone's already.
        let kind = Some(v[E_KIND] as usize).filter(|k| *k < 3)?;
        let row = all[z].points[p].rows[kind];
        all[z].points.iter_mut().for_each(|p| p.rows[kind] = row);
        chosen(&with_zones(b, g, &all), z, p)
    }),
];

fn looped(raw: &[u8], v: &[i32], start: bool) -> Option<Vec<u8>> {
    let (g, mut all, z, p) = shown(raw, v);
    let around = &mut all[z].around;
    *around = if start { (p, around.1.max(p)) } else { (around.0.min(p), p) };
    Some(with_zones(raw, g, &all))
}

/// Near enough to a marker to take it.
const NEAR: f32 = 0.012;

fn draw_zones(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], _: Option<(f32, f32)>) {
    let (lemon, dim) = (os_theme::design::lemon::MAIN, os_theme::Color::rgb(0xffffff).with_alpha(70));
    let (_, all, chosen, _) = shown(raw, v);
    let at = |k: u8| r.x + r.w * f32::from(k) / 128.0;
    for k in (0..128u8).filter(|k| [1, 3, 6, 8, 10].contains(&(k % 12))) {
        c.fill_rect(Rect::span(at(k), at(k + 1), r.y, r.y + r.h), dim.with_alpha(12));
    }
    for (n, z) in all.iter().enumerate() {
        let (x0, x1) = (at(z.from), all.get(n + 1).map_or(r.x + r.w, |z| at(z.from)));
        let y = r.y + r.h * (1.0 - z.volume);
        let col = if n == chosen { lemon } else { dim };
        c.fill_rect(Rect::span(x0 + 1.0, x1, y, r.y + r.h), col.with_alpha(if n == chosen { 60 } else { 30 }));
        c.fill_rect(Rect::span(x0 + 1.0, x1, y, (y + 2.0).min(r.y + r.h)), col);
        c.fill_rect(Rect::span(x0, x0 + 6.0, (y - 3.0).max(r.y), (y + 4.0).min(r.y + r.h)), col);
    }
}

fn edit_zones(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let (g, mut all, _, _) = shown(raw, v);
    let key = (s.to.0 * 128.0).clamp(0.0, 127.0) as u8;
    if s.first {
        let marker = (0..all.len()).find(|&z| (f32::from(all[z].from) / 128.0 - s.to.0 + 0.004).abs() < NEAR);
        let inside = all.iter().rposition(|z| z.from <= key).unwrap_or(0);
        s.held = usize::MAX;
        return match (s.right, marker) {
            // The lowest zone stays.
            (true, Some(z)) if z > 0 => {
                all.remove(z);
                chosen(&with_zones(raw, g, &all), z - 1, 0)
            }
            (true, None) if all.len() < ZONES => {
                let mut new = all[inside].clone();
                new.from = key;
                all.insert(inside + 1, new);
                chosen(&with_zones(raw, g, &all), inside + 1, 0)
            }
            (false, Some(z)) => {
                s.held = z;
                chosen(raw, z, 0)
            }
            (false, None) => chosen(raw, inside, 0),
            _ => None,
        };
    }
    let z = s.held;
    if z >= all.len() {
        return None;
    }
    if z > 0 {
        let top = all.get(z + 1).map_or(127, |n| n.from.saturating_sub(1));
        all[z].from = key.clamp((all[z - 1].from + 1).min(top), top);
    }
    all[z].volume = s.to.1.clamp(0.0, 1.0);
    Some(with_zones(raw, g, &all))
}

fn draw_points(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], _: Option<(f32, f32)>) {
    let (lemon, white) = (os_theme::design::lemon::MAIN, os_theme::Color::rgb(0xffffff));
    let (_, all, z, p) = shown(raw, v);
    let zone = &all[z];
    let place = |p: &Point| (r.x + r.w * drawn::ruler(p.t), r.y + r.h * (1.0 - p.volume));
    let bottom = r.y + r.h;
    for t in [0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 7.0, 10.0, 15.0] {
        let x = r.x + r.w * drawn::ruler(t);
        c.fill_rect(Rect::span(x, x + 1.0, r.y, bottom), white.with_alpha(if t == 1.0 || t == 10.0 { 40 } else { 18 }));
    }
    let (a, b) = (place(&zone.points[zone.around.0]).0, place(&zone.points[zone.around.1]).0);
    c.fill_rect(Rect::span(a, b.max(a + 2.0), r.y, bottom), lemon.with_alpha(28));
    for pair in zone.points.windows(2) {
        let ((x0, y0), (x1, y1)) = (place(&pair[0]), place(&pair[1]));
        c.line(x0, y0, x1, y1, 1.5, white.with_alpha(150));
    }
    let (x, y) = place(&zone.points[zone.points.len() - 1]);
    c.line(x, y, r.x + r.w, y, 1.5, white.with_alpha(60));
    for (n, point) in zone.points.iter().enumerate() {
        let (x, y) = place(point);
        let col = if n == p { lemon } else { white.with_alpha(190) };
        let (y0, y1) = ((y - 4.0).max(r.y), (y + 4.0).min(bottom));
        c.fill_rect(Rect::span((x - 4.0).max(r.x), (x + 4.0).min(r.x + r.w), y0, y1), col);
    }
}

fn edit_points(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let (g, mut all, z, _) = shown(raw, v);
    let zone = &mut all[z];
    if s.first {
        s.held = usize::MAX;
        let marker = (0..zone.points.len()).find(|&p| {
            let point = &zone.points[p];
            (drawn::ruler(point.t) - s.to.0).abs() < NEAR && (point.volume - s.to.1).abs() < 0.12
        });
        let before = zone.points.iter().rposition(|p| drawn::ruler(p.t) <= s.to.0).unwrap_or(0);
        return match (s.right, marker) {
            (true, Some(p)) if zone.points.len() > 1 => {
                zone.points.remove(p);
                let last = zone.points.len() - 1;
                let shift = |k: usize| if k > p { k - 1 } else { k }.min(last);
                zone.around = (shift(zone.around.0), shift(zone.around.1));
                chosen(&with_zones(raw, g, &all), z, p.saturating_sub(1))
            }
            (true, None) if zone.points.len() < POINTS => {
                let (a, b) = (&zone.points[before], zone.points.get(before + 1).unwrap_or(&zone.points[before]));
                let mut new = Point::between(a, b, drawn::time(s.to.0).max(a.t + 0.001));
                new.volume = s.to.1.clamp(0.0, 1.0);
                zone.points.insert(before + 1, new);
                let shift = |k: usize| if k > before { k + 1 } else { k };
                zone.around = (shift(zone.around.0), shift(zone.around.1));
                chosen(&with_zones(raw, g, &all), z, before + 1)
            }
            (false, Some(p)) => {
                s.held = p;
                chosen(raw, z, p)
            }
            (false, None) => chosen(raw, z, before),
            _ => None,
        };
    }
    let p = s.held;
    if p >= zone.points.len() {
        return None;
    }
    let from = if p == 0 { 0.0 } else { zone.points[p - 1].t + 0.001 };
    let to = zone.points.get(p + 1).map_or(drawn::LONGEST, |n| n.t - 0.001);
    zone.points[p].t = if p == 0 { 0.0 } else { drawn::time(s.to.0).max(from).min(to.max(from)) };
    zone.points[p].volume = s.to.1.clamp(0.0, 1.0);
    Some(with_zones(raw, g, &all))
}

fn draw_partials(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let (lemon, white) = (os_theme::design::lemon::MAIN, os_theme::Color::rgb(0xffffff));
    let (_, all, z, p) = shown(raw, v);
    let kind = v[E_KIND] as usize;
    let mut zone = all[z].clone();
    let row = zone.row(p, kind);
    let w = r.w / WIDE as f32;
    let over = mouse.map(|m| (m.0 * WIDE as f32) as usize);
    let height = |x: u8| r.y + r.h * (1.0 - f32::from(x) / f32::from(drawn::TOP));
    let zero = height(Zone::REST[kind]);
    c.fill_rect(Rect::span(r.x, r.x + r.w, zero - 0.5, zero + 0.5), white.with_alpha(50));
    for (k, &x) in row.iter().enumerate() {
        let left = r.x + k as f32 * w;
        if k % 8 == 7 {
            c.fill_rect(Rect::span(left, left + w, r.y, r.y + r.h), white.with_alpha(10));
        }
        let y = height(x);
        let col = if over == Some(k) { lemon } else { lemon.with_alpha(190) };
        c.fill_rect(Rect::span(left + 0.5, left + w - 0.5, y.min(zero) - 0.5, y.max(zero) + 0.5), col);
    }
}

fn edit_partials(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let (g, mut all, z, p) = shown(raw, v);
    let (kind, tool) = (v[E_KIND] as usize, v[E_TOOL]);
    let place = |x: f32| ((x * WIDE as f32).max(0.0) as usize).min(WIDE - 1);
    let row = all[z].row(p, kind);
    let step = |y: f32| (y.clamp(0.0, 1.0) * f32::from(drawn::TOP)).round() as u8;
    let (a, b) = (place(s.from.0), place(s.to.0));
    // Every partial the pointer passed, on the line it passed along.
    for k in a.min(b)..=a.max(b) {
        let f = if a == b { 1.0 } else { (k as f32 - a as f32) / (b as f32 - a as f32) };
        let x = if s.right { Zone::REST[kind] } else { step(s.from.1 + (s.to.1 - s.from.1) * f) };
        if let Some(reach) = (tool as usize).checked_sub(7).map(|t| REACH[t]) {
            // A bell around it goes up or down as far as it does.
            let by = f32::from(x) - f32::from(row[k]);
            for (m, y) in row.iter_mut().enumerate() {
                let away = (m as f32 - k as f32) / reach;
                *y = (f32::from(*y) + by * (-away * away).exp()).round().clamp(0.0, f32::from(drawn::TOP)) as u8;
            }
        }
        row[k] = x;
        let every = |of: usize| (k + 1) % of == 0;
        let near = |m: usize| match tool {
            1 => !every(2) && m % 2 == 1,
            2 => every(2) && m % 2 == 0,
            3..=5 => every(tool as usize) && m % tool as usize == 0,
            6 => true,
            _ => false,
        };
        (0..WIDE).filter(|m| near(m + 1)).for_each(|m| row[m] = x);
    }
    Some(with_zones(raw, g, &all))
}

/// A generator's sound: snapshots of its partials, and what stays the same through all of them.
struct Spectrum {
    /// Seconds from the start, rising.
    times: Vec<f32>,
    /// How much velocity takes from each partial.
    velocity: [f32; WIDE],
    levels: Vec<[f32; WIDE]>,
    /// Semitones, and -1..1; one row for all the snapshots, or one for each.
    detune: Vec<[f32; WIDE]>,
    pan: Vec<[f32; WIDE]>,
    /// Where the loop starts and ends.
    around: (f32, f32),
}

/// A place in a spectrum of `peaks` (partial, width, level).
fn bumps(peaks: &[(f32, f32, f32)], k: f32) -> f32 {
    peaks.iter().map(|&(at, wide, level)| level * (-((k - at) / wide).powi(2)).exp()).sum()
}

fn built(which: usize) -> Spectrum {
    let saw = |k: f32| 1.0 / k;
    let odd = |k: f32| if k as usize % 2 == 1 { 1.0 / k } else { 0.0 };
    fn soft(k: f32, tilt: f32) -> f32 {
        k.powf(-tilt)
    }
    // Mouths: resonances in Hz over a note of 220.
    let voice = |f: [f32; 3], k: f32| {
        soft(k, 1.2)
            * (0.05 + bumps(&[(f[0] / 220.0, 0.8, 1.0), (f[1] / 220.0, 0.9, 0.7), (f[2] / 220.0, 1.6, 0.4)], k))
            * 1.6
    };
    type Shot = (f32, Box<dyn Fn(f32) -> f32>);
    let shots: Vec<Shot> = match which {
        0 => vec![(0.0, Box::new(|k| if k == 1.0 { 1.0 } else { 0.0 }))],
        1 => vec![(0.0, Box::new(saw))],
        2 => vec![(0.0, Box::new(odd))],
        3 => vec![(0.0, Box::new(|k| (std::f32::consts::PI * k * 0.18).sin().abs() * 1.6 / k))],
        4 => vec![(
            0.0,
            Box::new(|k| match k as usize {
                1 => 0.7,
                2 => 0.55,
                3 => 0.4,
                4 => 0.35,
                6 => 0.25,
                8 => 0.22,
                10 => 0.1,
                12 => 0.1,
                16 => 0.08,
                _ => 0.0,
            }),
        )],
        5 => vec![
            (0.0, Box::new(move |k| soft(k, 2.6))),
            (1.5, Box::new(move |k| soft(k, 1.7))),
            (4.0, Box::new(move |k| soft(k, 2.1))),
            (7.0, Box::new(move |k| soft(k, 1.7))),
        ],
        6 => vec![
            (0.0, Box::new(move |k| soft(k, 1.6))),
            (2.0, Box::new(move |k| soft(k, 0.95) * 0.8)),
            (5.0, Box::new(move |k| soft(k, 1.3))),
        ],
        7 => vec![
            (0.0, Box::new(move |k| 0.2 * soft(k, 2.5))),
            (0.07, Box::new(move |k| soft(k, 0.8) * 0.8)),
            (0.3, Box::new(move |k| soft(k, 1.1))),
            (2.0, Box::new(move |k| soft(k, 1.4))),
        ],
        8 => vec![
            (0.0, Box::new(move |k| 0.3 * soft(k, 1.4))),
            (0.15, Box::new(move |k| soft(k, 0.9) * (0.6 + 0.4 * (k * 1.7).sin()))),
            (1.2, Box::new(move |k| soft(k, 1.0) * (0.6 + 0.4 * (k * 2.1).sin()))),
            (2.4, Box::new(move |k| soft(k, 0.95) * (0.6 + 0.4 * (k * 1.7).cos()))),
        ],
        9 => vec![
            (0.0, Box::new(move |k| 0.5 * odd(k))),
            (0.08, Box::new(move |k| odd(k) * 1.1 + 0.12 * soft(k, 1.0) + bumps(&[(7.0, 2.0, 0.15)], k))),
        ],
        10 => vec![
            (0.0, Box::new(move |k| soft(k, 2.0))),
            (
                0.12,
                Box::new(|k| match k as usize {
                    1 => 1.0,
                    2 => 0.35,
                    3 => 0.12,
                    4 => 0.04,
                    _ => 0.0,
                }),
            ),
        ],
        11 => vec![(0.0, Box::new(move |k| voice([700.0, 1150.0, 2600.0], k)))],
        12 => vec![(0.0, Box::new(move |k| voice([320.0, 800.0, 2300.0], k)))],
        13 => vec![
            (0.0, Box::new(move |k| voice([700.0, 1150.0, 2600.0], k))),
            (0.6, Box::new(move |k| voice([530.0, 1850.0, 2500.0], k))),
            (1.2, Box::new(move |k| voice([280.0, 2250.0, 2900.0], k))),
            (1.8, Box::new(move |k| voice([450.0, 800.0, 2600.0], k))),
            (2.4, Box::new(move |k| voice([700.0, 1150.0, 2600.0], k))),
        ],
        14 => (0..9)
            .map(|n| {
                (
                    n as f32 * 0.4,
                    Box::new(move |k: f32| {
                        0.35 * soft(k, 1.3) + bumps(&[(1.5f32.powi(n) + 1.0, 1.0 + 0.35 * 1.5f32.powi(n), 0.6)], k)
                    }) as Box<dyn Fn(f32) -> f32>,
                )
            })
            .collect(),
        // Struck ones: each partial dies at its own pace.
        15..=19 => {
            let plan: (fn(f32) -> f32, fn(f32) -> f32) = match which {
                15 => (
                    |k| if [1.0, 2.0, 3.0, 5.0, 8.0, 11.0, 15.0].contains(&k) { 0.7 / k.powf(0.35) } else { 0.0 },
                    |k| 0.35 + 0.25 * k,
                ),
                16 => (|k| if [1.0, 3.0, 6.0, 10.0].contains(&k) { 1.0 / k.powf(0.5) } else { 0.0 }, |k| 0.6 + 0.5 * k),
                17 => (|k| if [1.0, 4.0, 10.0].contains(&k) { 1.0 / k.powf(0.7) } else { 0.0 }, |k| 2.5 + 2.0 * k),
                18 => {
                    (|k| 1.1 / k.powf(1.1) * (std::f32::consts::PI * k / 8.0).sin().abs().max(0.05), |k| 0.4 + 0.22 * k)
                }
                _ => (|k| 0.45 / k.powf(0.25) * if k < 40.0 { 1.0 } else { 0.0 }, |k| 0.8 + 0.12 * k),
            };
            [0.0f32, 0.02, 0.05, 0.1, 0.2, 0.4, 0.8, 1.6, 3.2, 6.4, 12.0]
                .into_iter()
                .map(|t| (t, Box::new(move |k: f32| (plan.0)(k) * (-t * (plan.1)(k)).exp()) as Box<dyn Fn(f32) -> f32>))
                .collect()
        }
        _ => vec![(0.0, Box::new(|_| 0.0))],
    };
    let mut detune = [0.0f32; WIDE];
    let mut pan = [0.0f32; WIDE];
    for (i, (d, p)) in detune.iter_mut().zip(&mut pan).enumerate() {
        let k = (i + 1) as f32;
        *p = if i == 0 { 0.0 } else { (k * 2.4).sin() * 0.8 };
        *d = match which {
            // Bells and metal ring off the row of whole multiples.
            15 => 12.0 * ((k + 0.04 * k.powf(1.6) * (k * 1.3).sin()) / k).log2(),
            16 => 12.0 * (1.0 + 0.02 * (k - 1.0).sqrt()).log2(),
            19 => 0.9 * (k * 5.7).sin() * (k - 1.0).min(1.0),
            18 => 12.0 * (1.0 + 0.0004 * k * k).sqrt().log2(),
            _ => 0.0,
        };
    }
    let times: Vec<f32> = shots.iter().map(|s| s.0).collect();
    let mut levels: Vec<[f32; WIDE]> =
        shots.iter().map(|s| std::array::from_fn(|i| (s.1)((i + 1) as f32).max(0.0))).collect();
    // The same loudness for all.
    let most = levels.iter().map(|l| l.iter().map(|x| x * x).sum::<f32>().sqrt()).fold(1e-6, f32::max);
    levels.iter_mut().flatten().for_each(|x| *x /= most);
    let end = times[times.len() - 1];
    let from = if (15..=19).contains(&which) {
        0.1
    } else if times.len() > 3 {
        times[1]
    } else {
        0.0
    };
    Spectrum {
        around: (from.min(end), end),
        times,
        levels,
        detune: vec![detune],
        pan: vec![pan],
        velocity: [0.0; WIDE],
    }
}

static BUILT: LazyLock<Vec<Spectrum>> = LazyLock::new(|| (0..SPECTRA.len()).map(built).collect());

impl Spectrum {
    fn at(&self, t: f32, level: &mut [f32; WIDE], detune: &mut [f32; WIDE], pan: &mut [f32; WIDE]) {
        let last = self.times.len() - 1;
        let j = self.times.partition_point(|x| *x <= t).clamp(1, last.max(1));
        let (i, j) = if last == 0 { (0, 0) } else { (j - 1, j) };
        let f = if i == j { 0.0 } else { ((t - self.times[i]) / (self.times[j] - self.times[i])).clamp(0.0, 1.0) };
        for (rows, to) in [(&self.levels, level), (&self.detune, detune), (&self.pan, pan)] {
            let (a, b) = if rows.len() > 1 { (&rows[i], &rows[j]) } else { (&rows[0], &rows[0]) };
            for ((to, a), b) in to.iter_mut().zip(a).zip(b) {
                *to = a + (b - a) * f;
            }
        }
    }
}

/// Where `t` seconds of playing are in something with a loop between `a` and `b`.
fn round(t: f32, kind: i32, (a, b): (f32, f32)) -> f32 {
    let span = b - a;
    if kind == 0 || t < b || span <= 0.0 {
        // Without a loop, or with one of no length, the last place holds.
        return if kind == 0 { t } else { t.min(b) };
    }
    let over = t - b;
    match kind {
        1 => a + over.rem_euclid(span),
        2 => b - over.rem_euclid(span),
        _ => {
            let x = over.rem_euclid(2.0 * span);
            if x < span { b - x } else { a + x - span }
        }
    }
}

type Banks = [Bank<WIDE>; GENS];

/// What the text holds: the file, and the generators' zones with the keys they start at.
pub struct Loaded {
    file: Option<Partials>,
    zones: [Vec<(u8, Spectrum)>; GENS],
    /// What sounds in place of the noise, and its rate.
    hiss: Option<(Vec<f32>, Vec<f32>, f32)>,
}

pub struct Synth {
    banks: Vec<(Banks, u64)>,
    bank: Option<Arc<Loaded>>,
    noise: Noise,
    chorus: Chorus,
    echoes: Echoes,
    hall: Hall,
    eq: Graphic,
}

pub struct Voice {
    bank: usize,
    amp: Env,
    env: [Env; 4],
    /// The generators' times, the path's, and the voice's own.
    at: [f32; GENS],
    path: f32,
    t: f32,
    filter: [Ladder; 2],
    /// Where the noise's sample is, frames.
    hiss: f64,
    pwm: [f32; GENS],
}

const MOST: usize = 34;

impl Sound for Synth {
    type Voice = Voice;
    type Bank = Loaded;
    const PLAYS_ON: bool = true;

    fn new(rate: f32) -> Synth {
        LazyLock::force(&BUILT);
        Synth {
            banks: (0..MOST).map(|_| (std::array::from_fn(|_| Bank::new()), 0)).collect(),
            bank: None,
            noise: Noise::new(71),
            chorus: Chorus::new(rate),
            echoes: Echoes::new(rate),
            hall: Hall::new(rate),
            eq: Graphic::default(),
        }
    }

    fn load(text: &str) -> Option<Loaded> {
        let spectra = |g: usize| zones(text, g).iter().map(|z| (z.from, z.spectrum())).collect();
        let hiss = Some(state::piece(text, HISS_FILE))
            .filter(|p| !p.is_empty())
            .and_then(|p| os_engine::sample::load_shared(std::path::Path::new(p)).ok())
            .map(|s| {
                let (l, r) = s.to_stereo_f32();
                (l.to_vec(), r.to_vec(), s.rate as f32)
            })
            .filter(|h| h.0.len() > 1);
        Some(Loaded { file: Partials::load(state::piece(text, ""), WIDE), zones: std::array::from_fn(spectra), hiss })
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

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        let bank = (0..MOST).min_by_key(|&k| self.banks[k].1).unwrap_or(0);
        let (banks, seen) = &mut self.banks[bank];
        *seen = c.time + 1;
        for b in banks.iter_mut() {
            // The generators start in phase, so that mixing them morphs instead of beating; partials are spread out
            // among themselves to keep the peaks down.
            (0..WIDE).for_each(|k| b.place(k, 0.5 * ((k * k) as f32 / WIDE as f32).fract()));
        }
        Voice {
            bank,
            amp: Env::default(),
            env: Default::default(),
            at: [0.0; GENS],
            path: 0.0,
            t: 0.0,
            filter: Default::default(),
            hiss: 0.0,
            pwm: std::array::from_fn(|g| {
                let at = g * GEN;
                if c.on(at + PWM_FREE) { (c.now() * super::lfo_hz(c.v[at + PWM_RATE])).fract() as f32 } else { 0.0 }
            }),
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            v.env.iter_mut().chain([&mut v.amp]).for_each(Env::retrigger);
            (v.at, v.path, v.t, v.hiss) = ([0.0; GENS], 0.0, 0.0, 0.0);
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.env.iter_mut().chain([&mut v.amp]).for_each(Env::release);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        let past = len as f32 * dt;
        for (k, e) in v.env.iter_mut().enumerate() {
            let a = adsr(c, EGS + 4 * k);
            for _ in 0..len {
                e.step(&a, dt);
            }
        }
        let key = (n.pitch - 60.0) / 60.0;
        let sources = [
            0.0,
            c.wheel,
            c.pitch,
            n.velocity,
            key,
            v.env[0].level(),
            v.env[1].level(),
            v.env[2].level(),
            v.env[3].level(),
        ];
        let mut add = [0.0f32; TARGETS.len()];
        for k in (ROUTES..E_GEN).step_by(3) {
            add[c.v[k + 2] as usize] += sources[c.v[k] as usize] * c.n(k + 1);
        }
        // A rate knob spans eight times slower to eight times faster.
        let pace = |at: usize, more: f32, sync: bool| {
            let x = c.n(at) + more + 2.0 * c.n(at + 1) * key + c.n(at + 2) * (2.0 * n.velocity - 1.0);
            past * 8f32.powf(x) * if sync { c.tempo / 60.0 } else { 1.0 }
        };

        // Where the path is, and what each corner gives.
        let places: [(f32, f32); 4] = std::array::from_fn(|k| (c.n(PATH + 2 * k), c.n(PATH + 2 * k + 1)));
        let spans: [f32; 3] = std::array::from_fn(|k| c.secs(TIMES + k).max(1e-3));
        let whole: f32 = spans.iter().sum();
        let mut left = round(v.path, c.v[P_LOOP], (0.0, whole)).min(whole);
        v.path += pace(P_RATE, add[11], c.on(P_SYNC));
        let mut leg = 0;
        while leg < 2 && left > spans[leg] {
            left -= spans[leg];
            leg += 1;
        }
        let f = (left / spans[leg]).clamp(0.0, 1.0);
        let ((x0, y0), (x1, y1)) = (places[leg], places[leg + 1]);
        let x = (x0 + (x1 - x0) * f + add[1]).clamp(0.0, 1.0);
        let y = (y0 + (y1 - y0) * f + add[2]).clamp(0.0, 1.0);
        let corners = [(1.0 - x) * y, x * y, (1.0 - x) * (1.0 - y), x * (1.0 - y)];

        let pitch = n.pitch + c.v[TRANSPOSE] as f32 + c.v[FINE] as f32 / 100.0 + 24.0 * add[14];
        let hz = key_hz(pitch);
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        let (banks, seen) = &mut self.banks[v.bank];
        *seen = c.time + 1;
        for g in 0..GENS {
            let at = g * GEN;
            let which = c.v[at + SPECTRUM] as usize;
            let kind = if c.on(at + RELEASE) && !n.on { 0 } else { c.v[at + LOOP] };
            let bank = self.bank.as_deref();
            let own = bank.filter(|_| which == DRAWN).and_then(|b| b.zones[g].iter().rfind(|z| z.0 <= n.key));
            let spectrum = own.map_or(&BUILT[which], |z| &z.1);
            let file = bank.and_then(|b| b.file.as_ref()).filter(|_| which == FILE);
            let around = file.map_or(spectrum.around, |f| (0.25 * f.seconds(), 0.75 * f.seconds()));
            let t = round(v.at[g], kind, around);
            if kind == 0 && c.v[at + LOOP] != 0 && !n.on {
                // Out of the loop from where it was.
                v.at[g] = t;
            }
            let t = if kind == 0 && c.v[at + LOOP] != 0 { v.at[g].min(around.1.max(t)) } else { t };
            v.at[g] += pace(at + RATE, add[7 + g], c.on(at + SYNC));
            let weight =
                corners[g] * (c.n(at + MIX) + add[3 + g]).clamp(0.0, 1.0) * if c.on(at + MUTE) { 0.0 } else { 0.62 };
            let (mut level, mut cents, mut place) = ([0.0f32; WIDE], [0.0f32; WIDE], [0.0f32; WIDE]);
            let mut bend = 1.0;
            spectrum.at(t, &mut level, &mut cents, &mut place);
            if let Some(f) = file {
                // Louder by the root of what a row of partials adds up to.
                bend = f.at(t, &mut level);
                level.iter_mut().for_each(|x| *x *= 0.7);
            }
            level.iter_mut().zip(&spectrum.velocity).for_each(|(x, s)| *x *= 1.0 - s * (1.0 - n.velocity));
            // Two voices a moment apart cancel some partials and not others.
            let mode = c.v[at + PWM];
            if mode > 0 {
                let swing = (std::f32::consts::TAU * v.pwm[g]).sin();
                let apart = 0.02 + 0.46 * (c.n(at + PWM_PHASE) + 0.5 + 0.5 * swing) * 0.5;
                for (k, x) in level.iter_mut().enumerate() {
                    let p = std::f32::consts::PI * apart * (k + 1) as f32;
                    *x *= if mode == 1 { p.cos().abs() } else { p.sin().abs() * 1.4 };
                }
            }
            v.pwm[g] = (v.pwm[g] + super::lfo_hz(c.v[at + PWM_RATE]) as f32 * past).fract();
            let (detune, wide, pan) = (c.n(at + DETUNE), c.n(at + PANNING), c.n(at + PAN));
            let step = hz * bend * dt;
            let bent = cents.iter().any(|d| *d != 0.0) && detune > 0.0;
            let turn: [f32; WIDE] = std::array::from_fn(|k| {
                step * (k + 1) as f32 * if bent { crate::parts::semitones(cents[k] * detune) } else { 1.0 }
            });
            let (mut gl, mut gr) = ([0.0f32; WIDE], [0.0f32; WIDE]);
            for k in 0..WIDE {
                // Close enough to equal power, without a sine for each.
                let p = (pan + wide * place[k]).clamp(-1.0, 1.0);
                (gl[k], gr[k]) = (
                    level[k] * weight * (1.0 - p * (0.55 + 0.45 * p.abs())).min(1.25),
                    level[k] * weight * (1.0 + p * (0.55 + 0.45 * p.abs())).min(1.25),
                );
            }
            banks[g].run(WIDE, &turn, &gl, &gr, &mut a[..len], &mut b[..len]);
        }

        let mix = (c.n(H_MIX) + add[12]).clamp(0.0, 1.0);
        if mix > 0.0 {
            let away = 6.0 * add[13] + c.n(H_KEY) * (pitch - 60.0) / 12.0;
            let rung = Rung::new(c.hz(H_CUT) * 2f32.powf(away), c.n(H_RES), c.rate);
            let pass = [None, Some(Pass::Low24), Some(Pass::Band), Some(Pass::High)][c.v[H_FILTER] as usize];
            let feel = 1.0 - c.n(H_VEL) * (1.0 - n.velocity);
            let fall = c.secs(H_DECAY).max(1e-3);
            let (pl, pr) = sides(c.n(H_PAN));
            let sample = self.bank.as_deref().and_then(|b| b.hiss.as_ref());
            for i in 0..len {
                let e = c.n(H_LEVEL) + (1.0 - c.n(H_LEVEL)) * (-3.0 * (v.t + i as f32 * dt) / fall).exp();
                let mut z = match sample {
                    Some((l, r, rate)) => {
                        let end = l.len() as f32 - 1.0;
                        let at = round(v.hiss as f32, c.v[N_LOOP], (0.0, end));
                        v.hiss += f64::from(rate * dt) * f64::from(c.n(N_RATIO));
                        let read = |x: &[f32]| {
                            let i = at.max(0.0) as usize;
                            let (a, b) = (x.get(i).copied().unwrap_or(0.0), x.get(i + 1).copied().unwrap_or(0.0));
                            a + (b - a) * at.max(0.0).fract()
                        };
                        let z = [read(l), read(r)];
                        if c.on(N_MONO) { [0.5 * (z[0] + z[1]); 2] } else { z }
                    }
                    None => [self.noise.next() * 0.5; 2],
                };
                if let Some(p) = pass {
                    for (z, f) in z.iter_mut().zip(&mut v.filter) {
                        *z = f.step(*z, &rung, p);
                    }
                }
                a[i] += z[0] * e * mix * feel * pl;
                b[i] += z[1] * e * mix * feel * pr;
            }
        }
        v.t += past;
        let amp = adsr(c, M_ATT);
        let gain = 0.75 * (c.n(LEVEL) + add[15]).clamp(0.0, 1.0) * (1.0 - c.n(CURVE) * (1.0 - n.velocity));
        let (pl, pr) = sides(add[16]);
        for i in 0..len {
            let g = v.amp.step(&amp, dt) * gain;
            l[i] += a[i] * g * pl;
            r[i] += b[i] * g * pr;
        }
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let d = c.n(DRIVE);
        if d > 0.0 {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x = drive(*x, d);
            }
        }
        if c.on(CHORUS) {
            self.chorus.run(l, r, super::lfo_hz(c.v[CHORUS + 2]) as f32, c.n(CHORUS + 1), c.n(CHORUS + 3));
        }
        if c.on(DELAY) {
            let t = echo(c.v[DELAY + 1]) as f32;
            let side = c.n(DELAY + 2);
            // The side that answers first waits half as long as the other.
            let time = if side < 0.0 { [t * (1.0 + 0.5 * side), t] } else { [t, t * (1.0 - 0.5 * side)] };
            self.echoes.run(
                l,
                r,
                &Echoing {
                    time,
                    feedback: c.n(DELAY + 3),
                    depth: c.n(DELAY + 4),
                    low_cut: 40.0,
                    high_cut: 10000.0,
                    mix: c.n(DELAY + 5),
                    cross: side != 0.0,
                },
            );
        }
        if c.on(REVERB) {
            let (high, mix) = (c.hz(REVERB + 2), c.n(REVERB + 3));
            self.hall.run(l, r, room_time(c.v[REVERB + 1]) as f32, 1.3, high, high * 0.6, 1.0 - 0.5 * mix, mix);
        }
        if c.on(EQ) {
            self.eq.run(l, r, std::array::from_fn(|k| 12.0 * c.n(EQ + 1 + k)), c.rate);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let echoes = if c.on(DELAY) {
            echo(c.v[DELAY + 1]) as f32 * (2.0 + 6.9 / (1.02 - c.n(DELAY + 3))).min(60.0)
        } else {
            0.05
        };
        echoes + if c.on(REVERB) { room_time(c.v[REVERB + 1]) as f32 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echoes.clear();
        self.hall.clear();
        self.eq.clear();
        self.banks.iter_mut().for_each(|b| b.1 = 0);
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(
    Morph,
    Synth,
    PAGE,
    defs(),
    "lemon-morph",
    b"LemonStudioMorph",
    [Synthesizer],
    &["Morphine", "Morphine_x64"],
    const WAS: &'static [usize] = &[N_RATIO, E_GEN];,
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        let kind = patch_of(words);
        suit(kind, v, M_ATT);
        let (a, b) = match kind {
            Patch::Bass => (1, 2),
            Patch::Pad => (5, 6),
            Patch::Lead => (1, 7),
            Patch::Pluck => (15, 17),
            Patch::Keys => (18, 4),
            Patch::Unknown => return,
        };
        (v[SPECTRUM], v[GEN + SPECTRUM]) = (a, b);
    }
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    #[test]
    fn every_setting_counts() {
        let on = [
            ("path1_x", 500),
            ("path1_y", 500),
            ("path1_time", 200),
            ("path2_time", 200),
            ("path3_time", 200),
            ("a_loop", 1),
            ("a_rate", 900),
            ("b_spectrum", 13),
            ("b_rate", 900),
            ("b_loop", 1),
            ("c_rate", 900),
            ("c_loop", 1),
            ("d_rate", 1000),
            ("d_loop", 1),
            ("path_loop", 1),
            ("a_pwm", 1),
            ("b_pwm", 2),
            ("c_pwm", 1),
            ("d_pwm", 1),
            ("d_spectrum", 14),
            ("c_spectrum", 15),
            ("noise_mix", 300),
            ("amp_sustain", 700),
            ("glide", 300),
            ("chorus_on", 1),
            ("delay_on", 1),
            ("eq_on", 1),
            ("eq2", 200),
            ("route1_dest", 11),
            ("route2_source", 5),
            ("route2_amount", 200),
            ("route2_dest", 2),
            ("route3_source", 6),
            ("route3_amount", 200),
            ("route3_dest", 12),
            ("route4_source", 7),
            ("route4_amount", 200),
            ("route4_dest", 14),
            ("route5_source", 8),
            ("route5_amount", 200),
            ("route5_dest", 16),
            ("route6_source", 3),
            ("route6_amount", 200),
            ("route6_dest", 3),
            ("route7_source", 3),
            ("route7_amount", 200),
            ("route7_dest", 8),
            ("route8_source", 3),
            ("route8_amount", 200),
            ("route8_dest", 13),
            ("route9_source", 4),
            ("route9_amount", 200),
            ("route9_dest", 5),
            ("route10_source", 1),
            ("route10_amount", 200),
            ("route10_dest", 6),
            ("route11_source", 1),
            ("route11_amount", 200),
            ("route11_dest", 7),
            ("route12_source", 3),
            ("route12_amount", -200),
            ("route12_dest", 15),
        ];
        // Seven of the spectra have partials off the row or a release to show.
        let silent = [
            "a_detune",
            "b_detune",
            "d_detune",
            "c_loop",
            "a_release_loop",
            "b_release_loop",
            "c_release_loop",
            "d_release_loop",
            "bend_range",
            "polyphony",
            "draw_generator",
            "draw_zone",
            "draw_point",
            "draw_kind",
            "draw_tool",
            "draw_model",
            // Heard with a sample only.
            "noise_ratio",
            "noise_loop",
            "noise_mono",
        ];
        check::every_setting_counts::<Morph>(&on, &silent, 1.0);
    }

    fn stroke(
        raw: &[u8],
        v: &mut [i32],
        f: fn(&[u8], &[i32], &mut Stroke) -> Option<Vec<u8>>,
        right: bool,
        path: &[(f32, f32)],
    ) -> Vec<u8> {
        let mut s = Stroke { from: path[0], to: path[0], first: true, right, held: 0, ..Default::default() };
        let mut raw = raw.to_vec();
        for &p in path {
            s.to = p;
            raw = f(&raw, v, &mut s).unwrap_or(raw);
            v[E_GEN..].copy_from_slice(&state::Block::read(&raw, COUNT).unwrap().values[E_GEN..]);
            (s.first, s.from) = (false, p);
        }
        raw
    }

    #[test]
    fn zones_and_breakpoints_are_drawn_and_heard() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        let raw = state::blank::<Morph>();
        // A second zone from key 64; the first has the saw's partials and the second only partial 3, which dies away.
        let raw = stroke(&raw, &mut v, edit_zones, true, &[(64.5 / 128.0, 0.5)]);
        assert_eq!((v[E_ZONE], v[E_POINT]), (1, 0));
        let clear = DRAWING.iter().find(|c| c.id() == "clear_point").copied();
        let Some(Control::Button { act, .. }) = clear else { panic!() };
        let raw = act(&raw, &v).unwrap();
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(2.5 / 128.0, 1.0)]);
        let raw = stroke(&raw, &mut v, edit_points, true, &[(drawn::ruler(1.0), 0.0)]);
        assert_eq!(v[E_POINT], 1);
        let raw = looped(&raw, &v, false).unwrap();
        let text = state::text(&raw, COUNT);
        let all = zones(text, 0);
        assert_eq!((all.len(), all[1].from, all[1].points.len(), all[1].around), (2, 64, 2, (0, 1)));
        assert_eq!(Zone::read(&all[1].write()).unwrap(), all[1]);
        assert_eq!(all[1].points[1].rows[0][2], drawn::TOP);
        let set = [
            ("a_spectrum", DRAWN as i32),
            ("b_mute", 1),
            ("c_mute", 1),
            ("d_mute", 1),
            ("path1_time", 1000),
            ("reverb_on", 0),
        ];
        let play = |key| check::play::<Morph>(&set, text, &[(key, 1.0, 0.0, 1.0)], 1.0, 0.0);
        let (low, high) = (play(57), play(69));
        assert!(low.tone(220.0, 0.1, 0.4) > 0.05 && low.tone(440.0, 0.1, 0.4) > 0.02);
        assert!(high.tone(1320.0, 0.1, 0.4) > 0.05 && high.tone(440.0, 0.1, 0.4) < 2e-3);
        assert!(high.rms(0.8, 0.9) < 0.4 * high.rms(0.1, 0.3));
        // The zone goes again at its start.
        let raw = stroke(&raw, &mut v, edit_zones, true, &[(64.2 / 128.0, 0.9)]);
        assert_eq!(zones(state::text(&raw, COUNT), 0).len(), 1);
    }

    /// What is shown of a breakpoint goes to the zone's others, the rest of them stays.
    #[test]
    fn a_breakpoint_is_copied_to_the_others() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        let raw = state::blank::<Morph>();
        let raw = stroke(&raw, &mut v, edit_points, true, &[(drawn::ruler(1.0), 0.5)]);
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(2.5 / 128.0, 1.0)]);
        v[E_KIND] = 1;
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(4.5 / 128.0, 1.0)]);
        v[E_KIND] = 0;
        let Some(Control::Button { act, .. }) = DRAWING.iter().find(|c| c.id() == "copy_to_points").copied() else { panic!() };
        let done = zones(state::text(&act(&raw, &v).unwrap(), COUNT), 0).remove(0);
        assert!(done.points.len() > 1);
        assert!(done.points.iter().all(|p| p.rows[0] == done.points[1].rows[0]) && done.points[0].rows[0][2] == drawn::TOP);
        assert_ne!(done.points[0].rows[1][4], done.points[1].rows[1][4]);
        v[E_KIND] = 4;
        assert!(act(&raw, &v).is_none());
    }

    #[test]
    fn a_drawn_copy_sounds_like_its_model() {
        for which in [6, 15] {
            let (s, built) = (Zone::of(0, 1.0, which).spectrum(), &BUILT[which]);
            assert_eq!(s.times.len(), built.times.len());
            for k in 0..WIDE {
                assert!((s.levels[0][k] - built.levels[0][k]).abs() < 0.02, "{which} {k}");
            }
        }
        assert!((neighbour(0, 1.0) - 12.0).abs() < 1e-4 && neighbour(3, -1.0) < 0.0);
    }

    #[test]
    fn a_tool_draws_its_partials_together() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        v[E_TOOL] = 2;
        let raw = state::blank::<Morph>();
        let raw = state::Block { values: v.clone(), ..state::Block::read(&raw, COUNT).unwrap() }.to_bytes();
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(3.5 / 128.0, 0.0)]);
        let row = zones(state::text(&raw, COUNT), 0)[0].points[0].rows[0];
        assert!(row.iter().skip(1).step_by(2).all(|x| *x == 0) && row[0] > 0 && row[2] > 0);
    }

    #[test]
    fn partials_answer_to_velocity_and_the_window() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        (v[E_KIND], v[E_TOOL]) = (3, 0);
        let block = state::Block::read(&state::blank::<Morph>(), COUNT).unwrap();
        let raw = state::Block { values: v.clone(), ..block }.to_bytes();
        // Velocity takes from the third partial, and the window shuts the fifth.
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(2.5 / 128.0, 1.0)]);
        v[E_KIND] = 4;
        let raw = drawn::with_values(&raw, COUNT, &[(E_KIND, 4)]).unwrap();
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(4.5 / 128.0, 0.0)]);
        let text = state::text(&raw, COUNT);
        let zone = &zones(text, 0)[0];
        assert_eq!((zone.velocity[2], zone.window[4], zone.window[5]), (drawn::TOP, 0, drawn::TOP));
        assert_eq!(Zone::read(&zone.write()).unwrap(), *zone);
        let set = [("a_spectrum", DRAWN as i32), ("b_mute", 1), ("c_mute", 1), ("d_mute", 1), ("path1_time", 1000)];
        let third = |velocity| {
            let h = check::play::<Morph>(&set, text, &[(57, velocity, 0.0, 0.6)], 0.6, 0.0);
            let [one, three, five] = [220.0, 660.0, 1100.0].map(|hz| h.tone(hz, 0.1, 0.5));
            assert!(five < 0.05 * one, "{five} {one}");
            three / one
        };
        let (soft, loud) = (third(0.25), third(1.0));
        assert!(soft < 0.4 * loud, "{soft} {loud}");
    }

    #[test]
    fn a_wide_tool_lifts_the_partials_around() {
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        v[E_TOOL] = 8;
        let block = state::Block::read(&state::blank::<Morph>(), COUNT).unwrap();
        let raw = state::Block { values: v.clone(), ..block }.to_bytes();
        let raw = stroke(&raw, &mut v, edit_partials, false, &[(60.5 / 128.0, 1.0)]);
        let row = zones(state::text(&raw, COUNT), 0)[0].points[0].rows[0];
        assert!(row[60] == drawn::TOP && row[57] > row[52] && row[52] > row[30] && row[63] > row[70], "{row:?}");
    }

    #[test]
    fn a_sample_takes_the_noises_place() {
        let tone = |hz: f32| (0..8820).map(move |i| 0.8 * (std::f32::consts::TAU * hz * i as f32 / 44100.0).sin());
        let file = check::wav(&tone(1000.0).collect::<Vec<_>>());
        let text = state::put_piece("", HISS_FILE, file.path().to_str().unwrap());
        let set = [
            ("a_mute", 1),
            ("b_mute", 1),
            ("c_mute", 1),
            ("d_mute", 1),
            ("noise_mix", 1000),
            ("noise_level", 1000),
            ("noise_filter", 0),
            ("reverb_on", 0),
        ];
        let play = |more: &[(&str, i32)], key| {
            check::play::<Morph>(&[&set[..], more].concat(), &text, &[(key, 1.0, 0.0, 0.9)], 0.9, 0.0)
        };
        // The same pitch on every key, once through; a loop goes on, and the ratio moves it.
        for key in [40, 70] {
            let h = play(&[], key);
            assert!(h.tone(1000.0, 0.02, 0.18) > 0.05 && h.rms(0.3, 0.8) < 1e-3);
        }
        let h = play(&[("noise_loop", 1), ("noise_ratio", 2000)], 60);
        assert!(h.tone(2000.0, 0.3, 0.8) > 0.05);
    }

    #[test]
    fn the_path_morphs_from_corner_to_corner() {
        // From a sine to a square, in a tenth of a second.
        let set = [
            ("a_spectrum", 0),
            ("b_spectrum", 2),
            ("b_panning", 0),
            ("path1_x", 0),
            ("path1_y", 1000),
            ("path2_x", 1000),
            ("path2_y", 1000),
            ("path3_x", 1000),
            ("path3_y", 1000),
            ("path4_x", 1000),
            ("path4_y", 1000),
            ("path1_time", 600),
            ("reverb_on", 0),
        ];
        let h = check::play::<Morph>(&set, "", &[(57, 0.8, 0.0, 4.0)], 4.0, 0.0);
        let third = |a: f32, b: f32| h.tone(660.0, a, b) / h.tone(220.0, a, b);
        assert!(
            third(0.0, 0.2) < 0.1 && (third(2.5, 3.5) - 1.0 / 3.0).abs() < 0.05,
            "{} {}",
            third(0.0, 0.2),
            third(2.5, 3.5)
        );
        assert_eq!(
            [
                round(5.0, 1, (1.0, 3.0)),
                round(3.5, 2, (1.0, 3.0)),
                round(3.5, 3, (1.0, 3.0)),
                round(9.0, 0, (1.0, 3.0))
            ],
            [1.0, 2.5, 2.5, 9.0]
        );
    }
}
