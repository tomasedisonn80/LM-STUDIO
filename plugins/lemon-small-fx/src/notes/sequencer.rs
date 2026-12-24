// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Note Sequencer: plays held chords as a pattern of up to 64 steps, in the manner of VFX Sequencer. Each step
//! picks a note of the chord, a velocity, an octave, a length, a kind and a step of the scale.

use std::time::{SystemTime, UNIX_EPOCH};

use os_engine::effects::knob::{choice, knob, percent, switch, Knob, Unit, PERCENT};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Font, Rect};

use super::{changed, inside, kept, Block, Chance, Event, Events, Note, Tool, KEYS};
use crate::live::Live;
use crate::page::Part;
use crate::{Control, Stroke};

pub const STEPS: usize = 64;
const BAR: usize = 16;
/// The lanes, in the order they are kept.
const NOTE: usize = 0;
const VELOCITY: usize = 1;
const OCTAVE: usize = 2;
const GATE: usize = 3;
const KIND: usize = 4;
const DEGREE: usize = 5;
const LANES: usize = 6;
const SIZE_OF_LANES: usize = LANES * STEPS;

const NOTES: [&str; 7] = ["N1", "N2", "N3", "N4", "N5", "Root", "Fix"];
const ROOT: u8 = 5;
const FIXED: u8 = 6;
const GATES: [(&str, f64); 9] =
    [("1/8", 0.125), ("1/4", 0.25), ("1/2", 0.5), ("-", 1.0), ("2x", 2.0), ("4x", 4.0), ("8x", 8.0), ("16x", 16.0), ("32x", 32.0)];
const KINDS: [&str; 6] = ["Rnd", "Chr", "Tie", "Rst", "Nrm", "Off"];
const RANDOM: u8 = 0;
const CHORD: u8 = 1;
const TIE: u8 = 2;
const REST: u8 = 3;
const NORMAL: u8 = 4;
const OFF: u8 = 5;
/// How many values each lane's steps have, and what a new pattern's steps are.
const SPAN: [usize; LANES] = [7, 128, 7, 9, 6, 25];
const REST_VALUE: [u8; LANES] = [0, 0, 3, 3, NORMAL, 12];

const MODES: &[&str] = &["On", "Off", "Thru", "2 notes on/off", "3 notes on/off", "2 notes on/thru", "3 notes on/thru"];
const CHANNELS: &[&str] = &["All", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];
const ORDERS: &[&str] = &["By pitch", "By pitch, down", "As played", "As played, down", "By velocity", "By velocity, down", "Chord from its root", "Chord as played"];
const MISSING: &[&str] = &["Don't play", "Cyclic", "First key", "Last key", "Fixed key"];
const QUANTIZE: [(&str, f64); 7] = [("Off", 0.0), ("1/16", 0.25), ("1/8", 0.5), ("1/4", 1.0), ("1/2", 2.0), ("1 bar", 4.0), ("2 bars", 8.0)];
const SYNC: [(&str, f64); 11] = [
    ("1/64", 1.0 / 64.0), ("1/48", 1.0 / 48.0), ("1/32", 1.0 / 32.0), ("1/24", 1.0 / 24.0), ("1/16", 1.0 / 16.0), ("1/12", 1.0 / 12.0),
    ("1/8", 1.0 / 8.0), ("1/6", 1.0 / 6.0), ("3/16", 3.0 / 16.0), ("1/4", 1.0 / 4.0), ("3/8", 3.0 / 8.0),
];
const ROOTS: &[&str] = &["Off/Note 1", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const SCALES: [(&str, u16); 10] = [
    ("Off/chromatic", 0xfff),
    ("From the chord", 0),
    ("Major", 0b1010_1011_0101),
    ("Minor", 0b0101_1010_1101),
    ("Harmonic minor", 0b1001_1010_1101),
    ("Melodic minor", 0b1010_1010_1101),
    ("Pentatonic major", 0b0010_1001_0101),
    ("Pentatonic minor", 0b0100_1010_1001),
    ("Pentatonic neutral", 0b0100_1010_0101),
    ("Pentatonic blues", 0b0100_1110_1001),
];

const fn firsts<T: Copy, const N: usize>(of: &[(&'static str, T); N]) -> [&'static str; N] {
    let mut out = [""; N];
    let mut i = 0;
    while i < N {
        out[i] = of[i].0;
        i += 1;
    }
    out
}
const QUANTIZE_NAMES: &[&str] = &firsts(&QUANTIZE);
const SYNC_NAMES: &[&str] = &firsts(&SYNC);
const SCALE_NAMES: &[&str] = &firsts(&SCALES);
const GATE_NAMES: &[&str] = &firsts(&GATES);

macro_rules! settings {
    ($($at:ident $knob:expr;)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Clone, Copy)]
        enum At { $($at),* }
        const KNOBS: [Knob; [$(At::$at),*].len()] = [$($knob),*];
    };
}

settings! {
    COUNT knob("steps", "Steps", "STEPS", (0, 64), 16, Unit::Linear(1.0, 0, ""));
    RATE choice("sync", "Step length", "STEP LENGTH", SYNC_NAMES, 4);
    GATE_TIME knob("gate", "Gate time", "GATE", (1, 125), 80, Unit::Linear(1.0, 0, "%"));
    SWING knob("swing", "Swing", "SWING", (-500, 500), 0, PERCENT);
    SHIFT knob("shift", "Pattern shift", "SHIFT", (-63, 63), 0, Unit::Linear(1.0, 0, ""));
    RESTART choice("restart", "Restart on", "RESTART ON", &["Beat 0", "Note", "1st note", "Play"], 0);
    LEVEL choice("out_velocity", "Output velocity", "VELOCITY", &["Lane", "Input", "Lane + input"], 0);
    MODE choice("mode", "Mode", "MODE", MODES, 0);
    IN_CHANNEL choice("in_color", "Color it takes", "COLOR IN", CHANNELS, 0);
    OUT_CHANNEL choice("out_color", "Color it gives", "COLOR OUT", CHANNELS, 0);
    IN_LOW choice("in_low", "Lowest key it takes", "LOWEST", &KEYS, 0);
    IN_HIGH choice("in_high", "Highest key it takes", "HIGHEST", &KEYS, 127);
    IN_MODE choice("in_mode", "Keys outside the range", "OUTSIDE", &["Truncate", "Pass thru", "Wrap"], 0);
    IN_QUANTIZE choice("quantize", "Input quantize", "QUANTIZE", QUANTIZE_NAMES, 0);
    LATCH switch("latch", "Latch", "LATCH", 0);
    ORDER choice("order", "Order", "ORDER", ORDERS, 0);
    REPLACE choice("missing", "Missing notes", "MISSING NOTES", MISSING, 0);
    REPLACE_OCTAVE choice("missing_octave", "Missing notes' octave", "THEIR OCTAVE", &["None", "+1", "-1"], 0);
    BEND knob("bend", "Smart bend", "SMART BEND", (-12, 12), 0, Unit::Linear(1.0, 0, ""));
    TONIC choice("root", "Scale root", "ROOT", ROOTS, 0);
    SCALE choice("scale", "Scale", "SCALE", SCALE_NAMES, 0);
    FORCE choice("force", "Force to scale", "FORCE", &["All notes", "Moved notes"], 0);
    FIXED_KEY choice("fixed", "Fixed note", "FIXED NOTE", &KEYS, 60);
    OUT_OCTAVE knob("octave", "Transpose octaves", "OCTAVE", (-3, 3), 0, Unit::Linear(1.0, 0, ""));
    TRANSPOSE knob("transpose", "Transpose", "TRANSPOSE", (-12, 12), 0, Unit::Linear(1.0, 0, " st"));
    LOOSE_VELOCITY percent("random_velocity", "Random velocity", "VELOCITY", 0);
    LOOSE_GATE percent("random_gate", "Random gate", "GATE", 0);
    LOOSE_START percent("random_start", "Random start", "START", 0);
    OUT_LOW choice("out_low", "Lowest key out", "LOWEST", &KEYS, 0);
    OUT_HIGH choice("out_high", "Highest key out", "HIGHEST", &KEYS, 127);
    SHOWN choice("page", "Steps shown", "STEPS SHOWN", &["1-16", "17-32", "33-48", "49-64"], 0);
    OCTAVE_POLY switch("octave_poly", "Octave moves only note 1", "OCT N1 ONLY", 1);
    SCALE_POLY switch("scale_poly", "Scale step follows the scale", "IN SCALE", 1);
}

const LANE_X: f32 = 72.0;
const LANE_W: f32 = 624.0;

macro_rules! lane {
    ($lane:ident, $id:literal, $y:literal, $h:literal, $help:literal) => {
        Control::Graph { id: $id, rect: Rect::new(LANE_X, $y, LANE_W, $h), help: $help, draw: draw::<$lane>, edit: edit::<$lane> }
    };
}

super::tool!(LemonNoteSequencer, NoteSequencerKind, "lemon-note-sequencer", b"LemonStudioNtSeq", 1,
    "Lemon Note Sequencer", "NOTE SEQUENCER", "Lemon Studio's arpeggiator of drawn steps", KNOBS,
    page 720.0 [
        Part::Own("STEPS", 704.0, 440.0, &[
            Control::Names { id: "page", rect: Rect::new(80.0, 8.0, 280.0, 18.0), cols: 4, names: &["1-16", "17-32", "33-48", "49-64"] },
            Control::Button { id: "dice", rect: Rect::new(400.0, 8.0, 80.0, 18.0), caption: "RANDOM", help: "A random pattern", on: |_| false, act: dice },
            Control::Button { id: "clear", rect: Rect::new(486.0, 8.0, 80.0, 18.0), caption: "CLEAR", help: "The pattern of a new instance", on: |_| false, act: clear },
            Control::Live { id: "position", rect: Rect::new(LANE_X, 32.0, LANE_W, 14.0), draw: position },
            lane!(NOTE, "notes", 48.0, 128.0, "The note of the chord each step plays; right-click brings it back"),
            lane!(VELOCITY, "velocities", 180.0, 60.0, "Each step's velocity, the bottom keeps the note's own; right-click brings it back"),
            lane!(OCTAVE, "octaves", 244.0, 52.0, "Octaves up or down; right-click brings it back"),
            lane!(GATE, "gates", 300.0, 36.0, "How much longer or shorter each step sounds; right-click brings it back"),
            lane!(KIND, "kinds", 340.0, 36.0, "Random, chord, tie, rest, normal or off; right-click brings it back"),
            lane!(DEGREE, "degrees", 380.0, 52.0, "Steps of the scale up or down; right-click brings it back"),
            Control::Label { x: 38.0, y: 104.0, text: "NOTE" },
            Control::Label { x: 38.0, y: 204.0, text: "VELOCITY" },
            Control::Label { x: 38.0, y: 264.0, text: "OCTAVE" },
            Control::Label { x: 38.0, y: 312.0, text: "GATE" },
            Control::Label { x: 38.0, y: 352.0, text: "TYPE" },
            Control::Label { x: 38.0, y: 400.0, text: "SCALE STEP" },
            Control::Switch { id: "octave_poly", x: 580.0, y: 9.0, name: "Oct N1 only" },
        ]), Part::Row,
        Part::Tabs(&["Arpeggiator", "Input", "Scale", "Output"]),
        Part::Tab, Part::Own("SCALE STEPS", 96.0, 78.0, &[Control::Switch { id: "scale_poly", x: 12.0, y: 30.0, name: "In scale" }]), Part::Knobs("PATTERN", 7),
        Part::Tab, Part::Knobs("NOTES IN", 5), Part::Knobs("HELD NOTES", 3), Part::Row, Part::Knobs("ORDER", 3),
        Part::Tab, Part::Knobs("SCALE", 5),
        Part::Tab, Part::Knobs("NOTES OUT", 2), Part::Knobs("LOOSEN", 3), Part::Knobs("RANGE", 2),
    ],
    tool Sequencer::default(),
    with { blank: Some(blank) }
);

type Lanes = [[u8; STEPS]; LANES];

fn new_lanes() -> Lanes {
    let mut l = REST_VALUE.map(|x| [x; STEPS]);
    l[NOTE] = std::array::from_fn(|k| (k % 4) as u8);
    l
}

fn read(raw: &[u8]) -> Lanes {
    let b = kept(raw, KNOBS.len());
    std::array::from_fn(|l| std::array::from_fn(|k| b.get(l * STEPS + k).map_or(REST_VALUE[l], |x| (*x).min(SPAN[l] as u8 - 1))))
}

fn written(raw: &[u8], lanes: &Lanes) -> Vec<u8> {
    changed(raw, KNOBS.len(), SIZE_OF_LANES, |b| b.chunks_mut(STEPS).zip(lanes).for_each(|(b, l)| b.copy_from_slice(l)))
}

fn blank() -> Vec<u8> {
    let settings: Vec<u8> = std::iter::once(1).chain(KNOBS.iter().map(|k| k.start)).flat_map(i32::to_le_bytes).collect();
    written(&settings, &new_lanes())
}

fn clear(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    Some(written(raw, &new_lanes()))
}

fn dice(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    let mut chance = Chance::new();
    chance.0 ^= SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.subsec_nanos()) | 1;
    (0..8).for_each(|_| _ = chance.next());
    let mut l = new_lanes();
    for k in 0..STEPS {
        l[NOTE][k] = chance.of(5) as u8;
        l[VELOCITY][k] = if chance.next() < 0.3 { 60 + chance.of(68) as u8 } else { 0 };
        l[OCTAVE][k] = if chance.next() < 0.25 { [2, 4][chance.of(2)] } else { 3 };
        l[GATE][k] = if chance.next() < 0.3 { 2 + chance.of(3) as u8 } else { 3 };
        l[KIND][k] = if chance.next() < 0.3 { [CHORD, TIE, REST, OFF][chance.of(4)] } else { NORMAL };
    }
    Some(written(raw, &l))
}

fn draw<const L: usize>(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let lanes = read(raw);
    let r = inside(r);
    let (first, w) = (v[At::SHOWN as usize].clamp(0, 3) as usize * BAR, r.w / BAR as f32);
    let count = v[At::COUNT as usize] as usize;
    let over = mouse.map(|m| ((m.0 * BAR as f32) as usize).min(BAR - 1));
    for i in 0..BAR {
        let k = first + i;
        let x = lanes[L][k];
        let cell = Rect::new(r.x + w * i as f32 + 1.0, r.y, w - 2.0, r.h);
        let silent = k >= count || (L != KIND && lanes[KIND][k] == OFF);
        c.fill_rect(cell, brand::TEXT.with_alpha(if over == Some(i) { 24 } else if i % 4 == 0 { 14 } else { 8 }));
        let ink = brand::MAIN.with_alpha(if silent { 60 } else { 230 });
        let named = |c: &mut Canvas, y: f32, text: &str| {
            let font = Font::new(10);
            c.text_center(font, Rect::new(cell.x, y, cell.w, 12.0), if silent { brand::TEXT.with_alpha(110) } else { brand::TEXT }, text);
        };
        match L {
            NOTE => {
                let h = r.h / SPAN[NOTE] as f32;
                let y = r.bottom() - h * f32::from(x + 1);
                c.fill_rect(Rect::new(cell.x, y + 1.0, cell.w, h - 2.0), ink.with_alpha(if silent { 40 } else { 90 }));
                named(c, y + 2.0, NOTES[usize::from(x)]);
            }
            VELOCITY => {
                let h = r.h * f32::from(x) / 127.0;
                c.fill_rect(Rect::new(cell.x, r.bottom() - h, cell.w, h), ink.with_alpha(if silent { 40 } else { 90 }));
                named(c, r.bottom() - 13.0, &if x == 0 { "-".into() } else { x.to_string() });
            }
            OCTAVE | DEGREE => {
                let middle = REST_VALUE[L];
                let (mid, unit) = (r.y + r.h / 2.0, r.h / 2.0 / f32::from(middle));
                let to = mid - unit * (f32::from(x) - f32::from(middle));
                c.fill_rect(Rect::span(cell.x, cell.right(), mid.min(to) - 1.0, mid.max(to) + 1.0), ink.with_alpha(if silent { 40 } else { 90 }));
                let d = i32::from(x) - i32::from(middle);
                named(c, mid - 6.0, &if d == 0 { "-".into() } else { format!("{d:+}") });
            }
            GATE => named(c, r.y + r.h / 2.0 - 6.0, GATE_NAMES[usize::from(x)]),
            _ => {
                if x != NORMAL {
                    c.fill_rect(cell, brand::MAIN.with_alpha(if silent { 40 } else { 90 }));
                }
                named(c, r.y + r.h / 2.0 - 6.0, KINDS[usize::from(x)]);
            }
        }
    }
}

/// The lanes with names step through them at each click; the others follow the pointer.
fn edit<const L: usize>(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let mut lanes = read(raw);
    let place = |x: f32| ((x * BAR as f32) as usize).min(BAR - 1);
    let first = v[At::SHOWN as usize].clamp(0, 3) as usize * BAR;
    let (a, b) = (place(s.from.0), place(s.to.0));
    if s.first && matches!(L, GATE | KIND) {
        // The upper half goes up, the lower half down; dragging on paints it.
        let x = i32::from(lanes[L][first + b]) + if s.to.1 >= 0.5 { 1 } else { -1 };
        s.held = x.rem_euclid(SPAN[L] as i32) as usize;
    }
    for i in a.min(b)..=a.max(b) {
        lanes[L][first + i] = if s.right {
            if L == NOTE { new_lanes()[NOTE][first + i] } else { REST_VALUE[L] }
        } else if matches!(L, GATE | KIND) {
            s.held as u8
        } else {
            ((s.to.1 * SPAN[L] as f32) as usize).min(SPAN[L] - 1) as u8
        };
    }
    Some(written(raw, &lanes))
}

/// The step that plays, over the lanes.
fn position(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let first = v[At::SHOWN as usize].clamp(0, 3) as usize * BAR;
    let area = Rect::new(r.x + 8.0, r.y, r.w - 16.0, r.h);
    let w = area.w / BAR as f32;
    for i in 0..BAR {
        let on = live.values[0] as usize == first + i + 1;
        let at = Rect::new(area.x + w * i as f32 + 1.0, r.y + 1.0, w - 2.0, r.h - 2.0);
        c.fill_rect(at, if on { brand::MAIN } else { brand::TEXT.with_alpha(12) });
        c.text_center(Font::new(10), at, if on { brand::DARK } else { brand::TEXT.with_alpha(130) }, &(first + i + 1).to_string());
    }
}

/// Chords it knows, as the semitones over their root; the first that holds what is played is meant.
const CHORDS: [&[u8]; 14] = [
    &[0, 4, 7], &[0, 3, 7], &[0, 3, 6], &[0, 4, 8], &[0, 5, 7], &[0, 2, 7], &[0, 4, 7, 11], &[0, 4, 7, 10], &[0, 3, 7, 10], &[0, 3, 6, 10],
    &[0, 3, 6, 9], &[0, 3, 7, 11], &[0, 4, 7, 9], &[0, 3, 7, 9],
];

/// The chord the keys (lowest first) belong to: its root's place in the octave and its semitones.
fn chord_of(keys: &[u8]) -> Option<(u8, &'static [u8])> {
    if keys.len() < 2 {
        return None;
    }
    CHORDS.iter().find_map(|chord| {
        keys.iter().map(|k| k % 12).find(|root| keys.iter().all(|k| chord.contains(&((k + 12 - root) % 12)))).map(|root| (root, *chord))
    })
}

fn in_scale(scale: u16, root: u8, key: i32) -> bool {
    scale >> (key - i32::from(root)).rem_euclid(12) & 1 == 1
}

/// The key itself, or the next below it that is in the scale.
fn fit(scale: u16, root: u8, key: i32) -> i32 {
    (0..12).map(|d| key - d).find(|k| in_scale(scale, root, *k)).unwrap_or(key)
}

/// The key `by` steps of the scale away.
fn degrees(scale: u16, root: u8, key: i32, by: i32) -> i32 {
    let mut key = fit(scale, root, key);
    for _ in 0..by.abs() {
        key += by.signum();
        while !in_scale(scale, root, key) {
            key += by.signum();
        }
    }
    key
}

fn wrap(key: i32, low: i32, high: i32) -> Option<i32> {
    if low > high {
        return None;
    }
    let mut key = key;
    while key < low {
        key += 12;
    }
    while key > high {
        key -= 12;
    }
    (key >= low && (0..128).contains(&key)).then_some(key)
}

/// The most notes held at a time.
const FINGERS: usize = 32;

/// A note put out: how many frames it has left, or, passed through, the note it stands for.
struct Voice {
    note: Note,
    left: f64,
    of: Option<Note>,
}

/// A step's notes that start later than the step.
struct Late {
    note: Note,
    wait: f64,
    long: f64,
}

pub struct Sequencer {
    v: [i32; KNOBS.len()],
    lanes: Lanes,
    /// The notes held down, in the order they came, and the chord the pattern plays.
    fingers: Vec<Note>,
    chord: Vec<Note>,
    voices: Vec<Voice>,
    late: Vec<Late>,
    chance: Chance,
    next_id: i32,
    /// Beats: of the song while it plays, else counted from the first note.
    clock: f64,
    playing: bool,
    /// Where the pattern's first step is.
    origin: f64,
    /// Whether a note has come since the song started.
    begun: bool,
    /// The last step played, counted from the origin.
    done: Option<i64>,
    /// The step of the pattern that plays, from 1.
    shown: usize,
}

impl Default for Sequencer {
    fn default() -> Self {
        Sequencer {
            v: KNOBS.map(|k| k.start),
            lanes: new_lanes(),
            fingers: Vec::with_capacity(FINGERS),
            chord: Vec::with_capacity(FINGERS),
            voices: Vec::with_capacity(512),
            late: Vec::with_capacity(64),
            chance: Chance::new(),
            next_id: 0,
            clock: 0.0,
            playing: false,
            origin: 0.0,
            begun: false,
            done: None,
            shown: 0,
        }
    }
}

impl Sequencer {
    fn at(&self, k: At) -> i32 {
        self.v[k as usize]
    }

    /// Beats of a step.
    fn long(&self) -> f64 {
        4.0 * SYNC[self.at(At::RATE).clamp(0, 10) as usize].1
    }

    /// Whether the notes held make the pattern run, and what becomes of them otherwise.
    fn runs(&self) -> (bool, bool) {
        let n = self.chord.len();
        match self.at(At::MODE) {
            0 => (true, false),
            1 => (false, false),
            2 => (false, true),
            3 => (n >= 2, false),
            4 => (n >= 3, false),
            5 => (n >= 2, n < 2),
            _ => (n >= 3, n < 3),
        }
    }

    fn put(&mut self, at: u32, mut note: Note, left: f64, of: Option<Note>, out: &mut Events) {
        if self.voices.len() == self.voices.capacity() {
            return;
        }
        self.next_id = (self.next_id + 1) & 0x3fff_ffff;
        note.id = Some(self.next_id);
        // A key that still sounds starts again.
        self.voices.retain(|v| {
            let same = v.note.key == note.key && of.is_none() == v.of.is_none();
            if same {
                out.push((at, Event::Off(v.note, 0.0)));
            }
            !same
        });
        out.push((at, Event::On(note)));
        self.voices.push(Voice { note, left, of });
    }

    fn end_passed(&mut self, at: u32, only: Option<&Note>, out: &mut Events) {
        self.voices.retain(|v| {
            let ends = v.of.is_some_and(|of| only.is_none_or(|n| of.is(n)));
            if ends {
                out.push((at, Event::Off(v.note, 0.0)));
            }
            !ends
        });
    }

    /// The scale in force and its root.
    fn scale(&self) -> (u16, u8) {
        let lowest = self.chord.iter().map(|n| n.key).min().unwrap_or(60);
        let mut keys = [0u8; FINGERS];
        for (k, n) in keys.iter_mut().zip(&self.chord) {
            *k = n.key;
        }
        let keys = &mut keys[..self.chord.len()];
        keys.sort_unstable();
        let chord = chord_of(keys);
        let detect = self.at(At::SCALE) == 1;
        let root = match self.at(At::TONIC) {
            0 if detect => chord.map_or(lowest % 12, |c| c.0),
            0 => lowest % 12,
            r => r as u8 - 1,
        };
        let scale = if detect {
            SCALES[if chord.is_some_and(|c| c.1.contains(&3)) { 3 } else { 2 }].1
        } else {
            SCALES[self.at(At::SCALE).clamp(0, 9) as usize].1
        };
        (scale, root)
    }

    /// A key on its way out: into the scale, moved, into the range.
    fn leave(&self, key: i32, moved: bool) -> Option<u8> {
        let (scale, root) = self.scale();
        let key = if self.at(At::SCALE) != 0 && (moved || self.at(At::FORCE) == 0) { fit(scale, root, key) } else { key };
        let key = key + 12 * self.at(At::OUT_OCTAVE) + self.at(At::TRANSPOSE);
        wrap(key, self.at(At::OUT_LOW), self.at(At::OUT_HIGH)).map(|k| k as u8)
    }

    fn colored(&self, n: Note) -> Note {
        let c = self.at(At::OUT_CHANNEL);
        Note { color: if c == 0 { n.color } else { c as u8 - 1 }, ..n }
    }

    /// The chord's notes from N1 up, at most as many as fit.
    fn ordered(&self) -> ([Note; FINGERS], usize) {
        let mut notes = [Note::new(60, 0.0); FINGERS];
        let mut n = self.chord.len();
        notes[..n].copy_from_slice(&self.chord);
        let order = self.at(At::ORDER);
        match order {
            2 | 3 => {}
            4 | 5 => notes[..n].sort_by(|a, b| b.velocity.total_cmp(&a.velocity)),
            _ => notes[..n].sort_by_key(|n| n.key),
        }
        if order >= 6 {
            let mut keys = [0u8; FINGERS];
            (0..n).for_each(|i| keys[i] = notes[i].key);
            if let Some((root, chord)) = chord_of(&keys[..n]) {
                let like = notes[0];
                if order == 6 {
                    // From the root that is played, or the first one over the lowest key.
                    let low = keys[..n].iter().copied().find(|k| k % 12 == root).unwrap_or(keys[0] + (root + 12 - keys[0] % 12) % 12);
                    n = chord.len();
                    for (note, d) in notes.iter_mut().zip(chord) {
                        *note = Note { key: (low + d).min(127), ..like };
                    }
                } else {
                    // The tones that are not played go over the others.
                    for d in chord {
                        let tone = (root + d) % 12;
                        let top = notes[n - 1].key;
                        let key = top + (tone + 12 - top % 12) % 12;
                        if n < FINGERS && key < 128 && notes[..n].iter().all(|n| n.key % 12 != tone) {
                            notes[n] = Note { key, ..like };
                            n += 1;
                        }
                    }
                }
            }
        }
        if matches!(order, 1 | 3 | 5) {
            notes[..n].reverse();
        }
        // Smart bend turns the notes before the pattern gets them.
        let bend = self.at(At::BEND);
        if bend != 0 {
            let (scale, root) = self.scale();
            for note in &mut notes[..n] {
                note.key = degrees(scale, root, i32::from(note.key), bend).clamp(0, 127) as u8;
            }
        }
        (notes, n)
    }

    /// The note a step's place in the chord gets.
    fn pick(&self, notes: &[Note], lane: u8) -> Option<Note> {
        let first = *notes.first()?;
        let fixed = Note { key: self.at(At::FIXED_KEY) as u8, ..first };
        match lane {
            ROOT => {
                let mut keys = [0u8; FINGERS];
                (0..self.chord.len()).for_each(|i| keys[i] = self.chord[i].key);
                let keys = &mut keys[..self.chord.len()];
                keys.sort_unstable();
                let root = chord_of(keys).map_or(keys[0] % 12, |c| c.0);
                Some(Note { key: keys.iter().copied().find(|k| k % 12 == root).unwrap_or(keys[0]), ..first })
            }
            FIXED => Some(fixed),
            n if usize::from(n) < notes.len() => Some(notes[usize::from(n)]),
            n => {
                let note = match self.at(At::REPLACE) {
                    0 => return None,
                    1 => notes[usize::from(n) % notes.len()],
                    2 => first,
                    3 => notes[notes.len() - 1],
                    _ => fixed,
                };
                let up = [0, 12, -12][self.at(At::REPLACE_OCTAVE).clamp(0, 2) as usize];
                Some(Note { key: (i32::from(note.key) + up).clamp(0, 127) as u8, ..note })
            }
        }
    }

    /// Plays step `n`, counted from the origin, at frame `at`; a beat has `beat` frames.
    fn step(&mut self, n: i64, at: u32, beat: f64, out: &mut Events) {
        let count = i64::from(self.at(At::COUNT));
        if count == 0 {
            return;
        }
        let shift = i64::from(self.at(At::SHIFT));
        let place = |n: i64| (n - shift).rem_euclid(count) as usize;
        let k = place(n);
        self.shown = k + 1;
        let kind = self.lanes[KIND][k];
        if matches!(kind, REST | OFF) || self.chord.is_empty() {
            return;
        }
        let (notes, len) = self.ordered();
        let notes = &notes[..len.min(if kind == CHORD || kind == RANDOM { FINGERS } else { 5 })];
        // Rests after it make it longer, a tie reaches into the next step.
        let rests = (1..count).take_while(|d| self.lanes[KIND][place(n + d)] == REST).count() as i64;
        let tied = self.lanes[KIND][place(n + rests + 1)] == TIE && count > 1;
        let step = self.long() * beat;
        let gate = GATES[usize::from(self.lanes[GATE][k])].1 * f64::from(self.at(At::GATE_TIME)) / 100.0;
        let loose = 1.0 + f64::from(self.at(At::LOOSE_GATE)) / 1000.0 * f64::from(self.chance.next() * 2.0 - 1.0);
        let mut long = step * (rests as f64 + (gate * loose).max(0.02));
        if tied {
            long = long.max(step * (rests + 1) as f64 + 0.05 * step);
        }
        let wait = step * f64::from(self.at(At::LOOSE_START)) / 1000.0 * f64::from(self.chance.next());
        let (scale, root) = self.scale();
        let octave = 12 * (i32::from(self.lanes[OCTAVE][k]) - 3);
        let by = i32::from(self.lanes[DEGREE][k]) - 12;
        let lane = self.lanes[VELOCITY][k];
        let one = match kind {
            CHORD => None,
            RANDOM => Some(notes[self.chance.of(notes.len())]),
            _ => {
                let Some(note) = self.pick(notes, self.lanes[NOTE][k]) else { return };
                Some(note)
            }
        };
        for (i, note) in one.as_ref().map_or(notes, std::slice::from_ref).iter().enumerate() {
            let mut key = i32::from(note.key);
            if kind != CHORD || i == 0 || self.at(At::OCTAVE_POLY) == 0 {
                key += octave;
            }
            if by != 0 {
                key = if self.at(At::SCALE_POLY) == 1 { degrees(scale, root, key, by) } else { key + by };
            }
            let Some(key) = self.leave(key, by != 0) else { continue };
            let drawn = f32::from(lane) / 127.0;
            let velocity = match self.at(At::LEVEL) {
                0 if lane > 0 => drawn,
                2 if lane > 0 => drawn * note.velocity,
                _ => note.velocity,
            };
            let loose = self.at(At::LOOSE_VELOCITY) as f32 / 1000.0 * (self.chance.next() * 2.0 - 1.0);
            let velocity = (velocity + loose).clamp(1.0 / 127.0, 1.0);
            let note = self.colored(Note { key, velocity, ..*note });
            if wait >= 1.0 && self.late.len() < self.late.capacity() {
                self.late.push(Late { note, wait: f64::from(at) + wait, long });
            } else {
                self.put(at, note, f64::from(at) + long, None, out);
            }
        }
    }

    fn press(&mut self, at: u32, n: Note, out: &mut Events) {
        let color = self.at(At::IN_CHANNEL);
        if color != 0 && i32::from(n.color) + 1 != color {
            return;
        }
        let (low, high, key) = (self.at(At::IN_LOW), self.at(At::IN_HIGH), i32::from(n.key));
        let inside = (low..=high).contains(&key);
        let key = match self.at(At::IN_MODE) {
            0 if !inside => return,
            1 if inside && self.at(At::MODE) != 1 => {
                self.put(at, self.colored(n), f64::INFINITY, Some(n), out);
                return;
            }
            2 => match wrap(key, low, high) {
                Some(k) => k as u8,
                None => return,
            },
            _ => n.key,
        };
        if self.fingers.is_empty() {
            // A new chord replaces the latched one.
            self.chord.clear();
        }
        if self.fingers.len() == FINGERS {
            return;
        }
        let ran = self.runs().0 && !self.chord.is_empty();
        self.fingers.push(Note { key, ..n });
        if self.at(At::IN_QUANTIZE) == 0 || !self.playing {
            self.chord.push(Note { key, ..n });
        }
        // Mode "2 notes on/thru" passes a note until there are enough.
        let (runs, thru) = self.runs();
        let starts = runs && !ran;
        if starts {
            let first = !self.begun;
            self.begun = true;
            if !self.playing || self.at(At::RESTART) == 1 || (self.at(At::RESTART) == 2 && first) {
                self.origin = self.clock;
                self.done = None;
            }
        }
        if thru {
            if let Some(k) = self.leave(i32::from(key), false) {
                self.put(at, self.colored(Note { key: k, ..n }), f64::INFINITY, Some(n), out);
            }
        } else if runs && self.at(At::IN_MODE) != 1 {
            self.end_passed(at, None, out);
        }
        // A chord played a moment after its step still gets it.
        if starts && self.playing {
            let since = (self.clock - self.origin) / self.long();
            let last = (since + 1e-6).floor();
            if since - last < 0.15 && since >= 0.0 {
                self.done = Some(last as i64 - 1);
            }
        }
    }

    fn release(&mut self, at: u32, n: &Note, out: &mut Events) {
        self.end_passed(at, Some(n), out);
        // `n` names the key before it was wrapped.
        let same = |f: &Note| if f.id.is_some() && n.id.is_some() { f.id == n.id } else { f.color == n.color && f.key % 12 == n.key % 12 };
        if let Some(i) = self.fingers.iter().position(same) {
            self.fingers.remove(i);
        }
        if self.at(At::LATCH) == 0 {
            if let Some(i) = self.chord.iter().position(same) {
                self.chord.remove(i);
            }
            if self.fingers.is_empty() {
                self.chord.clear();
            }
        }
    }

    /// Plays from frame `from` to `to`.
    fn run(&mut self, from: usize, to: usize, beat: f64, out: &mut Events) {
        let (start, end) = (self.clock, self.clock + (to - from) as f64 / beat);
        let long = self.long();
        let swing = f64::from(self.at(At::SWING)) / 1000.0;
        let quantize = QUANTIZE[self.at(At::IN_QUANTIZE).clamp(0, 6) as usize].1;
        if quantize > 0.0 && self.playing && self.at(At::LATCH) * i32::from(self.fingers.is_empty()) == 0 {
            // The notes held take over at the next line of the grid.
            let line = (start / quantize - 1e-6).ceil() * quantize;
            if line < end && self.chord != self.fingers {
                self.chord.clone_from(&self.fingers);
            }
        }
        if self.runs().0 {
            let first = ((start - self.origin) / long).floor() as i64 - 1;
            for n in first.max(0)..=((end - self.origin) / long).ceil() as i64 {
                let time = self.origin + (n as f64 + if n % 2 == 1 { swing } else { 0.0 }) * long;
                let missed = time < start - 1e-7 && self.done == Some(n - 1);
                if self.done.is_some_and(|d| n <= d) || time >= end - 1e-7 || (time < start - 1e-7 && !missed) {
                    continue;
                }
                self.done = Some(n);
                let at = from + ((time - start).max(0.0) * beat) as usize;
                self.step(n, at.min(to - 1) as u32, beat, out);
            }
        }
        self.clock = end;
    }
}

impl Tool for Sequencer {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(v);
        if self.at(At::LATCH) == 0 && self.fingers.is_empty() {
            self.chord.clear();
        }
    }

    fn set_state(&mut self, raw: &[u8]) {
        self.lanes = read(raw);
    }

    fn reset(&mut self) {
        self.fingers.clear();
        self.chord.clear();
        self.voices.clear();
        self.late.clear();
        self.begun = false;
        self.done = None;
        self.shown = 0;
    }

    fn process(&mut self, block: &Block, events: &[(u32, Event)], out: &mut Events) {
        let beat = 60.0 / block.tempo * f64::from(block.rate);
        match block.beats {
            Some(b) => {
                if !self.playing {
                    self.origin = if self.at(At::RESTART) == 0 { 0.0 } else { b };
                    self.begun = false;
                }
                // Within a few frames it is the same clock; anything else is a jump.
                if !self.playing || (b - self.clock).abs() * beat > 8.0 {
                    self.clock = b;
                    self.done = None;
                    if self.at(At::RESTART) == 0 {
                        self.origin = 0.0;
                    }
                }
                self.playing = true;
            }
            None => self.playing = false,
        }
        let mut at = 0;
        let mut next = 0;
        while at < block.frames {
            while let Some(&(frame, event)) = events.get(next).filter(|e| e.0 as usize <= at) {
                next += 1;
                match event {
                    Event::On(n) => self.press(frame, n, out),
                    Event::Off(n, _) => self.release(frame, &n, out),
                    Event::Shape(n, shape, x) => {
                        for v in self.voices.iter_mut().filter(|v| v.of.is_some_and(|of| of.is(&n))) {
                            v.note.set_shape(shape, x);
                            out.push((frame, Event::Shape(v.note, shape, x)));
                        }
                        for f in self.fingers.iter_mut().chain(&mut self.chord).filter(|f| f.is(&n)) {
                            f.set_shape(shape, x);
                        }
                    }
                }
            }
            let to = events.get(next).map_or(block.frames, |e| (e.0 as usize).min(block.frames));
            self.run(at, to, beat, out);
            at = to;
        }
        let frames = block.frames as f64;
        for i in (0..self.late.len()).rev() {
            if self.late[i].wait < frames {
                let l = self.late.remove(i);
                self.put(l.wait as u32, l.note, l.wait + l.long, None, out);
            } else {
                self.late[i].wait -= frames;
            }
        }
        self.voices.retain_mut(|v| {
            if v.left < frames {
                out.push((v.left as u32, Event::Off(v.note, 0.0)));
                return false;
            }
            v.left -= frames;
            true
        });
        if self.chord.is_empty() {
            self.shown = 0;
        }
    }

    fn busy(&self) -> bool {
        !(self.chord.is_empty() && self.voices.is_empty() && self.late.is_empty())
    }

    fn show(&self, values: &mut [f32; crate::live::VALUES]) {
        values[0] = self.shown as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn with(settings: &[(At, i32)]) -> Sequencer {
        let mut t = Sequencer::default();
        let mut v = SPEC.start();
        settings.iter().for_each(|(k, x)| v[*k as usize] = *x);
        t.set(&v);
        t
    }

    fn chord(keys: &[u8]) -> Vec<(u32, Event)> {
        keys.iter().map(|k| (0, Event::On(note(*k, 0)))).collect()
    }

    /// The starts of `blocks` blocks of 10 ms, each with its frame, and how many ends there were.
    fn play_on(t: &mut Sequencer, first: &[(u32, Event)], blocks: usize) -> (Vec<(usize, Note)>, usize) {
        let (mut on, mut off) = (Vec::new(), 0);
        for b in 0..blocks {
            let out = play(t, if b == 0 { first } else { &[] });
            on.extend(out.iter().filter_map(|e| if let Event::On(n) = e.1 { Some((b * 480 + e.0 as usize, n)) } else { None }));
            off += ends(&out);
        }
        (on, off)
    }

    fn keys(on: &[(usize, Note)]) -> Vec<u8> {
        on.iter().map(|n| n.1.key).collect()
    }

    #[test]
    fn a_chord_becomes_the_pattern_in_time() {
        let mut t = with(&[]);
        let (on, off) = play_on(&mut t, &chord(&[67, 60, 64]), 100);
        // N4 is missing. A step at 120 bpm is 6000 frames.
        assert_eq!(keys(&on), [60, 64, 67, 60, 64, 67]);
        for (got, want) in on.iter().zip([0, 6000, 12000, 24000, 30000, 36000]) {
            assert!(got.0.abs_diff(want) <= 1, "{} {want}", got.0);
        }
        assert_eq!(off, 6);
        let ends: Vec<_> = [60, 64, 67].iter().map(|k| (0, Event::Off(note(*k, 0), 0.0))).collect();
        assert_eq!(play_on(&mut t, &ends, 60).0.len(), 0);
        assert!(!t.busy());
    }

    #[test]
    fn with_the_song_it_keeps_to_the_songs_steps() {
        let mut t = with(&[(At::REPLACE, 1)]);
        let mut on = Vec::new();
        for b in 0..100 {
            let block = Block { beats: Some(4.0 + b as f64 * 0.02), ..BLOCK };
            let mut out = Vec::new();
            // A little late for the first step.
            let late = [(200, Event::On(Note::new(60, 0.5)))];
            t.process(&block, &late[..usize::from(b == 0)], &mut out);
            on.extend(out.iter().filter_map(|e| if let Event::On(_) = e.1 { Some(b * 480 + e.0 as usize) } else { None }));
        }
        let want = [200, 6000, 12000, 18000, 24000, 30000, 36000, 42000];
        assert_eq!(on.len(), want.len(), "{on:?}");
        assert!(on.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1), "{on:?}");
    }

    #[test]
    fn steps_move_tie_rest_and_play_chords() {
        let mut t = with(&[(At::COUNT, 4), (At::SCALE, 2), (At::TONIC, 1), (At::OCTAVE_POLY, 0)]);
        t.lanes[KIND][..4].copy_from_slice(&[NORMAL, REST, TIE, CHORD]);
        t.lanes[NOTE][..4].copy_from_slice(&[0, 0, ROOT, 0]);
        t.lanes[OCTAVE][0] = 4;
        t.lanes[DEGREE][2] = 13;
        t.lanes[VELOCITY][2] = 127;
        let mut out = Vec::new();
        for b in 0..49 {
            out.extend(play(&mut t, if b == 0 { chord(&[60, 64, 67]) } else { vec![] }.as_slice()).into_iter().map(|(f, e)| (b * 480 + f, e)));
        }
        let on: Vec<_> = starts(&out).iter().map(|n| (n.key, n.velocity)).collect();
        assert_eq!(on, [(72, 0.5), (62, 1.0), (60, 0.5), (64, 0.5), (67, 0.5)]);
        // The first note lasts through the rest and into the tied one.
        let end = out.iter().find(|e| matches!(e.1, Event::Off(n, _) if n.key == 72)).unwrap().0;
        assert!((12000..13000).contains(&end), "{end}");
    }

    #[test]
    fn modes_ranges_and_latch() {
        let mut t = with(&[(At::MODE, 5), (At::TRANSPOSE, 2)]);
        let (on, off) = play_on(&mut t, &chord(&[60]), 30);
        assert_eq!((keys(&on), off), (vec![62], 0));
        let (on, _) = play_on(&mut t, &chord(&[64]), 30);
        assert_eq!(keys(&on)[..2], [62, 66]);

        let mut t = with(&[(At::LATCH, 1), (At::IN_LOW, 60), (At::IN_HIGH, 71), (At::IN_MODE, 2)]);
        play(&mut t, &chord(&[36]));
        let (on, _) = play_on(&mut t, &[(0, Event::Off(note(36, 0), 0.0))], 60);
        assert_eq!(keys(&on), [60]);
        assert!(t.busy());

        let mut t = with(&[(At::MODE, 1)]);
        assert!(play_on(&mut t, &chord(&[60]), 30).0.is_empty());
    }

    #[test]
    fn chords_are_known_and_ordered() {
        assert_eq!(chord_of(&[55, 60, 64]).unwrap(), (0, CHORDS[0]));
        assert_eq!(chord_of(&[57, 60, 64]).unwrap(), (9, CHORDS[1]));
        let order = |mode, keys: &[u8]| {
            let mut t = with(&[(At::ORDER, mode)]);
            t.chord = keys.iter().map(|k| Note::new(*k, f32::from(k % 7) / 7.0)).collect();
            let (n, len) = t.ordered();
            n[..len].iter().map(|n| n.key).collect::<Vec<_>>()
        };
        assert_eq!(order(0, &[64, 55, 60]), [55, 60, 64]);
        assert_eq!(order(1, &[64, 55, 60]), [64, 60, 55]);
        assert_eq!(order(2, &[64, 55, 60]), [64, 55, 60]);
        assert_eq!(order(3, &[64, 55, 60]), [60, 55, 64]);
        assert_eq!(order(4, &[64, 55, 60]), [55, 60, 64]);
        assert_eq!(order(6, &[64, 55, 60]), [60, 64, 67]);
        assert_eq!(order(6, &[60, 64]), [60, 64, 67]);
        assert_eq!(order(7, &[55, 60, 64]), [55, 60, 64]);
    }

    #[test]
    fn scales_move_and_fit() {
        let major = SCALES[2].1;
        assert_eq!([60, 61, 63].map(|k| fit(major, 0, k)), [60, 60, 62]);
        assert_eq!((degrees(major, 0, 62, 1), degrees(major, 0, 60, -1), degrees(major, 0, 60, 7)), (64, 59, 72));
        let mut t = with(&[(At::BEND, 1), (At::SCALE, 2), (At::TONIC, 1)]);
        t.chord = [60, 64, 67].map(|k| Note::new(k, 0.5)).to_vec();
        assert_eq!(t.ordered().0[..3].iter().map(|n| n.key).collect::<Vec<_>>(), [62, 65, 69]);
    }

    #[test]
    fn drawing_and_dice_keep_the_lanes_in_range() {
        let v = SPEC.start();
        let mut raw = blank();
        assert_eq!(read(&raw), new_lanes());
        for _ in 0..20 {
            raw = dice(&raw, &v).unwrap();
            assert!(read(&raw).iter().zip(SPAN).all(|(l, n)| l.iter().all(|x| usize::from(*x) < n)));
        }
        let mut s = Stroke { from: (0.0, 1.0), to: (0.99, 1.0), first: true, right: false, held: 0, ..Default::default() };
        let raw = edit::<NOTE>(&raw, &v, &mut s).unwrap();
        assert_eq!(read(&raw)[NOTE][..16], [FIXED; 16]);
        assert_ne!(read(&raw)[NOTE][16..], [FIXED; 48]);
    }
}
