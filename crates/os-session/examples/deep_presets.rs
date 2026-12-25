// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes the factory presets of `deep_presets.txt` into `factory-presets/` (see its README):
//!
//! ```text
//! cargo run --release -p os-session --example deep_presets            # every preset, and a table of how it sounds
//! cargo run --release -p os-session --example deep_presets -- --check # the table only, nothing written
//! ```
//!
//! A line is `category | name | key | setting ; setting ...`. A setting is an id of the instrument's table and its
//! value as the editor shows it (`filter_cutoff 1.2kHz`), `x: 5ms 1s 80 300ms` the attack, decay, sustain and release
//! whose ids start with `x_` (or with nothing), `text ...`, the line of text of the instruments that have one, or `text+ name=...`, a stored piece beside it (a
//! program, a drawn curve).
//! Every preset is played once and its volume set so that they are about equally loud.

use std::path::Path;
use std::sync::Arc;

use lemon_instruments::deep::{acid, drumhead, duo, matrix, morph, prism, saw, six, strings};
use lemon_instruments::more::{bassdrum, drumpad, fm, speech, twelve};
use lemon_instruments::state::{put_piece, Block};
use lemon_instruments::voices::{Sound, Voices};
use lemon_instruments::{def, Instrument};
use os_session::presets::{encode, Header};

const SPECS: &str = include_str!("deep_presets.txt");
const RATE: f32 = 44100.0;
/// The level the presets are set to: the loudest 0.4 s, rms. A struck sound stops at the peak instead.
const TARGET: f32 = 0.17;
const PEAK: f32 = 0.7;

fn place<I: Instrument>(name: &str, id: &str) -> usize {
    I::defs().iter().position(|d| d.id == id).unwrap_or_else(|| panic!("{name}: no setting {id}"))
}

/// The settings and the text of a preset.
fn read<I: Instrument>(name: &str, spec: &str) -> (Vec<i32>, String) {
    let mut v: Vec<i32> = I::defs().iter().map(|d| d.start).collect();
    let mut text = String::new();
    let mut set = |id: &str, x: &str| {
        let k = place::<I>(name, id);
        v[k] = def::parse(&I::defs()[k], x).unwrap_or_else(|| panic!("{name}: {id} {x}"));
    };
    for w in spec.split(';').map(str::trim) {
        let (id, x) = w.split_once(' ').unwrap_or_else(|| panic!("{name}: {w}"));
        if id == "text" {
            text = put_piece(&text, "", x);
        } else if id == "text+" {
            let (piece, x) = x.split_once('=').unwrap_or_else(|| panic!("{name}: {w}"));
            text = put_piece(&text, piece.trim(), x);
        } else if let Some(env) = id.strip_suffix(':') {
            for (stage, x) in ["attack", "decay", "sustain", "release"].iter().zip(x.split_whitespace()) {
                let own = format!("{env}_{stage}");
                set(if I::defs().iter().any(|d| d.id == own) { &own } else { stage }, x);
            }
        } else {
            set(id, x.trim());
        }
    }
    (v, text)
}

/// A note (each drum of a kit in turn, the key of a loop) and its tail.
fn play<I: Instrument>(v: &[i32], text: &str, key: u8, seconds: f32) -> [Vec<f32>; 2] {
    let mut p = Voices::<I>::new(RATE);
    p.sound.take(I::Sound::load(text).map(Arc::new));
    let kit = I::NAME == "Lemon Drumhead";
    let notes: Vec<(f32, f32, u8)> = if kit && text.is_empty() {
        (0..16).map(|k| (f32::from(k) * 0.16, f32::from(k) * 0.16 + 0.1, 36 + k)).collect()
    } else {
        vec![(0.0, seconds * 0.6, if kit { 84 } else { key })]
    };
    let n = (seconds * RATE) as usize;
    let mut events: Vec<(usize, bool, u8)> =
        notes.iter().flat_map(|&(a, b, k)| [((a * RATE) as usize, true, k), ((b * RATE) as usize, false, k)]).collect();
    events.sort();
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut at = 0;
    for (t, on, key) in events {
        p.render(&mut l[at..t], &mut r[at..t], v);
        at = t;
        if on {
            p.note_on(key, 100.0 / 127.0, None, v);
        } else {
            p.note_off(key, None, v);
        }
    }
    p.render(&mut l[at..], &mut r[at..], v);
    [l, r]
}

fn rms(a: &[Vec<f32>; 2], from: usize, to: usize) -> f32 {
    let sum: f32 = a.iter().flat_map(|x| &x[from..to]).map(|x| x * x).sum();
    (sum / (2 * (to - from)) as f32).sqrt()
}

fn write<I: Instrument>(volume: &str, check: bool) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory-presets").join(I::NAME);
    let own = SPECS.split("\n[").find_map(|s| s.strip_prefix(I::NAME)?.strip_prefix(']')).expect(I::NAME);
    for line in own.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let part: Vec<&str> = line.splitn(4, '|').map(str::trim).collect();
        let [category, name, key, spec] = part[..] else { panic!("{line}") };
        let (mut v, text) = read::<I>(name, spec);
        // C5 is key 60 in Lemon Studio.
        let key = 12 * key[1..].parse::<u8>().unwrap();
        let slow =
            I::defs().iter().zip(&v).filter(|(d, _)| d.id.ends_with("attack")).filter_map(|(d, v)| match d.unit {
                def::Unit::Time(seconds) => Some(seconds(*v)),
                _ => None,
            });
        let seconds = 2.6 + 2.0 * slow.fold(0.0, f64::max) as f32;
        // An instrument with no volume of its own ("") plays as it is.
        let volume = (!volume.is_empty()).then(|| place::<I>(name, volume));
        let (mut loud, mut peak) = (0.0, 0.0);
        for _ in 0..6 {
            let a = play::<I>(&v, &text, key, seconds);
            let w = (0.4 * RATE) as usize;
            loud = (0..a[0].len() - w).step_by(w / 4).map(|x| rms(&a, x, x + w)).fold(0.0, f32::max);
            peak = a.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
            let gain = (TARGET / loud).min(PEAK / peak);
            let Some(volume) = volume.filter(|_| (gain - 1.0).abs() >= 0.03) else { break };
            let (low, high) = I::defs()[volume].range;
            v[volume] = if low < 0 {
                // Its ends are 20 dB up and down.
                (v[volume] + (high as f32 * gain.log10()).round() as i32).clamp(low, high)
            } else {
                ((v[volume] as f32 * gain) as i32).clamp(1, high)
            };
        }
        println!(
            "{:14} {category:9} {name:18} volume {:4} rms {:5.1} peak {:5.1}",
            I::NAME,
            volume.map_or(0, |k| v[k]),
            20.0 * loud.log10(),
            20.0 * peak.log10()
        );
        if !check {
            std::fs::create_dir_all(dir.join(category)).unwrap();
            let state = Block { values: v, text, original: Vec::new() }.to_bytes();
            let head = Header {
                plugin: I::NAME.into(),
                id: format!("clap:{}", I::CLAP_ID),
                format: "clap".into(),
                body: String::new(),
            };
            std::fs::write(dir.join(category).join(format!("{name}.ospreset")), encode(&head, &state)).unwrap();
        }
    }
}

fn main() {
    let check = std::env::args().any(|a| a == "--check");
    std::thread::scope(|s| {
        s.spawn(|| {
            write::<six::Six>("volume", check);
            write::<duo::Duo>("gain", check);
            write::<saw::Saw>("level", check);
        });
        s.spawn(|| {
            write::<acid::Acid>("volume", check);
            write::<strings::Strings>("volume", check);
            write::<matrix::Matrix>("volume", check);
        });
        s.spawn(|| {
            write::<morph::Morph>("level", check);
            write::<drumhead::Drumhead>("volume", check);
        });
        s.spawn(|| {
            write::<fm::Fm10>("", check);
            write::<bassdrum::BassDrum>("level", check);
            write::<drumpad::Drumpad>("volume", check);
            write::<speech::Speaker>("volume", check);
            write::<twelve::Twelve>("volume", check);
        });
        s.spawn(|| write::<prism::Prism>("post_volume", check));
    });
}
