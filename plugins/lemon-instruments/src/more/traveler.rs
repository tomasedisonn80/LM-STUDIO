// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Traveler: each key moves over a sample along a path of its own, as a hand moves a record.
//!
//! It plays the channels of FL's Wave Traveller, whose manual page its controls follow: every key has a patch with a
//! part of the sample, a path through any number of points with the manual's curves, a volume curve, mutes, a length
//! in steps or a speed, and fades. The saved state's layout is not public: a file's bytes are kept, and its keys play
//! Lemon Studio's own patches. The twelve of [`KIT`] come again in every octave until a key is given one of its own.
//!
//! The state's text is the sample's path, then a line for every key that was changed: its number and its
//! [`Patch::line`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::SystemTime;

use lemon_small_fx::live::Live;
use lemon_small_fx::view::{graph_grid, graph_line, graph_xy};
use lemon_small_fx::{Card, Control, Picked, Stroke};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use super::path::{height, Bow, Patch, Point, BOWS, FINE, MOST, MUTES, PERCENT, STEPS};
use super::tape::{self, Tape};
use crate::def::{def, line, made, names, sec, Area, Def, Line, Page, Unit, FILE};
use crate::{instrument, Instrument};
use crate::parts::smooth;
use crate::state::{self, Block};
use crate::voices::{Ctx, Mode, Note, Sound};

const KEY: usize = 0;
const SHOWS: usize = 1;
const VOLUME: usize = 2;
const SIZE: usize = 3;

const KEYS: usize = 128;

fn defs() -> Vec<Def> {
    static NAMES: LazyLock<&'static [&'static str]> = LazyLock::new(|| {
        const OCTAVE: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        Vec::leak((0..KEYS).map(|k| made(format!("{}{}", OCTAVE[k % 12], k / 12))).collect())
    });
    vec![
        def("key", "Key to edit", "KEY", Unit::Named(*NAMES), (0, KEYS as i32 - 1), 60),
        names("shows", "Curve to edit", &["Path", "Volume"], 0),
        crate::def::pct("volume", "Volume", "VOLUME", 800),
    ]
}

const PAGE: Page = Page {
    name: "Lemon Traveler",
    word: "TRAVELER",
    about: "Lemon Studio's scratching sample player",
    secs: &[line("EDIT", 1, 2), sec("OUT", 1, 1)],
    picture: None,
    text: Some(Line { id: FILE, heading: "SAMPLE", show: tape::shown::<SIZE>, edit: |b, t| state::with_first_line(b, SIZE, t) }),
};

/// The patches a new instance has, by name: the way between points, the steps, the points (%), and the eighths of the
/// phrase that are heard.
const KIT: [(&str, Bow, f32, &[i32], u8); 12] = [
    ("Forward", Bow::Line, 8.0, &[0, 100], 0xff),
    ("Backward", Bow::Line, 4.0, &[100, 0], 0xff),
    ("There and back", Bow::HalfCosine, 4.0, &[0, 100, 0], 0xff),
    ("Baby", Bow::HalfCosine, 4.0, &[0, 40, 0, 40, 0, 40, 0, 40, 0], 0xff),
    ("Forward cuts", Bow::HalfCosine, 4.0, &[0, 50, 0, 50, 0, 50, 0, 50, 0], 0x55),
    ("Tear", Bow::HalfCosine, 4.0, &[0, 25, 30, 60, 40, 35, 10, 5, 0], 0xff),
    ("Chirp", Bow::HalfCosine, 4.0, &[0, 60, 0, 60, 0, 60, 0, 60, 0], 0x99),
    ("Transformer", Bow::Line, 4.0, &[0, 60, 0], 0x55),
    ("Scribble", Bow::HalfCosine, 2.0, &[20, 32, 20, 32, 20, 32, 20, 32, 20], 0xff),
    ("Drag", Bow::HalfCosine, 8.0, &[0, 10, 25, 45, 55, 50, 35, 15, 0], 0xff),
    ("Brake", Bow::QuarterSine, 8.0, &[0, 92], 0xff),
    ("Spin up", Bow::QuarterCosine, 8.0, &[0, 100], 0xff),
];

fn own(k: usize) -> Patch {
    let (_, bow, steps, points, heard) = KIT[k % KIT.len()];
    let last = (points.len() - 1) as f32;
    let mute = (0..MUTES).filter(|n| heard >> (n * 8 / MUTES) & 1 == 0).fold(0, |m, n| m | 1 << n);
    Patch {
        start: 0.0,
        end: 1.0,
        tempo: true,
        steps,
        percent: 1.0,
        attack: 0.06,
        release: 0.22,
        mute,
        path: points.iter().enumerate().map(|(i, y)| Point::new(i as f32 / last, *y as f32 / 100.0, bow)).collect(),
        volume: vec![Point::new(0.0, 1.0, Bow::Line), Point::new(1.0, 1.0, Bow::Line)],
    }
}

/// The keys' own lines in a state's text.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split('\n').skip(1).filter_map(|l| {
        let (key, patch) = l.trim().split_once(' ')?;
        Some((key.parse().ok().filter(|k| *k < KEYS)?, patch))
    })
}

fn patch_of(text: &str, key: usize) -> Patch {
    lines(text).find(|(k, _)| *k == key).and_then(|(_, l)| Patch::read(l)).unwrap_or_else(|| own(key))
}

/// The state with another patch on a key.
fn with_patch(raw: &[u8], key: usize, patch: &Patch) -> Option<Vec<u8>> {
    let mut block = Block::read(raw, SIZE)?;
    let mut text = block.text.split('\n').next().unwrap_or("").to_string();
    for (k, l) in lines(&block.text).filter(|(k, _)| *k != key) {
        text += &format!("\n{k} {l}");
    }
    if *patch != own(key) {
        text += &format!("\n{key} {}", patch.line());
    }
    block.text = text;
    Some(block.to_bytes())
}

/// The block of now for one of the first version: 26 settings for each of an octave's keys, the same in every octave,
/// and the volume.
fn older(raw: &[u8]) -> Option<Vec<u8>> {
    const PATCH: usize = 26;
    const COUNT: usize = 12 * PATCH + 1;
    let len = usize::try_from(state::int(raw, 4 * COUNT)?).ok()?;
    let block = Block::read(raw, COUNT).filter(|_| len <= raw.len() - 4 * COUNT - 4)?;
    // A state of now has its text and the file's bytes there, which are hardly in every setting's range.
    let range = |k: usize| match k {
        0 | 1 | 5 | 6 => 0..=1000,
        2 => 5..=800,
        3 => 5..=640,
        4 => 0..=1,
        7 => 0..=4,
        8 => -1000..=1000,
        _ => 0..=100,
    };
    let (patches, volume) = block.values.split_at(COUNT - 1);
    if !patches.iter().enumerate().all(|(k, v)| range(k % PATCH).contains(v)) || !(0..=1000).contains(&volume[0]) {
        return None;
    }
    let patch = |v: &[i32]| {
        let share = |k: usize| v[k] as f32 / 1000.0;
        let speed = v[2].max(1) as f32 / 100.0;
        let bow = [Bow::HalfCosine, Bow::Line, Bow::QuarterSine, Bow::QuarterCosine, Bow::Tension][v[7].clamp(0, 4) as usize];
        // Eight levels, each held for its eighth of the phrase.
        let held = |k: usize| [k, k + 1].map(|x| Point::new(x as f32 / 8.0, v[18 + k] as f32 / 100.0, Bow::Line));
        Patch {
            start: share(0),
            end: share(1),
            tempo: v[4] != 0,
            steps: (v[3] as f32 / 10.0 / speed).clamp(STEPS.0, STEPS.1),
            percent: speed.clamp(PERCENT.0, PERCENT.1),
            attack: share(5),
            release: share(6),
            mute: 0,
            path: (0..9)
                .map(|k| Point { tension: share(8), ..Point::new(k as f32 / 8.0, v[9 + k] as f32 / 100.0, bow) })
                .collect(),
            volume: (0..8).flat_map(held).collect(),
        }
    };
    let lines: Vec<String> = block.values.chunks_exact(PATCH).map(|v| patch(v).line()).collect();
    let mut text = block.text.trim().to_string();
    for k in 0..KEYS {
        text += &format!("\n{k} {}", lines[k % 12]);
    }
    Some(Block { values: vec![60, 0, block.values[COUNT - 1]], text, original: block.original }.to_bytes())
}

fn fade(share: f32) -> f32 {
    2.0 * share.powi(3)
}

/// A patch worked out for playing.
struct Track {
    patch: Patch,
    /// Where the hand is and how loud, [`FINE`] steps and the end.
    path: Vec<f32>,
    level: Vec<f32>,
}

impl Track {
    fn new(patch: Patch) -> Track {
        let fine = |c: &[Point]| (0..=FINE).map(|i| height(c, i as f32 / FINE as f32)).collect();
        Track { path: fine(&patch.path), level: fine(&patch.volume), patch }
    }

    fn at(curve: &[f32], t: f32) -> f32 {
        let x = t.clamp(0.0, 1.0) * FINE as f32;
        let k = (x as usize).min(FINE - 1);
        curve[k] + (curve[k + 1] - curve[k]) * (x - k as f32)
    }
}

/// What the text names: the sample, if there is one, and every key's track.
pub struct Rack {
    tape: Option<Arc<Tape>>,
    keys: Vec<Arc<Track>>,
}

static OWN: LazyLock<Vec<Arc<Track>>> = LazyLock::new(|| (0..KIT.len()).map(|k| Arc::new(Track::new(own(k)))).collect());
static SHOUT: LazyLock<Arc<Tape>> = LazyLock::new(|| Arc::new(tape::shout()));

/// The samples in use, by file, so that an edit of a patch does not read one again.
static TAPES: Mutex<Vec<(String, Option<SystemTime>, Weak<Tape>)>> = Mutex::new(Vec::new());

/// The sample of a file while it is in use.
fn in_use(path: &str) -> Option<Arc<Tape>> {
    let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut tapes = TAPES.lock().unwrap_or_else(|e| e.into_inner());
    tapes.retain(|t| t.2.strong_count() > 0);
    tapes.iter().find(|t| t.0 == path && t.1 == time).and_then(|t| t.2.upgrade())
}

fn read(path: &str) -> Option<Arc<Tape>> {
    if path.is_empty() {
        return None;
    }
    if let Some(tape) = in_use(path) {
        return Some(tape);
    }
    let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let tape = Arc::new(Tape::read(path)?);
    TAPES.lock().unwrap_or_else(|e| e.into_inner()).push((path.into(), time, Arc::downgrade(&tape)));
    Some(tape)
}

pub struct Deck {
    rack: Arc<Rack>,
    /// How far through its phrase the newest note is.
    place: f32,
}

pub struct Hand {
    t: f32,
    level: f32,
    gate: f32,
    age: f32,
}

fn first() -> Rack {
    Rack { tape: None, keys: (0..KEYS).map(|k| OWN[k % KIT.len()].clone()).collect() }
}

impl Sound for Deck {
    type Voice = Hand;
    type Bank = Rack;

    fn new(_rate: f32) -> Deck {
        LazyLock::force(&SHOUT);
        Deck { rack: Arc::new(first()), place: 0.0 }
    }
    fn load(text: &str) -> Option<Rack> {
        let mut rack = first();
        rack.tape = read(text.split('\n').next().unwrap_or("").trim());
        for (k, l) in lines(text) {
            if let Some(patch) = Patch::read(l) {
                rack.keys[k] = Arc::new(Track::new(patch));
            }
        }
        Some(rack)
    }
    fn take(&mut self, bank: Option<Arc<Rack>>) -> Option<Arc<Rack>> {
        // Always one: `load` never fails.
        bank.map(|b| std::mem::replace(&mut self.rack, b))
    }
    fn place(&self) -> f32 {
        self.place
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(16)
    }

    fn start(&mut self, _n: &Note, _c: &Ctx) -> Hand {
        Hand { t: 0.0, level: 0.0, gate: 1.0, age: 0.0 }
    }

    fn render(&mut self, h: &mut Hand, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let tape = self.rack.tape.as_ref().unwrap_or(&SHOUT);
        let track = &self.rack.keys[usize::from(n.key).min(KEYS - 1)];
        let p = &track.patch;
        let len = tape.len() as f32;
        let (from, to) = (p.start * len, p.end * len);
        // How long the phrase takes: so many steps, or as long as the part plays at the speed.
        let mut seconds = if p.tempo { p.steps * 15.0 / c.tempo } else { (to - from).abs() / tape.rate / p.percent };
        // The pitch wheel and slides move the hand's speed.
        seconds = (seconds / crate::parts::semitones(n.pitch - f32::from(n.key))).max(0.01);
        let step = 1.0 / (seconds * c.rate);
        let slew = smooth(120.0, c.rate);
        let shut = 1.0 / (fade(p.release).max(0.003) * c.rate);
        let attack = fade(p.attack).max(1e-4);
        let gain = 1.1 * n.velocity * c.n(VOLUME);
        for (a, b) in l.iter_mut().zip(r) {
            let place = from + (to - from) * Track::at(&track.path, h.t);
            let (x, y) = tape.at(f64::from(place));
            let muted = p.mute >> ((h.t * MUTES as f32) as usize).min(MUTES - 1) & 1 != 0;
            let level = if muted { 0.0 } else { Track::at(&track.level, h.t) };
            h.level += (level - h.level) * slew;
            let e = (h.age / attack).min(1.0) * h.gate.max(0.0) * h.level * gain;
            *a += x * e;
            *b += y * e;
            h.age += 1.0 / c.rate;
            h.t += step;
            // At the end of the path the hand rests: nothing moves, nothing sounds.
            if !n.on || h.t >= 1.0 {
                h.gate -= shut.max(if h.t >= 1.0 { 1.0 / (0.004 * c.rate) } else { 0.0 });
            }
        }
        self.place = h.t.min(1.0);
        h.gate > 0.0
    }
}

// The editor.

const WIDE: f32 = 640.0;
const INNER: f32 = WIDE - 32.0;

/// Slider `n` of the patch's row.
macro_rules! slider {
    ($n:literal, $id:literal, $help:literal) => {
        Control::Graph {
            id: $id,
            rect: Rect::new(16.0 + $n as f32 * (SLIDER + 6.0), 340.0, SLIDER, 26.0),
            help: $help,
            draw: |c, r, b, v, _| draw_slider(c, r, b, v, $n),
            edit: |b, v, s| edit_slider(b, v, s, $n),
        }
    };
}

const AREA: Area = Area {
    size: (WIDE, 470.0),
    cards: &[
        Card { x0: 8.0, x1: WIDE - 8.0, y0: 0.0, y1: 82.0, heading: "WAVE" },
        Card { x0: 8.0, x1: WIDE - 8.0, y0: 110.0, y1: 304.0, heading: "SCRATCH" },
        Card { x0: 8.0, x1: WIDE - 8.0, y0: 332.0, y1: 402.0, heading: "PATCH" },
        Card { x0: 8.0, x1: WIDE - 8.0, y0: 430.0, y1: 470.0, heading: "KEYS" },
    ],
    controls: &[
        Control::Live { id: "wave", rect: Rect::new(16.0, 8.0, INNER, 66.0), draw: draw_wave },
        Control::Graph {
            id: "curve",
            rect: Rect::new(16.0, 118.0, INNER, 156.0),
            help: "Click to add a point and drag it; right-click a point to delete it, or a curve to change its kind",
            draw: draw_curve,
            edit: edit_curve,
        },
        Control::Graph {
            id: "mutes",
            rect: Rect::new(16.0, 278.0, INNER, 20.0),
            help: "Drag to mute parts of the phrase; right-drag to hear them again",
            draw: draw_mutes,
            edit: edit_mutes,
        },
        slider!(0, "start", "Where the key's part of the sample starts; right-click resets it"),
        slider!(1, "end", "Where the key's part of the sample ends: before the start, it plays backwards"),
        slider!(2, "speed", "The phrase's length in steps, or its speed beside the sample's own"),
        slider!(3, "attack", "The time the key fades in"),
        slider!(4, "release", "The time the key fades out"),
        button(0, "tempo", "TEMPO", "The phrase's length follows the song's tempo, or the sample's own speed", |b, v| {
            change(b, v, |p| p.tempo = !p.tempo)
        }, |b| Block::read(b, SIZE).is_some_and(|k| patch_of(&k.text, key(&k.values)).tempo)),
        button(1, "preset", "PRESET", "The next of the twelve patches a new instance has", |b, v| {
            let now = patch_of(state::text(b, SIZE), key(v));
            let next = (0..KIT.len()).position(|k| own(k) == now).map_or(0, |k| k + 1);
            change(b, v, |p| *p = own(next))
        }, never),
        button(2, "copy", "COPY", "Copy the key's patch, for another key", |b, v| {
            *COPIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(patch_of(state::text(b, SIZE), key(v)));
            None
        }, never),
        button(3, "paste", "PASTE", "Give the key the patch copied last", |b, v| {
            let copied = COPIED.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
            change(b, v, |p| *p = copied)
        }, never),
        button(4, "full", "100 %", "Stretch the curve to its whole height", |b, v| stretched(b, v, 1.0), never),
        button(5, "half", "50 %", "Stretch the curve to half its height", |b, v| stretched(b, v, 0.5), never),
        Control::Menu {
            id: "patch_files",
            rect: Rect::new(16.0 + 6.0 * (BUTTON + 6.0), 374.0, BUTTON, 22.0),
            caption: "FILES",
            help: "Save the key's patch as a file, or give the key one that was saved",
            items: |_| files(patches().as_deref()).into_iter().map(|(name, _)| (name, None)).collect(),
            pick: |b, v, line, _| pick_file(patches().as_deref(), b, v, line),
            auto: None,
        },
        Control::Graph {
            id: "keys",
            rect: Rect::new(16.0, 434.0, INNER, 32.0),
            help: "Click a key to hear and edit its patch; a dot marks the keys with one of their own",
            draw: draw_keys,
            edit: |b, _, s| {
                if s.first {
                    s.play = Some(key_at(s.to) as u8);
                }
                let mut block = Block::read(b, SIZE)?;
                block.values[KEY] = key_at(s.to) as i32;
                Some(block.to_bytes())
            },
        },
    ],
};

type Act = fn(&[u8], &[i32]) -> Option<Vec<u8>>;

const SLIDER: f32 = (INNER - 4.0 * 6.0) / 5.0;

/// Seven buttons in a row.
const BUTTON: f32 = (INNER - 6.0 * 6.0) / 7.0;

const fn button(n: usize, id: &'static str, caption: &'static str, help: &'static str, act: Act, on: fn(&[u8]) -> bool) -> Control {
    let w = BUTTON;
    Control::Button { id, rect: Rect::new(16.0 + n as f32 * (w + 6.0), 374.0, w, 22.0), caption, help, on, act }
}

fn never(_: &[u8]) -> bool {
    false
}

static COPIED: Mutex<Option<Patch>> = Mutex::new(None);

/// The ending of a patch's file, and its first line.
const ENDING: &str = "lemonpatch";
const HEAD: &str = "Lemon Traveler patch";

/// The folder the patches' files are in.
fn patches() -> Option<PathBuf> {
    os_paths::user_dir().map(|d| d.join("Presets").join("Traveler patches"))
}

/// The menu's lines: saving first, then the files there, by name.
fn files(folder: Option<&Path>) -> Vec<(&'static str, Option<PathBuf>)> {
    /// The names shown so far: a menu's are kept for good, each once.
    static SHOWN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut found: Vec<PathBuf> = folder.and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    found.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ENDING)));
    found.sort();
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut lasting = |name: String| match shown.iter().find(|n| **n == name) {
        Some(n) => *n,
        None => {
            shown.push(made(name));
            shown[shown.len() - 1]
        }
    };
    let saved = found.into_iter().map(|p| (lasting(p.file_stem().unwrap_or_default().to_string_lossy().into_owned()), Some(p)));
    std::iter::once(("Save this patch", None)).chain(saved).collect()
}

fn pick_file(folder: Option<&Path>, b: &[u8], v: &[i32], line: usize) -> Picked {
    match files(folder).into_iter().nth(line) {
        Some((_, Some(file))) => {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let patch = text.strip_prefix(HEAD).and_then(|t| Patch::read(t.trim()));
            match patch {
                Some(p) => change(b, v, |to| *to = p).map_or(Picked::Nothing, Picked::State),
                None => Picked::Said("This file holds no patch".into()),
            }
        }
        Some((_, None)) => {
            let saved = || {
                let folder = folder.ok_or_else(|| std::io::Error::other("no folder for it"))?;
                std::fs::create_dir_all(folder)?;
                // The first number that is free; a file that is there is never written over.
                let mut n = 1;
                loop {
                    let path = folder.join(format!("Patch {n}.{ENDING}"));
                    match std::fs::File::create_new(&path) {
                        Ok(mut f) => {
                            use std::io::Write;
                            writeln!(f, "{HEAD}\n{}", patch_of(state::text(b, SIZE), key(v)).line())?;
                            return Ok(path);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                        Err(e) => return Err(e),
                    }
                }
            };
            Picked::Said(saved().map_or_else(|e| format!("The patch was not saved: {e}"), |p| format!("Saved as {}", p.display())))
        }
        None => Picked::Nothing,
    }
}

fn key(v: &[i32]) -> usize {
    (v[KEY].max(0) as usize).min(KEYS - 1)
}

/// The state with the chosen key's patch changed; `None` when nothing changes.
fn change(b: &[u8], v: &[i32], f: impl FnOnce(&mut Patch)) -> Option<Vec<u8>> {
    let was = patch_of(state::text(b, SIZE), key(v));
    let mut p = was.clone();
    f(&mut p);
    (p != was).then(|| with_patch(b, key(v), &p))?
}

fn curve_of<'a>(p: &'a mut Patch, v: &[i32]) -> &'a mut Vec<Point> {
    if v[SHOWS] == 0 { &mut p.path } else { &mut p.volume }
}

/// The curve moved and stretched so that it runs from the bottom to `top`.
fn stretched(b: &[u8], v: &[i32], top: f32) -> Option<Vec<u8>> {
    change(b, v, |p| {
        let c = curve_of(p, v);
        let (low, high) = c.iter().fold((1.0f32, 0.0f32), |(l, h), p| (l.min(p.y), h.max(p.y)));
        if high - low > 1e-3 {
            let to = |y: f32| ((y - low) / (high - low) * top).clamp(0.0, 1.0);
            for p in c {
                p.y = to(p.y);
                p.hands = p.hands.map(|(x, y)| (x, to(y)));
            }
        }
    })
}

/// What the pointer holds of a curve: a point, a handle of the way after one, or the bend of a tension.
const HANDLE: usize = 1000;
const BEND: usize = 5000;

/// Where a handle or a bend is.
fn grip(c: &[Point], held: usize) -> Option<(f32, f32)> {
    let k = if held >= BEND { held - BEND } else { (held - HANDLE) / 2 };
    let (a, b) = (c.get(k)?, c.get(k + 1)?);
    match a.bow {
        Bow::Bezier(_) if held < BEND => {
            let h = a.hands[(held - HANDLE) % 2];
            Some((a.x + (b.x - a.x) * h.0, h.1))
        }
        Bow::Tension if held >= BEND => {
            let x = 0.5 * (a.x + b.x);
            Some((x, height(c, x)))
        }
        _ => None,
    }
}

fn edit_curve(b: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let mut held = s.held;
    let edited = change(b, v, |p| {
        let c = curve_of(p, v);
        // In pixels, about.
        let far = |(x, y): (f32, f32)| 5.0 * ((x - s.to.0) / s.near.0).hypot((y - s.to.1) / s.near.1);
        let near = c.iter().enumerate().map(|(k, p)| (k, far((p.x, p.y)))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|n| n.1 < 8.0);
        let after = c.partition_point(|p| p.x <= s.to.0).clamp(1, c.len() - 1) - 1;
        if s.right {
            if !s.first {
                return;
            }
            match near {
                Some((k, _)) if k > 0 && k + 1 < c.len() => {
                    c.remove(k);
                }
                _ => {
                    let now = BOWS.iter().position(|b| b.0 == c[after].bow).unwrap_or(0);
                    c[after].bow = BOWS[(now + 1) % BOWS.len()].0;
                    if c[after].bow == Bow::Bezier(false) {
                        // The handles start on the straight line.
                        let (y0, y1) = (c[after].y, c[after + 1].y);
                        c[after].hands = [(1.0 / 3.0, y0 + (y1 - y0) / 3.0), (2.0 / 3.0, y0 + (y1 - y0) * 2.0 / 3.0)];
                    }
                }
            }
            return;
        }
        if s.first {
            let grips = (0..c.len()).flat_map(|k| [HANDLE + 2 * k, HANDLE + 2 * k + 1, BEND + k]);
            let grip = grips.filter_map(|g| Some((g, far(grip(c, g)?)))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|n| n.1 < 8.0);
            held = match (near, grip) {
                (Some((k, _)), _) => k,
                (None, Some((g, _))) => g,
                (None, None) if c.len() < MOST => {
                    let mut new = Point::new(s.to.0, s.to.1, c[after].bow);
                    (new.tension, new.hands) = (c[after].tension, [(1.0 / 3.0, s.to.1), (2.0 / 3.0, c[after + 1].y)]);
                    c[after].hands[1].1 = s.to.1;
                    c.insert(after + 1, new);
                    after + 1
                }
                _ => usize::MAX,
            };
        }
        match held {
            k if k < c.len() => {
                let last = c.len() - 1;
                if k > 0 && k < last {
                    c[k].x = s.to.0.clamp(c[k - 1].x + 0.002, (c[k + 1].x - 0.002).max(c[k - 1].x + 0.002));
                }
                c[k].y = s.to.1;
            }
            h if (HANDLE..BEND).contains(&h) => {
                let (k, side) = ((h - HANDLE) / 2, (h - HANDLE) % 2);
                if k + 1 >= c.len() {
                    return;
                }
                let wide = (c[k + 1].x - c[k].x).max(1e-4);
                c[k].hands[side] = (((s.to.0 - c[k].x) / wide).clamp(0.0, 1.0), s.to.1);
                // The handle across the point keeps opposite.
                let (at, other) = if side == 0 { (k, k.checked_sub(1)) } else { (k + 1, Some(k + 1)) };
                if let Some(o) = other.filter(|o| c[k].bow == Bow::Bezier(true) && o + 1 < c.len() && c[*o].bow == Bow::Bezier(true)) {
                    let to = (2.0 * c[at].x - s.to.0, (2.0 * c[at].y - s.to.1).clamp(0.0, 1.0));
                    let wide = (c[o + 1].x - c[o].x).max(1e-4);
                    c[o].hands[1 - side] = (((to.0 - c[o].x) / wide).clamp(0.0, 1.0), to.1);
                }
            }
            h if h >= BEND && h != usize::MAX && h - BEND + 1 < c.len() => {
                let k = h - BEND;
                let (y0, y1) = (c[k].y, c[k + 1].y);
                if (y1 - y0).abs() > 1e-3 {
                    // Halfway the curve's share is a half to the power of 4 to the tension.
                    let share = ((s.to.1 - y0) / (y1 - y0)).clamp(0.05, 0.95);
                    c[k].tension = (share.ln() / 0.5f32.ln()).log(4.0).clamp(-1.0, 1.0);
                }
            }
            _ => {}
        }
    });
    s.held = held;
    edited
}

fn edit_mutes(b: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let cell = |x: f32| ((x * MUTES as f32) as usize).min(MUTES - 1);
    let (from, to) = (cell(s.from.0.min(s.to.0)), cell(s.from.0.max(s.to.0)));
    change(b, v, |p| {
        for k in from..=to {
            p.mute = if s.right { p.mute & !(1 << k) } else { p.mute | 1 << k };
        }
    })
}

/// A slider's number and name; the patch's value there (0..1), and its words.
fn slid(p: &Patch, n: usize) -> (&'static str, f32, String) {
    let ratio = |x: f32, (a, b): (f32, f32)| (x / a).ln() / (b / a).ln();
    let time = |x: f32| format!("{:.0} ms", fade(x) * 1000.0);
    match n {
        0 => ("START", p.start, format!("{:.1}%", p.start * 100.0)),
        1 => ("END", p.end, format!("{:.1}%", p.end * 100.0)),
        2 if p.tempo => ("LENGTH", ratio(p.steps, STEPS), format!("{:.1} steps", p.steps)),
        2 => ("SPEED", ratio(p.percent, PERCENT), format!("{:.0}%", p.percent * 100.0)),
        3 => ("ATT", p.attack, time(p.attack)),
        _ => ("REL", p.release, time(p.release)),
    }
}

fn slide(p: &mut Patch, n: usize, x: f32) {
    let ratio = |(a, b): (f32, f32)| a * (b / a).powf(x);
    let x = (x * 1000.0).round() / 1000.0;
    match n {
        0 => p.start = x,
        1 => p.end = x,
        // Half steps, and whole percents.
        2 if p.tempo => p.steps = (ratio(STEPS) * 2.0).round() / 2.0,
        2 => p.percent = (ratio(PERCENT) * 100.0).round() / 100.0,
        3 => p.attack = x,
        _ => p.release = x,
    }
}

fn edit_slider(b: &[u8], v: &[i32], s: &Stroke, n: usize) -> Option<Vec<u8>> {
    change(b, v, |p| {
        if s.right {
            let first = own(key(v));
            match n {
                0 => p.start = first.start,
                1 => p.end = first.end,
                2 => (p.steps, p.percent) = (first.steps, first.percent),
                3 => p.attack = first.attack,
                _ => p.release = first.release,
            }
        } else {
            slide(p, n, s.to.0);
        }
    })
}

const LABEL: Font = Font::new(10).bold();

fn draw_slider(c: &mut Canvas, r: Rect, b: &[u8], v: &[i32], n: usize) {
    let (name, x, words) = slid(&patch_of(state::text(b, SIZE), key(v)), n);
    let bar = Rect::new(r.x + 8.0, r.bottom() - 6.0, r.w - 16.0, 2.0);
    c.fill_rect(bar, plug::TICK);
    c.fill_rect(Rect { w: bar.w * x.clamp(0.0, 1.0), ..bar }, brand::MAIN);
    let y = r.y + 3.0;
    c.text(LABEL, r.x + 8.0, y, plug::DIM, os_ui::lang::t(name));
    c.text_right(LABEL, r.right() - 8.0, y, brand::TEXT, &words);
}

fn draw_curve(c: &mut Canvas, r: Rect, b: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let mut p = patch_of(state::text(b, SIZE), key(v));
    graph_grid(c, r, &std::array::from_fn::<_, 9, _>(|k| k as f32 / 8.0), &[0.0, 0.5, 1.0]);
    let name = (0..KIT.len()).find(|k| own(*k) == p).map_or(os_ui::lang::t("Its own patch"), |k| KIT[k].0);
    c.text(LABEL, r.x + 10.0, r.y + 10.0, plug::DIM, &format!("{}  {name}", crate::def::text(&Traveler::defs()[KEY], v[KEY])));
    let faint = if v[SHOWS] == 0 { p.volume.clone() } else { p.path.clone() };
    graph_line(c, r, plug::TICK, |x| height(&faint, x));
    let curve = curve_of(&mut p, v);
    graph_line(c, r, brand::MAIN, |x| height(curve, x));
    for (k, a) in curve.iter().enumerate() {
        for (g, from) in [(HANDLE + 2 * k, Some(a)), (HANDLE + 2 * k + 1, curve.get(k + 1)), (BEND + k, None)] {
            if let Some(at) = grip(curve, g) {
                let (x, y) = graph_xy(r, at);
                if let Some(p) = from {
                    let (x0, y0) = graph_xy(r, (p.x, p.y));
                    c.line(x0, y0, x, y, 1.0, plug::FAINT);
                }
                c.stroke_circle(x, y, 3.0, 1.0, plug::DIM);
            }
        }
    }
    for p in curve.iter() {
        let (x, y) = graph_xy(r, (p.x, p.y));
        c.fill_circle(x, y, 3.5, brand::MAIN);
    }
    if let Some((x, _)) = mouse {
        let after = curve.partition_point(|p| p.x <= x).clamp(1, curve.len() - 1) - 1;
        let name = BOWS.iter().find(|b| b.0 == curve[after].bow).map_or("", |b| os_ui::lang::t(b.1));
        c.text_right(LABEL, r.right() - 10.0, r.y + 10.0, plug::DIM, name);
    }
}

fn draw_mutes(c: &mut Canvas, r: Rect, b: &[u8], v: &[i32], _: Option<(f32, f32)>) {
    let mute = patch_of(state::text(b, SIZE), key(v)).mute;
    // Under the curve's own places.
    let (x0, w) = (r.x + 8.0, (r.w - 16.0) / MUTES as f32);
    for k in 0..MUTES {
        let at = Rect::new(x0 + k as f32 * w, r.y + 7.0, w - 1.0, 6.0);
        c.fill_rect(at, if mute >> k & 1 != 0 { plug::TICK } else { brand::MAIN });
    }
}

/// The highest levels of a sample in 512 places.
fn peaks(tape: &Arc<Tape>) -> Arc<Vec<f32>> {
    static SEEN: Mutex<Vec<(Weak<Tape>, Arc<Vec<f32>>)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|s| s.0.strong_count() > 0);
    if let Some(s) = seen.iter().find(|s| std::ptr::eq(s.0.as_ptr(), Arc::as_ptr(tape))) {
        return s.1.clone();
    }
    let n = tape.len();
    let most = |k: usize| {
        let part = k * n / 512..((k + 1) * n / 512).min(n);
        tape.l[part.clone()].iter().chain(&tape.r[part]).fold(0.0f32, |m, x| m.max(x.abs()))
    };
    let p = Arc::new((0..512).map(most).collect::<Vec<_>>());
    seen.push((Arc::downgrade(tape), p.clone()));
    p
}

fn draw_wave(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let text = state::text(&live.raw, SIZE);
    let k = key(v);
    let p = patch_of(text, k);
    let path = text.split('\n').next().unwrap_or("").trim();
    let tape = if path.is_empty() { Some(SHOUT.clone()) } else { in_use(path) };
    let (x0, w) = (r.x + 8.0, r.w - 16.0);
    let part = Rect::span(x0 + p.start.min(p.end) * w, x0 + p.start.max(p.end) * w, r.y + 4.0, r.bottom() - 4.0);
    c.fill_rect(part, plug::GRID);
    if let Some(tape) = tape {
        let peaks = peaks(&tape);
        for x in 0..w as usize {
            let h = (peaks[(x * 512 / w as usize).min(511)].min(1.0) * (r.h - 16.0)).max(1.0);
            let at = x0 + x as f32;
            let inside = part.x <= at && at < part.right();
            c.fill_rect(Rect::new(at, r.cy() - h / 2.0, 1.0, h), if inside { brand::MAIN } else { plug::TICK });
        }
    }
    let place = live.values[crate::PLACE];
    if place > 0.0 {
        let at = p.start + (p.end - p.start) * height(&p.path, (place - 1.0).clamp(0.0, 1.0));
        c.fill_rect(Rect::new(x0 + at * w, r.y + 3.0, 1.5, r.h - 6.0), brand::TEXT);
    }
}

/// The white keys before a key.
fn whites(k: usize) -> usize {
    k / 12 * 7 + [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6][k % 12]
}

fn black(k: usize) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

/// Where a key is on the drawn keyboard: its left side and its width, shares of the whole.
fn key_place(k: usize) -> (f32, f32) {
    let w = 1.0 / (whites(KEYS - 1) + 1) as f32;
    let x = whites(k) as f32 * w;
    if black(k) { (x - 0.3 * w, 0.6 * w) } else { (x, w) }
}

fn key_at((x, y): (f32, f32)) -> usize {
    let on = |k: &usize| {
        let (left, w) = key_place(*k);
        (left..=left + w).contains(&x)
    };
    (0..KEYS).filter(|k| black(*k) && y > 0.4).find(on).or_else(|| (0..KEYS).filter(|k| !black(*k)).find(on)).unwrap_or(0)
}

fn draw_keys(c: &mut Canvas, r: Rect, b: &[u8], v: &[i32], _: Option<(f32, f32)>) {
    let (x0, w, y0, h) = (r.x + 8.0, r.w - 16.0, r.y + 4.0, r.h - 8.0);
    let mut own = [false; KEYS];
    lines(state::text(b, SIZE)).for_each(|(k, _)| own[k] = true);
    for dark in [false, true] {
        for k in (0..KEYS).filter(|k| black(*k) == dark) {
            let (x, wide) = key_place(k);
            let at = Rect::new(x0 + x * w, y0, (wide * w - 0.7).max(1.0), if dark { h * 0.6 } else { h });
            let ink = if k == key(v) { brand::MAIN } else if dark { plug::WELL } else { plug::DIM };
            c.fill_rect(at, ink);
            if own[k] {
                c.fill_circle(at.cx(), at.bottom() - 4.0, 1.6, if dark { brand::TEXT } else { plug::WELL_LINE });
            }
        }
    }
}

instrument!(Traveler, Deck, PAGE, defs(), "lemon-traveler", b"LemonStudioTravl", [Sampler], &["Wave Traveller", "Wave Traveler"],
    const FILE_SAMPLE: bool = true;,
    const KEEPS_LINES: bool = true;,
    fn older(raw: &[u8]) -> Option<Vec<u8>> {
        self::older(raw)
    },
    const AREA: Option<&'static Area> = Some(&AREA);,
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = super::tape::sound_file(words);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    fn text(key: usize, f: impl FnOnce(&mut Patch)) -> String {
        let mut p = own(key);
        f(&mut p);
        format!("\n{key} {}", p.line())
    }

    fn play(text: &str, notes: &[(u8, f32, f32, f32)], seconds: f32) -> check::Heard {
        check::play::<Traveler>(&[], text, notes, seconds, 0.0)
    }

    #[test]
    fn a_straight_path_plays_the_sample_as_it_is() {
        let own = tape::shout();
        let text = text(60, |p| (p.tempo, p.attack) = (false, 0.0));
        let h = play(&text, &[(60, 0.8, 0.0, 2.0)], 1.0);
        let g = 1.1 * 0.8 * 0.8;
        for k in (5000..40000).step_by(997) {
            let near = (k - 30..k + 30).map(|i| (own.l[i] * g - h.l[k]).abs()).fold(f32::MAX, f32::min);
            assert!(near < 0.05, "{k}: {near}");
        }
    }

    #[test]
    fn everything_in_a_patch_counts_and_only_on_its_key() {
        let notes = |k| [(k, 0.8, 0.0, 1.05), (k, 0.8, 1.05, 1.15)];
        let plain = play("", &notes(60), 1.4);
        let other = play("", &notes(72), 1.4);
        let edits: [fn(&mut Patch); 9] = [
            |p| p.start = 0.3,
            |p| p.end = 0.4,
            |p| p.tempo = false,
            |p| p.steps = 3.0,
            |p| p.attack = 0.7,
            |p| p.release = 0.6,
            |p| p.mute = 0xff0,
            |p| p.path.insert(1, Point::new(0.5, 0.1, Bow::Tension)),
            |p| p.volume[1].y = 0.0,
        ];
        for (n, f) in edits.into_iter().enumerate() {
            let t = text(60, f);
            let differs = |h: &check::Heard, p: &check::Heard| h.l.iter().zip(&p.l).any(|(a, b)| (a - b).abs() > 1e-4);
            assert!(differs(&play(&t, &notes(60), 1.4), &plain), "{n}");
            assert!(!differs(&play(&t, &notes(72), 1.4), &other), "{n}");
        }
        let fast = |x: f32| play(&text(60, |p| (p.tempo, p.percent) = (false, x)), &notes(60), 1.4);
        assert_ne!(fast(1.0).l, fast(2.0).l);
    }

    #[test]
    fn every_key_scratches_and_stops() {
        for key in 60..72 {
            let h = play("", &[(key, 0.8, 0.0, 1.5)], 2.0);
            assert!((0.05..1.0).contains(&h.peak()) && !h.rings, "{key}: {}", h.peak());
        }
    }

    #[test]
    fn a_state_keeps_the_sample_and_the_changed_keys() {
        let b = state::blank::<Traveler>();
        let mut p = own(61);
        p.steps = 7.5;
        let b = with_patch(&b, 61, &p).unwrap();
        let b = state::with_first_line(&b, SIZE, "/a b/c.wav");
        assert_eq!(state::first_line(&b, SIZE), "/a b/c.wav");
        assert_eq!(patch_of(state::text(&b, SIZE), 61), p);
        assert_eq!(patch_of(state::text(&b, SIZE), 60), own(60));
        // A key back on its first patch leaves nothing behind.
        assert_eq!(state::text(&with_patch(&b, 61, &own(61)).unwrap(), SIZE), "/a b/c.wav");
    }

    #[test]
    fn a_state_of_the_first_version_keeps_its_scratches() {
        let one = [100, 900, 200, 40, 1, 60, 220, 4, 500, 0, 10, 20, 30, 40, 50, 60, 70, 80, 100, 0, 100, 100, 100, 100, 100, 50];
        let mut values = one.repeat(12);
        values[26 + 9] = 77;
        values.push(640);
        let old = Block { values, text: "/a b/c.wav".into(), original: b"what the file held".repeat(9) };
        let read = older(&old.to_bytes()).unwrap();
        let block = Block::read(&read, SIZE).unwrap();
        assert_eq!((block.values[VOLUME], state::first_line(&read, SIZE), &block.original), (640, "/a b/c.wav", &old.original));
        let (a, b) = (patch_of(&block.text, 60), patch_of(&block.text, 73));
        assert_eq!((a.start, a.end, a.steps, a.path[8].y, a.path[0].bow), (0.1, 0.9, 2.0, 0.8, Bow::Tension));
        assert_eq!((b.path[0].y, height(&a.volume, 0.2), height(&a.volume, 0.3)), (0.77, 0.0, 1.0));
        // A state of now is none of the first version, whatever is in it.
        assert_eq!(older(&read), None);
        let blank = state::blank::<Traveler>();
        assert_eq!(older(&blank), None);
        assert_eq!(older(&with_patch(&blank, 3, &a).unwrap()), None);
        let zeros = Block { original: vec![0; 3000], ..Block::read(&blank, SIZE).unwrap() };
        assert_eq!(older(&zeros.to_bytes()), None);
    }

    /// Strokes on the curve, as the editor sends them.
    fn stroke(b: &[u8], v: &[i32], right: bool, at: &[(f32, f32)]) -> Vec<u8> {
        let mut s = Stroke { from: at[0], to: at[0], first: true, right, held: usize::MAX, add: false, near: (0.0085, 0.035), play: None };
        let mut b = b.to_vec();
        for &to in at {
            s.to = to;
            b = edit_curve(&b, v, &mut s).unwrap_or(b);
            (s.first, s.from) = (false, to);
        }
        b
    }

    #[test]
    fn points_are_added_moved_bent_and_removed() {
        let v = [60, 0, 800];
        let path = |b: &[u8]| patch_of(state::text(b, SIZE), 60).path;
        let b = stroke(&state::blank::<Traveler>(), &v, false, &[(0.5, 0.9), (0.4, 0.2)]);
        let p = path(&b);
        assert_eq!((p.len(), p[1].x, p[1].y), (3, 0.4, 0.2));
        // A point stays between its neighbours, and the ends stay at the ends.
        let far = path(&stroke(&b, &v, false, &[(0.4, 0.2), (1.0, 1.0)]));
        assert!(far.len() == 3 && far[1].x < 1.0 && far[1].y == 1.0);
        let end = path(&stroke(&b, &v, false, &[(0.0, 0.0), (0.3, 0.6)]));
        assert_eq!((end[0].x, end[0].y), (0.0, 0.6));
        // The second part: line, Bezier, locked, tension; each has something to hold.
        let mut c = stroke(&b, &v, true, &[(0.7, 0.9)]);
        assert_eq!(path(&c)[1].bow, Bow::Bezier(false));
        let at = grip(&path(&c), HANDLE + 2).unwrap();
        let moved = path(&stroke(&c, &v, false, &[at, (0.6, 0.95)]));
        assert!(moved.len() == 3 && (moved[1].hands[0].1 - 0.95).abs() < 2e-3);
        for _ in 0..2 {
            c = stroke(&c, &v, true, &[(0.7, 0.95)]);
        }
        assert_eq!(path(&c)[1].bow, Bow::Tension);
        let at = grip(&path(&c), BEND + 1).unwrap();
        let bent = path(&stroke(&c, &v, false, &[at, (0.7, 0.7)]));
        assert!((height(&bent, 0.7) - 0.7).abs() < 5e-3, "{}", height(&bent, 0.7));
        // Removed again; an end can't be.
        assert_eq!(path(&stroke(&b, &v, true, &[(0.4, 0.2)])).len(), 2);
        assert_eq!(path(&stroke(&b, &v, true, &[(0.0, 0.0)])).len(), 3);
        // The volume's curve is another.
        let loud = stroke(&b, &[60, 1, 800], false, &[(0.5, 0.5)]);
        assert_eq!(path(&loud), path(&b));
        assert_eq!(patch_of(state::text(&loud, SIZE), 60).volume.len(), 3);
    }

    #[test]
    fn locked_handles_stay_opposite() {
        let v = [60, 0, 800];
        let mut p = own(60);
        p.path = [(0.0, 0.2), (0.5, 0.5), (1.0, 0.8)].map(|(x, y)| Point::new(x, y, Bow::Bezier(true))).to_vec();
        let b = with_patch(&state::blank::<Traveler>(), 60, &p).unwrap();
        let at = grip(&p.path, HANDLE + 2).unwrap();
        let p = patch_of(state::text(&stroke(&b, &v, false, &[at, (0.6, 0.7)]), SIZE), 60).path;
        let (a, b) = (grip(&p, HANDLE + 1).unwrap(), grip(&p, HANDLE + 2).unwrap());
        assert!((a.0 - 0.4).abs() < 2e-3 && (a.1 - 0.3).abs() < 2e-3 && (b.0 - 0.6).abs() < 2e-3, "{a:?} {b:?}");
    }

    #[test]
    fn the_keyboard_and_the_sliders_go_where_they_are_clicked() {
        for k in 0..KEYS {
            let (x, w) = key_place(k);
            assert_eq!(key_at((x + w / 2.0, if black(k) { 0.9 } else { 0.1 })), k);
        }
        for n in 0..5 {
            for tempo in [false, true] {
                let mut p = own(0);
                p.tempo = tempo;
                slide(&mut p, n, 0.62);
                assert!((slid(&p, n).1 - 0.62).abs() < 0.02, "{n}");
            }
        }
    }

    #[test]
    fn a_patch_goes_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("patches");
        let names = || files(Some(&folder)).into_iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(names(), ["Save this patch"]);
        let mut p = own(60);
        (p.start, p.mute) = (0.25, 0xf0);
        let v = [60, 0, 800];
        let raw = with_patch(&state::blank::<Traveler>(), 60, &p).unwrap();
        for _ in 0..2 {
            assert!(matches!(pick_file(Some(&folder), &raw, &v, 0), Picked::Said(s) if s.starts_with("Saved")));
        }
        assert_eq!(names(), ["Save this patch", "Patch 1", "Patch 2"]);
        // Another key takes it.
        let Picked::State(raw) = pick_file(Some(&folder), &raw, &[72, 0, 800], 1) else { panic!() };
        assert_eq!(patch_of(state::text(&raw, SIZE), 72).line(), p.line());
        std::fs::write(folder.join("Patch 1.lemonpatch"), "something else").unwrap();
        assert!(matches!(pick_file(Some(&folder), &raw, &v, 1), Picked::Said(_)));
    }
}
