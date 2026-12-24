// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Editor pages laid out from an effect's list of [`Knob`]s: rows of cards, a cell for each setting, pictures of the
//! sound beside them, and the hint and the wordmark below.

use os_engine::effects::knob::{Knob, Unit};
use os_ui::Rect;

use crate::{Card, Control, LiveDraw, Mark, Setting, Sound, Spec};

/// A card of a page, or the end of a row of them.
pub(crate) enum Part {
    /// So many of the next settings under a heading.
    Knobs(&'static str, usize),
    /// A picture: heading, id, width and height.
    Picture(&'static str, &'static str, f32, f32, LiveDraw),
    /// Controls of its own: heading, the card's width and height, and the controls from the card's corner.
    Own(&'static str, f32, f32, &'static [Control]),
    /// The next cards go in a new row.
    Row,
}

pub(crate) struct Page<const C: usize, const G: usize> {
    pub cards: [Card; G],
    pub controls: [Control; C],
    pub labels: [(f32, f32, &'static str); C],
    pub size: (u32, u32),
}

const CELL: f32 = 66.0;
/// A one-row card's height.
const HIGH: f32 = 78.0;
/// From one row's foot to the next row's head: the heading stands in it.
const BETWEEN: f32 = 24.0;

const fn letters(names: &[&str]) -> usize {
    let (mut i, mut most) = (0, 0);
    while i < names.len() {
        if names[i].len() > most {
            most = names[i].len();
        }
        i += 1;
    }
    most
}

/// How wide a setting's cell is. A choice of up to four is a list, a longer one a dial that names its value.
const fn cell(k: &Knob) -> f32 {
    match k.unit {
        Unit::Names(names) if names.len() <= 4 => {
            let most = letters(names);
            let most = if k.cap.len() > most { k.cap.len() } else { most };
            let w = 34.0 + 6.6 * most as f32;
            if w > 60.0 { w } else { 60.0 }
        }
        Unit::Names(names) => 20.0 + 6.6 * letters(names) as f32 + if letters(names) < 7 { 46.0 - 6.6 * letters(names) as f32 } else { 0.0 },
        _ => CELL,
    }
}

pub(crate) const fn count(parts: &[Part]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < parts.len() {
        n += !matches!(parts[i], Part::Row) as usize;
        i += 1;
    }
    n
}

/// The controls that belong to no setting laid out here.
pub(crate) const fn others(parts: &[Part]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < parts.len() {
        n += match parts[i] {
            Part::Picture(..) => 1,
            Part::Own(_, _, _, own) => own.len(),
            _ => 0,
        };
        i += 1;
    }
    n
}

/// Lays `parts` out. `wide` is the least width, for the wordmark.
pub(crate) const fn lay<const C: usize, const G: usize>(knobs: &'static [Knob], parts: &[Part], wide: f32) -> Page<C, G> {
    let mut cards = [const { Card { x0: 0.0, x1: 0.0, y0: 0.0, y1: 0.0, heading: "" } }; G];
    let mut controls = [const { Control::Shape { id: "", cx: 0.0, cy: 0.0 } }; C];
    let mut labels = [(0.0, 0.0, ""); C];
    let mut width = wide;
    let (mut p, mut k, mut c, mut g) = (0, 0, 0, 0);
    let (mut x, mut y, mut tall, mut first) = (8.0, 28.0, HIGH, 0);
    while p <= parts.len() {
        if p == parts.len() || matches!(parts[p], Part::Row) {
            // The row's cards are as tall as its tallest.
            let mut i = first;
            while i < g {
                cards[i].y1 = y + tall;
                i += 1;
            }
            if x > width {
                width = x;
            }
            (first, x, y, tall) = (g, 8.0, y + tall + BETWEEN, HIGH);
            p += 1;
            continue;
        }
        let x0 = x;
        let heading = match parts[p] {
            Part::Picture(heading, id, w, h, draw) => {
                controls[c] = Control::Live { id, rect: Rect::new(x0 + 8.0, y + 8.0, w, h), draw };
                c += 1;
                x += w + 16.0;
                if h + 16.0 > tall {
                    tall = h + 16.0;
                }
                heading
            }
            Part::Own(heading, w, h, own) => {
                let mut i = 0;
                while i < own.len() {
                    controls[c] = moved(own[i], x0, y);
                    c += 1;
                    i += 1;
                }
                x += w;
                if h > tall {
                    tall = h;
                }
                heading
            }
            Part::Knobs(heading, n) => {
                x += 4.0;
                let mut i = 0;
                while i < n {
                    let s = &knobs[k];
                    let w = cell(s);
                    let cx = x + w / 2.0;
                    controls[c] = match s.unit {
                        Unit::Names(names) if names.len() <= 4 => {
                            let mut top = y + 8.0;
                            if names.len() < 4 {
                                labels[c] = (cx, y + 8.0, s.cap);
                                top = y + 24.0;
                            }
                            Control::Choice { id: s.id, x: x + 8.0, top, names }
                        }
                        Unit::Names(_) => {
                            labels[c] = (cx, y + 5.0, s.cap);
                            Control::Knob { id: s.id, cx, cy: y + 37.0, r: 14.0, caption: "", bipolar: false }
                        }
                        _ => Control::Knob { id: s.id, cx, cy: y + 30.0, r: 18.0, caption: s.cap, bipolar: s.range.0 < 0 && s.range.1 > 0 },
                    };
                    x += w;
                    k += 1;
                    c += 1;
                    i += 1;
                }
                x += 4.0;
                heading
            }
            Part::Row => "",
        };
        cards[g] = Card { x0, x1: x, y0: y, y1: 0.0, heading };
        g += 1;
        x += 8.0;
        p += 1;
    }
    // The last card of a row reaches the side.
    let mut i = 0;
    while i < G {
        if i + 1 == G || cards[i + 1].y0 != cards[i].y0 {
            cards[i].x1 = width - 8.0;
        }
        i += 1;
    }
    Page { cards, controls, labels, size: (width as u32, (y - BETWEEN + 42.0) as u32) }
}

const fn shifted(r: Rect, dx: f32, dy: f32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, r.w, r.h)
}

/// A control elsewhere.
const fn moved(control: Control, dx: f32, dy: f32) -> Control {
    match control {
        Control::Knob { id, cx, cy, r, caption, bipolar } => Control::Knob { id, cx: cx + dx, cy: cy + dy, r, caption, bipolar },
        Control::Choice { id, x, top, names } => Control::Choice { id, x: x + dx, top: top + dy, names },
        Control::TextLines { id, rect, show, edit } => Control::TextLines { id, rect: shifted(rect, dx, dy), show, edit },
        Control::Graph { id, rect, help, draw, edit } => Control::Graph { id, rect: shifted(rect, dx, dy), help, draw, edit },
        Control::Button { id, rect, caption, help, on, act } => Control::Button { id, rect: shifted(rect, dx, dy), caption, help, on, act },
        Control::Live { id, rect, draw } => Control::Live { id, rect: shifted(rect, dx, dy), draw },
        Control::Text { id, x0, y0, x1, y1, show, edit } => Control::Text { id, x0: x0 + dx, y0: y0 + dy, x1: x1 + dx, y1: y1 + dy, show, edit },
        Control::File { id, x0, y0, x1, y1, show, edit } => Control::File { id, x0: x0 + dx, y0: y0 + dy, x1: x1 + dx, y1: y1 + dy, show, edit },
        Control::List { id, rect, names } => Control::List { id, rect: shifted(rect, dx, dy), names },
        Control::Names { id, rect, cols, names } => Control::Names { id, rect: shifted(rect, dx, dy), cols, names },
        Control::Switch { id, x, y, name } => Control::Switch { id, x: x + dx, y: y + dy, name },
        Control::Pad { id, x, y, rect, off } => Control::Pad { id, x, y, rect: shifted(rect, dx, dy), off },
        Control::Picture { rect, draw } => Control::Picture { rect: shifted(rect, dx, dy), draw },
        _ => panic!("not laid out by a page"),
    }
}

pub(crate) const fn settings<const N: usize>(knobs: &[Knob; N]) -> [Setting; N] {
    let mut out = [const { Setting { id: "", name: "", range: (0, 0), start: 0, magnet: None } }; N];
    let mut i = 0;
    while i < N {
        let k = &knobs[i];
        out[i] = Setting { id: k.id, name: k.name, range: k.range, start: k.start, magnet: if k.range.0 < 0 && k.range.1 > 0 { Some(0) } else { None } };
        i += 1;
    }
    out
}

pub(crate) const fn hint(size: (u32, u32)) -> Rect {
    Rect::new(8.0, size.1 as f32 - 32.0, size.0 as f32 - 16.0, 22.0)
}

pub(crate) const fn mark(size: (u32, u32)) -> Mark {
    Mark { x: size.0 as f32 - 8.0, y: size.1 as f32 - 21.0, anchor: 1.0, stacked: false }
}

/// What most descriptions have in common.
pub(crate) const PLAIN: Spec = Spec {
    name: "",
    word: "",
    about: "",
    settings: &[],
    version: Some(1),
    any_version: true,
    fields: &[],
    tail: &[],
    blank: None,
    locate: None,
    size: (0, 0),
    cards: &[],
    controls: &[],
    display: None,
    mark: Mark { x: 0.0, y: 0.0, anchor: 1.0, stacked: false },
    hint: None,
    labels: &[],
    text: |_, _| String::new(),
    parse: |_, _| None,
    sound: |_, _| -> Box<dyn Sound> { unreachable!() },
    rings: false,
};

/// An effect whose settings are its engine module's `KNOBS` and whose editor is laid out from `page`.
macro_rules! effect {
    (
        $plugin:ident, $kind:ident, $id:literal, $class:literal, [$($feature:ident),*], $vst:ident,
        $name:literal, $word:literal, $about:literal, $knobs:expr,
        page $wide:literal [$($part:expr),* $(,)?],
        sound $sound:expr
        $(, with { $($field:ident : $value:expr),* $(,)? })?
        $(, ports { $($item:item)* })?
    ) => {
        pub const NAME: &str = $name;
        const PARTS: &[crate::page::Part] = &[$($part),*];
        static PAGE: crate::page::Page<{ $knobs.len() + crate::page::others(PARTS) }, { crate::page::count(PARTS) }> =
            crate::page::lay(&$knobs, PARTS, $wide);
        static SETTINGS: [crate::Setting; $knobs.len()] = crate::page::settings(&$knobs);
        const SIZE: (u32, u32) = crate::page::lay::<{ $knobs.len() + crate::page::others(PARTS) }, { crate::page::count(PARTS) }>(&$knobs, PARTS, $wide).size;
        pub const SPEC: &crate::Spec = &crate::Spec {
            name: NAME,
            word: $word,
            about: $about,
            settings: &SETTINGS,
            size: SIZE,
            cards: &PAGE.cards,
            controls: &PAGE.controls,
            labels: &PAGE.labels,
            hint: Some(crate::page::hint(SIZE)),
            mark: crate::page::mark(SIZE),
            text: |k, v| $knobs[k].text(v),
            parse: |k, s| $knobs[k].parse(s),
            sound: |rate, v| crate::planar::own(rate, $sound(rate, v)),
            $($($field: $value,)*)?
            ..crate::page::PLAIN
        };
        crate::planar::kind!($plugin, $kind, $id, $class, [$($feature),*], $vst $($(, $item)*)?);
    };
}
pub(crate) use effect;
