// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes the factory presets of `factory_presets.txt` into `factory-presets/` (see its README):
//!
//! ```text
//! cargo run --release -p os-session --example factory_presets            # every preset, and a table of how it sounds
//! cargo run --release -p os-session --example factory_presets -- --check # the table only, nothing written
//! ```
//!
//! A line is `category | name | key | setting ; setting ...` (Lemon Sampler: `category | name | Name = value ; ...`).
//! Every synth preset is played once at its key and its level set so that they are about equally loud.
//!
//! Kumquat: `o<n> <wave> <ratio> <out %> a<ms> [d<ms>] s<%> r<ms> [n<noise>]` an operator (wave sine, tri, saw,
//! square, pulse, pluck); `m<to><from> <%>` modulation; `x<to><from> <%>` ring modulation; `lp|bp|hp <Hz> [q<%>] [k]
//! [e<%> a d s r]` the filter with its key tracking and envelope, `lp2` one after it, `bp2` one beside it;
//! `lfoc <Hz> <%>` the cutoff's LFO, `vib <Hz> <cents>`, `trem <Hz> <%>`; `pit <semitones> <ms>` a pitch fall;
//! `uni <voices> <cents>`; `drive <%>`; `send <%>` to the effects `cho <%>`, `del <time, 192 a beat> <%>`,
//! `rev <decay, 0.1 s> <%>`.
//!
//! Smith: `pre dec rel full morph rich` its knobs, `seed <a> <b>`, `uni <voices> <cents>`, `att <ms>`, `tone <dB an octave>`
//! how fast the overtones fall, `dcy <low> <high>` the decay map, `cut <cutoff> <resonance>`, `del`, `rev`.

use std::path::Path;

use citrus::state as cs;
use os_dsp::curve::{Curve, Point, LFO, MAP};
use os_session::presets::{encode, encode_params, Header, PARAMS_BODY};
use smith::state as ss;

const SPECS: &str = include_str!("factory_presets.txt");
const RATE: u32 = 44100;
/// The level the presets are set to: the loudest 0.4 s of a note at velocity 100, rms.
const TARGET: f64 = 0.17;
const PEAK: f64 = 0.9;

fn pt(ms: f64, level: f64, tension: f64) -> Point {
    // The curves count in half seconds.
    Point { dist: (ms / 500.0) as f32, level: level as f32, tension: tension as f32, ..Point::default() }
}

#[derive(Clone, Copy, Default)]
struct Env {
    a: f64,
    d: f64,
    s: f64,
    r: f64,
}

/// `a3 d400 s70 r90` among the words; the rest are given back.
fn env<'a>(words: &[&'a str]) -> (Env, Vec<&'a str>) {
    let mut e = Env { a: 2.0, d: 300.0, s: 1.0, r: 80.0 };
    let mut rest = Vec::new();
    for w in words {
        let v = w.get(1..).and_then(|x| x.parse::<f64>().ok());
        match (w.as_bytes()[0], v) {
            (b'a', Some(v)) => e.a = v,
            (b'd', Some(v)) => e.d = v,
            (b's', Some(v)) => e.s = v / 100.0,
            (b'r', Some(v)) => e.r = v,
            _ => rest.push(*w),
        }
    }
    (e, rest)
}

/// Sets an envelope that runs from `base` up by `span` and falls to the sustain level.
fn set_env(c: &mut Curve, e: Env, base: f64, span: f64) {
    c.points = vec![pt(0.0, base, 0.0), pt(e.a, base + span, 0.0), pt(e.d, base + span * e.s, FALL), pt(e.r, base, FALL)];
    (c.decay, c.sustain, c.enabled) = (1, 2, true);
    c.keep_sytrus();
}
/// The tension of a falling segment: fast at first, as a struck or released sound falls.
const FALL: f64 = -0.35;

fn map(levels: &[(f64, f64)]) -> Curve {
    let mut c = Curve::default_of(MAP);
    let mut last = 0.0;
    c.points = levels
        .iter()
        .map(|&(x, level)| {
            let p = Point { dist: (x - last) as f32, level: level as f32, ..Point::default() };
            last = x;
            p
        })
        .collect();
    c.keep_sytrus();
    c
}

fn set_lfo(c: &mut Curve, hz: f64, depth: f64, delay_ms: f64) {
    *c = Curve::default_of(LFO);
    c.points = vec![pt(0.0, 0.5, 0.0), pt(delay_ms, 0.5, 0.0), pt(delay_ms, 0.5 + depth, 0.0), pt(200.0, 0.5, 0.0)];
    c.sustain = 2;
    c.enabled = true;
    // `Lfo`: 10001^(speed / 65536) - 1 is 0.0032 Hz a unit.
    c.lfo[0] = ((hz / 0.0032 + 1.0).ln() / 10001f64.ln() * 65536.0).round().clamp(512.0, 65536.0) as i32;
    c.keep_sytrus();
}

/// A matrix cell for gain `g` (the inverse of `os_dsp::num::cell_gain`).
fn cell(g: f64) -> i32 {
    (((g * 10.0 + 1.0).ln() / 11f64.ln()) * 256.0).round() as i32
}

fn detune(cents: f64) -> i32 {
    (((cents / 5.0 + 1.0).ln() / 11f64.ln()) * 256.0).round().min(256.0) as i32
}

fn cutoff(kind: u8, hz: f64) -> f64 {
    let scale = if kind == 3 { 0.000_664_67 } else { 0.000_399_93 };
    ((hz / f64::from(RATE) / scale + 1.0).ln() / 1501f64.ln()).clamp(0.02, 1.0)
}

fn numbers(words: &[&str]) -> Vec<f64> {
    words.iter().filter_map(|w| w.parse().ok()).collect()
}

fn reverb(k: &[f64]) -> [i32; 9] {
    [140, 90, 6, 60, 100, k[0] as i32, 60, 2, k[1] as i32]
}

fn citrus_state(name: &str, spec: &str) -> cs::State {
    let mut st = citrus::preset::default_patch();
    st.name = name.into();
    st.matrix = [0; 81];
    for m in 0..cs::OPERATORS {
        st.modules[m].header[1] = 256;
        st.modules[m].header[2] = 1200;
    }
    // The envelopes' scales and the effects as a new patch shows them.
    for (k, v) in [(0, 128), (1, 128), (3, 128), (4, 128), (5, 128), (7, 128), (8, 1), (9, 90), (10, 128), (13, 64), (25, 256), (26, 256)] {
        st.s[k] = v;
    }
    let settings: Vec<Vec<&str>> = spec.split(';').map(|p| p.split_whitespace().collect()).collect();
    let mut outs = [0.0f64; 6];
    let mut filters: Vec<&str> = Vec::new();
    let mut send = 0.0;
    for w in &settings {
        let (head, args) = (w[0], &w[1..]);
        let n = numbers(args);
        let two = || (head.as_bytes()[1] - b'1', head.as_bytes()[2] - b'1');
        match head {
            "uni" => {
                st.s[8] = n[0] as i32;
                st.s[11] = detune(n[1]);
            }
            "send" => send = n[0] / 100.0,
            "cho" => {
                for (k, v) in [(16, 3), (17, 420), (18, 700), (19, 26), (20, 110), (21, -24), (22, (n[0] * 1.28) as i32)] {
                    st.s[k] = v;
                }
            }
            "del" => st.delays[0] = cs::Delay { feedback: (n[1] * 1.28) as i32, time: n[0] as i32, stereo: 40, level: 100, mode: 2, synced: true, serial: false, on: true },
            "rev" => {
                st.reverb.knobs = reverb(&n);
                st.reverb.on = true;
            }
            "lp" | "bp" | "hp" | "lp2" | "bp2" => {
                let f = filters.len();
                filters.push(head);
                let m = &mut st.modules[cs::OPERATORS + f];
                let (e, rest) = env(&args[1..]);
                let get = |c: char| rest.iter().find_map(|w| w.strip_prefix(c)?.parse::<f64>().ok());
                m.filter.kind = match &head[..2] {
                    "lp" => 3,
                    "bp" => 4,
                    _ => 6,
                };
                let c = cutoff(m.filter.kind, n[0]);
                let q = get('q').unwrap_or(0.0) / 100.0;
                m.header = [1, 128, (c * 256.0) as i32, 0, 128, 0, 0, 128, 128, 0];
                // Band pass: from 3 octaves wide down to a third of one; the others: Q 0.7 to 9.
                m.header[3] = (256.0 * if m.filter.kind == 4 { ((3.0 * 0.12f64.powf(q)) / 0.1199 + 1.0).ln() / 101f64.ln() } else { 0.44 + 0.34 * q }) as i32;
                if rest.contains(&"k") {
                    m.arts[cs::F_CUTOFF].maps[cs::MAP_KEY] = map(&[(0.0, 0.5 - 0.474), (1.0, 0.5 + 0.474)]);
                }
                if let Some(x) = get('e') {
                    let up = (x / 100.0).min(1.0 - c).min(0.5);
                    m.arts[cs::F_CUTOFF].env_amount = 1.0;
                    set_env(&mut m.arts[cs::F_CUTOFF].env, e, 0.5, up);
                }
            }
            "lfoc" => {
                st.master_lfo = 128;
                set_lfo(&mut st.modules[6].arts[cs::F_CUTOFF].lfo, n[0], n[1] / 200.0, 0.0);
            }
            "vib" => {
                st.master_lfo = 128;
                for m in 0..cs::OPERATORS {
                    set_lfo(&mut st.modules[m].arts[cs::OP_PITCH].lfo, n[0], n[1] / 2400.0, if n[1] < 20.0 { 250.0 } else { 10.0 });
                }
            }
            "trem" => {
                st.master_lfo = 128;
                for m in 0..cs::OPERATORS {
                    set_lfo(&mut st.modules[m].arts[cs::OP_VOLUME].lfo, n[0], n[1] / 200.0, 0.0);
                }
            }
            "pit" => {
                for m in 0..cs::OPERATORS {
                    st.modules[m].header[2] = (n[0] * 100.0) as i32;
                    let art = &mut st.modules[m].arts[cs::OP_PITCH];
                    art.env_amount = 1.0;
                    art.env.points = vec![pt(0.0, 1.0, 0.0), pt(0.1, 1.0, 0.0), pt(n[1], 0.5, FALL), pt(10.0, 0.5, 0.0)];
                    (art.env.decay, art.env.sustain, art.env.enabled) = (1, 2, true);
                    art.env.keep_sytrus();
                }
            }
            "drive" => {}
            _ if head.starts_with('o') => {
                let m = usize::from(head.as_bytes()[1] - b'1');
                let (e, rest) = env(&args[1..]);
                let n = numbers(&rest);
                outs[m] = n[1] / 100.0;
                let module = &mut st.modules[m];
                let op = &mut module.op;
                op.ratio = (n[0] * 10000.0) as i32;
                op.levels[0] = 1.0;
                op.flags[cs::BAND_LIMIT] = 1;
                op.flags[cs::SMOOTHING] = 1;
                op.flags[cs::DC_REMOVAL] = 1;
                op.shape = match args[0] {
                    "sine" => [0, 0, 0, 0, 128],
                    "tri" => [128, 0, 0, 0, 128],
                    "saw" => [256, 0, 0, 0, 128],
                    "square" => [384, 0, 0, 0, 128],
                    "pulse" => [440, 0, 0, 0, 128],
                    "pluck" => {
                        op.flags[cs::PLUCKED] = 1;
                        [256, 0, 0, 0, 100]
                    }
                    w => panic!("{name}: wave {w}"),
                };
                op.noise = rest.iter().find_map(|w| w.strip_prefix('n')?.parse().ok()).unwrap_or(0);
                let art = &mut module.arts[cs::OP_VOLUME];
                art.env_amount = 1.0;
                set_env(&mut art.env, e, 0.0, 1.0);
                // A modulator plays harder with velocity: soft notes are darker.
                if outs[m] == 0.0 {
                    art.maps[cs::MAP_VEL] = map(&[(0.0, 0.3), (0.8, 1.0), (1.0, 1.15)]);
                }
            }
            _ if head.starts_with('m') || head.starts_with('x') => {
                let (to, from) = two();
                let at = usize::from(to) * 9 + usize::from(from);
                let t = if head.starts_with('m') { &mut st.matrix } else { &mut st.ring };
                t[at] = (n[0] * 2.56) as i32;
            }
            _ => panic!("{name}: {head}"),
        }
    }
    let drive = settings.iter().find(|w| w[0] == "drive").map(|w| numbers(&w[1..])[0]);
    if drive.is_some() && filters.is_empty() {
        filters.push("thru");
        st.modules[6].header = [0, 128, 256, 0, 128, 0, 0, 128, 128, 0];
    }
    let out = |st: &mut cs::State, row: usize, g: f64| {
        st.matrix[row * 9 + cs::COL_OUT] = cell(g);
        st.matrix[row * 9 + cs::COL_SEND] = if send > 0.0 { cell(g * send) } else { 0 };
    };
    for (o, &g) in outs.iter().enumerate().filter(|o| *o.1 > 0.0 && filters.is_empty()) {
        out(&mut st, o, g);
    }
    let serial = filters.get(1).is_some_and(|f| *f == "lp2");
    for f in 0..filters.len() {
        if !(serial && f == 0) {
            out(&mut st, cs::OPERATORS + f, 1.0);
        }
        for (o, &g) in outs.iter().enumerate().filter(|_| !(serial && f == 1)) {
            if g > 0.0 {
                st.matrix[(cs::OPERATORS + f) * 9 + o] = cell(g);
            }
        }
    }
    if serial {
        st.modules[6].header[9] = 256;
    }
    if let Some(d) = drive {
        let m = &mut st.modules[6];
        m.filter.shaper_on = true;
        let k = 1.0 + d / 14.0;
        let points: Vec<(f64, f64)> = [0.0f64, 0.05, 0.1, 0.17, 0.25, 0.35, 0.5, 0.7, 1.0].iter().map(|&x| (x, (k * x).tanh() / k.tanh() * 0.6)).collect();
        m.filter.shaper = map(&points);
    }
    st
}

fn smith_state(name: &str, spec: &str) -> ss::State {
    let mut st = ss::State { comment: format!("{name}\rLemon Studio\r\r"), ..ss::State::default() };
    st.ints[ss::U_PITCH] = 0;
    let mut tone = 5.0;
    for w in spec.split(';').map(|p| p.split_whitespace().collect::<Vec<_>>()) {
        let n = numbers(&w[1..]);
        let int = |k: usize| n[k] as i32;
        let ramp = |a: f64, b: f64| map(&[(0.0, a), (1.0, b)]);
        match w[0] {
            "pre" => st.ints[ss::PRE] = int(0),
            "dec" => st.ints[ss::DEC] = int(0),
            "rel" => st.ints[ss::REL] = int(0),
            "full" => st.ints[ss::FULL] = int(0),
            "morph" => st.ints[ss::MORPH] = int(0),
            "rich" => st.ints[ss::RICH] = int(0),
            "seed" => (st.ints[ss::SEED1], st.ints[ss::SEED2]) = (int(0), int(1)),
            "uni" => (st.ints[ss::U_ORD], st.ints[ss::U_PITCH], st.ints[ss::U_PAN]) = (int(0), detune(n[1]), 90),
            // The map reads the lines by octaves, 15 of them; the key's own pitch is `rich - 6` octaves up. A map level
            // `l` is the gain (9^l - 1) / 2.
            "tone" => tone = n[0],
            "dcy" => st.finals[ss::M_DECAY] = ramp(n[0], n[1]),
            "cut" => (st.ints[ss::CUT], st.ints[ss::RES]) = (int(0), int(1)),
            "att" => {
                let e = &mut st.arts[ss::A_VOLUME].env;
                e.points = vec![pt(0.0, 0.0, 0.0), pt(n[0], 1.0, 0.0), pt(600.0, 0.92, 0.0), pt(1500.0, 0.0, FALL)];
                (e.decay, e.sustain, e.enabled) = (1, 2, true);
                e.keep_sytrus();
            }
            "del" => {
                st.delay_on = true;
                (st.ints[ss::DELAY], st.ints[ss::DELAY + 1], st.ints[ss::DELAY + 2], st.ints[ss::DELAY + 3]) = ((n[1] * 1.28) as i32, int(0), 40, 50);
            }
            "rev" => {
                st.reverb_on = true;
                st.ints[ss::REVERB..ss::REVERB + 9].copy_from_slice(&reverb(&n));
            }
            w => panic!("{name}: {w}"),
        }
    }
    let own = f64::from(st.ints[ss::RICH] - 6);
    let points: Vec<(f64, f64)> = (0..=15)
        .map(|octave| {
            let gain = 2.0 * 10f64.powf(-tone * (f64::from(octave) - own).max(0.0) / 20.0);
            (f64::from(octave) / 15.0, (2.0 * gain + 1.0).ln() / 9f64.ln())
        })
        .collect();
    st.finals[ss::M_IMPULSE] = map(&points);
    st
}

/// A note of 1.6 s (longer for a slow attack) and its tail.
fn play(plugin: &str, fl: &[u8], key: i32, seconds: f64) -> [Vec<f32>; 2] {
    let n = (seconds * f64::from(RATE)) as usize;
    let off = n * 6 / 10;
    let cents = (key - 60) as f32 * 100.0;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    macro_rules! run {
        ($e:expr, $on:expr, $off:ident) => {{
            let id = $e.note_on($on);
            for at in (0..n).step_by(512) {
                let to = (at + 512).min(n);
                if at <= off && off < to {
                    $e.$off(id);
                }
                $e.render(&mut l[at..to], &mut r[at..to]);
            }
        }};
    }
    if plugin == "Kumquat" {
        let mut e = citrus::engine::Kumquat::new(RATE);
        e.set_tempo(120.0);
        assert!(e.load_state(fl));
        let levels = citrus::voice::Levels { vol: 1.0, pitch: cents, ..Default::default() };
        run!(e, citrus::engine::NoteOn { levels, velocity: 100.0 / 128.0, release: 0.5 }, note_off);
    } else {
        let mut e = smith::synth::Smith::new(RATE);
        e.set_tempo(120.0);
        assert!(e.load_state(fl));
        let levels = citrus::voice::Levels { vol: 1.0, pitch: cents, ..Default::default() };
        run!(e, smith::synth::NoteOn { levels, velocity: 100.0 / 128.0 }, note_off);
    }
    [l, r]
}

struct Heard {
    /// The rms of the loudest 0.4 s, the peak, the first and the last 50 ms (rms), and the zero crossings per second.
    loud: f64,
    peak: f64,
    tail: f64,
    crossings: f64,
}

fn hear(a: &[Vec<f32>; 2]) -> Heard {
    let n = a[0].len();
    let rms = |from: usize, to: usize| {
        let sum: f64 = (from..to).map(|i| (f64::from(a[0][i]).powi(2) + f64::from(a[1][i]).powi(2)) / 2.0).sum();
        (sum / (to - from) as f64).sqrt()
    };
    let w = (RATE as usize * 2) / 5;
    let loudest = (0..n - w).step_by(w / 4).max_by(|&x, &y| rms(x, x + w).total_cmp(&rms(y, y + w))).unwrap();
    let mono: Vec<f32> = (loudest..loudest + w).map(|i| a[0][i] + a[1][i]).collect();
    Heard {
        loud: rms(loudest, loudest + w),
        peak: a.iter().flatten().fold(0.0f64, |m, v| m.max(f64::from(v.abs()))),
        tail: rms(n - 2205, n),
        crossings: mono.windows(2).filter(|p| p[0] < 0.0 && p[1] >= 0.0).count() as f64 / 0.4,
    }
}

fn key_number(k: &str) -> i32 {
    // C5 is key 60 in Lemon Studio.
    12 * k[1..].parse::<i32>().unwrap()
}

fn file(dir: &Path, plugin: &str, category: &str, name: &str) -> std::path::PathBuf {
    let d = dir.join(plugin).join(category);
    std::fs::create_dir_all(&d).unwrap();
    d.join(format!("{name}.ospreset"))
}

fn main() {
    let check = std::env::args().any(|a| a == "--check");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory-presets");
    let mut plugin = "";
    let mut jobs = Vec::new();
    for line in SPECS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(p) = line.strip_prefix('[') {
            plugin = p.trim_end_matches(']');
            continue;
        }
        jobs.push((plugin, line.split('|').map(str::trim).collect::<Vec<_>>()));
    }
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some((plugin, part)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let (category, name) = (part[0], part[1]);
                    let head = |id: &str, body: &str| Header { plugin: plugin.to_string(), id: format!("clap:org.lemonstudio.{id}"), format: "clap".into(), body: body.into() };
                    if *plugin == "Lemon Sampler" {
                        let mut b = encode_params(&head("lemon-sampler", PARAMS_BODY), &[]);
                        for p in part[2].split(';') {
                            b.extend(format!("{}\n", p.trim()).bytes());
                        }
                        if !check {
                            std::fs::write(file(&dir, plugin, category, name), b).unwrap();
                        }
                        continue;
                    }
                    let key = key_number(part[2]);
                    let slow = part[3].split_whitespace().filter_map(|w| w.strip_prefix('a')?.parse::<f64>().ok()).fold(0.0, f64::max).max(if part[3].contains("att") { 1200.0 } else { 0.0 });
                    let seconds = 2.6 + slow / 500.0;
                    // The level that makes it as loud as the others, found by playing it: the volumes are curves.
                    let mut level = 128;
                    let mut h;
                    let mut fl;
                    let mut round = 0;
                    loop {
                        fl = if *plugin == "Kumquat" {
                            let mut st = citrus_state(name, part[3]);
                            st.main_volume = level;
                            st.to_bytes(None)
                        } else {
                            let mut st = smith_state(name, part[3]);
                            st.ints[ss::LEVEL] = level;
                            st.to_bytes()
                        };
                        h = hear(&play(plugin, &fl, key, seconds));
                        let gain = (TARGET / h.loud).min(PEAK / h.peak);
                        if round == 5 || (gain.log2() * 6.02).abs() < 0.3 {
                            break;
                        }
                        // A step of the knob is about 0.15 dB.
                        let max = if *plugin == "Kumquat" { 160 } else { 256 };
                        level = (f64::from(level) + gain.log2() * 6.02 / 0.16).clamp(16.0, f64::from(max)) as i32;
                        round += 1;
                    }
                    println!("{plugin:7} {category:16} {name:20} level {level:3} rms {:6.1} peak {:6.1} tail {:6.1} zc {:6.0}", 20.0 * h.loud.log10(), 20.0 * h.peak.log10(), 20.0 * h.tail.max(1e-9).log10(), h.crossings);
                    if !check {
                        let (id, state) = if *plugin == "Kumquat" { ("citrus", citrus::plugin_state_from_fl(&fl)) } else { ("smith", smith::plugin_state_from_fl(&fl)) };
                        std::fs::write(file(&dir, plugin, category, name), encode(&head(id, ""), &state)).unwrap();
                    }
                }
            });
        }
    });
}
