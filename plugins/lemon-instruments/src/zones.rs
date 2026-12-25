// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Zones: a sampler that plays recordings spread over the keyboard and the velocities ([`crate::bank`]), with two
//! filters, two envelopes, an LFO and effects.
//!
//! It stands in for FL's DirectWave and its free player, and follows the manual page. The saved state of the original
//! has no public layout, but it names its program or its recordings: where those lie on this computer they are played,
//! with the ranges their names give. Where they don't, an instrument of the starter library with a like name plays.
//! The knobs go for every zone; the ZONES page gives each settings of its own beside them ([`Edits`]), kept as lines
//! after the path.

use std::sync::Arc;

use lemon_small_fx::{Control, Stroke};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::bank::{resolve, Bank, Filter, Hold, Length, Pass, Play, Stretch, Way, Zone, LAYERS};
use crate::def::{def, hertz, line, mid, names, pct, sec, semis, switch, synced, tab, time, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, sine, sway, Adsr, Chorus, Crusher, Echo, Env, Noise, Phase, Room, Svf, Tuned};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const TUNE: usize = 0;
const FINE: usize = 1;
const START: usize = 2;
const PROGRAM: usize = 3;
const LOOP: usize = 4;
const REVERSE: usize = 5;
const FILTER: [usize; 2] = [6, 10];
const PARALLEL: usize = 14;
const AMP: usize = 15;
const ENV: usize = 19;
const LFO_RATE: usize = 23;
const LFO_DELAY: usize = 24;
const LFO_SHAPE: usize = 25;
const LFO_FREE: usize = 26;
const ENV_FILTER: usize = 27;
const ENV_PITCH: usize = 28;
const LFO_FILTER: usize = 29;
const LFO_PITCH: usize = 30;
const LFO_LEVEL: usize = 31;
const VEL_LEVEL: usize = 32;
const VEL_FILTER: usize = 33;
const KEY_FILTER: usize = 34;
const RING: usize = 35;
const CRUSH: usize = 37;
const DRIVE: usize = 38;
const MODE: usize = 39;
const GLIDE: usize = 40;
const DELAY: usize = 41;
const BOUNCE: usize = 44;
const CHORUS: usize = 45;
const REVERB: usize = 48;
const PAN: usize = 51;
const VOLUME: usize = 52;
const COLORS: usize = 53;
const STRETCH: usize = 54;
const SYNC: usize = 55;
const TIMES: usize = 56;
const TICKS: usize = 57;
const GRAIN: usize = 58;
const SMOOTH: usize = 59;
const CHOSEN: usize = 60;
const COUNT: usize = 61;

const LOOPS: [&str; 6] = ["As the file", "Off", "Forward", "Sustained", "Bounce", "One shot"];
const FILTERS: [&str; 6] = ["Off", "Low", "High", "Band", "Notch", "Vowel"];

/// 0.02 to 40 Hz.
fn slow(v: i32) -> f64 {
    0.02 * 2000f64.powf(f64::from(v) / 1000.0)
}

/// 1 Hz to 5 kHz.
fn ring(v: i32) -> f64 {
    5000f64.powf(f64::from(v) / 1000.0)
}

const DEFS: [Def; COUNT] = [
    semis("tune", "Tune", "TUNE", 48, 0),
    def("fine", "Fine tune", "FINE", Unit::Cents(1), (-100, 100), 0),
    pct("start", "Start", "START", 0),
    def("program", "Program", "PROGRAM", Unit::Count, (1, 512), 1),
    def("loop", "Loop", "", Unit::Listed(&LOOPS), (0, 5), 0),
    switch("reverse", "Reverse", "REVERSE", false),
    names("filter_1", "Filter 1 type", &FILTERS, 0),
    hertz("cutoff_1", "Filter 1 frequency", "FREQ", 800),
    pct("emphasis_1", "Filter 1 emphasis", "EMPH", 100),
    pct("shape_1", "Filter 1 shape", "SHAPE", 0),
    names("filter_2", "Filter 2 type", &FILTERS, 0),
    hertz("cutoff_2", "Filter 2 frequency", "FREQ", 200),
    pct("emphasis_2", "Filter 2 emphasis", "EMPH", 100),
    pct("shape_2", "Filter 2 shape", "SHAPE", 0),
    switch("parallel", "Filters side by side", "PARALLEL", false),
    time("attack", "Amp attack", "A", 0),
    time("decay", "Amp decay", "D", 400),
    pct("sustain", "Amp sustain", "S", 1000),
    time("release", "Amp release", "R", 340),
    time("env_attack", "Envelope attack", "A", 0),
    time("env_decay", "Envelope decay", "D", 400),
    pct("env_sustain", "Envelope sustain", "S", 0),
    time("env_release", "Envelope release", "R", 340),
    def("lfo_rate", "LFO rate", "RATE", Unit::Hertz(slow), (0, 1000), 720),
    time("lfo_attack", "LFO attack", "ATTACK", 0),
    names("lfo_shape", "LFO shape", &["Triangle", "Saw", "Square", "Sine", "Random"], 3),
    switch("lfo_free", "LFO runs on between notes", "FREE", false),
    mid("env_filter", "Envelope to filter", "ENV", 0),
    mid("env_pitch", "Envelope to pitch", "ENV PITCH", 0),
    mid("lfo_filter", "LFO to filter", "LFO", 0),
    mid("lfo_pitch", "LFO to pitch", "LFO PITCH", 0),
    mid("lfo_level", "LFO to level", "LFO AMP", 0),
    mid("velocity_level", "Velocity to level", "VEL AMP", 700),
    mid("velocity_filter", "Velocity to filter", "VEL", 0),
    mid("key_filter", "Key to filter", "KEY", 0),
    def("ring_rate", "Ring modulation rate", "RING", Unit::Hertz(ring), (0, 1000), 700),
    pct("ring_mix", "Ring modulation mix", "MIX", 0),
    pct("crush", "Decimator and quantizer", "CRUSH", 0),
    pct("drive", "Drive", "DRIVE", 0),
    names("mode", "Play mode", &["Poly", "Mono", "Legato"], 0),
    time("glide", "Glide", "GLIDE", 0),
    synced("delay_time", "Delay time", 6),
    pct("delay_feedback", "Delay feedback", "FEEDBK", 350),
    pct("delay_mix", "Delay mix", "MIX", 0),
    switch("delay_bounce", "Delay bounces", "BOUNCE", true),
    pct("chorus_rate", "Chorus rate", "RATE", 250),
    pct("chorus_depth", "Chorus depth", "DEPTH", 400),
    pct("chorus_mix", "Chorus mix", "MIX", 0),
    pct("reverb_room", "Reverb room", "ROOM", 500),
    time("reverb_decay", "Reverb decay", "DECAY", 600),
    pct("reverb_mix", "Reverb mix", "MIX", 0),
    mid("pan", "Pan", "PAN", 0),
    pct("volume", "Volume", "VOLUME", 700),
    switch("programs_by_color", "A program for each note color", "BY COLOR", false),
    switch("stretch", "Time stretching", "STRETCH", false),
    switch("stretch_sync", "Stretch to the song's beats", "SYNC", false),
    def("stretch_length", "Stretched length", "LENGTH", Unit::Percent(1000), (100, 8000), 1000),
    def("stretch_ticks", "Length in quarters of a beat", "TICKS", Unit::Count, (1, 128), 16),
    def("stretch_grain", "Grain length", "GRAIN", Unit::Time(grain), (0, 1000), 500),
    pct("stretch_smooth", "Grain smoothing", "SMOOTH", 500),
    def("zone", "Zone to edit", "ZONE", Unit::Count, (1, 2048), 1),
];

/// 5 to 500 ms.
fn grain(v: i32) -> f64 {
    0.005 * 100f64.powf(f64::from(v) / 1000.0)
}

fn show(raw: &[u8]) -> (String, String) {
    let text = state::first_line(raw, DEFS.len());
    let status = if text.is_empty() {
        "A folder, SoundFont, SFZ or audio file. Until one is chosen a built-in sound plays"
    } else if resolve(text).is_none() && resolve(text.trim_end_matches(".dwp")).is_none() {
        "Not found on this computer: a built-in sound plays"
    } else {
        "A folder, SoundFont, SFZ or audio file"
    };
    (text.into(), status.into())
}

const PAGE: Page = Page {
    name: "Lemon Zones",
    word: "ZONES",
    about: "Lemon Studio's multisample player",
    secs: &[
        tab("PLAY", "ZONES", 2, 6),
        sec("FILTER 1", 2, 4),
        sec("FILTER 2", 2, 5),
        line("AMP", 1, 4),
        sec("ENVELOPE", 1, 4),
        sec("LFO", 1, 4),
        line("TO FILTER, PITCH AND LEVEL", 1, 8),
        sec("COLOR", 1, 4),
        line("PLAY", 1, 2),
        sec("DELAY", 1, 4),
        sec("CHORUS", 1, 3),
        line("REVERB", 1, 3),
        sec("OUT", 1, 2),
        tab("ZONES", "ZONES BY KEY AND VELOCITY", 3, 1).panel(WIDTH, &MAP).at(CHOSEN),
        line("THE ZONE", 2, 0).panel(WIDTH, &ROWS),
        line("TIME STRETCH", 1, 6).at(STRETCH),
        sec("PROGRAMS", 1, 1).at(COLORS),
    ],
    picture: None,
    text: Some(crate::def::Line { id: lemon_small_fx::PROGRAM_FILE, heading: "FILE OR FOLDER", show, edit: |raw, text| state::with_text(raw, DEFS.len(), text) }),
};

const WIDTH: f32 = 700.0;

/// What a zone can have of its own, as whole numbers.
const FIELDS: usize = 19;
const LOW: usize = 0;
const SOFT: usize = 2;
const ROOT: usize = 4;
const TRACK: usize = 7;
const GAIN: usize = 8;
const ZONE_PAN: usize = 9;
const FROM: usize = 10;
const Z_CUT: usize = 11;
const Z_RES: usize = 12;
const Z_ATTACK: usize = 13;
const Z_RELEASE: usize = 14;
const GROUP: usize = 15;
const ORDER: usize = 16;
const CHANCE: usize = 17;
const MUTE: usize = 18;

/// The names and ranges of the fields.
const FIELD: [(&str, i32, i32); FIELDS] = [
    ("LOW KEY", 0, 127), ("HIGH KEY", 0, 127), ("SOFTEST", 0, 127), ("LOUDEST", 0, 127), ("ROOT", 0, 127), ("SEMI", -36, 36), ("FINE", -50, 50), ("KEY TRACK", -100, 100),
    ("GAIN", -48, 24), ("PAN", -100, 100), ("START", 0, 1000), ("CUTOFF", 0, 1000), ("RESONANCE", 0, 1000), ("ATTACK", 0, 1000), ("RELEASE", 0, 1000), ("GROUP", 0, 99),
    ("TURNS", 0, 3), ("CHANCE", 0, 100), ("MUTE GROUP", 0, 99),
];

/// What a zone was given; the rest is as its file says.
type Edits = [Option<i32>; FIELDS];

/// The line's name for a zone, both counted from 1.
fn named(program: usize, zone: usize) -> String {
    format!("zone{}_{}", program + 1, zone + 1)
}

fn edits(line: &str) -> Edits {
    let mut all = [None; FIELDS];
    for (k, word) in line.split_whitespace().enumerate().take(FIELDS) {
        all[k] = word.parse::<i32>().ok().map(|x| x.clamp(FIELD[k].1, FIELD[k].2));
    }
    all
}

fn written(all: &Edits) -> String {
    if all.iter().all(Option::is_none) {
        return String::new();
    }
    all.iter().map(|x| x.map_or("-".into(), |x| x.to_string())).collect::<Vec<_>>().join(" ")
}

/// A zone's fields before any are changed.
fn plain(z: &Zone) -> [i32; FIELDS] {
    let order = [crate::bank::Order::All, crate::bank::Order::Cycle, crate::bank::Order::Random, crate::bank::Order::Other];
    let mut f = [0; FIELDS];
    (f[LOW], f[LOW + 1]) = (z.keys.0.into(), z.keys.1.into());
    (f[SOFT], f[SOFT + 1]) = (z.velocities.0.into(), z.velocities.1.into());
    f[ROOT] = (z.root.round() as i32).clamp(0, 127);
    f[TRACK] = (z.track * 100.0).round() as i32;
    f[ZONE_PAN] = (z.pan * 100.0).round() as i32;
    f[Z_CUT] = 1000;
    f[GROUP] = i32::from(z.group);
    f[ORDER] = order.iter().position(|o| *o == z.order).unwrap_or(0) as i32;
    f[CHANCE] = (z.chance * 100.0).round() as i32;
    f[MUTE] = i32::from(z.mute);
    f
}

fn give(z: &mut Zone, e: &Edits) {
    let key = |k: usize, now: u8| e[k].map_or(now, |x| x as u8);
    z.keys = (key(LOW, z.keys.0), key(LOW + 1, z.keys.1));
    z.velocities = (key(SOFT, z.velocities.0), key(SOFT + 1, z.velocities.1));
    if let Some(root) = e[ROOT] {
        // The recording's own cents stay.
        z.root += root as f32 - z.root.round();
    }
    z.root -= e[ROOT + 1].unwrap_or(0) as f32 + e[ROOT + 2].unwrap_or(0) as f32 / 100.0;
    z.track = e[TRACK].map_or(z.track, |x| x as f32 / 100.0);
    z.gain *= 10f32.powf(e[GAIN].unwrap_or(0) as f32 / 20.0);
    z.pan = e[ZONE_PAN].map_or(z.pan, |x| x as f32 / 100.0);
    let len = z.end.saturating_sub(z.start);
    z.start += (len as f32 * e[FROM].unwrap_or(0) as f32 / 1000.0) as usize;
    z.start = z.start.min(z.end.saturating_sub(1));
    if e[Z_CUT].is_some_and(|x| x < 1000) || e[Z_RES].is_some_and(|x| x > 0) {
        let from = z.filter.unwrap_or(Filter { kind: Pass::Low, hz: 20000.0, res: 0.0, key: 0.0, velocity: 0.0, env: None });
        z.filter = Some(Filter {
            hz: e[Z_CUT].map_or(from.hz, |x| crate::def::cutoff(x) as f32),
            res: e[Z_RES].map_or(from.res, |x| x as f32 / 1000.0),
            ..from
        });
    }
    if e[Z_ATTACK].is_some() || e[Z_RELEASE].is_some() {
        let secs = |k: usize, now: f32| e[k].map_or(now, |x| crate::def::seconds(x) as f32);
        // One that has only an attack rings as long as the rest lets it.
        let from = z.amp.unwrap_or(Adsr { attack: 0.0, hold: 0.0, decay: 0.0, sustain: 1.0, release: 60.0 });
        z.amp = Some(Adsr { attack: secs(Z_ATTACK, from.attack), release: secs(Z_RELEASE, from.release).max(0.005), ..from });
        z.release = e[Z_RELEASE].map_or(z.release, |x| crate::def::seconds(x) as f32);
    }
    z.group = e[GROUP].map_or(z.group, |x| x as u16);
    z.order = e[ORDER].map_or(z.order, |x| [crate::bank::Order::All, crate::bank::Order::Cycle, crate::bank::Order::Random, crate::bank::Order::Other][x as usize]);
    z.chance = e[CHANCE].map_or(z.chance, |x| x as f32 / 100.0);
    z.mute = e[MUTE].map_or(z.mute, |x| x as u16);
}

/// The program the page shows, with its zones as their files have them, and its place.
fn pictured(raw: &[u8], v: &[i32]) -> Option<(Arc<Bank>, usize)> {
    let path = state::first_line(raw, COUNT);
    let bank = Bank::in_use(path, like(path))?;
    let program = (v[PROGRAM].max(1) as usize - 1).min(bank.programs.len().checked_sub(1)?);
    Some((bank, program))
}

/// The fields of a zone as they are now.
fn now(raw: &[u8], program: usize, k: usize, z: &Zone) -> [i32; FIELDS] {
    let (from, e) = (plain(z), edits(state::piece(state::text(raw, COUNT), &named(program, k))));
    std::array::from_fn(|n| e[n].unwrap_or(from[n]))
}

/// The state with one field of a zone changed; `None`: as its file says.
fn with(raw: &[u8], program: usize, zone: usize, set: &[(usize, Option<i32>)]) -> Vec<u8> {
    let name = named(program, zone);
    let mut e = edits(state::piece(state::text(raw, COUNT), &name));
    for &(k, x) in set {
        e[k] = x.map(|x| x.clamp(FIELD[k].1, FIELD[k].2));
    }
    state::with_piece(raw, COUNT, &name, &written(&e))
}

const SMALL: Font = Font::new(10).bold();

const MAP: [Control; 1] = [Control::Graph {
    id: "zone",
    rect: Rect::new(0.0, 0.0, WIDTH, 190.0),
    help: "Click a zone to hear and edit it, again for the one under it; drag its edges to give it other keys and velocities; right-click undoes that",
    draw: draw_map,
    edit: edit_map,
}];

/// A zone's rectangle: left, bottom, right and top, 0..1.
fn place(f: &[i32; FIELDS]) -> [f32; 4] {
    let x = |k: i32| k as f32 / 128.0;
    [x(f[LOW]), x(f[SOFT]), x(f[LOW + 1] + 1), x(f[SOFT + 1] + 1)]
}

fn draw_map(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], _mouse: Option<(f32, f32)>) {
    c.fill_rect(r, plug::TRACK);
    // The Cs.
    for o in 1..11 {
        c.fill_rect(Rect::new((r.x + r.w * (12 * o) as f32 / 128.0).round(), r.y, 1.0, r.h), plug::FAINT.with_alpha(60));
    }
    let Some((bank, program)) = pictured(raw, v) else {
        let lh = c.line_height(SMALL);
        return c.text_center(SMALL, Rect::new(r.x, (r.cy() - lh / 2.0).round(), r.w, lh), plug::DIM, os_ui::lang::t("Loading..."));
    };
    let zones = &bank.programs[program].zones;
    let chosen = chosen(v, zones.len());
    let mut show = |k: usize| {
        let [a, b, e, t] = place(&now(raw, program, k, &zones[k]));
        let q = Rect::new(r.x + r.w * a, r.y + r.h * (1.0 - t), (r.w * (e - a)).max(2.0), (r.h * (t - b)).max(2.0));
        let col = if k == chosen { brand::MAIN } else { plug::DIM };
        c.fill_rect(q, col.with_alpha(if k == chosen { 70 } else { 25 }));
        for edge in [Rect { h: 1.0, ..q }, Rect { w: 1.0, ..q }, Rect { y: q.bottom() - 1.0, h: 1.0, ..q }, Rect { x: q.right() - 1.0, w: 1.0, ..q }] {
            c.fill_rect(edge, col.with_alpha(170));
        }
    };
    (0..zones.len()).filter(|k| *k != chosen).for_each(&mut show);
    if chosen < zones.len() {
        show(chosen);
    }
    c.text(SMALL, r.x + 6.0, r.y + 4.0, brand::TEXT, &format!("{} / {}", chosen + 1, zones.len()));
}

fn chosen(v: &[i32], count: usize) -> usize {
    (v[CHOSEN].max(1) as usize - 1).min(count.saturating_sub(1))
}

fn edit_map(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let (bank, program) = pictured(raw, v)?;
    let zones = &bank.programs[program].zones;
    let at = chosen(v, zones.len());
    let f = now(raw, program, at, zones.get(at)?);
    let step = |x: f32| (x * 128.0).round() as i32;
    let (x, y) = s.to;
    if s.first {
        s.held = usize::MAX;
        if s.right {
            return Some(with(raw, program, at, &[(LOW, None), (LOW + 1, None), (SOFT, None), (SOFT + 1, None)]));
        }
        let [a, b, e, t] = place(&f);
        let within = |p: f32, a: f32, b: f32, near: f32| p > a - near && p < b + near;
        let far = [(LOW, (x - a).abs() / s.near.0), (LOW + 1, (x - e).abs() / s.near.0), (SOFT, (y - b).abs() / s.near.1), (SOFT + 1, (y - t).abs() / s.near.1)];
        if within(x, a, e, s.near.0) && within(y, b, t, s.near.1) {
            s.held = far.into_iter().filter(|f| f.1 <= 1.0).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(usize::MAX, |f| f.0);
        }
        if s.held != usize::MAX {
            return None;
        }
        let hit = |k: &usize| {
            let [a, b, e, t] = place(&now(raw, program, *k, &zones[*k]));
            (a..e).contains(&x) && (b..t).contains(&y)
        };
        // The next one there after the one that is chosen.
        let next = (1..=zones.len()).map(|k| (at + k) % zones.len()).find(hit)?;
        s.play = Some((x * 128.0).clamp(0.0, 127.0) as u8);
        return crate::deep::drawn::with_values(raw, COUNT, &[(CHOSEN, next as i32 + 1)]);
    }
    let to = match s.held {
        LOW => step(x).min(f[LOW + 1]),
        1 => (step(x) - 1).max(f[LOW]),
        SOFT => step(y).min(f[SOFT + 1]),
        3 => (step(y) - 1).max(f[SOFT]),
        _ => return None,
    };
    Some(with(raw, program, at, &[(s.held, Some(to))]))
}

const ACROSS: usize = 5;

macro_rules! slider {
    ($k:expr, $id:literal, $help:literal) => {
        Control::Graph {
            id: $id,
            rect: Rect::new((($k - ROOT) % ACROSS) as f32 * 140.0, (($k - ROOT) / ACROSS) as f32 * 42.0, 134.0, 30.0),
            help: $help,
            draw: |c, r, raw, v, _| draw_slider(c, r, raw, v, $k),
            edit: |raw, v, s| edit_slider(raw, v, s, $k),
        }
    };
}

const ROWS: [Control; FIELDS - ROOT] = [
    slider!(4, "zone_root", "The key that plays the zone as it was recorded; right-click undoes a change"),
    slider!(5, "zone_semi", "The zone's pitch in semitones"),
    slider!(6, "zone_fine", "The zone's pitch in cents"),
    slider!(7, "zone_track", "How far the zone's pitch follows the keys"),
    slider!(8, "zone_gain", "The zone's level in decibels, beside its file's"),
    slider!(9, "zone_pan", "The zone's place between left and right"),
    slider!(10, "zone_start", "Where in the recording the zone starts"),
    slider!(11, "zone_cutoff", "The zone's own filter, before the two for all zones"),
    slider!(12, "zone_resonance", "The resonance of the zone's own filter"),
    slider!(13, "zone_attack", "The time the zone fades in"),
    slider!(14, "zone_release", "The time the zone fades out after its key"),
    slider!(15, "zone_group", "Zones of one trigger group take turns; 0 is none"),
    slider!(16, "zone_turns", "How the zones of a trigger group take turns"),
    slider!(17, "zone_chance", "How often the zone plays when it is asked"),
    slider!(18, "zone_mute", "A zone ends those that play in its mute group; 0 is none"),
];

/// A field in words.
fn worded(k: usize, x: i32) -> String {
    match k {
        ROOT => format!("{}{}", ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"][x as usize % 12], x / 12),
        GAIN => format!("{x} dB"),
        TRACK | CHANCE => format!("{x}%"),
        FROM | Z_RES => format!("{}%", x / 10),
        Z_CUT if x >= 1000 => "Off".into(),
        Z_CUT => format!("{:.0} Hz", crate::def::cutoff(x)),
        Z_ATTACK | Z_RELEASE => format!("{:.2} s", crate::def::seconds(x)),
        ORDER => ["All", "Cycle", "Random", "No repeats"][x.clamp(0, 3) as usize].into(),
        _ => x.to_string(),
    }
}

fn draw_slider(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], k: usize) {
    let (name, low, high) = FIELD[k];
    let value = pictured(raw, v).and_then(|(b, p)| {
        let zones = &b.programs[p].zones;
        let at = chosen(v, zones.len());
        Some(now(raw, p, at, zones.get(at)?)[k])
    });
    let bar = Rect::new(r.x + 4.0, r.bottom() - 6.0, r.w - 8.0, 2.0);
    c.fill_rect(bar, plug::TICK);
    c.text(SMALL, r.x + 4.0, r.y + 4.0, plug::DIM, os_ui::lang::t(name));
    if let Some(x) = value {
        c.fill_rect(Rect { w: bar.w * (x - low) as f32 / (high - low) as f32, ..bar }, brand::MAIN);
        c.text_right(SMALL, r.right() - 4.0, r.y + 4.0, brand::TEXT, &worded(k, x));
    }
}

fn edit_slider(raw: &[u8], v: &[i32], s: &mut Stroke, k: usize) -> Option<Vec<u8>> {
    let (bank, program) = pictured(raw, v)?;
    let at = chosen(v, bank.programs[program].zones.len());
    let (_, low, high) = FIELD[k];
    let x = low + (s.to.0.clamp(0.0, 1.0) * (high - low) as f32).round() as i32;
    let set = (!s.right).then_some(x);
    Some(with(raw, program, at, &[(k, set)]))
}

/// The starter library's instrument whose sound a name suggests.
pub fn like(name: &str) -> &'static str {
    const WORDS: [(&str, &str); 34] = [
        ("rhodes", "Tine Electric Piano"), ("e-piano", "Tine Electric Piano"), ("epiano", "Tine Electric Piano"), ("electric piano", "Tine Electric Piano"),
        ("wurl", "Reed Electric Piano"), ("felt", "Felt Piano"), ("piano", "Studio Piano"), ("grand", "Studio Piano"), ("organ", "Drawbar Organ"),
        ("vibra", "Vibraphone"), ("vibes", "Vibraphone"), ("bell", "Music Box"), ("music box", "Music Box"), ("celest", "Music Box"),
        ("marimba", "Marimba"), ("xylo", "Marimba"), ("kalimba", "Marimba"), ("upright", "Upright Bass"), ("acoustic bass", "Upright Bass"), ("double bass", "Upright Bass"),
        ("pick", "Pick Bass"), ("slap", "Finger Bass"), ("808", "Analog Bass"), ("sub", "Analog Bass"), ("synth bass", "Analog Bass"), ("bass", "Finger Bass"),
        ("nylon", "Nylon Guitar"), ("classic", "Nylon Guitar"), ("guitar", "Steel Guitar"), ("harp", "Nylon Guitar"),
        ("choir", "Choir"), ("vox", "Choir"), ("voice", "Choir"), ("strin", "String Ensemble"),
    ];
    let name = name.to_lowercase();
    WORDS.iter().find(|w| name.contains(w.0)).map_or("Tine Electric Piano", |w| w.1)
}

/// The programs with what their zones were given, and the bank they come from, which the editor pictures.
pub struct Programs {
    own: Bank,
    _from: Arc<Bank>,
}

/// One zone sounding, with what it has of its own.
#[derive(Clone, Copy)]
struct Layer {
    play: Play,
    amp: Env,
    env: Env,
    svf: [Svf; 2],
    /// The number of its mute group's newest zone when it began.
    turn: u32,
    level: f32,
}

pub struct Sampler {
    bank: Option<Arc<Programs>>,
    /// How many zones each mute group has started.
    mutes: [u32; 100],
    noise: Noise,
    count: u32,
    last: [u16; 100],
    lfo: Phase,
    crusher: Crusher,
    chorus: Chorus,
    echo: Echo,
    room: Room,
}

pub struct Voice {
    plays: [Option<Layer>; LAYERS],
    program: usize,
    amp: Env,
    env: Env,
    svf: [[Svf; 4]; 2],
    lfo: Phase,
    ring: Phase,
    held: f32,
    t: f32,
    quiet: f32,
    release: f32,
}

impl Sampler {
    fn way(c: &Ctx) -> Way {
        Way {
            hold: match c.v[LOOP] {
                1 => Some(Hold::Off),
                2 | 4 => Some(Hold::Loop),
                3 => Some(Hold::Sustain),
                5 => Some(Hold::Shot),
                _ => None,
            },
            bounce: c.v[LOOP] == 4,
            backward: c.on(REVERSE),
            from: c.n(START),
            stretch: c.on(STRETCH).then(|| Stretch {
                length: if c.on(SYNC) { Length::Seconds(c.v[TICKS] as f32 * 15.0 / c.tempo) } else { Length::Times(c.v[TIMES] as f32 / 1000.0) },
                grain: grain(c.v[GRAIN]) as f32,
                smooth: c.n(SMOOTH),
            }),
        }
    }

    fn program(bank: &Bank, n: &Note, c: &Ctx) -> usize {
        // Past the last program the last one plays.
        let at = c.v[PROGRAM].max(1) as usize - 1 + if c.on(COLORS) { usize::from(n.channel) } else { 0 };
        at.min(bank.programs.len().saturating_sub(1))
    }

    fn strike(&mut self, n: &Note, c: &Ctx) -> [Option<Layer>; LAYERS] {
        let mut plays = [None; LAYERS];
        if let Some(bank) = self.bank.as_deref().map(|b| &b.own) {
            let program = Self::program(bank, n, c);
            let (count, at) = bank.pick(program, n.key, n.velocity, self.count, &mut self.last, &mut self.noise);
            // Zones struck together do not end each other.
            for &z in &at[..count] {
                let g = &mut self.mutes[usize::from(bank.programs[program].zones[z].mute).min(99)];
                *g = g.wrapping_add(1);
            }
            for (p, &z) in plays.iter_mut().zip(&at[..count]) {
                let zone = &bank.programs[program].zones[z];
                let turn = self.mutes[usize::from(zone.mute).min(99)];
                *p = Some(Layer { play: Play::new(z, zone, &Self::way(c)), amp: Env::default(), env: Env::default(), svf: Default::default(), turn, level: 1.0 });
            }
        }
        self.count = self.count.wrapping_add(1);
        plays
    }

    /// One of the two filters over a block.
    fn filter(svf: &mut [Svf; 4], kind: i32, share: f32, emphasis: f32, shape: f32, rate: f32, l: &mut [f32], r: &mut [f32]) {
        if kind == 0 {
            return;
        }
        let share = share.clamp(0.0, 1.0);
        let t = Tuned::new(20.0 * 1000f32.powf(share), emphasis * 0.96, rate);
        // The vowels from "oo" over "ah" to "ee": two humps.
        let vowel = [(300.0, 800.0), (500.0, 900.0), (780.0, 1200.0), (480.0, 1900.0), (290.0, 2300.0)];
        let at = share * 3.999;
        let (i, f) = (at as usize, at.fract());
        let hump = |k: usize| {
            let of = |v: (f32, f32)| if k == 0 { v.0 } else { v.1 };
            Tuned::new(of(vowel[i]) + (of(vowel[i + 1]) - of(vowel[i])) * f, 0.75 + 0.2 * emphasis, rate)
        };
        let humps = (hump(0), hump(1));
        for (c, x) in [l, r].into_iter().enumerate() {
            for x in x {
                let y = if kind == 5 {
                    0.6 * svf[c].step(*x, &humps.0).1 + 0.45 * svf[c + 2].step(*x, &humps.1).1
                } else {
                    let (low, band, high) = svf[c].step(*x, &t);
                    match kind {
                        1 => low,
                        2 => high,
                        3 => band,
                        _ => low + high,
                    }
                };
                *x = if shape > 0.0 { (drive(y, shape) * 1.1).clamp(-0.95, 0.95) } else { y };
            }
        }
    }
}

impl Layer {
    /// Adds a stretch of the zone, through its own filter and envelope.
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, z: &Zone, way: &Way, pitch: f32, n: &Note, muted: bool, rate: f32, l: &mut [f32], r: &mut [f32]) {
        let len = l.len();
        if z.filter.is_none() && z.amp.is_none() && z.mute == 0 {
            return self.play.add(z, way, pitch, n.on, rate, l, r);
        }
        let dt = 1.0 / rate;
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        self.play.add(z, way, pitch, n.on, rate, &mut a[..len], &mut b[..len]);
        if let Some(f) = &z.filter {
            let env = f.env.map_or(0.0, |(e, depth)| {
                (0..len).for_each(|_| _ = self.env.step(&e, dt));
                depth * self.env.level()
            });
            let cents = env + f.key * (n.pitch - 60.0) + f.velocity * n.velocity;
            let t = Tuned::new((f.hz * 2f32.powf(cents / 1200.0)).clamp(20.0, 0.45 * rate), f.res * 0.95, rate);
            for (svf, x) in self.svf.iter_mut().zip([&mut a[..len], &mut b[..len]]) {
                for x in x {
                    let (low, band, high) = svf.step(*x, &t);
                    *x = match f.kind {
                        Pass::Low => low,
                        Pass::High => high,
                        Pass::Band => band,
                        Pass::Stop => low + high,
                    };
                }
            }
        }
        // A one-shot plays out whatever its key does.
        let shot = Sampler::shot(z, way);
        for i in 0..len {
            let e = z.amp.map_or(1.0, |amp| if shot && self.amp.level() >= 1.0 { 1.0 } else { self.amp.step(&amp, dt) });
            if muted {
                self.level = (self.level - 200.0 * dt).max(0.0);
            }
            l[i] += a[i] * e * self.level;
            r[i] += b[i] * e * self.level;
        }
    }

    fn done(&self) -> bool {
        self.play.done() || self.amp.done() || self.level <= 0.0
    }
}

impl Sound for Sampler {
    type Voice = Voice;
    type Bank = Programs;

    fn new(rate: f32) -> Sampler {
        Sampler {
            bank: None,
            mutes: [0; 100],
            noise: Noise::new(3),
            count: 0,
            last: [0; 100],
            lfo: Phase(0.0),
            crusher: Crusher::default(),
            chorus: Chorus::new(rate),
            echo: Echo::new(rate),
            room: Room::new(rate),
        }
    }

    fn load(text: &str) -> Option<Programs> {
        let path = state::piece(text, "").trim();
        let own = || Bank::starter(like(path));
        let from = if path.is_empty() { own() } else { Bank::open(path).ok().or_else(own) }?;
        let mut own = Bank::clone(&from);
        for (name, line) in text.lines().skip(1).filter_map(|l| l.split_once('=')) {
            let place = || name.strip_prefix("zone")?.split_once('_').and_then(|(p, z)| Some((p.parse::<usize>().ok()?.checked_sub(1)?, z.parse::<usize>().ok()?.checked_sub(1)?)));
            if let Some(z) = place().and_then(|(p, z)| own.programs.get_mut(p)?.zones.get_mut(z)) {
                give(z, &edits(line));
            }
        }
        Some(Programs { own, _from: from })
    }

    fn take(&mut self, bank: Option<Arc<Programs>>) -> Option<Arc<Programs>> {
        std::mem::replace(&mut self.bank, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        [Mode::Poly(48), Mode::Mono, Mode::Legato][c.v[MODE].clamp(0, 2) as usize]
    }

    fn glide(&self, c: &Ctx) -> f32 {
        c.secs(GLIDE)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let plays = self.strike(n, c);
        let program = self.bank.as_ref().map_or(0, |b| Self::program(&b.own, n, c));
        let release = self.bank.as_ref().map_or(0.0, |b| {
            let zones = &b.own.programs.get(program).map_or(&[][..], |p| &p.zones);
            plays.iter().flatten().map(|p| zones[p.play.zone].release).fold(0.0, f32::max)
        });
        Voice {
            plays,
            program,
            amp: Env::default(),
            env: Env::default(),
            svf: Default::default(),
            lfo: Phase(0.0),
            ring: Phase(0.0),
            held: self.noise.next(),
            t: 0.0,
            quiet: 0.0,
            release,
        }
    }

    fn follow(&mut self, v: &mut Voice, n: &Note, c: &Ctx, legato: bool) {
        // Legato goes on in the recording that sounds, while one does.
        if !legato || v.plays.iter().flatten().all(Layer::done) {
            v.plays = self.strike(n, c);
            v.program = self.bank.as_ref().map_or(0, |b| Self::program(&b.own, n, c));
            v.amp = Env::default();
            v.env.retrigger();
            v.t = 0.0;
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
        for p in v.plays.iter_mut().flatten() {
            p.amp.release();
            p.env.release();
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let Some(bank) = self.bank.clone() else { return false };
        let Some(program) = bank.own.programs.get(v.program) else { return false };
        let len = l.len();
        let dt = 1.0 / c.rate;
        let span = len as f32 * dt;
        let step = slow(c.v[LFO_RATE]) as f32 * span;
        let t = if c.on(LFO_FREE) { self.lfo.0 } else { v.lfo.0 };
        if v.lfo.0 + step >= 1.0 {
            v.held = self.noise.next();
        }
        v.lfo.step(step);
        let lfo = sway(c.v[LFO_SHAPE], t, v.held) * (v.t / c.secs(LFO_DELAY).max(1e-3)).min(1.0);
        let env = Adsr { attack: c.secs(ENV), hold: 0.0, decay: c.secs(ENV + 1), sustain: c.n(ENV + 2), release: c.secs(ENV + 3) };
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        let env = v.env.level();
        let pitch = n.pitch + c.v[TUNE] as f32 + c.v[FINE] as f32 / 100.0 + 24.0 * c.n(ENV_PITCH) * env + 4.0 * c.n(LFO_PITCH) * lfo;
        let way = Self::way(c);
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        let (mut alive, mut shot) = (false, false);
        for p in v.plays.iter_mut().flatten() {
            // Another program or file since the note began: its zones are gone.
            let Some(z) = program.zones.get(p.play.zone).filter(|_| !p.done()) else { continue };
            let muted = z.mute > 0 && p.turn != self.mutes[usize::from(z.mute).min(99)];
            p.add(z, &way, pitch, n, muted, c.rate, &mut a[..len], &mut b[..len]);
            alive |= !p.done();
            shot |= Self::shot(z, &way);
        }
        let to_filter = c.n(ENV_FILTER) * env * 0.7 + c.n(LFO_FILTER) * lfo * 0.3 + c.n(VEL_FILTER) * (n.velocity - 0.5) * 0.6 + c.n(KEY_FILTER) * (n.pitch - 60.0) / 120.0;
        let (a, b) = (&mut a[..len], &mut b[..len]);
        let mut second = None;
        if c.on(PARALLEL) && c.v[FILTER[1]] != 0 {
            let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
            x[..len].copy_from_slice(a);
            y[..len].copy_from_slice(b);
            second = Some((x, y));
        }
        for (k, at) in FILTER.into_iter().enumerate() {
            let (x, y) = match &mut second {
                Some((x, y)) if k == 1 => (&mut x[..len], &mut y[..len]),
                _ => (&mut *a, &mut *b),
            };
            Self::filter(&mut v.svf[k], c.v[at], c.n(at + 1) + to_filter, c.n(at + 2), c.n(at + 3), c.rate, x, y);
        }
        if let Some((x, y)) = second {
            for i in 0..len {
                a[i] = 0.5 * (a[i] + x[i]);
                b[i] = 0.5 * (b[i] + y[i]);
            }
        }
        // A file's own release is heard where it is the longer one.
        let amp = Adsr { attack: c.secs(AMP), hold: 0.0, decay: c.secs(AMP + 1), sustain: c.n(AMP + 2), release: c.secs(AMP + 3).max(v.release) };
        let velocity = c.n(VEL_LEVEL);
        let gain = if velocity >= 0.0 { 1.0 - velocity * (1.0 - n.velocity) } else { 1.0 + velocity * n.velocity } * (1.0 + 0.5 * c.n(LFO_LEVEL) * (lfo - c.n(LFO_LEVEL).signum()));
        let (mix, ring_step) = (c.n(RING + 1), ring(c.v[RING]) as f32 * dt);
        let mut loud = 0.0f32;
        for i in 0..len {
            let e = if shot { v.amp.level().max((v.t * 2000.0).min(1.0)) } else { v.amp.step(&amp, dt) } * gain;
            let m = 1.0 - mix + mix * sine(v.ring.step(ring_step));
            l[i] += a[i] * e * m;
            r[i] += b[i] * e * m;
            loud = loud.max((a[i] * e).abs()).max((b[i] * e).abs());
            v.t += dt;
        }
        v.quiet = if loud > 1e-5 { 0.0 } else { v.quiet + span };
        // A filter's ring after the recording's end is heard out.
        (alive || v.quiet < 0.05) && (shot || !v.amp.done())
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        self.lfo.step(slow(c.v[LFO_RATE]) as f32 * l.len() as f32 / c.rate);
        self.crusher.run(l, r, c.n(CRUSH));
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x = drive(*x, c.n(DRIVE));
        }
        if c.v[CHORUS + 2] > 0 {
            self.chorus.run(l, r, 0.05 + 5.0 * c.n(CHORUS), c.n(CHORUS + 1), c.n(CHORUS + 2));
        }
        if c.v[DELAY + 2] > 0 {
            self.echo.run(l, r, crate::def::length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1), 8000.0, c.n(DELAY + 2), c.on(BOUNCE));
        }
        if c.v[REVERB + 2] > 0 {
            self.room.run(l, r, c.secs(REVERB + 1).max(0.1), 0.3 + 1.7 * c.n(REVERB), 7000.0, c.n(REVERB + 2));
        }
        let pan = c.n(PAN);
        let g = c.n(VOLUME) * 1.4;
        for (x, y) in l.iter_mut().zip(r) {
            *x *= g * (1.0 - pan).min(1.0);
            *y *= g * (1.0 + pan).min(1.0);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let echo = if c.v[DELAY + 2] > 0 { crate::mini::echo_tail(crate::def::length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1)) } else { 0.0 };
        let room = if c.v[REVERB + 2] > 0 { c.secs(REVERB + 1) * 1.2 } else { 0.0 };
        echo.max(room) + 0.1
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echo.clear();
        self.room.clear();
    }
}

impl Sampler {
    fn shot(z: &Zone, way: &Way) -> bool {
        way.hold.unwrap_or(z.hold) == Hold::Shot
    }
}

/// The path among a state's words that says most: a program, a bank of sounds, or the folder of its recordings.
fn path_in(words: &[String]) -> Option<String> {
    let ends = |w: &str, kinds: &[&str]| kinds.iter().any(|k| w.to_ascii_lowercase().ends_with(k));
    let looks = |w: &&String| w.contains(['\\', '/']);
    if let Some(w) = words.iter().filter(looks).find(|w| ends(w, &[".dwp", ".sf2", ".sfz"])) {
        return Some(w.clone());
    }
    let files: Vec<&String> = words.iter().filter(looks).filter(|w| ends(w, &[".wav", ".flac", ".wv", ".ogg", ".aif", ".aiff", ".mp3"])).collect();
    let first = files.first()?;
    // Several recordings of one folder are its zones.
    let folder = |w: &str| w.rfind(['\\', '/']).map(|i| w[..i].to_string());
    let own = folder(first)?;
    Some(if files.iter().any(|w| w != first) && files.iter().all(|w| folder(w).as_ref() == Some(&own)) { own } else { (*first).clone() })
}

instrument!(Zones, Sampler, PAGE, DEFS, "lemon-zones", b"LemonStudioZones", [Sampler], &["DirectWave", "DirectWave Player"],
    const WAS: &'static [usize] = &[COLORS];,
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = path_in(words).unwrap_or_default();
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;

    #[test]
    fn a_state_names_its_recordings() {
        let find = |w: &[&str]| path_in(&w.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert_eq!(find(&["noise", r"C:\Sounds\Strings.dwp", r"C:\Sounds\a_C5.wav"]).as_deref(), Some(r"C:\Sounds\Strings.dwp"));
        assert_eq!(find(&[r"C:\Sounds\a_C5.wav", r"C:\Sounds\a_C6.wav"]).as_deref(), Some(r"C:\Sounds"));
        assert_eq!(find(&[r"C:\Sounds\a_C5.wav"]).as_deref(), Some(r"C:\Sounds\a_C5.wav"));
        assert_eq!(find(&["DirectWave", "Zone 1"]), None);
    }

    #[test]
    fn a_name_finds_a_like_instrument() {
        assert_eq!(like(r"C:\DirectWave\Grand Piano.dwp"), "Studio Piano");
        assert_eq!(like("Solo Strings"), "String Ensemble");
        assert!(like("") == "Tine Electric Piano" && os_library::instruments::instrument(like("")).is_some());
    }

    fn settings() -> Vec<i32> {
        DEFS.iter().map(|d| d.start).collect()
    }

    /// Two recordings, a low and a high one, in a folder.
    fn pair() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, hz) in [("a_C5+KC0-B5.wav", 220.0), ("b_C6+KC6-B9.wav", 880.0)] {
            let mut wav = Vec::new();
            let x: Vec<f32> = (0..48000).flat_map(|i| [0.5 * sine((i as f32 * hz / 48000.0).fract()); 2]).collect();
            os_engine::wav::write_f32_stereo(&mut wav, 48000, &x).unwrap();
            std::fs::write(dir.path().join(name), wav).unwrap();
        }
        dir
    }

    fn heard(text: &str, notes: &[(u8, u8)], v: &[i32]) -> Vec<f32> {
        let mut p = Voices::<Zones>::new(48000.0);
        p.sound.take(Sampler::load(text).map(Arc::new));
        let mut out = Vec::new();
        for &(channel, key) in notes {
            p.note_from(channel, key, 1.0, None, v);
            let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
            p.render(&mut l, &mut r, v);
            out.extend(l);
        }
        out
    }

    fn hz(x: &[f32]) -> f32 {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * 48000.0 / x.len() as f32
    }

    #[test]
    fn a_zone_is_edited_by_itself() {
        let dir = pair();
        let mut raw = state::with_text(&state::blank::<Zones>(), COUNT, dir.path().to_str().unwrap());
        let _open = Bank::open(dir.path().to_str().unwrap()).unwrap();
        let v = settings();
        let play = |raw: &[u8], key| heard(state::text(raw, COUNT), &[(0, key)], &v);
        assert!((hz(&play(&raw, 60)) - 220.0).abs() < 8.0 && (hz(&play(&raw, 72)) - 880.0).abs() < 12.0);
        // The low zone's right edge, at key 72, to key 84, and an octave up.
        let mut s = Stroke { to: (72.0 / 128.0, 0.5), first: true, near: (0.007, 0.03), held: usize::MAX, ..Default::default() };
        assert_eq!(edit_map(&raw, &v, &mut s), None);
        assert_eq!(s.held, LOW + 1);
        (s.first, s.to) = (false, (84.0 / 128.0, 0.5));
        raw = edit_map(&raw, &v, &mut s).unwrap();
        raw = with(&raw, 0, 0, &[(ROOT + 1, Some(12)), (Z_CUT, Some(400))]);
        let bank = Sampler::load(state::text(&raw, COUNT)).unwrap();
        let zones = &bank.own.programs[0].zones;
        assert_eq!((zones[0].keys, zones[1].keys), ((0, 83), (72, 119)));
        assert!(zones[0].filter.is_some() && zones[1].filter.is_none());
        assert!((hz(&play(&raw, 60)) - 440.0).abs() < 12.0);
        // A right click takes the ranges back, and the rest of the zone's settings stay.
        raw = edit_map(&raw, &v, &mut Stroke { first: true, right: true, ..s }).unwrap();
        let line = state::piece(state::text(&raw, COUNT), "zone1_1");
        assert_eq!((edits(line)[LOW + 1], edits(line)[ROOT + 1]), (None, Some(12)));
        assert_eq!(state::first_line(&raw, COUNT), dir.path().to_str().unwrap());
        // Another file has other zones.
        let other = (PAGE.text.as_ref().unwrap().edit)(&raw, "/other.sfz");
        assert_eq!(state::text(&other, COUNT), "/other.sfz");
    }

    #[test]
    fn a_mute_group_ends_what_plays_in_it() {
        let dir = pair();
        let path = dir.path().to_str().unwrap().to_string();
        let mute = |on: bool| {
            let line = written(&std::array::from_fn(|k| (k == MUTE && on).then_some(4)));
            let text = state::put_piece(&state::put_piece(&path, "zone1_1", &line), "zone1_2", &line);
            let x = heard(&text, &[(0, 60), (0, 72)], &settings());
            // What is left of the first note under the second.
            let (mut a, mut b) = (0.0, 0.0);
            for (i, x) in x[12000..19200].iter().enumerate() {
                let t = std::f32::consts::TAU * i as f32 * 220.0 / 48000.0;
                (a, b) = (a + x * t.cos(), b + x * t.sin());
            }
            a.hypot(b) / 3600.0
        };
        let (on, off) = (mute(true), mute(false));
        assert!(off > 0.05 && on < 0.02 * off, "{on} {off}");
    }

    #[test]
    fn note_colors_play_programs() {
        let dir = tempfile::tempdir().unwrap();
        let from = pair();
        for (sub, name) in [("1", "a_C5+KC0-B5.wav"), ("2", "b_C6+KC6-B9.wav")] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
            std::fs::copy(from.path().join(name), dir.path().join(sub).join("x_C5.wav")).unwrap();
        }
        let mut v = settings();
        let text = dir.path().to_str().unwrap();
        assert!((hz(&heard(text, &[(1, 60)], &v)) - 220.0).abs() < 8.0);
        v[COLORS] = 1;
        assert!((hz(&heard(text, &[(1, 60)], &v)) - 880.0).abs() < 12.0);
        assert!((hz(&heard(text, &[(0, 60)], &v)) - 220.0).abs() < 8.0);
    }
}
