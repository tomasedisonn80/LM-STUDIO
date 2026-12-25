// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Vocal Tuner: moves a voice to the nearest note of a scale or to the notes played on a keyboard, up to four at
//! once. It opens Pitcher's slots.
//!
//! The pitch is found with YIN (de Cheveigné and Kawahara, 2002), and moved by laying grains of two periods out at
//! another spacing (pitch-synchronous overlap and add, Moulines and Charpentier, 1990).

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Mark, Setting, Sound, Spec};
use os_ui::Rect;

use crate::kit::{pole, ratio, Follow, Glide, Line, Pole};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, middle, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Vocal Tuner";

const SPEED: usize = 0;
const SPREAD: usize = 1;
const GENDER: usize = 2;
const FINE: usize = 3;
const BYPASS: usize = 4;
const PASS: usize = 5;
const PAN: usize = 17;
const FORMANT: usize = 22;
const A: usize = 23;
const REF: usize = 24;
const MIDI: usize = 25;
const OCTAVES: usize = 26;
const HARMONY: usize = 27;
const KEY: usize = 28;
const SCALE: usize = 29;
const MIX: usize = 30;
const VELOCITY: usize = 31;
const LOWEST: usize = 32;
const NOTE: usize = 33;
const PORT: usize = 45;
const CUSTOM: usize = 46;
const COUNT: usize = 47;

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const SCALES: [&str; 2] = ["Major", "Minor"];
const REFS: [&str; 3] = ["Left", "Right", "Independent"];
const LOWS: [&str; 6] = ["40 Hz", "55 Hz", "80 Hz", "110 Hz", "170 Hz", "220 Hz"];
const LOW: [f32; 6] = [40.0, 55.0, 80.0, 110.0, 170.0, 220.0];
const HIGHEST: f32 = 1100.0;
const FROM: [&str; 2] = ["Key and scale", "Own choice"];

macro_rules! note {
    ($id:literal, $name:literal) => { setting($id, concat!("Note ", $name), 0, 1, 1) };
}
macro_rules! pass {
    ($id:literal, $name:literal) => { setting($id, concat!("Leave ", $name), 0, 1, 0) };
}

/// In the project's order, which its automation counts by. The last one is only Lemon Studio's.
const SETTINGS: [Setting; COUNT] = [
    setting("speed", "Correction speed", 0, 1000, 500),
    setting("spread", "Stereo spread", 0, 1000, 500),
    centred("gender", "Gender", 0, 1000, 500),
    centred("fine", "Fine tune", 0, 1000, 500),
    setting("bypass", "Bypass", 0, 1, 0),
    pass!("pass-c", "C"),
    pass!("pass-cs", "C#"),
    pass!("pass-d", "D"),
    pass!("pass-ds", "D#"),
    pass!("pass-e", "E"),
    pass!("pass-f", "F"),
    pass!("pass-fs", "F#"),
    pass!("pass-g", "G"),
    pass!("pass-gs", "G#"),
    pass!("pass-a", "A"),
    pass!("pass-as", "A#"),
    pass!("pass-b", "B"),
    centred("pan1", "Voice 1 pan", 0, 1000, 500),
    centred("pan2", "Voice 2 pan", 0, 1000, 500),
    centred("pan3", "Voice 3 pan", 0, 1000, 500),
    centred("pan4", "Voice 4 pan", 0, 1000, 500),
    setting("spare", "Unused", 0, 1000, 0),
    setting("formant", "Keep formants", 0, 1, 0),
    centred("reference", "A pitch", 0, 1000, 500),
    setting("channel", "Pitch reference", 0, 2, 0),
    setting("midi", "MIDI", 0, 1, 0),
    setting("octaves", "Octaves", 0, 1, 0),
    setting("harmonize", "Harmonize", 0, 1, 0),
    setting("key", "Key", 0, 11, 0),
    setting("scale", "Scale", 0, 1, 0),
    setting("mix", "Mix with input", 0, 1, 0),
    setting("velocity", "Velocity", 0, 1, 0),
    setting("lowest", "Lowest pitch", 0, 5, 2),
    note!("note-c", "C"),
    note!("note-cs", "C#"),
    note!("note-d", "D"),
    note!("note-ds", "D#"),
    note!("note-e", "E"),
    note!("note-f", "F"),
    note!("note-fs", "F#"),
    note!("note-g", "G"),
    note!("note-gs", "G#"),
    note!("note-a", "A"),
    note!("note-as", "A#"),
    note!("note-b", "B"),
    setting("port", "MIDI port", 0, 256, 0),
    setting("notes-from", "Notes from", 0, 1, 0),
];

macro_rules! notes {
    ($($n:literal $id:literal $pass:literal $name:literal)*) => { &[
        list("notes-from", 20.0, 44.0, 116.0, &FROM),
        list("key", 146.0, 44.0, 50.0, &NOTES),
        list("scale", 204.0, 44.0, 70.0, &SCALES),
        $(
            switch($id, 20.0 + ($n % 6) as f32 * 43.0, 84.0 + ($n / 6) as f32 * 52.0, $name),
            switch($pass, 20.0 + ($n % 6) as f32 * 43.0, 102.0 + ($n / 6) as f32 * 52.0, ""),
        )*
        knob("speed", 326.0, 64.0, "SPEED"),
        middle("fine", 382.0, 64.0, "FINE"),
        middle("gender", 326.0, 136.0, "GENDER"),
        middle("reference", 382.0, 136.0, "A PITCH"),
        switch("formant", 304.0, 178.0, "Keep formants"),
        switch("midi", 428.0, 44.0, "MIDI"),
        switch("octaves", 428.0, 64.0, "Octaves"),
        switch("harmonize", 428.0, 84.0, "Harmonize"),
        switch("mix", 428.0, 104.0, "Mix input"),
        switch("velocity", 428.0, 124.0, "Velocity"),
        knob("port", 462.0, 160.0, "PORT"),
        middle("pan1", 40.0, 246.0, "VOICE 1"),
        middle("pan2", 96.0, 246.0, "VOICE 2"),
        middle("pan3", 152.0, 246.0, "VOICE 3"),
        middle("pan4", 208.0, 246.0, "VOICE 4"),
        knob("spread", 264.0, 246.0, "SPREAD"),
        list("channel", 312.0, 236.0, 92.0, &REFS),
        list("lowest", 412.0, 236.0, 72.0, &LOWS),
        switch("bypass", 312.0, 266.0, "Bypass"),
    ] };
}

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "VOCAL TUNER",
    about: "Lemon Studio's pitch correction and harmonizer",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (512, 342),
    cards: &[
        Card { x0: 8.0, x1: 288.0, y0: 28.0, y1: 198.0, heading: "NOTES (LOWER ROW: LEAVE AS SUNG)" },
        Card { x0: 296.0, x1: 412.0, y0: 28.0, y1: 198.0, heading: "PITCH" },
        Card { x0: 420.0, x1: 504.0, y0: 28.0, y1: 198.0, heading: "KEYBOARD" },
        Card { x0: 8.0, x1: 296.0, y0: 222.0, y1: 294.0, heading: "VOICES" },
        Card { x0: 304.0, x1: 504.0, y0: 222.0, y1: 294.0, heading: "INPUT" },
    ],
    controls: notes!(
        0 "note-c" "pass-c" "C" 1 "note-cs" "pass-cs" "C#" 2 "note-d" "pass-d" "D" 3 "note-ds" "pass-ds" "D#"
        4 "note-e" "pass-e" "E" 5 "note-f" "pass-f" "F" 6 "note-fs" "pass-fs" "F#" 7 "note-g" "pass-g" "G"
        8 "note-gs" "pass-gs" "G#" 9 "note-a" "pass-a" "A" 10 "note-as" "pass-as" "A#" 11 "note-b" "pass-b" "B"
    ),
    display: None,
    mark: Mark { x: 504.0, y: 318.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 306.0, 496.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Tuner::new(rate, v)),
    rings: true,
};

fn part(v: i32) -> f32 {
    v as f32 / 1000.0
}
/// The A's frequency, an octave's twelfth either way of 440 Hz.
fn a_hz(v: i32) -> f32 {
    440.0 * 2f32.powf((part(v) - 0.5) / 6.0)
}

fn unit(k: usize) -> Unit {
    match k {
        SPEED | SPREAD | 21 => Unit::Is(|v| part(v) * 100.0, 1, "%"),
        GENDER => Unit::Is(|v| 24.0 * part(v) - 12.0, 2, " st"),
        FINE => Unit::Is(|v| 200.0 * part(v) - 100.0, 1, " ct"),
        PAN..=20 => Unit::Is(|v| 200.0 * part(v) - 100.0, 1, "%"),
        A => Unit::Is(a_hz, 2, " Hz"),
        REF => Unit::Names(&REFS),
        KEY => Unit::Names(&NOTES),
        SCALE => Unit::Names(&SCALES),
        LOWEST => Unit::Names(&LOWS),
        PORT => Unit::Is(|v| v as f32 - 1.0, 0, ""),
        CUSTOM => Unit::Names(&FROM),
        _ => Unit::Names(&OFF_ON),
    }
}
units!(unit);

/// Whether note `n` (from C) is in the scale of the key.
fn in_scale(key: i32, scale: i32, n: i32) -> bool {
    let mask = if scale == 0 { 0b1010_1011_0101 } else { 0b0101_1010_1101 };
    mask >> (n - key).rem_euclid(12) & 1 != 0
}

const HEAD: usize = 12;
/// Where the notes' bytes and the port are.
const MASK: usize = HEAD + 33 * 4;
const PORT_AT: usize = MASK + 12;

/// A setting of the floats: its ints from 0 to the range's end, evenly over 0 to 1, but for the reference channel, whose
/// numbers are halves.
fn from_file(k: usize, v: f32) -> i32 {
    if k == REF { (2.0 * v.clamp(0.0, 1.0)) as i32 } else { state::from_share(v, SETTINGS[k].range.1) }
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        if b.get(..4)? != b"SSLF" {
            return None;
        }
        let mut v = (0..NOTE).map(|k| Some(from_file(k, state::float(b, HEAD + 4 * k)?))).collect::<Option<Vec<i32>>>()?;
        v.extend(b.get(MASK..PORT_AT)?.iter().map(|&n| i32::from(n != 0)));
        v.push(state::float(b, PORT_AT).map_or(0, |v| (256.0 * v.clamp(0.0, 1.0)) as i32));
        v.push(1);
        Some(v)
    },
    write: |b, k, v| match k {
        ..NOTE => state::put_float(b, HEAD + 4 * k, state::to_share(v, SETTINGS[k].range.1)),
        NOTE..PORT => b[MASK + k - NOTE] = v as u8,
        PORT => state::put_float(b, PORT_AT, v as f32 / 256.0),
        // The notes of a key and scale: a project keeps them as the twelve switches.
        _ => {
            let [key, scale] = [KEY, SCALE].map(|k| state::float(b, HEAD + 4 * k).map_or(0, |v| from_file(k, v)));
            for n in 0..12 {
                b[MASK + n] = u8::from(in_scale(key, scale, n as i32));
            }
        }
    },
    blank: || {
        let mut b = b"SSLF".to_vec();
        b.extend((PORT_AT as i32 + 4 - 8).to_le_bytes());
        b.extend([0; 4]);
        b.extend((0..NOTE).flat_map(|k| state::to_share(SETTINGS[k].start, SETTINGS[k].range.1).to_le_bytes()));
        b.extend([1; 12]);
        b.extend([0; 4]);
        b
    },
};

/// The virtual MIDI port a slot listens to, if it has one and its MIDI switch is on.
pub fn midi_port(slot: &[u8]) -> Option<u8> {
    let v = (LAYOUT.read)(slot)?;
    u8::try_from(v[PORT] - 1).ok().filter(|_| v[MIDI] != 0)
}

/// The detector works on every fourth frame.
const EVERY: usize = 4;

/// Follows the pitch of one channel.
struct Pitch {
    rate: f32,
    buf: Vec<f32>,
    /// The frames in order, and the difference for each lag.
    flat: Vec<f32>,
    diff: Vec<f32>,
    at: usize,
    low: [Pole; 2],
    count: usize,
}

impl Pitch {
    fn new(rate: f32) -> Pitch {
        let rate = rate / EVERY as f32;
        let lag = (rate / LOW[0]) as usize + 3;
        Pitch { rate, buf: vec![0.0; 2 * lag], flat: vec![0.0; 2 * lag], diff: vec![0.0; lag + 1], at: 0, low: Default::default(), count: 0 }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.low = Default::default();
    }
    #[inline]
    fn push(&mut self, x: f32, k: f32) {
        let [a, b] = &mut self.low;
        let y = b.low(a.low(x, k), k);
        self.count += 1;
        if self.count >= EVERY {
            self.count = 0;
            self.buf[self.at] = y;
            self.at = (self.at + 1) % self.buf.len();
        }
    }
    /// The frequency over `lowest`, `None` for a sound without one.
    fn find(&mut self, lowest: f32) -> Option<f32> {
        let most = ((self.rate / lowest) as usize + 2).min(self.diff.len() - 1);
        let n = 2 * most;
        let len = self.buf.len();
        for i in 0..n {
            self.flat[i] = self.buf[(self.at + len - n + i) % len];
        }
        let x = &self.flat[..n];
        if x.iter().map(|v| v * v).sum::<f32>() < 1e-7 * n as f32 {
            return None;
        }
        let mut sum = 0.0;
        self.diff[0] = 1.0;
        for lag in 1..=most {
            let d: f32 = x[..most].iter().zip(&x[lag..]).map(|(a, b)| (a - b) * (a - b)).sum();
            sum += d;
            self.diff[lag] = if sum > 0.0 { d * lag as f32 / sum } else { 1.0 };
        }
        let least = (self.rate / HIGHEST) as usize;
        let mut lag = (least.max(2)..most).find(|&l| self.diff[l] < 0.15)?;
        while lag + 1 < most && self.diff[lag + 1] < self.diff[lag] {
            lag += 1;
        }
        let [a, b, c] = [self.diff[lag - 1], self.diff[lag], self.diff[lag + 1]];
        let bend = a - 2.0 * b + c;
        let off = if bend > 1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        Some(self.rate / (lag as f32 + off))
    }
}

#[derive(Clone, Copy, Default)]
struct Grain {
    /// Frames until its middle is heard (negative after it), and where its middle is in the input: frames before now.
    to: f32,
    from: f32,
    half: f32,
    speed: f32,
}

const GRAINS: usize = 12;

/// One moved voice: grains laid out at its pitch.
#[derive(Clone, Copy)]
struct Voice {
    grains: [Grain; GRAINS],
    /// Frames until the next grain's middle.
    next: f32,
    /// Where the grain before that one was taken from, as [`Grain::from`].
    mark: f32,
    gain: Glide,
    pan: Glide,
    /// The pitch's ratio, gliding (in semitones).
    shift: f32,
    note: Option<u8>,
}

impl Voice {
    fn new() -> Voice {
        Voice { grains: [Grain::default(); GRAINS], next: 0.0, mark: 0.0, gain: Glide::new(0.0), pan: Glide::new(0.5), shift: 0.0, note: None }
    }

    /// A frame of the voice from each line. `late`: how many frames ago the input is that is heard now. `period`: the
    /// input's; `ratio` the pitch's and `speed` the grains'. Without a pitch (`voiced`) the grains need not fit.
    #[inline]
    fn frame<const N: usize>(&mut self, lines: [&Line; N], late: f32, period: f32, ratio: f32, speed: f32, voiced: bool) -> [f32; N] {
        let half = (period / speed).min(late * 0.6);
        // The grain begins half its length before its middle.
        if self.next <= half {
            // Whole periods from the last place, the nearest to what is heard at that time.
            let heard = late - self.next;
            let periods = ((self.mark - heard) / period).round();
            self.mark -= periods * period;
            // A place that is not here yet, or no longer, is given up for one that is.
            if !voiced || (self.mark - heard).abs() > period {
                self.mark = heard;
            }
            if let Some(g) = self.grains.iter_mut().find(|g| g.to <= -g.half) {
                *g = Grain { to: self.next, from: self.mark, half, speed };
            }
            // The next is a period on, however long the period is by then.
            self.next += period / ratio;
            self.mark -= period;
        }
        let mut y = [0.0; N];
        for g in &mut self.grains {
            if g.to > -g.half {
                let u = -g.to;
                if u > -g.half {
                    let w = 0.5 + 0.5 * (std::f32::consts::PI * u / g.half).cos();
                    let at = g.from - u * g.speed;
                    for (y, l) in y.iter_mut().zip(lines) {
                        *y += w * l.read(at);
                    }
                }
                g.to -= 1.0;
                // The input moves on by a frame.
                g.from += 1.0;
            }
        }
        self.next -= 1.0;
        self.mark += 1.0;
        // Grains closer or further apart than half their length add up to more or less than one.
        y.map(|v| v / (ratio / speed).max(0.7))
    }
}

/// A channel's pitch and the voices made of it.
struct Side {
    pitch: Pitch,
    /// The last period in frames, and the pitch as a note.
    period: f32,
    note: Option<f32>,
    /// The note corrected to, kept for a while at the border between two.
    target: f32,
    voices: [Voice; 4],
}

struct Tuner {
    rate: f32,
    v: [i32; COUNT],
    lines: [Line; 2],
    sides: [Side; 2],
    keys: Vec<(u8, f32)>,
    late: usize,
    hop: usize,
    on: Glide,
    dry: Glide,
    heard: Follow,
}

/// The delay for a lowest pitch: a grain reaches a period and a half ahead.
fn latency(lowest: i32, rate: f32) -> usize {
    (2.0 * rate / LOW[lowest.clamp(0, 5) as usize]) as usize + 4
}

impl Tuner {
    fn new(rate: u32, v: &[i32]) -> Tuner {
        let rate = rate as f32;
        let line = Line::new((6.0 * rate / LOW[0]) as usize);
        let side = || Side { pitch: Pitch::new(rate), period: 0.005 * rate, note: None, target: 0.0, voices: [Voice::new(); 4] };
        let mut t = Tuner {
            rate,
            v: [0; COUNT],
            lines: [line.clone(), line],
            sides: [side(), side()],
            keys: Vec::with_capacity(128),
            late: 0,
            hop: 0,
            on: Glide::new(1.0),
            dry: Glide::new(0.0),
            heard: Follow::default(),
        };
        t.set(v);
        t.reset();
        t
    }

    fn open(&self, n: i32) -> bool {
        let n = n.rem_euclid(12);
        if self.v[CUSTOM] == 0 { in_scale(self.v[KEY], self.v[SCALE], n) } else { self.v[NOTE + n as usize] != 0 }
    }

    /// The note `side`'s pitch goes to by itself: the nearest one switched on.
    fn nearest(&self, note: f32, last: f32) -> f32 {
        let near = note.round() as i32;
        let best = (near - 7..=near + 7).filter(|&n| self.open(n)).min_by(|a, b| (*a as f32 - note).abs().total_cmp(&(*b as f32 - note).abs()));
        match best {
            None => note,
            Some(n) if self.open(last as i32) && (last - note).abs() < (n as f32 - note).abs() + 0.15 => last,
            Some(n) => n as f32,
        }
    }

    fn harmony(&self) -> bool {
        self.v[MIDI] != 0 && self.v[HARMONY] != 0
    }

    /// Takes the pitches anew and gives the voices their notes.
    fn update(&mut self) {
        let independent = self.v[REF] == 2;
        let lowest = LOW[self.v[LOWEST].clamp(0, 5) as usize];
        let tune = a_hz(self.v[A]);
        let harmony = self.harmony();
        for s in 0..if independent { 2 } else { 1 } {
            let found = self.sides[s].pitch.find(lowest);
            let note = found.map(|f| 69.0 + 12.0 * (f / tune).log2());
            if let Some(f) = found {
                self.sides[s].period = self.rate / f;
            }
            self.sides[s].note = note;
            let target = match (note, self.v[MIDI] != 0, self.keys.last()) {
                (None, ..) => None,
                (Some(n), false, _) => {
                    let near = (n.round() as i32).rem_euclid(12) as usize;
                    if self.v[PASS + near] != 0 { None } else { Some(self.nearest(n, self.sides[s].target)) }
                }
                (_, true, None) => None,
                (_, true, Some(&(k, _))) if self.v[OCTAVES] != 0 => Some(f32::from(k)),
                // The key's note in the octave that is nearest.
                (Some(n), true, Some(&(k, _))) => Some(f32::from(k) + 12.0 * ((n - f32::from(k)) / 12.0).round()),
            };
            if let Some(t) = target {
                self.sides[s].target = t;
            }
            let time = if self.v[SPEED] >= 1000 { 0.0 } else { ratio(0.4, 0.002, part(self.v[SPEED])) };
            let k = pole(time, self.rate / HOP as f32);
            let mut chosen: [Option<(u8, f32)>; 4] = [None; 4];
            if harmony {
                // The highest key is the first voice's.
                for &(n, vel) in &self.keys {
                    let at = chosen.iter().position(|c| c.is_none_or(|(m, _)| m < n));
                    if let Some(at) = at {
                        chosen[at..].rotate_right(1);
                        chosen[at] = Some((n, vel));
                    }
                }
            }
            let spread = 2.0 * part(self.v[SPREAD]);
            let louder = self.v[VELOCITY] != 0 && (harmony || self.v[OCTAVES] == 0);
            let side = &mut self.sides[s];
            for (i, voice) in side.voices.iter_mut().enumerate() {
                if harmony {
                    let level = chosen[i].map_or(0.0, |(_, vel)| if louder { vel } else { 1.0 });
                    voice.gain.to(level);
                    voice.pan.to((0.5 + (part(self.v[PAN + i]) - 0.5) * spread).clamp(0.0, 1.0));
                    if let (Some((n, _)), Some(note)) = (chosen[i], note) {
                        voice.shift = f32::from(n) - note;
                    }
                    voice.note = chosen[i].map(|c| c.0);
                } else {
                    let vel = self.keys.last().map_or(1.0, |k| k.1);
                    voice.gain.to(if i > 0 { 0.0 } else if louder && self.v[MIDI] != 0 { vel } else { 1.0 });
                    voice.pan.to(0.5);
                    if i == 0 {
                        let to = match (target, note) {
                            (Some(t), Some(n)) => t - n,
                            _ => 0.0,
                        };
                        voice.shift += (to.clamp(-36.0, 36.0) - voice.shift) * k;
                    }
                }
            }
        }
    }
}

/// Frames between two looks at the pitch.
const HOP: usize = 192;

impl Sound for Tuner {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(&v[..COUNT]);
        self.late = latency(self.v[LOWEST], self.rate);
        self.on.to(if self.v[BYPASS] != 0 { 0.0 } else { 1.0 });
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Tuner::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        for s in &mut self.sides {
            s.pitch.clear();
            s.voices = [Voice::new(); 4];
            s.note = None;
            s.voices.iter_mut().for_each(|v| v.mark = self.late as f32);
        }
        self.keys.clear();
        self.hop = 0;
        self.on.jump();
        self.dry.jump();
        self.heard = Follow::default();
    }

    fn latency(&self) -> u32 {
        self.late as u32
    }

    fn is_quiet(&self) -> bool {
        self.heard.0 < 1e-6
    }

    fn key(&mut self, note: u8, velocity: Option<f32>) {
        self.keys.retain(|k| k.0 != note);
        if let Some(v) = velocity {
            self.keys.push((note, v));
        }
        // It is heard now, not at the next look.
        self.hop = 0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = pole(0.005, self.rate);
        let down = pole(0.5, self.rate);
        let cut = Pole::share(2000.0, self.rate);
        let independent = self.v[REF] == 2;
        let late = self.late as f32;
        let gender = 2f32.powf(2.0 * part(self.v[GENDER]) - 1.0);
        let fine = 2.0 * part(self.v[FINE]) - 1.0;
        let kept = self.v[FORMANT] != 0;
        let harmony = self.harmony();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            self.heard.next(x[0].abs().max(x[1].abs()), 1.0, down);
            self.lines[0].push(x[0]);
            self.lines[1].push(x[1]);
            if independent {
                self.sides[0].pitch.push(x[0], cut);
                self.sides[1].pitch.push(x[1], cut);
            } else {
                self.sides[0].pitch.push(x[usize::from(self.v[REF] == 1)], cut);
            }
            if self.hop == 0 {
                self.update();
                self.hop = HOP;
            }
            self.hop -= 1;
            // Without keys to go to the input is heard as it is, but only where it is asked for.
            self.dry.to(if self.v[MIX] != 0 { 1.0 } else { 0.0 });
            let mut wet = [0.0f32; 2];
            let mut voiced = |voice: &mut Voice, period: f32, pitched: bool, side: Option<usize>| {
                let g = voice.gain.next(k);
                let pan = voice.pan.next(k);
                if g < 1e-5 {
                    // It starts afresh with the next key.
                    voice.next = 0.0;
                    voice.mark = late;
                    return;
                }
                let ratio = 2f32.powf((voice.shift + fine) / 12.0);
                let speed = (gender * if kept { 1.0 } else { ratio }).clamp(0.25, 4.0);
                let gains = [(2.0 * (1.0 - pan)).min(1.0) * g, (2.0 * pan).min(1.0) * g];
                match side {
                    None => {
                        let y = voice.frame([&self.lines[0], &self.lines[1]], late, period, ratio, speed, pitched);
                        wet[0] += y[0] * gains[0];
                        wet[1] += y[1] * gains[1];
                    }
                    Some(s) => wet[s] += voice.frame([&self.lines[s]], late, period, ratio, speed, pitched)[0] * gains[s],
                }
            };
            let used = if harmony { 4 } else { 1 };
            for s in 0..if independent { 2 } else { 1 } {
                let side = &mut self.sides[s];
                for v in &mut side.voices[..used] {
                    voiced(v, side.period, side.note.is_some(), independent.then_some(s));
                }
            }
            let (on, dry) = (self.on.next(k), self.dry.next(k));
            let out: [f32; 2] = std::array::from_fn(|c| {
                let was = self.lines[c].tap(self.late);
                was + (wet[c] + dry * was - was) * on
            });
            self.heard.next(out[0].abs().max(out[1].abs()), 1.0, down);
            [*l, *r] = out;
        }
    }
}

kind!(LemonVocalTuner, VocalTunerKind, "lemon-vocal-tuner", b"LemonStudioVocTn", PitchShifter, PitchShift,
    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;);

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48000.0;

    /// A buzz at `hz`, as a voice's chords make.
    fn voice(hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (1..8).map(|h| (std::f32::consts::TAU * (hz * h as f32 * i as f32 / RATE)).sin() * 0.25 / h as f32).sum()).collect()
    }
    fn pitch(x: &[f32]) -> f32 {
        let mut p = Pitch::new(RATE);
        let k = Pole::share(2000.0, RATE);
        x.iter().for_each(|x| p.push(*x, k));
        p.find(40.0).unwrap_or(0.0)
    }
    fn run(change: &[(usize, i32)], keys: &[u8], hz: f32) -> [Vec<f32>; 2] {
        let mut v = SPEC.start();
        change.iter().for_each(|&(k, x)| v[k] = x);
        let mut t = Tuner::new(48000, &v);
        keys.iter().for_each(|&k| t.key(k, Some(0.5)));
        let mut l = voice(hz, 48000);
        let mut r = l.clone();
        for (l, r) in l.chunks_mut(500).zip(r.chunks_mut(500)) {
            t.process(l, r);
        }
        [l, r]
    }
    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }
    fn hz(note: f32) -> f32 {
        440.0 * 2f32.powf((note - 69.0) / 12.0)
    }

    #[test]
    fn a_pitch_is_found() {
        for f in [82.0, 110.0, 196.4, 440.0, 703.0] {
            assert!(cents(pitch(&voice(f, 9600)), f).abs() < 6.0, "{f} {}", pitch(&voice(f, 9600)));
        }
    }

    #[test]
    fn a_voice_goes_to_the_nearest_note_of_the_scale() {
        // A little over C#4: with C major that is D or C, with every note on C#.
        for (set, note) in [(vec![(SPEED, 1000)], 62.0), (vec![(SPEED, 1000), (CUSTOM, 1)], 61.0), (vec![(SPEED, 1000), (CUSTOM, 1), (PASS + 1, 1)], 61.2)] {
            for kept in [0, 1] {
                let mut set = set.clone();
                set.push((FORMANT, kept));
                let [l, _] = run(&set, &[], hz(61.2));
                assert!(cents(pitch(&l[24000..]), hz(note)).abs() < 8.0, "{note}: {}", cents(pitch(&l[24000..]), hz(note)));
                let peak = l[24000..].iter().fold(0.0f32, |a, v| a.max(v.abs()));
                assert!((0.2..1.2).contains(&peak), "{peak}");
            }
        }
    }

    #[test]
    fn nothing_to_correct_leaves_the_sound_late_but_whole() {
        let [l, _] = run(&[(CUSTOM, 1), (SPEED, 1000), (PASS + 9, 1)], &[], 220.0);
        let x = voice(220.0, 48000);
        let late = latency(2, RATE);
        for i in 24000..47000 {
            assert!((l[i] - x[i - late]).abs() < 0.02, "{i}: {} {}", l[i], x[i - late]);
        }
    }

    #[test]
    fn keys_choose_the_notes() {
        // In the octave sung, and in the key's own.
        assert!(cents(pitch(&run(&[(MIDI, 1), (SPEED, 1000)], &[76], hz(51.0))[0][24000..]), hz(52.0)).abs() < 8.0);
        assert!(cents(pitch(&run(&[(MIDI, 1), (OCTAVES, 1), (SPEED, 1000)], &[59], hz(51.0))[0][24000..]), hz(59.0)).abs() < 8.0);
        // The higher key is the first voice: to the left here, the other to the right.
        let set = [(MIDI, 1), (HARMONY, 1), (PAN, 0), (PAN + 1, 1000)];
        let [l, r] = run(&set, &[52, 59], hz(55.0));
        assert!(cents(pitch(&l[24000..]), hz(59.0)).abs() < 8.0);
        assert!(cents(pitch(&r[24000..]), hz(52.0)).abs() < 8.0);
        let quiet = run(&set, &[], hz(55.0));
        assert!(quiet[0][24000..].iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn the_midi_port_is_the_slots() {
        let mut b = (LAYOUT.blank)();
        (LAYOUT.write)(&mut b, PORT, 38);
        assert_eq!(midi_port(&b), None);
        (LAYOUT.write)(&mut b, MIDI, 1);
        assert_eq!(midi_port(&b), Some(37));
        (LAYOUT.write)(&mut b, PORT, 0);
        assert_eq!(midi_port(&b), None);
    }

    #[test]
    fn a_scale_is_saved_as_its_notes() {
        let mut raw: Vec<u8> = SPEC.start().iter().flat_map(|v| v.to_le_bytes()).collect();
        state::put(&mut raw, 4 * KEY, 2);
        let b = LAYOUT.save(SPEC, &raw);
        let v = (LAYOUT.read)(&b).unwrap();
        // D major.
        assert_eq!(v[NOTE..PORT], [0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1]);
        assert_eq!((v[KEY], v[CUSTOM]), (2, 1));
    }
}
