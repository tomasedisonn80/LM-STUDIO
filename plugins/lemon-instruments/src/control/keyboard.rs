// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Key Values: every key has a value for a controller link, and a second output follows how hard keys are played.
//!
//! From the public manual page of Fruity Keyboard Controller: the two outputs, a value for each key that rises with the
//! keys at first, another for its release, mapping a range of keys at once, and the time to reach a value. Lemon
//! Studio's own choices: the ready-made mappings, that a glide has an even speed, and that a release counts when the
//! last key is let go.

use std::sync::Arc;

use lemon_small_fx::notes::KEYS;
use lemon_small_fx::{Card, Control, Picked, Stroke};
use os_theme::design::lemon as brand;
use os_theme::Color;
use os_ui::{Canvas, Font, Rect};

use crate::def::{def, sec, time, switch, Area, Def, Page, Unit};
use crate::state;
use crate::voices::{Ctx, Note, Sound};

const ATTACK: usize = 0;
const RELEASE: usize = 1;
const LINKED: usize = 2;
const OFF: usize = 3;
const KEY: usize = 4;
const LOW: usize = 5;
const HIGH: usize = 6;
const COUNT: usize = 7;

const COUNT_OF_KEYS: usize = 128;

pub const OUTPUTS: [&str; 2] = ["Note", "Velocity"];

const DEFS: [Def; COUNT] = [
    time("attack", "Time to a key's value", "ATTACK", 0),
    time("release", "Time to the value after a key", "RELEASE", 0),
    switch("linked", "One time for both", "LINK", false),
    switch("note_off", "A value after a key", "NOTE OFF", false),
    def("key", "Key to edit", "KEY", Unit::Named(&KEYS), (0, 127), 60),
    def("low", "Lowest key to map", "LOWEST", Unit::Named(&KEYS), (0, 127), 0),
    def("high", "Highest key to map", "HIGHEST", Unit::Named(&KEYS), (0, 127), 127),
];

/// The values of the keys, 0..1: while one is down, and after it.
#[derive(Clone, PartialEq, Debug)]
pub struct Values {
    on: [f32; COUNT_OF_KEYS],
    off: [f32; COUNT_OF_KEYS],
}

impl Default for Values {
    fn default() -> Self {
        Values { on: std::array::from_fn(|k| k as f32 / 127.0), off: [0.0; COUNT_OF_KEYS] }
    }
}

/// The pieces of the text the values are in.
const NAMES: [&str; 2] = ["on", "off"];

impl Values {
    fn read(text: &str) -> Values {
        let mut all = Values::default();
        for (row, name) in [&mut all.on, &mut all.off].into_iter().zip(NAMES) {
            for (to, x) in row.iter_mut().zip(state::piece(text, name).split_whitespace()) {
                *to = x.parse().ok().filter(|x: &f32| x.is_finite()).map_or(*to, |x| x.clamp(0.0, 1.0));
            }
        }
        all
    }

    fn row(&mut self, after: bool) -> &mut [f32; COUNT_OF_KEYS] {
        if after { &mut self.off } else { &mut self.on }
    }
}

fn values(raw: &[u8]) -> Values {
    Values::read(state::text(raw, COUNT))
}

fn changed(raw: &[u8], f: impl FnOnce(&mut Values)) -> Vec<u8> {
    let mut all = values(raw);
    f(&mut all);
    let line = |row: &[f32]| row.iter().map(|x| format!("{x:.5}")).collect::<Vec<_>>().join(" ");
    let raw = state::with_piece(raw, COUNT, NAMES[0], &line(&all.on));
    state::with_piece(&raw, COUNT, NAMES[1], &line(&all.off))
}

/// The keys to map, the lower first.
fn range(v: &[i32]) -> (usize, usize) {
    let (a, b) = (v[LOW] as usize, v[HIGH] as usize);
    (a.min(b), a.max(b))
}

fn is_black(key: usize) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

const MAPS: [&str; 7] = [
    "Rising with the keys", "Falling with the keys", "White keys only, rising", "Every octave from 0 to 100 %",
    "Low in the middle, high at both ends", "All at 0 %", "All at 100 %",
];

/// Ready-made values for the keys of the range.
fn map(all: &mut Values, (a, b): (usize, usize), which: usize) {
    let span = (b - a).max(1) as f32;
    let whites = (a..=b).filter(|k| !is_black(*k)).count();
    let mut white = 0;
    for k in a..=b {
        let rising = (k - a) as f32 / span;
        all.on[k] = match which {
            0 => rising,
            1 => 1.0 - rising,
            2 => {
                // A black key has the value of the white one below it.
                if !is_black(k) {
                    white += 1;
                }
                (white as f32 - 1.0).max(0.0) / (whites.max(2) - 1) as f32
            }
            3 => (k % 12) as f32 / 11.0,
            4 => (2.0 * rising - 1.0).abs(),
            5 => 0.0,
            _ => 1.0,
        };
    }
}

// The editor.

const WIDTH: f32 = 656.0;
const INNER: f32 = WIDTH - 32.0;

const AREA: Area = Area {
    size: (WIDTH, 296.0),
    cards: &[
        Card { x0: 8.0, x1: WIDTH - 8.0, y0: 0.0, y1: 134.0, heading: "VALUES OF THE KEYS" },
        Card { x0: 8.0, x1: WIDTH - 8.0, y0: 162.0, y1: 236.0, heading: "AFTER A KEY (WITH NOTE OFF)" },
        Card { x0: 8.0, x1: WIDTH - 8.0, y0: 264.0, y1: 296.0, heading: "CHOSEN KEY" },
    ],
    controls: &[
        Control::Graph {
            id: "values",
            rect: Rect::new(16.0, 8.0, INNER, 86.0),
            help: "Draw the value each key gives; a right click sets one back",
            draw: |c, r, b, v, mouse| draw_row(c, r, b, v, mouse, false),
            edit: |b, _, s| edit_row(b, s, false),
        },
        Control::Graph {
            id: "keys",
            rect: Rect::new(16.0, 98.0, INNER, 30.0),
            help: "Click a key to hear and choose it; right-drag over the keys that are mapped together",
            draw: draw_keys,
            edit: edit_keys,
        },
        Control::Graph {
            id: "after",
            rect: Rect::new(16.0, 170.0, INNER, 58.0),
            help: "Draw the value each key leaves behind when it is let go; a right click sets one back",
            draw: |c, r, b, v, mouse| draw_row(c, r, b, v, mouse, true),
            edit: |b, _, s| edit_row(b, s, true),
        },
        Control::Graph {
            id: "value",
            rect: Rect::new(16.0, 268.0, 220.0, 24.0),
            help: "The chosen key's value",
            draw: |c, r, b, v, _| draw_slider(c, r, b, v, false),
            edit: |b, v, s| edit_slider(b, v, s, false),
        },
        Control::Graph {
            id: "value_after",
            rect: Rect::new(244.0, 268.0, 220.0, 24.0),
            help: "The value the chosen key leaves behind",
            draw: |c, r, b, v, _| draw_slider(c, r, b, v, true),
            edit: |b, v, s| edit_slider(b, v, s, true),
        },
        Control::Menu {
            id: "map",
            rect: Rect::new(472.0, 270.0, 168.0, 20.0),
            caption: "MAP THE RANGE",
            help: "Give the keys from LOWEST to HIGHEST values at once",
            items: |_| MAPS.iter().map(|m| (*m, None)).collect(),
            pick: |b, v, which, _| Picked::State(changed(b, |all| map(all, range(v), which))),
            auto: None,
        },
    ],
};

fn key_at(x: f32) -> usize {
    ((x * COUNT_OF_KEYS as f32).max(0.0) as usize).min(COUNT_OF_KEYS - 1)
}

/// The place of a key in a row of all of them.
fn bar(r: Rect, key: usize) -> (f32, f32) {
    let w = r.w / COUNT_OF_KEYS as f32;
    (r.x + w * key as f32, w)
}

fn draw_row(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>, after: bool) {
    let mut all = values(raw);
    let (row, (low, high)) = (all.row(after), range(v));
    let on = !after || v[OFF] != 0;
    for (k, x) in row.iter().enumerate() {
        let (left, w) = bar(r, k);
        let h = (r.h * x).max(1.0);
        let ink = if k == v[KEY] as usize { brand::MAIN } else { Color::rgb(0xffffff).with_alpha(if (low..=high).contains(&k) { 150 } else { 70 }) };
        c.fill_rect(Rect::new(left, r.y + r.h - h, w - 1.0, h), if on { ink } else { ink.with_alpha(40) });
    }
    if let Some((x, _)) = mouse {
        let k = key_at(x);
        c.text(Font::new(11), r.x + 6.0, r.y + 3.0, brand::TEXT, &format!("{} {:.1}%", KEYS[k], 100.0 * row[k]));
    }
}

fn edit_row(raw: &[u8], s: &mut Stroke, after: bool) -> Option<Vec<u8>> {
    let (a, b) = (key_at(s.from.0), key_at(s.to.0));
    Some(changed(raw, |all| {
        let row = all.row(after);
        for k in a.min(b)..=a.max(b) {
            let t = if a == b { 1.0 } else { (k as f32 - a as f32) / (b as f32 - a as f32) };
            let drawn = s.from.1 + (s.to.1 - s.from.1) * t;
            row[k] = if s.right { *Values::default().row(after).get(k).unwrap_or(&0.0) } else { drawn.clamp(0.0, 1.0) };
        }
    }))
}

fn draw_keys(c: &mut Canvas, r: Rect, _: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let (low, high) = range(v);
    for k in 0..COUNT_OF_KEYS {
        let (x, w) = bar(r, k);
        let (ink, h) = if is_black(k) { (Color::rgb(0x202020), r.h * 0.6) } else { (Color::rgb(0xe8e8e8), r.h) };
        c.fill_rect(Rect::new(x, r.y, w - 0.5, r.h), Color::rgb(0xe8e8e8).with_alpha(if (low..=high).contains(&k) { 255 } else { 90 }));
        c.fill_rect(Rect::new(x, r.y, w - 0.5, h), if (low..=high).contains(&k) { ink } else { ink.with_alpha(90) });
        if k == v[KEY] as usize || mouse.is_some_and(|m| key_at(m.0) == k) {
            c.fill_rect(Rect::new(x, r.y, w - 0.5, r.h), brand::MAIN.with_alpha(if k == v[KEY] as usize { 220 } else { 90 }));
        }
    }
}

fn edit_keys(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let at = key_at(s.to.0);
    if s.right {
        if s.first {
            s.held = at;
        }
        let from = s.held.min(COUNT_OF_KEYS - 1);
        return crate::deep::drawn::with_values(raw, COUNT, &[(LOW, from.min(at) as i32), (HIGH, from.max(at) as i32)]);
    }
    if s.first {
        s.play = Some(at as u8);
    }
    crate::deep::drawn::with_values(raw, COUNT, &[(KEY, at as i32)])
}

fn draw_slider(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], after: bool) {
    let x = values(raw).row(after)[v[KEY] as usize];
    c.fill_rect(r, Color::rgb(0xffffff).with_alpha(14));
    c.fill_rect(Rect::new(r.x, r.y, r.w * x, r.h), brand::MAIN.with_alpha(70));
    let what = os_ui::lang::t(if after { "After it" } else { "Value" });
    let y = r.y + (r.h - c.line_height(Font::new(11))) / 2.0;
    c.text(Font::new(11), r.x + 8.0, y, brand::TEXT, &format!("{} {what}: {:.2}%", KEYS[v[KEY] as usize], 100.0 * x));
}

fn edit_slider(raw: &[u8], v: &[i32], s: &mut Stroke, after: bool) -> Option<Vec<u8>> {
    let key = v[KEY] as usize;
    Some(changed(raw, |all| {
        let to = if s.right { Values::default().row(after)[key] } else { s.to.0.clamp(0.0, 1.0) };
        all.row(after)[key] = to;
    }))
}

const PAGE: Page = Page {
    name: "Lemon Key Values",
    word: "KEY VALUES",
    about: "Lemon Studio's controller that gives other controls a value for every key",
    secs: &[sec("SMOOTHING", 1, 3), sec("RELEASED KEYS", 1, 1), sec("KEYS", 1, 3)],
    picture: None,
    text: None,
};

// What it plays.

pub struct Controls {
    all: Arc<Values>,
    values: [Option<f32>; 2],
    /// Where the note's value goes, and how far it is at a time.
    to: f32,
    step: f32,
    newest: u8,
    down: bool,
    held: bool,
}

impl Controls {
    /// Goes to `to` in so many seconds; the first value there is comes at once.
    fn go(&mut self, to: f32, seconds: f32) {
        let now = *self.values[0].get_or_insert(to);
        self.to = to;
        self.step = if seconds > 0.0 { (to - now).abs() / seconds } else { f32::INFINITY };
    }
}

impl Sound for Controls {
    type Voice = u8;
    type Bank = Values;
    const PLAYS_ON: bool = true;

    fn new(_: f32) -> Controls {
        Controls { all: Arc::default(), values: [None; 2], to: 0.0, step: 0.0, newest: 0, down: false, held: false }
    }
    fn load(text: &str) -> Option<Values> {
        Some(Values::read(text))
    }
    fn take(&mut self, bank: Option<Arc<Values>>) -> Option<Arc<Values>> {
        bank.map(|new| std::mem::replace(&mut self.all, new))
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> u8 {
        let to = self.all.on[usize::from(n.key.min(127))];
        self.go(to, c.secs(ATTACK));
        self.values[1] = Some(n.velocity.clamp(0.0, 1.0));
        (self.newest, self.down, self.held) = (n.key.min(127), true, true);
        n.key
    }

    fn render(&mut self, _: &mut u8, n: &Note, _: &Ctx, _: &mut [f32], _: &mut [f32]) -> bool {
        self.held |= n.on;
        n.on
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], _: &mut [f32]) {
        if !std::mem::take(&mut self.held) && std::mem::take(&mut self.down) && c.on(OFF) {
            let to = self.all.off[usize::from(self.newest)];
            self.go(to, c.secs(if c.on(LINKED) { ATTACK } else { RELEASE }));
        }
        if let Some(now) = &mut self.values[0] {
            let most = self.step * l.len() as f32 / c.rate;
            *now = if (self.to - *now).abs() <= most { self.to } else { *now + most.copysign(self.to - *now) };
        }
    }

    fn controls(&self) -> &[Option<f32>] {
        &self.values
    }
}

crate::instrument!(Keyboard, Controls, PAGE, self::DEFS, "lemon-key-values", b"LemonStudioKeyVa", [Utility],
    &["Fruity Keyboard Controller"],
    const CONTROLS: &'static [&'static str] = &OUTPUTS;,
    const AREA: Option<&'static Area> = Some(&AREA););

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;

    fn after(voices: &mut Voices<Keyboard>, v: &[i32], seconds: f32) -> [Option<f32>; 2] {
        let n = (seconds * 48000.0) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        voices.render(&mut l, &mut r, v);
        voices.sound.controls().try_into().unwrap()
    }

    #[test]
    fn keys_give_their_values_and_glide() {
        let mut v = DEFS.map(|d| d.start);
        let mut voices = Voices::<Keyboard>::new(48000.0);
        assert_eq!(after(&mut voices, &v, 0.1), [None; 2]);
        voices.note_on(127, 0.5, Some(1), &v);
        assert_eq!(after(&mut voices, &v, 0.01), [Some(1.0), Some(0.5)]);
        voices.note_off(127, Some(1), &v);
        assert_eq!(after(&mut voices, &v, 0.01), [Some(1.0), Some(0.5)], "it stays");
        // Down to nothing in a second, half of it here.
        v[ATTACK] = 464;
        voices.note_on(0, 1.0, Some(2), &v);
        let [note, velocity] = after(&mut voices, &v, 0.5);
        assert!((note.unwrap() - 0.5).abs() < 0.01 && velocity == Some(1.0), "{note:?}");
        // Let go: to the value after the key.
        voices.sound.take(Some(Arc::new(Values::read("\noff=0.75"))));
        (v[OFF], v[RELEASE]) = (1, 0);
        voices.note_off(0, Some(2), &v);
        assert_eq!(after(&mut voices, &v, 0.01)[0], Some(0.75));
    }

    #[test]
    fn a_range_is_mapped_and_kept() {
        let raw = state::blank::<Keyboard>();
        assert_eq!(values(&raw), Values::default());
        let raw = changed(&raw, |all| map(all, (48, 60), 0));
        let all = values(&raw);
        assert_eq!((all.on[48], all.on[54], all.on[60]), (0.0, 0.5, 1.0));
        assert!((all.on[61] - 61.0 / 127.0).abs() < 1e-4, "the others stay");
        let all = values(&changed(&raw, |all| map(all, (60, 72), 2)));
        assert_eq!((all.on[60], all.on[61], all.on[72]), (0.0, 0.0, 1.0));
        assert_eq!(state::Block::read(&raw, COUNT).unwrap().values, DEFS.map(|d| d.start));
    }
}
