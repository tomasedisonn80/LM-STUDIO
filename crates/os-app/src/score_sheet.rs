// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Piano roll ▸ File ▸ Export as score sheet...: the channel's notes in the pattern as sheet music, a PDF of A4 pages.
//!
//! Notes go to the nearest sixteenth and to a treble staff from middle C up and a bass staff below it (one staff when
//! only one is used). A staff has one voice: notes that start together are a chord, which lasts until the next one at
//! the longest. The key signature is the one that needs the fewest accidentals. Everything is drawn as shapes, with no
//! music font.

use std::collections::BTreeMap;
use std::fmt::Write;

/// What the sheet is made of. Ticks, at `ppq` ticks per quarter note.
#[derive(Debug, Clone, Default)]
pub struct Score {
    /// Start, length and key (60 is middle C, C5 in the piano roll) of each note.
    pub notes: Vec<(u32, u32, u8)>,
    pub ppq: u32,
    /// The time signature.
    pub meter: (u32, u32),
    pub title: String,
    pub part: String,
    pub bpm: f64,
}

const PAGE: (f64, f64) = (595.0, 842.0);
const MARGIN: f64 = 48.0;
/// Between two staff lines (pt).
const SP: f64 = 5.2;
/// From the treble staff's lowest line to the bass staff's highest, and from one system to the next.
const STAFF_GAP: f64 = 9.0 * SP;
const SYSTEM_GAP: f64 = 11.0 * SP;
/// Sixteenths of the lengths a note or rest can have, longest first, with (head: 0 whole, 1 half, 2 filled), flags and
/// dots.
const VALUES: [(u32, u8, u8, bool); 8] =
    [(16, 0, 0, false), (12, 1, 0, true), (8, 1, 0, false), (6, 2, 0, true), (4, 2, 0, false), (3, 2, 1, true), (2, 2, 1, false), (1, 2, 2, false)];
/// Semitones above C of the natural notes C to B.
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
/// The order in which sharps join a key signature, as steps above C; flats join in the opposite order.
const SHARPS: [i32; 7] = [3, 0, 4, 1, 5, 2, 6];

/// A chord or a rest (no keys) of one staff inside one bar, in sixteenths from the bar's start.
#[derive(Debug, Clone, PartialEq)]
struct Event {
    at: u32,
    value: usize,
    keys: Vec<u8>,
    /// Goes on in the next event.
    tie: bool,
}

/// The key signature that needs the fewest accidentals: sharps (positive) or flats (negative).
fn key_signature(keys: &[u8]) -> i32 {
    let outside = |sig: i32| {
        let scale: Vec<i32> = (0..7).map(|step| (NATURAL[step as usize] + altered(sig, step)).rem_euclid(12)).collect();
        keys.iter().filter(|&&k| !scale.contains(&(i32::from(k) % 12))).count()
    };
    (-6..=6).min_by_key(|&sig: &i32| (outside(sig), sig.abs(), sig < 0)).unwrap_or(0)
}

/// What key signature `sig` does to natural `step`: 1, 0 or -1.
fn altered(sig: i32, step: i32) -> i32 {
    let i = SHARPS.iter().position(|&s| s == step).unwrap_or(0) as i32;
    if sig > 0 && i < sig {
        1
    } else if sig < 0 && 6 - i < -sig {
        -1
    } else {
        0
    }
}

/// How `key` is written under `sig`: its staff step (C0 is 0) and its alteration.
fn spell(key: u8, sig: i32) -> (i32, i32) {
    let (octave, pc) = (i32::from(key) / 12, i32::from(key) % 12);
    let sharp = if sig < 0 { -1 } else { 1 };
    // As the signature has it, then as a natural, then altered.
    let ways: [&dyn Fn(i32) -> i32; 3] = [&|step| altered(sig, step.rem_euclid(7)), &|_| 0, &|_| sharp];
    ways.iter()
        .flat_map(|a| (-1..=7).map(move |step: i32| (step, a(step))))
        .find(|&(step, a)| NATURAL[step.rem_euclid(7) as usize] + 12 * step.div_euclid(7) + a == pc)
        .map(|(step, a)| (octave * 7 + step, a))
        .unwrap_or((octave * 7, 0))
}

/// The bars of one staff: its events, rests in the gaps, long ones cut at the bar lines and tied.
fn bars(notes: &[(u32, u32, u8)], bar: u32, count: usize) -> Vec<Vec<Event>> {
    let mut chords: BTreeMap<u32, (u32, Vec<u8>)> = BTreeMap::new();
    for &(at, len, key) in notes {
        let c = chords.entry(at).or_default();
        c.0 = c.0.max(len);
        if !c.1.contains(&key) {
            c.1.push(key);
        }
    }
    let starts: Vec<u32> = chords.keys().copied().collect();
    let mut out = vec![Vec::new(); count];
    let mut fill = |mut a: u32, b: u32, keys: &[u8]| {
        while a < b {
            let (n, at) = ((a / bar) as usize, a % bar);
            let Some(events) = out.get_mut(n) else { return };
            let room = (b - a).min(bar - at);
            // A rest starts where one of its length may: on a multiple of it.
            let fits = |&(len, _, _, dot): &(u32, u8, u8, bool)| len <= room && (!keys.is_empty() || (!dot && at % len == 0));
            let value = VALUES.iter().position(fits).unwrap_or(VALUES.len() - 1);
            a += VALUES[value].0;
            events.push(Event { at, value, keys: keys.to_vec(), tie: !keys.is_empty() && a < b });
        }
    };
    let mut t = 0;
    for (i, (at, (len, mut keys))) in chords.into_iter().enumerate() {
        keys.sort_unstable();
        fill(t, at, &[]);
        t = (at + len).min(starts.get(i + 1).copied().unwrap_or(u32::MAX));
        fill(at, t, &keys);
    }
    fill(t, bar * count as u32, &[]);
    out
}

/// A page's drawing operators, y up as PDF has it.
#[derive(Default)]
struct Pen(String);

impl Pen {
    fn line(&mut self, a: (f64, f64), b: (f64, f64), w: f64) {
        let _ = writeln!(self.0, "{w:.2} w {:.2} {:.2} m {:.2} {:.2} l S", a.0, a.1, b.0, b.1);
    }

    fn polygon(&mut self, p: &[(f64, f64)]) {
        for (i, (x, y)) in p.iter().enumerate() {
            let _ = write!(self.0, "{x:.2} {y:.2} {} ", if i == 0 { "m" } else { "l" });
        }
        self.0.push_str("h f\n");
    }

    /// A smooth line through `p`.
    fn curve(&mut self, p: &[(f64, f64)], w: f64) {
        let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
        let _ = write!(self.0, "{w:.2} w {:.2} {:.2} m ", p[0].0, p[0].1);
        for i in 0..p.len() as isize - 1 {
            let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            let (p1, p2) = ((b.0 + (c.0 - a.0) / 6.0, b.1 + (c.1 - a.1) / 6.0), (c.0 - (d.0 - b.0) / 6.0, c.1 - (d.1 - b.1) / 6.0));
            let _ = write!(self.0, "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", p1.0, p1.1, p2.0, p2.1, c.0, c.1);
        }
        self.0.push_str("S\n");
    }

    /// An ellipse turned by `turn` radians, filled or drawn `w` wide.
    fn oval(&mut self, c: (f64, f64), r: (f64, f64), turn: f64, w: Option<f64>) {
        let (sin, cos) = turn.sin_cos();
        let at = |x: f64, y: f64| (c.0 + x * r.0 * cos - y * r.1 * sin, c.1 + x * r.0 * sin + y * r.1 * cos);
        let k = 0.5523;
        let s = at(1.0, 0.0);
        let _ = write!(self.0, "{:.2} w {:.2} {:.2} m ", w.unwrap_or(0.0), s.0, s.1);
        for [a, b, c] in [[(1.0, k), (k, 1.0), (0.0, 1.0)], [(-k, 1.0), (-1.0, k), (-1.0, 0.0)], [(-1.0, -k), (-k, -1.0), (0.0, -1.0)], [(k, -1.0), (1.0, -k), (1.0, 0.0)]] {
            let (a, b, c) = (at(a.0, a.1), at(b.0, b.1), at(c.0, c.1));
            let _ = write!(self.0, "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", a.0, a.1, b.0, b.1, c.0, c.1);
        }
        self.0.push_str(if w.is_some() { "h S\n" } else { "h f\n" });
    }

    /// Text in Helvetica, bold or not; `centre` puts its middle at `at` (measured roughly).
    fn text(&mut self, at: (f64, f64), size: f64, bold: bool, centre: bool, text: &str) {
        let x = if centre { at.0 - text.chars().count() as f64 * size * 0.26 } else { at.0 };
        let _ = write!(self.0, "BT /F{} {size} Tf {x:.2} {:.2} Td (", if bold { 2 } else { 1 }, at.1);
        for c in text.chars() {
            match c {
                '(' | ')' | '\\' => {
                    let _ = write!(self.0, "\\{c}");
                }
                ' '..='~' => self.0.push(c),
                '\u{a0}'..='\u{ff}' => {
                    let _ = write!(self.0, "\\{:03o}", c as u32);
                }
                _ => self.0.push('?'),
            }
        }
        self.0.push_str(") Tj ET\n");
    }

    fn accidental(&mut self, x: f64, y: f64, a: i32) {
        let p = |dx: f64, dy: f64| (x + dx * SP, y + dy * SP);
        match a {
            1 => {
                self.line(p(-0.22, -1.35), p(-0.22, 1.25), 0.6);
                self.line(p(0.22, -1.25), p(0.22, 1.35), 0.6);
                self.line(p(-0.5, 0.28), p(0.5, 0.56), 1.6);
                self.line(p(-0.5, -0.56), p(0.5, -0.28), 1.6);
            }
            -1 => {
                self.line(p(-0.35, -0.6), p(-0.35, 1.8), 0.7);
                self.curve(&[p(-0.35, 0.3), p(0.15, 0.5), p(0.35, 0.15), p(-0.35, -0.6)], 0.95);
            }
            _ => {
                self.line(p(-0.28, -0.6), p(-0.28, 1.4), 0.6);
                self.line(p(0.28, -1.4), p(0.28, 0.6), 0.6);
                self.line(p(-0.28, 0.4), p(0.28, 0.6), 1.5);
                self.line(p(-0.28, -0.6), p(0.28, -0.4), 1.5);
            }
        }
    }

    /// The treble clef on the staff whose lowest line is at `y`, or the bass clef.
    fn clef(&mut self, x: f64, y: f64, treble: bool) {
        if treble {
            let g = |dx: f64, dy: f64| (x + dx * SP, y + (1.0 + dy) * SP);
            self.curve(
                &[
                    g(0.05, -0.5), g(-0.42, -0.1), g(-0.2, 0.55), g(0.4, 0.62), g(0.9, 0.0), g(0.55, -0.8), g(-0.25, -0.98), g(-1.0, -0.45),
                    g(-1.05, 0.5), g(-0.45, 1.5), g(0.3, 2.4), g(0.5, 3.4), g(0.2, 4.1), g(-0.12, 3.5), g(-0.1, 2.4), g(0.15, 0.5), g(0.42, -1.6),
                    g(0.15, -2.35), g(-0.35, -2.3), g(-0.5, -1.95),
                ],
                1.15,
            );
            self.oval(g(-0.35, -1.95), (0.28 * SP, 0.28 * SP), 0.0, None);
        } else {
            let f = |dx: f64, dy: f64| (x + dx * SP, y + (3.0 + dy) * SP);
            self.oval(f(-0.7, 0.0), (0.3 * SP, 0.3 * SP), 0.0, None);
            self.curve(&[f(-0.9, 0.1), f(-0.6, 0.75), f(0.1, 0.95), f(0.65, 0.3), f(0.5, -0.8), f(-0.1, -1.7), f(-1.0, -2.4)], 1.4);
            self.oval(f(1.15, 0.5), (0.18 * SP, 0.18 * SP), 0.0, None);
            self.oval(f(1.15, -0.5), (0.18 * SP, 0.18 * SP), 0.0, None);
        }
    }

    fn rest(&mut self, x: f64, y: f64, value: usize) {
        let p = |dx: f64, dy: f64| (x + dx * SP, y + (2.0 + dy) * SP);
        let (_, head, flags, dot) = VALUES[value];
        match (head, flags) {
            (0, _) => self.polygon(&[p(-0.6, 1.0), p(0.6, 1.0), p(0.6, 0.5), p(-0.6, 0.5)]),
            (1, _) => self.polygon(&[p(-0.6, 0.0), p(0.6, 0.0), p(0.6, 0.5), p(-0.6, 0.5)]),
            (_, 0) => {
                self.curve(&[p(-0.3, 1.5), p(0.35, 0.7)], 0.8);
                self.polygon(&[p(0.35, 0.7), p(-0.15, 0.05), p(0.4, -0.7), p(-0.35, 0.1), p(0.05, 0.75)]);
                self.curve(&[p(0.4, -0.7), p(-0.3, -0.55), p(-0.3, -1.1), p(0.05, -1.4)], 1.1);
            }
            (_, n) => {
                self.line(p(0.5, 0.8), p(-0.05, -1.0 - f64::from(n - 1)), 0.8);
                for k in 0..n {
                    let d = f64::from(k);
                    self.oval(p(-0.4 - 0.15 * d, 0.6 - d), (0.24 * SP, 0.24 * SP), 0.0, None);
                    self.curve(&[p(-0.4 - 0.15 * d, 0.42 - d), p(0.05 - 0.15 * d, 0.4 - d), p(0.5 - 0.2 * d, 0.8 - d)], 0.8);
                }
            }
        }
        if dot {
            self.oval(p(1.1, 0.5), (0.2 * SP, 0.2 * SP), 0.0, None);
        }
    }
}

/// One staff of the system: its lowest line's step (E4 of the treble staff, G2 of the bass staff) and its bars.
struct Staff {
    treble: bool,
    bars: Vec<Vec<Event>>,
}

impl Staff {
    fn low(&self) -> i32 {
        // Middle C (key 60) is step 35.
        if self.treble { 37 } else { 25 }
    }
}

/// The PDF file; `None` without notes.
pub fn pdf(score: &Score) -> Option<Vec<u8>> {
    let grid = f64::from(score.ppq.max(1)) / 4.0;
    let near = |t: u32| (f64::from(t) / grid).round() as u32;
    let notes: Vec<(u32, u32, u8)> =
        score.notes.iter().map(|&(at, len, key)| (near(at), (near(at.saturating_add(len))).saturating_sub(near(at)).max(1), key)).collect();
    let end = notes.iter().map(|n| n.0 + n.1).max()?;
    let (num, den) = (score.meter.0.clamp(1, 32), score.meter.1.clamp(1, 16));
    let bar = (num * 16 / den).max(1);
    let count = end.div_ceil(bar).min(4000) as usize;
    let keys: Vec<u8> = notes.iter().map(|n| n.2).collect();
    let sig = key_signature(&keys);
    let staves: Vec<Staff> = [true, false]
        .into_iter()
        .filter_map(|treble| {
            let own: Vec<_> = notes.iter().copied().filter(|n| (n.2 >= 60) == treble).collect();
            (!own.is_empty()).then(|| Staff { treble, bars: bars(&own, bar, count) })
        })
        .collect();

    // The bars' widths by how many places something starts at, as many to a line as fit.
    let inner = PAGE.0 - 2.0 * MARGIN;
    let head = |first: bool| (4.0 + 1.1 * f64::from(sig.abs()) + if first { 3.1 } else { 0.0 }) * SP;
    let want = |n: usize| {
        let mut at: Vec<u32> = staves.iter().flat_map(|s| s.bars[n].iter().map(|e| e.at)).collect();
        at.sort_unstable();
        at.dedup();
        (3.0 + 3.4 * at.len() as f64) * SP
    };
    let mut lines: Vec<(usize, usize, f64)> = Vec::new();
    let mut n = 0;
    while n < count {
        let room = inner - head(n == 0);
        let (first, mut w) = (n, want(n));
        n += 1;
        while n < count && w + want(n) <= room {
            w += want(n);
            n += 1;
        }
        lines.push((first, n, w));
    }

    let height = staves.len() as f64 * 4.0 * SP + (staves.len() - 1) as f64 * STAFF_GAP;
    let mut pages = Vec::new();
    let mut pen = Pen::default();
    let top = PAGE.1 - MARGIN;
    pen.text((PAGE.0 / 2.0, top - 12.0), 18.0, true, true, &score.title);
    pen.text((MARGIN, top - 34.0), 10.0, false, false, &score.part);
    pen.text((MARGIN, top - 50.0), 9.0, false, false, &format!("Tempo {:.0} BPM", score.bpm));
    let mut y = top - 88.0;
    let last = lines.len() - 1;
    for (l, &(first, end, w)) in lines.iter().enumerate() {
        if y - height < MARGIN {
            pages.push(std::mem::take(&mut pen));
            y = top - 24.0;
        }
        let room = inner - head(first == 0);
        // The last line keeps its own width unless it is nearly full.
        let stretch = if l == last && w < 0.7 * room { 1.0 } else { room / w };
        let right = MARGIN + head(first == 0) + w * stretch;
        pen.text((MARGIN, y + 1.6 * SP), 7.0, false, false, &(first + 1).to_string());
        let bottoms: Vec<f64> = (0..staves.len()).map(|k| y - 4.0 * SP - k as f64 * (4.0 * SP + STAFF_GAP)).collect();
        let foot = bottoms.last().copied().unwrap_or(y);
        if staves.len() > 1 {
            pen.line((MARGIN, y), (MARGIN, foot), 0.8);
            pen.line((MARGIN - 5.0, y + 2.0), (MARGIN - 5.0, foot - 2.0), 2.4);
        }
        for (staff, &b) in staves.iter().zip(&bottoms) {
            for k in 0..5 {
                let ly = b + f64::from(k) * SP;
                pen.line((MARGIN, ly), (right, ly), 0.45);
            }
            pen.clef(MARGIN + 1.8 * SP, b, staff.treble);
            for k in 0..sig.abs() {
                let step = SHARPS[if sig > 0 { k } else { 6 - k } as usize];
                // Sharps from A3 to G5 of the treble staff, flats a little lower; the bass staff two lines down.
                let lowest = if sig > 0 { 40 } else { 38 };
                let at = (0..12).map(|o| step + 7 * o).find(|s| *s >= lowest).unwrap_or(step) - if staff.treble { 0 } else { 14 };
                pen.accidental(MARGIN + (4.0 + 1.1 * f64::from(k)) * SP, b + f64::from(at - staff.low()) * SP / 2.0, sig.signum());
            }
            if first == 0 {
                let x = MARGIN + head(true) - 1.6 * SP;
                pen.text((x, b + 2.15 * SP), 2.6 * SP, true, true, &num.to_string());
                pen.text((x, b + 0.15 * SP), 2.6 * SP, true, true, &den.to_string());
            }
        }
        let mut x = MARGIN + head(first == 0);
        // Where a tie from the bar before came from: per staff, the heads' (x, step).
        for bar_n in first..end {
            let width = want(bar_n) * stretch;
            let mut at: Vec<u32> = staves.iter().flat_map(|s| s.bars[bar_n].iter().map(|e| e.at)).collect();
            at.sort_unstable();
            at.dedup();
            let step = (width - 2.0 * SP) / at.len().max(1) as f64;
            let place = |t: u32| x + 2.0 * SP + at.iter().position(|&a| a == t).unwrap_or(0) as f64 * step;
            for (staff, &b) in staves.iter().zip(&bottoms) {
                draw_bar(&mut pen, staff, &staff.bars[bar_n], b, sig, (16 / den).max(4), &place, x + width);
            }
            x += width;
            let done = bar_n + 1 == count;
            if done {
                pen.line((x - 3.5, y), (x - 3.5, foot), 0.7);
            }
            pen.line((x, y), (x, foot), if done { 2.6 } else { 0.7 });
        }
        y -= height + SYSTEM_GAP;
    }
    pages.push(pen);
    Some(file(&pages.into_iter().map(|p| p.0).collect::<Vec<_>>()))
}

/// The events of one bar of a staff whose lowest line is at `b`; `beat` sixteenths of a beam group; `end`: the bar line.
#[allow(clippy::too_many_arguments)]
fn draw_bar(pen: &mut Pen, staff: &Staff, events: &[Event], b: f64, sig: i32, beat: u32, place: &dyn Fn(u32) -> f64, end: f64) {
    let y_of = |step: i32| b + f64::from(step - staff.low()) * SP / 2.0;
    let mid = staff.low() + 4;
    // The alterations in force, by staff step.
    let mut force: BTreeMap<i32, i32> = BTreeMap::new();
    // Stems to join: (x, y of the head at the stem's side, flags, up).
    let mut group: Vec<(f64, f64, u8)> = Vec::new();
    let mut i = 0;
    while i < events.len() {
        // The events beamed together: eighths and shorter inside one beat, with no rest between them.
        let joins = |e: &Event| !e.keys.is_empty() && VALUES[e.value].2 > 0;
        let mut j = i + 1;
        if joins(&events[i]) {
            while j < events.len() && joins(&events[j]) && events[j].at / beat == events[i].at / beat {
                j += 1;
            }
        }
        let run = &events[i..j];
        let steps: Vec<Vec<(i32, i32)>> = run.iter().map(|e| e.keys.iter().map(|&k| spell(k, sig)).collect()).collect();
        let all: Vec<i32> = steps.iter().flatten().map(|s| s.0).collect();
        let far = |f: fn(i32, i32) -> i32, from: i32| all.iter().copied().fold(from, f);
        let up = all.is_empty() || (mid - far(i32::min, i32::MAX)) >= (far(i32::max, i32::MIN) - mid);
        group.clear();
        for (k, (e, steps)) in run.iter().zip(&steps).enumerate() {
            let x = place(e.at);
            let (_, head, flags, dot) = VALUES[e.value];
            if e.keys.is_empty() {
                // A whole bar's rest is a whole rest in its middle.
                if events.len() == 1 {
                    pen.rest((x + end) / 2.0 - SP, b, 0);
                } else {
                    pen.rest(x, b, e.value);
                }
                continue;
            }
            let r = 0.62 * SP;
            let mut prev: Option<(i32, bool)> = None;
            let mut signs = 0;
            for &(step, a) in steps {
                // Neighbours a step apart lie side by side.
                let aside = prev.is_some_and(|(p, side)| step - p == 1 && !side);
                prev = Some((step, aside));
                let hx = if aside { x + 2.0 * r } else { x };
                let y = y_of(step);
                match head {
                    0 => pen.oval((hx, y), (0.78 * SP, 0.44 * SP), 0.0, Some(1.3)),
                    1 => pen.oval((hx, y), (0.58 * SP, 0.38 * SP), 0.45, Some(1.1)),
                    _ => pen.oval((hx, y), (0.66 * SP, 0.46 * SP), 0.35, None),
                }
                let ledger = |pen: &mut Pen, s: i32| pen.line((hx - 1.1 * SP, y_of(s)), (hx + 1.1 * SP, y_of(s)), 0.6);
                (step..staff.low() - 1).filter(|s| (staff.low() - s) % 2 == 0).for_each(|s| ledger(pen, s));
                (staff.low() + 10..=step).filter(|s| (s - staff.low()) % 2 == 0).for_each(|s| ledger(pen, s));
                if force.get(&step).copied().unwrap_or_else(|| altered(sig, step.rem_euclid(7))) != a {
                    force.insert(step, a);
                    pen.accidental(x - (1.35 + 0.95 * f64::from(signs % 3)) * SP, y, a);
                    signs += 1;
                }
                if dot {
                    let dy = if (step - staff.low()) % 2 == 0 { SP / 2.0 } else { 0.0 };
                    pen.oval((hx + 1.15 * SP, y + dy), (0.17 * SP, 0.17 * SP), 0.0, None);
                }
                if e.tie {
                    // To the next event's place, or over the bar line.
                    let to = run.get(k + 1).or(events.get(j)).map_or(end + 1.2 * SP, |n| place(n.at) - 0.6 * SP);
                    let s = if up { -1.0 } else { 1.0 };
                    let (xa, ya) = (hx + 0.7 * SP, y + s * 0.5 * SP);
                    pen.curve(&[(xa, ya), ((xa + to) / 2.0, ya + s * 0.75 * SP), (to, ya)], 0.8);
                }
            }
            if head > 0 {
                let (lo, hi) = (steps.iter().map(|s| s.0).min().unwrap_or(mid), steps.iter().map(|s| s.0).max().unwrap_or(mid));
                let sx = if up { x + r } else { x - r };
                let (from, tip) = if up { (y_of(lo), y_of(hi) + 3.4 * SP) } else { (y_of(hi), y_of(lo) - 3.4 * SP) };
                if run.len() == 1 {
                    pen.line((sx, from), (sx, tip), 0.75);
                    let s = if up { -1.0 } else { 1.0 };
                    for f in 0..flags {
                        let fy = tip + s * f64::from(f) * 0.9 * SP;
                        pen.curve(&[(sx, fy), (sx + 0.35 * SP, fy + s * 0.75 * SP), (sx + 0.95 * SP, fy + s * 1.4 * SP), (sx + 0.7 * SP, fy + s * 2.3 * SP)], 1.1);
                    }
                } else {
                    group.push((sx, from, flags));
                }
                if run.len() > 1 && k + 1 == run.len() {
                    // The beam lies level, clear of every head of the group.
                    let edge = if up { y_of(far(i32::max, i32::MIN)) + 3.4 * SP } else { y_of(far(i32::min, i32::MAX)) - 3.4 * SP };
                    let s = if up { -1.0 } else { 1.0 };
                    for &(x, from, _) in &group {
                        pen.line((x, from), (x, edge), 0.75);
                    }
                    let mut beam = |a: f64, b: f64, n: f64| {
                        let y = edge + s * n * 0.8 * SP;
                        pen.polygon(&[(a - 0.35, y), (b + 0.35, y), (b + 0.35, y + s * 0.5 * SP), (a - 0.35, y + s * 0.5 * SP)]);
                    };
                    beam(group[0].0, group[group.len() - 1].0, 0.0);
                    for (g, &(x, _, flags)) in group.iter().enumerate().filter(|(_, g)| g.2 > 1) {
                        debug_assert!(flags > 1);
                        match group.get(g + 1) {
                            Some(n) if n.2 > 1 => beam(x, n.0, 1.0),
                            _ if g > 0 && group[g - 1].2 > 1 => {}
                            _ if g > 0 => beam(x - SP, x, 1.0),
                            _ => beam(x, x + SP, 1.0),
                        }
                    }
                }
            }
        }
        i = j;
    }
}

/// Lines of text, each bold or not, as a PDF of as many pages as they need.
pub fn text_pdf(lines: &[(bool, String)]) -> Vec<u8> {
    const LINE: f64 = 14.0;
    let per = ((PAGE.1 - 2.0 * MARGIN) / LINE) as usize;
    let pages: Vec<String> = lines
        .chunks(per)
        .map(|page| {
            let mut pen = Pen(String::new());
            for (i, (bold, text)) in page.iter().enumerate() {
                pen.text((MARGIN, PAGE.1 - MARGIN - i as f64 * LINE), if *bold { 11.0 } else { 9.0 }, *bold, false, text);
            }
            pen.0
        })
        .collect();
    file(&pages)
}

/// The PDF file of `pages`' operators, with the two built-in Helvetica fonts.
fn file(pages: &[String]) -> Vec<u8> {
    let font = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>");
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {} /MediaBox [0 0 {} {}] >>", kids.join(" "), pages.len(), PAGE.0, PAGE.1),
        font("Helvetica"),
        font("Helvetica-Bold"),
    ];
    for (i, page) in pages.iter().enumerate() {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + 2 * i));
        let body = format!("1 J 1 j\n{page}");
        objects.push(format!("<< /Length {} >>\nstream\n{body}endstream", body.len()));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        let _ = write!(out, "{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let table = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for a in at {
        let _ = writeln!(out, "{a:010} 00000 n ");
    }
    let _ = write!(out, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_spelled_by_the_signature() {
        // D major: F sharp and C sharp are in the signature.
        let d: Vec<u8> = [62, 64, 66, 67, 69, 71, 73].to_vec();
        assert_eq!(key_signature(&d), 2);
        assert_eq!(spell(66, 2), (5 * 7 + 3, 1));
        // E flat major writes A sharp as B flat.
        assert_eq!(key_signature(&[63, 65, 67, 68, 70, 72, 74]), -3);
        assert_eq!(spell(70, -3), (5 * 7 + 6, -1));
        assert_eq!(spell(60, 0), (35, 0));
        assert_eq!((spell(71, -6), spell(65, 6)), ((36 + 6, -1), (35 + 2, 1)), "C flat and E sharp");
    }

    #[test]
    fn bars_have_rests_ties_and_chords() {
        let b = bars(&[(0, 4, 60), (0, 4, 64), (6, 14, 62)], 16, 2);
        let e = |at, value, keys: &[u8], tie| Event { at, value, keys: keys.to_vec(), tie };
        assert_eq!(b[0], [e(0, 4, &[60, 64], false), e(4, 6, &[], false), e(6, 2, &[62], true), e(14, 6, &[62], true)]);
        assert_eq!(b[1], [e(0, 4, &[62], false), e(4, 4, &[], false), e(8, 2, &[], false)]);
        assert_eq!(b.iter().map(|b| b.iter().map(|e| VALUES[e.value].0).sum::<u32>()).collect::<Vec<_>>(), [16, 16]);
    }

    /// A whole piece: valid PDF structure, more pages for more bars. `SCORE_SHEET_OUT` keeps the file to look at.
    #[test]
    fn a_pdf_of_the_notes() {
        assert!(pdf(&Score { ppq: 96, meter: (4, 4), ..Score::default() }).is_none());
        let mut notes = Vec::new();
        for bar in 0..60u32 {
            for (k, key) in [62u8, 66, 69, 74, 73, 71, 70, 67].into_iter().enumerate() {
                notes.push((bar * 384 + k as u32 * 48, 48, key));
            }
            if bar % 2 == 0 {
                notes.extend([(bar * 384, 500, 38), (bar * 384, 500, 45), (bar * 384 + 600, 24, 50), (bar * 384 + 624, 24, 51), (bar * 384 + 648, 48, 54)]);
            }
        }
        notes.push((60 * 384, 384, 60));
        let score = Score { notes, ppq: 96, meter: (4, 4), title: "Pattern (one)".into(), part: "Piano \u{e9}".into(), bpm: 128.0 };
        let b = pdf(&score).unwrap();
        if let Ok(p) = std::env::var("SCORE_SHEET_OUT") {
            std::fs::write(p, &b).unwrap();
        }
        let s = String::from_utf8(b).unwrap();
        assert!(s.starts_with("%PDF-1.4") && s.ends_with("%%EOF\n") && s.contains("(Pattern \\(one\\))"));
        assert!(s.matches("/Type /Page ").count() > 1);
        let table: usize = s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(s[table..].starts_with("xref"));
    }
}
