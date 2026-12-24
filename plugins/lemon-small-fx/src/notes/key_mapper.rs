// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Key Mapper: plays other keys for the ones that come in, by a table of an octave's keys and what each becomes,
//! in the manner of VFX Key Mapper.

use os_engine::effects::knob::{choice, knob, switch, Knob, Unit};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Font, Rect};

use super::{changed, kept, pass_shape, Block, Chance, Event, Events, Held, Note, Shape, Tool, NAMES};
use crate::page::Part;
use crate::{view, Control, Stroke};

const MODES: &[&str] = &["All", "All, same level", "Random", "Cycle up", "Cycle down"];
static KNOBS: [Knob; 5] = [
    choice("base", "Base key", "BASE KEY", &NAMES, 0),
    knob("offset", "Offset", "OFFSET", (-12, 12), 0, Unit::Linear(1.0, 0, " st")),
    choice("mode", "Several keys", "SEVERAL KEYS", MODES, 0),
    knob("slide", "Pitch slide", "SLIDE", (0, 64), 0, Unit::Linear(1.0, 0, " steps")),
    switch("enable", "Enable", "ENABLE", 1),
];

/// Keys a row can play: from an octave below the row's octave to one above it.
const COLUMNS: usize = 36;
/// Bytes of a row, and of them all.
const ROW: usize = 5;
const SIZE_OF_MAP: usize = 12 * ROW;
/// Frames of one slide step: 5 ms, a Lemon Studio choice.
const STEP: f32 = 0.005;

type Map = [u64; 12];

/// The map that plays each key as the nearest one of `scale` at or below it.
const fn scale(scale: u16) -> Map {
    let mut map = [0; 12];
    let mut k = 0;
    while k < 12 {
        let mut to = k;
        while scale >> to & 1 == 0 {
            to -= 1;
        }
        map[k] = 1 << (12 + to);
        k += 1;
    }
    map
}

const fn bytes(map: &Map) -> [u8; SIZE_OF_MAP] {
    let mut out = [0; SIZE_OF_MAP];
    let mut i = 0;
    while i < SIZE_OF_MAP {
        out[i] = (map[i / ROW] >> (8 * (i % ROW))) as u8;
        i += 1;
    }
    out
}

fn read(raw: &[u8]) -> Map {
    let b = kept(raw, KNOBS.len());
    std::array::from_fn(|k| (0..ROW).map(|i| u64::from(b.get(k * ROW + i).copied().unwrap_or(0)) << (8 * i)).sum())
}

fn written(raw: &[u8], map: &Map) -> Vec<u8> {
    changed(raw, KNOBS.len(), SIZE_OF_MAP, |b| b.copy_from_slice(&bytes(map)))
}

const EVERY: Map = scale(0xfff);
const MAJOR: Map = scale(0b1010_1011_0101);
const MINOR: Map = scale(0b0101_1010_1101);
const HARMONIC: Map = scale(0b1001_1010_1101);
const DORIAN: Map = scale(0b0110_1010_1101);
const MAJOR_FIVE: Map = scale(0b0010_1001_0101);
const MINOR_FIVE: Map = scale(0b0100_1010_1001);
const BLUES: Map = scale(0b0100_1110_1001);

/// Each key with the third and the fifth its major scale has over it.
const fn chords() -> Map {
    let steps = [0, 2, 4, 5, 7, 9, 11];
    let mut map = MAJOR;
    let mut k = 0;
    while k < 12 {
        let mut d = 6;
        while steps[d] > k {
            d -= 1;
        }
        let (a, b) = (d + 2, d + 4);
        map[k] |= 1 << (12 + steps[a % 7] + 12 * (a / 7)) | 1 << (12 + steps[b % 7] + 12 * (b / 7));
        k += 1;
    }
    map
}
const TRIADS: Map = chords();

macro_rules! button {
    ($k:literal, $id:literal, $caption:literal, $help:literal, $map:ident) => {
        Control::Button {
            id: $id,
            rect: Rect::new(498.0, 8.0 + 26.0 * $k as f32, 104.0, 20.0),
            caption: $caption,
            help: $help,
            on: |raw| read(raw) == $map,
            act: |raw, _| Some(written(raw, &$map)),
        }
    };
}

super::tool!(LemonKeyMapper, KeyMapperKind, "lemon-key-mapper", b"LemonStudioKeyMp", 1,
    "Lemon Key Mapper", "KEY MAPPER", "Lemon Studio's table of keys and what they play", KNOBS,
    page 560.0 [
        Part::Own("KEYS IN (DOWN) AND OUT (ACROSS)", 610.0, 250.0, &[
            Control::Graph { id: "map", rect: Rect::new(8.0, 8.0, 480.0, 234.0), help: "Click to add or remove a key; right-click to play only that key", draw, edit },
            button!(0, "every", "NO CHANGE", "Every key plays itself", EVERY),
            button!(1, "major", "MAJOR", "Only keys of the major scale", MAJOR),
            button!(2, "minor", "MINOR", "Only keys of the minor scale", MINOR),
            button!(3, "harmonic", "HARMONIC MINOR", "Only keys of the harmonic minor scale", HARMONIC),
            button!(4, "dorian", "DORIAN", "Only keys of the Dorian scale", DORIAN),
            button!(5, "major5", "PENTATONIC MAJOR", "Only keys of the major pentatonic scale", MAJOR_FIVE),
            button!(6, "minor5", "PENTATONIC MINOR", "Only keys of the minor pentatonic scale", MINOR_FIVE),
            button!(7, "blues", "BLUES", "Only keys of the blues scale", BLUES),
            button!(8, "triads", "TRIADS", "The chord of the major scale on each key", TRIADS),
        ]), Part::Row,
        Part::Knobs("MAPPING", 5),
    ],
    tool KeyMapper::default(),
    with { tail: &bytes(&EVERY) }
);

/// Room for the names of the keys that come in.
const NAMED: f32 = 24.0;

fn cell(at: (f32, f32)) -> Option<(usize, usize)> {
    let wide = 480.0 - 2.0 * view::GRAPH_MARGIN;
    let x = (at.0 * wide - NAMED) / (wide - NAMED);
    (x >= 0.0).then(|| (((1.0 - at.1) * 12.0).clamp(0.0, 11.0) as usize, ((x * COLUMNS as f32) as usize).min(COLUMNS - 1)))
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let map = read(raw);
    let r = super::inside(r);
    let (w, h) = ((r.w - NAMED) / COLUMNS as f32, r.h / 12.0);
    let over = mouse.and_then(cell);
    for (row, keys) in map.into_iter().enumerate() {
        let y = r.y + h * row as f32;
        c.text(Font::new(10), r.x + 4.0, y + 3.0, brand::TEXT, NAMES[(row + v[0].max(0) as usize) % 12]);
        for col in 0..COLUMNS {
            let at = Rect::new(r.x + NAMED + w * col as f32, y, w - 1.0, h - 1.0);
            let dark = [1, 3, 6, 8, 10].contains(&(col % 12));
            let ink = if keys >> col & 1 == 1 {
                brand::MAIN
            } else if over == Some((row, col)) {
                brand::MAIN.with_alpha(90)
            } else if col == row + 12 {
                brand::TEXT.with_alpha(70)
            } else {
                brand::TEXT.with_alpha(if dark { 10 } else { 26 })
            };
            c.fill_rect(at, ink);
        }
    }
    for octave in 1..3 {
        c.fill_rect(Rect::new(r.x + NAMED + w * 12.0 * octave as f32 - 1.0, r.y, 1.0, r.h), brand::TEXT.with_alpha(120));
    }
}

fn edit(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    if !s.first {
        return None;
    }
    let (row, col) = cell(s.to)?;
    let mut map = read(raw);
    map[row] = if s.right { 1 << col } else { map[row] ^ 1 << col };
    Some(written(raw, &map))
}

struct Slide {
    note: Note,
    /// The pitch it has by itself, and how far from it a step brings it.
    by: f32,
    left: i32,
    frames: f32,
}

pub struct KeyMapper {
    v: [i32; KNOBS.len()],
    map: Map,
    held: Held,
    slides: Vec<Slide>,
    /// The key each row played last.
    last: [usize; 12],
    chance: Chance,
}

impl Default for KeyMapper {
    fn default() -> Self {
        KeyMapper { v: std::array::from_fn(|k| KNOBS[k].start), map: EVERY, held: Held::default(), slides: Vec::with_capacity(256), last: [COLUMNS; 12], chance: Chance::new() }
    }
}

impl KeyMapper {
    /// The columns a press of `row` plays.
    fn chosen(&mut self, row: usize) -> u64 {
        let keys = self.map[row];
        let nth = |n: usize| (0..COLUMNS).filter(|c| keys >> c & 1 == 1).nth(n);
        let one = match self.v[2] {
            _ if keys == 0 => return 0,
            2 => nth(self.chance.of(keys.count_ones() as usize)),
            3 => (0..COLUMNS).find(|&c| keys >> c & 1 == 1 && self.last[row] < COLUMNS && c > self.last[row]).or(nth(0)),
            4 => (0..COLUMNS.min(self.last[row])).rev().find(|c| keys >> c & 1 == 1).or(nth(keys.count_ones() as usize - 1)),
            _ => return keys,
        };
        one.map_or(0, |c| {
            self.last[row] = c;
            1 << c
        })
    }

    fn start(&mut self, at: u32, n: Note, out: &mut Events) {
        if self.v[4] == 0 {
            out.extend(self.held.start(&n, n).map(|n| (at, Event::On(n))));
            return;
        }
        let row = usize::from(n.key % 12);
        let keys = self.chosen(row);
        let velocity = if self.v[2] == 1 { n.velocity / (keys.count_ones().max(1) as f32).sqrt() } else { n.velocity };
        for col in (0..COLUMNS).filter(|c| keys >> c & 1 == 1) {
            let key = i32::from(n.key) - row as i32 + col as i32 - 12 + self.v[1];
            let Ok(key @ 0..128) = u8::try_from(key) else { continue };
            let away = if self.v[3] > 0 { f32::from(n.key) - f32::from(key) } else { 0.0 };
            let Some(new) = self.held.start(&n, Note { key, velocity, pitch: n.pitch + away, ..n }) else { return };
            out.push((at, Event::On(new)));
            if away != 0.0 && self.slides.len() < self.slides.capacity() {
                self.slides.push(Slide { note: new, by: -away / self.v[3] as f32, left: self.v[3], frames: at as f32 });
            }
        }
    }
}

impl Tool for KeyMapper {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(v);
    }

    fn set_state(&mut self, raw: &[u8]) {
        self.map = read(raw);
    }

    fn reset(&mut self) {
        self.held.clear();
        self.slides.clear();
        self.last = [COLUMNS; 12];
    }

    fn process(&mut self, block: &Block, events: &[(u32, Event)], out: &mut Events) {
        for &(at, event) in events {
            match event {
                Event::On(n) => self.start(at, n, out),
                Event::Off(n, velocity) => {
                    for new in self.held.of(&n) {
                        self.slides.retain(|s| s.note.id != new.id);
                    }
                    self.held.end(at, &n, velocity, out);
                }
                // A slide ends in the pitch the note has by then.
                Event::Shape(n, shape, x) => {
                    if shape == Shape::Pitch {
                        for new in self.held.of(&n) {
                            self.slides.retain(|s| s.note.id != new.id);
                        }
                    }
                    pass_shape(&mut self.held, at, &n, shape, x, out);
                }
            }
        }
        let step = STEP * block.rate;
        self.slides.retain_mut(|s| {
            while s.left > 0 && s.frames + step < block.frames as f32 {
                s.frames += step;
                s.left -= 1;
                s.note.pitch += s.by;
                out.push((s.frames as u32, Event::Shape(s.note, Shape::Pitch, s.note.pitch)));
            }
            s.frames -= block.frames as f32;
            s.left > 0
        });
    }

    fn busy(&self) -> bool {
        !self.slides.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn keys(t: &mut KeyMapper, key: u8) -> Vec<u8> {
        let out = play(t, &[(0, Event::On(note(key, 0)))]);
        starts(&out).iter().map(|n| n.key).collect()
    }

    #[test]
    fn it_plays_what_the_table_says() {
        let mut t = KeyMapper::default();
        assert_eq!(keys(&mut t, 61), [61]);
        t.set_state(&written(&crate::params::default_state(SPEC), &MAJOR));
        assert_eq!([60, 61, 62, 63, 70].map(|k| keys(&mut t, k)[0]), [60, 60, 62, 62, 69]);
        t.map = TRIADS;
        assert_eq!(keys(&mut t, 62), [62, 65, 69]);
        assert_eq!(keys(&mut t, 71), [71, 74, 77]);
        t.v[1] = 2;
        t.v[2] = 3;
        assert_eq!([0; 4].map(|_| keys(&mut t, 60)[0]), [62, 66, 69, 62]);
        t.v[2] = 4;
        t.last = [COLUMNS; 12];
        assert_eq!([0; 4].map(|_| keys(&mut t, 60)[0]), [69, 66, 62, 69]);
        t.v[4] = 0;
        assert_eq!(keys(&mut t, 60), [60]);
    }

    #[test]
    fn a_new_instance_starts_on_no_change() {
        assert_eq!(read(&crate::params::default_state(SPEC)), EVERY);
    }

    #[test]
    fn a_slide_goes_from_the_key_played_to_the_one_heard() {
        let mut t = KeyMapper::default();
        t.v[1] = 4;
        t.v[3] = 3;
        let mut out = play(&mut t, &[(100, Event::On(note(60, 0)))]);
        while t.busy() {
            out.extend(play(&mut t, &[]));
        }
        assert_eq!(starts(&out)[0].pitch, -4.0);
        let bends: Vec<f32> = out.iter().filter_map(|e| if let Event::Shape(_, Shape::Pitch, x) = e.1 { Some(x) } else { None }).collect();
        assert_eq!(bends.len(), 3);
        assert!(bends[2].abs() < 1e-5 && bends[0] < bends[1]);
        assert_eq!(ends(&play(&mut t, &[(0, Event::Off(note(60, 0), 0.0))])), 1);
    }

    #[test]
    fn clicks_add_remove_and_replace() {
        let raw = crate::params::default_state(SPEC);
        let mut s = Stroke { from: (0.99, 0.99), to: (0.99, 0.99), first: true, right: false, held: 0, ..Default::default() };
        let raw = edit(&raw, &[], &mut s).unwrap();
        assert_eq!(read(&raw)[0], 1 << 12 | 1 << 35);
        s.right = true;
        assert_eq!(read(&edit(&raw, &[], &mut s).unwrap())[0], 1 << 35);
        s.to = (0.01, 0.5);
        assert_eq!(edit(&raw, &[], &mut s), None);
    }
}
