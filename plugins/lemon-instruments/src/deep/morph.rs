// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Morph: four generators, each a spectrum of 128 partials that moves from snapshot to snapshot, mixed by a path
//! over a square; a noise generator, four envelopes with a modulation matrix, and effects.
//!
//! It plays the channels of FL's Morphine, whose manual page its controls follow. A generator picks one of Lemon
//! Studio's spectra or the partials found in one audio file, named in the text line; drawing snapshots by hand, key
//! zones and noise samples are not here. The saved state's layout is not public: a file's bytes are kept, and only the
//! kind of patch is guessed from its name.

use std::sync::{Arc, LazyLock};

use super::partials::{Bank, Partials};
use super::{adsr, patch_of, room_time, sides, suit, Echoes, Echoing, Graphic, Hall, Ladder, Pass, Patch, Rung};
use crate::def::{line, made, sec, tab, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, key_hz, Chorus, Env, Noise};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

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
const COUNT: usize = ROUTES + 3 * 12;

const SPECTRA: [&str; 21] = [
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
];
const FILE: usize = SPECTRA.len() - 1;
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
        tab("MODULATION", "ENVELOPE 1", 1, 4),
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
    ],
    picture: None,
    text: Some(crate::def::Line {
        id: "file",
        heading: "SOUND FILE",
        show: |b| {
            let text = state::text(b, COUNT);
            let status = if text.is_empty() {
                "The path of an audio file: a generator set to File plays its partials".into()
            } else if std::path::Path::new(text).is_file() {
                "Played by the generators set to File".into()
            } else {
                "There is no such file".into()
            };
            (text.into(), status)
        },
        edit: |b, t| state::with_text(b, COUNT, t),
    }),
};

/// A generator's sound: snapshots of its partials, and what stays the same through all of them.
struct Spectrum {
    /// Seconds from the start, rising.
    times: Vec<f32>,
    levels: Vec<[f32; WIDE]>,
    /// Semitones, and -1..1.
    detune: [f32; WIDE],
    pan: [f32; WIDE],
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
    Spectrum { around: (from.min(end), end), times, levels, detune, pan }
}

static BUILT: LazyLock<Vec<Spectrum>> = LazyLock::new(|| (0..SPECTRA.len()).map(built).collect());

impl Spectrum {
    fn at(&self, t: f32, to: &mut [f32; WIDE]) {
        let j = self.times.partition_point(|x| *x <= t).max(1);
        if j >= self.times.len() {
            *to = self.levels[self.levels.len() - 1];
            return;
        }
        let f = ((t - self.times[j - 1]) / (self.times[j] - self.times[j - 1])).clamp(0.0, 1.0);
        for (k, to) in to.iter_mut().enumerate() {
            *to = self.levels[j - 1][k] + (self.levels[j][k] - self.levels[j - 1][k]) * f;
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

pub struct Synth {
    banks: Vec<(Banks, u64)>,
    file: Option<Arc<Partials>>,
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
    filter: Ladder,
    pwm: [f32; GENS],
}

const MOST: usize = 34;

impl Sound for Synth {
    type Voice = Voice;
    type Bank = Partials;

    fn new(rate: f32) -> Synth {
        LazyLock::force(&BUILT);
        Synth {
            banks: (0..MOST).map(|_| (std::array::from_fn(|_| Bank::new()), 0)).collect(),
            file: None,
            noise: Noise::new(71),
            chorus: Chorus::new(rate),
            echoes: Echoes::new(rate),
            hall: Hall::new(rate),
            eq: Graphic::default(),
        }
    }

    fn load(text: &str) -> Option<Partials> {
        Partials::load(text, WIDE)
    }
    fn take(&mut self, bank: Option<Arc<Partials>>) -> Option<Arc<Partials>> {
        std::mem::replace(&mut self.file, bank)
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
            filter: Ladder::default(),
            pwm: std::array::from_fn(|g| {
                let at = g * GEN;
                if c.on(at + PWM_FREE) { (c.now() * super::lfo_hz(c.v[at + PWM_RATE])).fract() as f32 } else { 0.0 }
            }),
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            v.env.iter_mut().chain([&mut v.amp]).for_each(Env::retrigger);
            (v.at, v.path, v.t) = ([0.0; GENS], 0.0, 0.0);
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
        for k in (ROUTES..COUNT).step_by(3) {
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
            let spectrum = &BUILT[which];
            let file = self.file.as_deref().filter(|_| which == FILE);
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
            let mut level = [0.0f32; WIDE];
            let mut bend = 1.0;
            match file {
                // Louder by the root of what a row of partials adds up to.
                Some(f) => {
                    bend = f.at(t, &mut level);
                    level.iter_mut().for_each(|x| *x *= 0.7);
                }
                None => spectrum.at(t, &mut level),
            }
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
            let bent = spectrum.detune.iter().any(|d| *d != 0.0) && detune > 0.0;
            let turn: [f32; WIDE] = std::array::from_fn(|k| {
                step * (k + 1) as f32 * if bent { crate::parts::semitones(spectrum.detune[k] * detune) } else { 1.0 }
            });
            let (mut gl, mut gr) = ([0.0f32; WIDE], [0.0f32; WIDE]);
            for k in 0..WIDE {
                // Close enough to equal power, without a sine for each.
                let p = (pan + wide * spectrum.pan[k]).clamp(-1.0, 1.0);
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
            for i in 0..len {
                let e = c.n(H_LEVEL) + (1.0 - c.n(H_LEVEL)) * (-3.0 * (v.t + i as f32 * dt) / fall).exp();
                let mut z = self.noise.next() * 0.5;
                if let Some(p) = pass {
                    z = v.filter.step(z, &rung, p);
                }
                z *= e * mix * feel;
                a[i] += z * pl;
                b[i] += z * pr;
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
        ];
        check::every_setting_counts::<Morph>(&on, &silent, 1.0);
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
