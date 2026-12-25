// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! How an instrument is described: its settings in one table, from which their value texts, their typed values, the
//! editor's layout and the hosted parameters come.

use lemon_small_fx::params::{leading_number, nearest_rising};
use lemon_small_fx::{Card, Control, Mark, Setting, Sound as FxSound, Spec};
pub use os_theme::design::lemon::MAIN;
use os_ui::{Canvas, Rect};

/// What a setting's number means.
#[derive(Clone, Copy)]
pub enum Unit {
    /// A share of the number given.
    Percent(i32),
    /// The same around zero.
    Signed(i32),
    /// One of a few names, the range's minimum first.
    Named(&'static [&'static str]),
    /// As [`Unit::Named`], shown as a list of all of them.
    Listed(&'static [&'static str]),
    Switch,
    /// Whole numbers.
    Count,
    /// Tenths, shown as decimals.
    Tenths,
    /// Hundredths of a semitone per step times the number given (100: semitones).
    Cents(i32),
    /// Seconds by a law that never falls.
    Time(fn(i32) -> f64),
    /// Hertz by a law that never falls.
    Hertz(fn(i32) -> f64),
}

pub struct Def {
    pub id: &'static str,
    pub name: &'static str,
    /// The caption under the knob (empty: its value).
    pub cap: &'static str,
    pub unit: Unit,
    pub range: (i32, i32),
    pub start: i32,
}

pub const fn def(
    id: &'static str,
    name: &'static str,
    cap: &'static str,
    unit: Unit,
    range: (i32, i32),
    start: i32,
) -> Def {
    Def { id, name, cap, unit, range, start }
}

/// A 0 to 100 % setting in thousandths.
pub const fn pct(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    def(id, name, cap, Unit::Percent(1000), (0, 1000), start)
}

/// A -100 to 100 % setting in thousandths.
pub const fn mid(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    def(id, name, cap, Unit::Signed(1000), (-1000, 1000), start)
}

pub const fn switch(id: &'static str, name: &'static str, cap: &'static str, on: bool) -> Def {
    def(id, name, cap, Unit::Switch, (0, 1), on as i32)
}

pub const fn time(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    def(id, name, cap, Unit::Time(seconds), (0, 1000), start)
}

pub const fn hertz(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    def(id, name, cap, Unit::Hertz(cutoff), (0, 1000), start)
}

pub const fn names(id: &'static str, name: &'static str, list: &'static [&'static str], start: i32) -> Def {
    def(id, name, "", Unit::Named(list), (0, list.len() as i32 - 1), start)
}

/// An envelope time: 0 to 10 s, fine at the short end.
pub fn seconds(v: i32) -> f64 {
    10.0 * (f64::from(v) / 1000.0).powi(3)
}

/// A filter frequency: 20 Hz to 20 kHz, even in octaves.
pub fn cutoff(v: i32) -> f64 {
    20.0 * 1000f64.powf(f64::from(v) / 1000.0)
}

/// A name made for a table built in a loop. Tables are built once.
pub fn made(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub fn text(d: &Def, v: i32) -> String {
    let x = f64::from(v);
    match d.unit {
        Unit::Percent(full) | Unit::Signed(full) => {
            // Rounded first: no minus before a zero.
            let tenths = (x / f64::from(full) * 1000.0).round() + 0.0;
            format!("{:.1}%", tenths / 10.0)
        }
        Unit::Named(n) | Unit::Listed(n) => n[((v - d.range.0).max(0) as usize).min(n.len() - 1)].into(),
        Unit::Switch => if v != 0 { "On" } else { "Off" }.into(),
        Unit::Count => v.to_string(),
        Unit::Tenths => format!("{:.1}", x / 10.0),
        Unit::Cents(step) => format!("{:.2} semitones", x * f64::from(step) / 100.0),
        Unit::Time(f) => {
            let s = f(v);
            match s {
                s if s < 0.99995 => format!("{:.1} ms", s * 1000.0),
                s if s < 9.9995 => format!("{s:.3} s"),
                s => format!("{s:.2} s"),
            }
        }
        Unit::Hertz(f) => {
            let hz = f(v);
            if hz < 999.95 { format!("{hz:.1} Hz") } else { format!("{:.3} kHz", hz / 1000.0) }
        }
    }
}

pub fn parse(d: &Def, s: &str) -> Option<i32> {
    let (lo, hi) = d.range;
    let fit = |x: f64| x.round().clamp(f64::from(lo), f64::from(hi)) as i32;
    let s = s.trim();
    Some(match d.unit {
        Unit::Percent(full) | Unit::Signed(full) => fit(leading_number(s)? / 100.0 * f64::from(full)),
        Unit::Named(n) | Unit::Listed(n) => lo + n.iter().position(|x| x.eq_ignore_ascii_case(s))? as i32,
        Unit::Switch => i32::from(matches!(s.to_ascii_lowercase().as_str(), "on" | "1" | "yes")),
        Unit::Count => fit(leading_number(s)?),
        Unit::Tenths => fit(leading_number(s)? * 10.0),
        Unit::Cents(step) => fit(leading_number(s)? * 100.0 / f64::from(step)),
        Unit::Time(f) => {
            let x = leading_number(s)?;
            nearest_rising(d.range, if s.contains("ms") { x / 1000.0 } else { x }, f)
        }
        Unit::Hertz(f) => {
            let x = leading_number(s)?;
            nearest_rising(d.range, if s.to_ascii_lowercase().contains('k') { x * 1000.0 } else { x }, f)
        }
    })
}

/// A card of the editor: the next `count` settings of the table in `rows` rows.
pub struct Sec {
    pub heading: &'static str,
    pub rows: usize,
    pub count: usize,
    /// Starts a new line of cards.
    pub line: bool,
    /// Starts a new page of this name; the cards up to the next one are on it.
    pub tab: Option<&'static str>,
    /// The first of the card's settings when they do not follow the card before.
    pub at: Option<usize>,
    /// The card's own controls instead of its settings' usual ones: as wide as this, and placed from its corner. They
    /// show the card's `count` settings.
    pub panel: Option<(f32, &'static [Control])>,
}

impl Sec {
    pub const fn at(mut self, setting: usize) -> Sec {
        self.at = Some(setting);
        self
    }
    pub const fn panel(mut self, width: f32, controls: &'static [Control]) -> Sec {
        self.panel = Some((width, controls));
        self
    }
}

pub const fn sec(heading: &'static str, rows: usize, count: usize) -> Sec {
    Sec { heading, rows, count, line: false, tab: None, at: None, panel: None }
}

pub const fn line(heading: &'static str, rows: usize, count: usize) -> Sec {
    Sec { heading, rows, count, line: true, tab: None, at: None, panel: None }
}

pub const fn tab(name: &'static str, heading: &'static str, rows: usize, count: usize) -> Sec {
    Sec { heading, rows, count, line: true, tab: Some(name), at: None, panel: None }
}

/// The parts of a description the table does not hold.
pub struct Page {
    pub name: &'static str,
    /// The name's own word in the editor.
    pub word: &'static str,
    pub about: &'static str,
    pub secs: &'static [Sec],
    /// A picture of the settings, on the first line of cards.
    pub picture: Option<fn(&mut Canvas, Rect, &[i32])>,
    /// A line of text the instrument keeps (a folder or a file).
    pub text: Option<Line>,
}

/// The [`Line`] of this name is a file's: a click opens the file dialog, and it is on every page.
pub const FILE: &str = "file";
/// The [`Line`] of this name is a number with buttons beside it.
pub const NUMBER: &str = "number";

/// The sound an instrument plays, pictured on every page to be edited there ([`Control::Wave`]).
pub struct Wave {
    pub id: &'static str,
    pub heading: &'static str,
    pub help: &'static str,
    pub draw: lemon_small_fx::WaveDraw,
    pub edit: lemon_small_fx::GraphEdit,
    /// A menu beside the heading.
    pub menu: Option<Menu>,
}

/// The button of a [`Control::Menu`].
pub struct Menu {
    pub id: &'static str,
    pub caption: &'static str,
    pub help: &'static str,
    pub items: lemon_small_fx::MenuItems,
    pub pick: lemon_small_fx::MenuPick,
    pub auto: Option<fn(&[u8], &[i32]) -> lemon_small_fx::Picked>,
}

/// The height of a [`Wave`]'s card.
const WAVE: f32 = 132.0;

pub struct Line {
    pub id: &'static str,
    pub heading: &'static str,
    pub show: fn(&[u8]) -> (String, String),
    pub edit: fn(&[u8], &str) -> Vec<u8>,
}

/// Cards and controls an instrument lays out itself, from (0, 0): they stand above its settings' cards.
pub struct Area {
    pub size: (f32, f32),
    pub cards: &'static [Card],
    pub controls: &'static [Control],
}

const CELL: (f32, f32) = (54.0, 66.0);
const SIDE: f32 = 8.0;
const PICTURE: f32 = 170.0;

enum Cell {
    Knob(usize),
    Choice(usize),
    Switches(Vec<usize>),
    List(usize),
}

impl Cell {
    fn width(&self, defs: &[Def]) -> f32 {
        let letters = |n: usize| 26.0 + 7.0 * n as f32;
        match self {
            Cell::Knob(_) => CELL.0,
            Cell::Choice(k) => letters(list(&defs[*k]).iter().map(|n| n.len()).max().unwrap_or(0)),
            Cell::Switches(ks) => letters(ks.iter().map(|&k| defs[k].cap.len()).max().unwrap_or(0)),
            Cell::List(k) => {
                columns(list(&defs[*k])) as f32
                    * (14.0 + 6.4 * list(&defs[*k]).iter().map(|n| n.len()).max().unwrap_or(0) as f32)
            }
        }
    }
}

fn list(d: &Def) -> &'static [&'static str] {
    match d.unit {
        Unit::Named(n) | Unit::Listed(n) => n,
        _ => &[],
    }
}

/// Lists fill two rows of cells, 16 px a name.
fn columns(names: &[&str]) -> usize {
    names.len().div_ceil(8)
}

/// The cells of a card's settings: neighbouring switches share one, four at most.
fn cells(defs: &[Def], from: usize, count: usize) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::new();
    for k in from..from + count {
        match defs[k].unit {
            Unit::Switch => match out.last_mut() {
                Some(Cell::Switches(s)) if s.len() < 4 => s.push(k),
                _ => out.push(Cell::Switches(vec![k])),
            },
            Unit::Listed(_) => out.push(Cell::List(k)),
            Unit::Named(n) if n.len() <= 4 => out.push(Cell::Choice(k)),
            _ => out.push(Cell::Knob(k)),
        }
    }
    out
}

/// The whole description. Its tables live as long as the program: an instrument's is made once.
pub fn spec(
    page: &'static Page,
    area: Option<&'static Area>,
    defs: &'static [Def],
    text: fn(usize, i32) -> String,
    parse: fn(usize, &str) -> Option<i32>,
    blank: fn() -> Vec<u8>,
    older: fn(&[u8]) -> Option<Vec<u8>>,
    wave: Option<Wave>,
) -> Spec {
    let settings: Vec<Setting> = defs
        .iter()
        .map(|d| Setting {
            id: d.id,
            name: d.name,
            range: d.range,
            start: d.start,
            magnet: (d.range.0 < 0 && d.range.1 > 0).then_some(0),
        })
        .collect();
    let mut cards: Vec<Card> = Vec::new();
    let mut controls = Vec::new();
    let pages: Vec<&'static str> = page.secs.iter().filter_map(|s| s.tab).collect();
    let tabs = lemon_small_fx::view::tab_rows(pages.len()) as f32 * 22.0;
    let mut first = if pages.is_empty() { 28.0 } else { 36.0 + tabs };
    if let Some(area) = area {
        assert!(pages.is_empty(), "{}: an area has no pages", page.name);
        cards.extend(area.cards.iter().map(|c| Card { y0: c.y0 + first, y1: c.y1 + first, ..*c }));
        controls.extend(area.controls.iter().map(|&c| lemon_small_fx::page::moved(c, 0.0, first)));
        first += area.size.1 + 28.0;
    }
    // Where each page's cards and controls start.
    let mut starts = Vec::new();
    let (mut x, mut y, mut from, mut wide, mut low) = (SIDE, first, 0, 0.0f32, 0.0f32);
    let mut line_height = 0.0f32;
    // The last card of every line, stretched to the widest line in the end.
    let mut ends = Vec::new();
    if let Some(draw) = page.picture {
        let h = page
            .secs
            .iter()
            .take_while(|s| !s.line || std::ptr::eq(*s, &page.secs[0]))
            .map(|s| s.rows)
            .max()
            .unwrap_or(1) as f32
            * CELL.1
            + 12.0;
        cards.push(Card { x0: x, x1: x + PICTURE, y0: y, y1: y + h, heading: "SHAPE" });
        controls.push(Control::Picture { rect: Rect::new(x + 8.0, y + 8.0, PICTURE - 16.0, h - 16.0), draw });
        line_height = h;
        x += PICTURE + 8.0;
    }
    for (n, s) in page.secs.iter().enumerate() {
        if s.line && n > 0 {
            ends.push(cards.len() - 1);
            (x, y) = (SIDE, y + line_height + 28.0);
            line_height = 0.0;
        }
        if s.tab.is_some() {
            if n > 0 {
                y = first;
            }
            starts.push(if n > 0 { (cards.len(), controls.len()) } else { (0, 0) });
        }
        from = s.at.unwrap_or(from);
        let cells = cells(defs, from, if s.panel.is_some() { 0 } else { s.count });
        from += s.count;
        // A list taller than a row has its column to itself.
        let tall = |cell: &Cell| matches!(cell, Cell::List(k) if list(&defs[*k]).len() > 4);
        let cols = (cells.len() + cells.iter().filter(|c| tall(c)).count() * (s.rows - 1)).div_ceil(s.rows);
        let mut spots = vec![(0, 0); cells.len()];
        let mut taken = vec![false; cols * s.rows];
        // The tall ones first: they need a whole column.
        for high in [true, false] {
            for (_, spot) in cells.iter().zip(&mut spots).filter(|(cell, _)| tall(cell) == high) {
                let at = taken.iter().position(|t| !t).expect("a place for every setting");
                *spot = (at % cols, at / cols);
                for row in if high { 0..s.rows } else { spot.1..spot.1 + 1 } {
                    taken[row * cols + spot.0] = true;
                }
            }
        }
        let widths: Vec<f32> = (0..cols)
            .map(|c| {
                cells.iter().zip(&spots).filter(|(_, s)| s.0 == c).map(|(cell, _)| cell.width(defs)).fold(0.0, f32::max)
            })
            .collect();
        let inner = s.panel.map_or(widths.iter().sum::<f32>(), |p| p.0);
        // Wide enough for its heading.
        let w = (inner + 12.0).max(s.heading.len() as f32 * 9.0 + 16.0);
        let h = s.rows as f32 * CELL.1 + 12.0;
        let pad = (w - inner) / 2.0;
        controls.extend(s.panel.iter().flat_map(|p| p.1).map(|c| lemon_small_fx::moved(*c, x + pad, y + 8.0)));
        for (cell, &(c, r)) in cells.iter().zip(&spots) {
            let left = x + pad + widths[..c].iter().sum::<f32>();
            let top = y + 8.0 + r as f32 * CELL.1;
            match cell {
                Cell::Knob(k) => {
                    let bipolar = defs[*k].range.0 < 0 && defs[*k].range.1 > 0;
                    controls.push(Control::Knob {
                        id: defs[*k].id,
                        cx: left + widths[c] / 2.0,
                        cy: top + 22.0,
                        r: 17.0,
                        caption: defs[*k].cap,
                        bipolar,
                    });
                }
                Cell::Choice(k) => {
                    controls.push(Control::Choice { id: defs[*k].id, x: left + 6.0, top, names: list(&defs[*k]) })
                }
                Cell::Switches(ks) => {
                    for (n, &k) in ks.iter().enumerate() {
                        controls.push(Control::Switch {
                            id: defs[k].id,
                            x: left + 6.0,
                            y: top + 16.0 * n as f32,
                            name: defs[k].cap,
                        });
                    }
                }
                Cell::List(k) => {
                    let rows = list(&defs[*k]).len().div_ceil(columns(list(&defs[*k])));
                    let height = (rows as f32 * 16.0).min(s.rows as f32 * CELL.1 - 4.0);
                    controls.push(Control::Names {
                        id: defs[*k].id,
                        rect: Rect::new(left + 2.0, top, widths[c] - 4.0, height),
                        cols: columns(list(&defs[*k])),
                        names: list(&defs[*k]),
                    });
                }
            }
        }
        cards.push(Card { x0: x, x1: x + w, y0: y, y1: y + h, heading: s.heading });
        x += w + 8.0;
        wide = wide.max(x);
        line_height = line_height.max(h);
        low = low.max(y + line_height);
    }
    assert_eq!(page.secs.iter().map(|s| s.count).sum::<usize>(), defs.len(), "{}: every setting in a card", page.name);
    ends.push(cards.len() - 1);
    // The widest line, and room for the hint beside the wordmark.
    let wide = wide.max(200.0 + page.word.len() as f32 * 17.0 + 200.0).ceil();
    let wide = wide.max(area.map_or(0.0, |a| a.size.0));
    for e in ends {
        cards[e].x1 = wide - SIDE;
    }
    y = low;
    // The sound and the line of text stand on every page.
    let sound = y + 28.0;
    if wave.is_some() {
        y = sound + WAVE;
    }
    let pictured = || {
        wave.as_ref().map(|w| {
            let card = Card { x0: SIDE, x1: wide - SIDE, y0: sound, y1: sound + WAVE, heading: w.heading };
            let rect = Rect::new(SIDE + 8.0, sound + 8.0, wide - 2.0 * SIDE - 16.0, WAVE - 14.0);
            // The menu has the place at the right.
            let rect = if w.menu.is_some() { Rect { w: rect.w - 104.0, ..rect } } else { rect };
            let mut own = vec![Control::Wave { id: w.id, rect, help: w.help, draw: w.draw, edit: w.edit }];
            if let Some(m) = &w.menu {
                let rect = Rect::new(wide - SIDE - 104.0, sound + 8.0, 96.0, 18.0);
                own.push(Control::Menu { id: m.id, rect, caption: m.caption, help: m.help, items: m.items, pick: m.pick, auto: m.auto });
            }
            (card, own)
        })
    };
    let top = y + 28.0;
    let words = || {
        page.text.as_ref().map(|t| {
            let field = if [FILE, lemon_small_fx::PROGRAM_FILE].contains(&t.id) { file } else { typed };
            let card = Card { x0: SIDE, x1: wide - SIDE, y0: top, y1: top + 48.0, heading: t.heading };
            let (x0, y0, mut x1, y1) = (SIDE + 8.0, top + 8.0, wide - SIDE - 8.0, top + 28.0);
            let mut own = Vec::new();
            if t.id == NUMBER {
                let buttons = crate::more::roulette::buttons();
                x1 -= 62.0 * buttons.len() as f32;
                for (k, (id, caption, help, act)) in buttons.into_iter().enumerate() {
                    let rect = Rect::new(x1 + 6.0 + 62.0 * k as f32, y0, 56.0, 20.0);
                    own.push(Control::Button { id, rect, caption, help, on: |_| false, act });
                }
            }
            own.push(field(t, x0, y0, x1, y1));
            (card, own)
        })
    };
    if page.text.is_some() {
        y = top + 48.0;
    }
    y += 8.0;
    if !pages.is_empty() {
        assert!(page.secs[0].tab.is_some(), "{}: every card on a page", page.name);
        let mut paged = vec![Control::Tabs { rect: Rect::new(SIDE, 8.0, wide - 2.0 * SIDE + 4.0, tabs), names: Vec::leak(pages) }];
        let (mut all_cards, mut all_controls) = (cards.into_iter(), controls.into_iter());
        for (n, &(card, control)) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or((usize::MAX, usize::MAX));
            paged.push(Control::Tab(n));
            paged.extend(all_cards.by_ref().take(end.0 - card).map(Control::Card));
            paged.extend(all_controls.by_ref().take(end.1 - control));
            paged.extend(pictured().into_iter().flat_map(|(card, wave)| std::iter::once(Control::Card(card)).chain(wave)));
            paged.extend(words().into_iter().flat_map(|(card, line)| std::iter::once(Control::Card(card)).chain(line)));
        }
        (cards, controls) = (Vec::new(), paged);
    } else {
        if let Some((card, wave)) = pictured() {
            cards.push(card);
            controls.extend(wave);
        }
        if let Some((card, line)) = words() {
            cards.push(card);
            controls.extend(line);
        }
    }
    Spec {
        name: page.name,
        word: page.word,
        about: page.about,
        settings: Vec::leak(settings),
        version: None,
        any_version: false,
        fields: &[],
        tail: &[],
        blank: Some(blank),
        older: Some(older),
        locate: None,
        size: (wide as u32, (y + 32.0) as u32),
        cards: Vec::leak(cards),
        controls: Vec::leak(controls),
        display: None,
        mark: Mark { x: wide - SIDE, y: y + 12.0, anchor: 1.0, stacked: false },
        hint: Some(Rect::new(SIDE, y, wide - 2.0 * SIDE, 22.0)),
        labels: &[],
        text,
        parse,
        sound: no_effect,
        rings: false,
    }
}

fn typed(t: &Line, x0: f32, y0: f32, x1: f32, y1: f32) -> Control {
    Control::Text { id: t.id, x0, y0, x1, y1, show: t.show, edit: t.edit }
}

fn file(t: &Line, x0: f32, y0: f32, x1: f32, y1: f32) -> Control {
    Control::File { id: t.id, x0, y0, x1, y1, show: t.show, edit: t.edit }
}

/// An instrument has voices instead of an effect's sound.
fn no_effect(_: u32, _: &[i32]) -> Box<dyn FxSound> {
    unreachable!("an instrument is not an effect")
}

/// Lengths in the song's time, and each in beats.
pub const LENGTHS: [&str; 13] =
    ["1/32", "1/16T", "1/16", "1/16D", "1/8T", "1/8", "1/8D", "1/4T", "1/4", "1/4D", "1/2", "1 bar", "2 bars"];
const BEATS: [f32; 13] = [0.125, 1.0 / 6.0, 0.25, 0.375, 1.0 / 3.0, 0.5, 0.75, 2.0 / 3.0, 1.0, 1.5, 2.0, 4.0, 8.0];

/// Length `v` of [`LENGTHS`] in seconds.
pub fn length(v: i32, tempo: f32) -> f32 {
    BEATS[(v.max(0) as usize).min(BEATS.len() - 1)] * 60.0 / tempo
}

/// A setting of the kind of [`LENGTHS`].
pub const fn synced(id: &'static str, name: &'static str, start: i32) -> Def {
    names(id, name, &LENGTHS, start)
}

/// A whole number of semitones.
pub const fn semis(id: &'static str, name: &'static str, cap: &'static str, most: i32, start: i32) -> Def {
    def(id, name, cap, Unit::Cents(100), (-most, most), start)
}
