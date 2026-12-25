// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Time Bender: the last two bars played along a drawn time envelope and through a drawn volume envelope, both
//! chosen from 36 slots. It opens Gross Beat's slots.

use nih_plug::prelude::*;
use lemon_small_fx::{view, Card, Control, Mark, Setting, Sound, Spec, Stroke};
use os_dsp::resample::{read_by, Quality};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{lang, Canvas, Color, Font, Rect};

use crate::bender_slots::{self as slots, point, Slot, Walk, BEATS, DEEP, SLOTS, SYNC, TIMES};
use crate::kit::{cubic, Block, Clock, Glide};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, middle, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Time Bender";

const TIME: usize = 0;
const VOLUME: usize = 1;
const TIME_MIX: usize = 2;
const VOLUME_MIX: usize = 3;
const ATTACK: usize = 4;
const RELEASE: usize = 5;
const TENSION: usize = 6;
const HOLD: usize = 7;
const SCRATCH: usize = 8;
const DC: usize = 9;
const EARLY: usize = 10;
const FINE: usize = 11;
const SOFT: usize = 12;
const KEYS: usize = 13;

const SETTINGS: [Setting; 14] = [
    setting("time", "Time slot", 0, 35, 0),
    setting("volume", "Volume slot", 0, 35, 0),
    setting("time-mix", "Time mix", 0, 256, 256),
    setting("volume-mix", "Volume mix", 0, 256, 256),
    setting("attack", "Attack", 0, 10000, 0),
    setting("release", "Release", 0, 10000, 0),
    centred("tension", "Tension", -256, 256, 0),
    setting("hold", "Hold", 0, 1, 0),
    centred("scratch", "Scratch", 0, 131072, 65536),
    setting("remove-dc", "Remove DC offset", 0, 1, 0),
    setting("early", "Attack compensation", 0, 1, 0),
    setting("fine", "High quality", 0, 1, 1),
    setting("soft", "Click reduction", 0, 1, 1),
    setting("keys", "Slots from notes", 0, 1, 1),
];

const LEFT: f32 = 16.0;
const GRAPH: f32 = 300.0;

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "TIME BENDER",
    about: "Lemon Studio's time and volume envelopes",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: Some(blank),
    older: None,
    locate: None,
    size: (860, 562),
    cards: &[
        Card { x0: 8.0, x1: 292.0, y0: 28.0, y1: 240.0, heading: "TIME" },
        Card { x0: 8.0, x1: 292.0, y0: 264.0, y1: 476.0, heading: "VOLUME" },
        Card { x0: 300.0, x1: 740.0, y0: 28.0, y1: 240.0, heading: "TIME ENVELOPE" },
        Card { x0: 300.0, x1: 740.0, y0: 264.0, y1: 476.0, heading: "VOLUME ENVELOPE" },
        Card { x0: 748.0, x1: 852.0, y0: 28.0, y1: 240.0, heading: "TIME" },
        Card { x0: 748.0, x1: 852.0, y0: 264.0, y1: 476.0, heading: "VOLUME" },
        Card { x0: 8.0, x1: 852.0, y0: 486.0, y1: 516.0, heading: "" },
    ],
    controls: &[
        Control::Cells { id: "time", rect: Rect::new(LEFT, 36.0, 268.0, 196.0), cols: 3, name: time_name },
        Control::Cells { id: "volume", rect: Rect::new(LEFT, 272.0, 268.0, 196.0), cols: 3, name: volume_name },
        Control::Graph { id: "time envelope", rect: Rect::new(GRAPH + 8.0, 36.0, 424.0, 166.0), help: HELP, draw: draw_time, edit: edit_time },
        Control::Graph { id: "time options", rect: Rect::new(GRAPH + 8.0, 206.0, 424.0, 28.0), help: OPTIONS, draw: draw_time_options, edit: edit_time_options },
        Control::Graph { id: "volume envelope", rect: Rect::new(GRAPH + 8.0, 272.0, 424.0, 166.0), help: HELP, draw: draw_volume, edit: edit_volume },
        Control::Graph { id: "volume options", rect: Rect::new(GRAPH + 8.0, 442.0, 424.0, 28.0), help: OPTIONS, draw: draw_volume_options, edit: edit_volume_options },
        knob("time-mix", 774.0, 62.0, "MIX"),
        Control::Knob { id: "scratch", cx: 800.0, cy: 138.0, r: 28.0, caption: "SCRATCH", bipolar: true },
        switch("hold", 776.0, 206.0, "HOLD"),
        knob("volume-mix", 774.0, 298.0, "MIX"),
        middle("tension", 826.0, 298.0, "TNS"),
        knob("attack", 774.0, 368.0, "ATT"),
        knob("release", 826.0, 368.0, "REL"),
        switch("fine", 20.0, 494.0, "High quality"),
        switch("soft", 150.0, 494.0, "Click reduction"),
        switch("early", 300.0, 494.0, "Attack compensation"),
        switch("remove-dc", 470.0, 494.0, "Remove DC offset"),
        switch("keys", 620.0, 494.0, "Slots from notes"),
    ],
    display: None,
    mark: Mark { x: 852.0, y: 538.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 526.0, 844.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Bender::new(rate, v)),
    rings: false,
};

const HELP: &str = "Drag a point or bend a line; right-click adds a point, deletes one, or changes a line's shape";
const OPTIONS: &str = "Click for the next choice, right-click for the one before";

/// The seconds of the volume's rise at value `v` (its fall takes twice that).
fn rise(v: i32) -> f32 {
    (501f32.powf(v as f32 / 10000.0) - 1.0) / 1000.0
}

fn unit(k: usize) -> Unit {
    match k {
        TIME | VOLUME => Unit::Is(|v| v as f32 + 1.0, 0, ""),
        TIME_MIX | VOLUME_MIX => Unit::Is(|v| v as f32 / 2.56, 1, "%"),
        ATTACK => Unit::Is(|v| rise(v) * 1000.0, 1, " ms"),
        RELEASE => Unit::Is(|v| rise(v) * 2000.0, 1, " ms"),
        TENSION => Unit::Is(|v| v as f32 / 2.56, 1, "%"),
        SCRATCH => Unit::Is(|v| scratched(v) as f32, 2, " beats"),
        _ => Unit::Names(&OFF_ON),
    }
}
units!(unit);

/// How far the scratch wheel moves the reading place, in beats.
fn scratched(v: i32) -> f64 {
    f64::from(v - 65536) / 65536.0 * f64::from(BEATS)
}

fn blank() -> Vec<u8> {
    let start: Vec<i32> = SETTINGS.iter().map(|s| s.start).collect();
    start.iter().flat_map(|v| v.to_le_bytes()).chain(new_slot()).collect()
}

fn new_slot() -> Vec<u8> {
    let start = std::array::from_fn(|k| SETTINGS[k].start);
    slots::new_bytes(&start, [0, 0, 1, 1, 1], 1)
}

/// The option byte setting `k` is, for a state of `version`.
fn option_at(p: &slots::Places, k: usize) -> Option<usize> {
    match k {
        DC | EARLY | FINE => Some(p.options + k - DC),
        SOFT => (p.version >= 5).then_some(p.options + 4),
        _ => p.keys,
    }
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        let p = slots::places(b)?;
        let mut v: Vec<i32> = SETTINGS.iter().map(|s| s.start).collect();
        for k in 0..=SCRATCH {
            if k < SCRATCH || p.version >= 2 {
                v[k] = state::int(b, 4 + 4 * k);
            }
        }
        // Bit 0 is the button; the others are not known.
        v[HOLD] &= 1;
        for k in DC..=KEYS {
            if let Some(at) = option_at(&p, k) {
                v[k] = i32::from(b[at] != 0);
            }
        }
        Some(v)
    },
    write: |b, k, v| {
        let Some(p) = slots::places(b) else { return };
        match k {
            SCRATCH if p.version < 2 => {}
            HOLD => {
                let was = state::int(b, 4 + 4 * k);
                state::put(b, 4 + 4 * k, was & !1 | v);
            }
            0..=SCRATCH => state::put(b, 4 + 4 * k, v),
            _ => {
                if let Some(at) = option_at(&p, k) {
                    b[at] = v as u8;
                }
            }
        }
    },
    blank: new_slot,
};

// ---------------------------------------------------------------------------------------------------------------
// The envelopes' editor

fn slot_name(raw: &[u8], i: usize) -> String {
    let number = i % TIMES + 1;
    let names = slots::places(state::slot(SPEC, raw)).and_then(|p| {
        let b = &state::slot(SPEC, raw)[p.slots[i].clone()];
        Some(b.get(1..1 + usize::from(b[0]))?.iter().map(|&c| char::from(c)).collect::<String>())
    });
    match names {
        Some(n) if !n.is_empty() => format!("{number} {n}"),
        _ => number.to_string(),
    }
}
fn time_name(raw: &[u8], v: i32) -> String {
    slot_name(raw, v.clamp(0, 35) as usize)
}
fn volume_name(raw: &[u8], v: i32) -> String {
    slot_name(raw, TIMES + v.clamp(0, 35) as usize)
}

/// The number, among all the slots, of the one chosen.
fn chosen(v: &[i32], volume: bool) -> usize {
    v[usize::from(volume)].clamp(0, 35) as usize + if volume { TIMES } else { 0 }
}

fn chosen_slot(raw: &[u8], v: &[i32], volume: bool) -> Option<Slot> {
    slots::read_one(state::slot(SPEC, raw), chosen(v, volume))
}

fn with_slot(raw: &[u8], v: &[i32], volume: bool, s: &Slot) -> Option<Vec<u8>> {
    let at = 4 * SETTINGS.len();
    let edited = slots::with(&raw[at..], chosen(v, volume), s)?;
    Some(raw[..at].iter().copied().chain(edited).collect())
}

const LABEL: Font = Font::new(10).bold();

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>, volume: bool) {
    let Some(s) = chosen_slot(raw, v, volume) else { return };
    let line = |c: &mut Canvas, a: (f32, f32), b: (f32, f32), col: Color| {
        let (a, b) = (view::graph_xy(r, a), view::graph_xy(r, b));
        c.line(a.0, a.1, b.0, b.1, 1.0, col);
    };
    let beats: Vec<f32> = (0..=4).map(|i| i as f32 / 4.0).collect();
    let across: Vec<f32> = (0..=8).map(|i| i as f32 / 8.0).collect();
    view::graph_grid(c, r, &beats, if volume { &beats } else { &across });
    if !volume {
        // Playing backwards at normal speed goes down two beats a beat; under the darker line there is nothing yet in
        // a song's first bar.
        for from in [1.0, 0.75, 0.5, 0.25] {
            line(c, (0.0, from), (from.min(1.0), 0.0), plug::GRID);
        }
        line(c, (0.0, 1.0), (1.0, 0.5), plug::FAINT);
    }
    let mut w = Walk::default();
    let n = 400;
    let col = if volume { Color::rgb(0xf0a050) } else { brand::MAIN };
    let points: Vec<(f32, f32)> = (0..=n).map(|i| {
        let x = i as f32 / n as f32;
        // The end of the bar, not the start of the next.
        view::graph_xy(r, (x, w.at(&s.curve, (x * BEATS).min(BEATS - 1e-3)).clamp(0.0, 1.0)))
    }).collect();
    c.polyline(&points, 1.5, col);
    let over = mouse.and_then(|m| near(&s, m));
    for (i, x) in places(&s).into_iter().enumerate() {
        let (px, py) = view::graph_xy(r, (x.min(1.0), s.curve.points[i].level.clamp(0.0, 1.0)));
        c.fill_circle(px, py, if over == Some(i) { 5.0 } else { 3.0 }, col);
    }
}
fn draw_time(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    draw(c, r, raw, v, mouse, false);
}
fn draw_volume(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    draw(c, r, raw, v, mouse, true);
}

/// The points' places across the graph.
fn places(s: &Slot) -> Vec<f32> {
    s.curve.points.iter().scan(0.0, |x, p| {
        *x += p.dist;
        Some(*x / BEATS)
    }).collect()
}

fn near(s: &Slot, (x, y): (f32, f32)) -> Option<usize> {
    // The graph is about 2.5 times as wide as high. Of points on one another the later is the one to move.
    let d = |i: usize, px: f32| ((px - x) * 2.5).hypot(s.curve.points[i].level - y);
    places(s).into_iter().enumerate().map(|(i, px)| (i, d(i, px))).filter(|p| p.1 < 0.06).min_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|p| p.0)
}

/// The nearest place on a grid of eighths and of sixths of a beat.
fn snapped(x: f32) -> f32 {
    let (a, b) = ((x * 8.0).round() / 8.0, (x * 6.0).round() / 6.0);
    if (a - x).abs() <= (b - x).abs() { a } else { b }
}

const BEND: usize = 1 << 32;
/// The shapes a line goes through when it is right-clicked: straight, S, jump, stairs, smooth stairs, pulse, wave, the
/// two other bends and half a sine.
const SHAPES: u8 = 10;

fn edit(raw: &[u8], v: &[i32], s: &mut Stroke, volume: bool) -> Option<Vec<u8>> {
    let mut slot = chosen_slot(raw, v, volume)?;
    let at = places(&slot);
    let last = at.len() - 1;
    let x = snapped(s.to.0 * BEATS) / BEATS;
    let y = if volume { (s.to.1 * 20.0).round() / 20.0 } else { 1.0 - snapped((1.0 - s.to.1) * DEEP) / DEEP };
    let points = &mut slot.curve.points;
    if s.first {
        let hit = chosen_slot(raw, v, volume).and_then(|c| near(&c, s.to));
        let next = at.iter().position(|&p| p > s.to.0).unwrap_or(last).max(1);
        if last == 0 {
            // A single point is a level: it gets an end.
            let level = points[0].level;
            points.push(point(BEATS, level, 0, 0.0));
        }
        match (hit, s.right) {
            (Some(i), true) if i > 0 && i < last => {
                points[i + 1].dist += points[i].dist;
                points.remove(i);
            }
            (Some(_), true) => return None,
            (Some(i), false) => {
                s.held = i;
                return None;
            }
            (None, false) => {
                s.held = BEND | next;
                return None;
            }
            (None, true) => {
                let line = Walk::default().at(&chosen_slot(raw, v, volume)?.curve, s.to.0 * BEATS);
                s.held = BEND | usize::MAX >> 1;
                if (line - s.to.1).abs() < 0.05 {
                    points[next].mode = (points[next].mode + 1) % SHAPES;
                } else {
                    let from = at[next - 1];
                    let x = x.clamp(from, at.get(next).copied().unwrap_or(1.0));
                    let dist = (x - from) * BEATS;
                    points[next].dist = (points[next].dist - dist).max(0.0);
                    let mode = points[next].mode;
                    points.insert(next, point(dist, y, mode, 0.0));
                    s.held = next;
                }
            }
        }
        return with_slot(raw, v, volume, &slot);
    }
    if s.held & BEND != 0 {
        let i = s.held & (BEND - 1);
        let rises = points.get(i)?.level >= points[i - 1].level;
        let by = (s.to.1 - s.from.1) * 2.0;
        points[i].tension = (points[i].tension + if rises { by } else { -by }).clamp(-1.0, 1.0);
        return with_slot(raw, v, volume, &slot);
    }
    let i = s.held;
    points.get_mut(i)?.level = y;
    if i > 0 && i < last {
        let (from, to) = (at[i - 1], at[i + 1]);
        let x = x.clamp(from, to);
        (points[i].dist, points[i + 1].dist) = ((x - from) * BEATS, (to - x) * BEATS);
    }
    with_slot(raw, v, volume, &slot)
}
fn edit_time(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    edit(raw, v, s, false)
}
fn edit_volume(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    edit(raw, v, s, true)
}

const SYNC_NAMES: [&str; 6] = ["Off", "1/4", "1/2", "1", "2", "4"];
const HOLD_NAMES: [&str; 3] = ["Off", "Last", "Next"];

fn draw_options(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>, volume: bool) {
    let Some(s) = chosen_slot(raw, v, volume) else { return };
    let on = |b: bool| lang::t(if b { "On" } else { "Off" });
    let texts = [
        lang::tr!("Start {}", lang::t(SYNC_NAMES[usize::from(s.trigger)])),
        lang::tr!("From {}", lang::t(SYNC_NAMES[usize::from(s.position)])),
        lang::tr!("Hold {}", lang::t(HOLD_NAMES[usize::from(s.hold)])),
        lang::tr!("Link {}", on(s.link)),
        lang::tr!("Key held {}", on(s.key_held)),
        lang::tr!("Once {}", on(s.once)),
    ];
    let lh = c.line_height(LABEL);
    let w = (r.w - 2.0 * view::GRAPH_MARGIN) / 6.0;
    for (i, t) in texts.iter().enumerate() {
        let cell = Rect::new(r.x + view::GRAPH_MARGIN + i as f32 * w, r.y, w, r.h);
        let col = if mouse.is_some_and(|m| (m.0 * 6.0) as usize == i) { brand::MAIN } else { plug::DIM };
        let f = os_ui::kit::fit_translated(c, LABEL, t, w - 2.0);
        c.text_center(f, Rect::new(cell.x, (cell.cy() - lh / 2.0).round(), w, lh), col, t);
    }
}
fn draw_time_options(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    draw_options(c, r, raw, v, mouse, false);
}
fn draw_volume_options(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    draw_options(c, r, raw, v, mouse, true);
}

fn edit_options(raw: &[u8], v: &[i32], s: &mut Stroke, volume: bool) -> Option<Vec<u8>> {
    if !s.first {
        return None;
    }
    let mut slot = chosen_slot(raw, v, volume)?;
    let turn = |v: u8, n: u8| (v + if s.right { n - 1 } else { 1 }) % n;
    match (s.to.0 * 6.0) as usize {
        0 => slot.trigger = turn(slot.trigger, 6),
        1 => slot.position = turn(slot.position, 6),
        2 => slot.hold = turn(slot.hold, 3),
        3 => slot.link = !slot.link,
        4 => slot.key_held = !slot.key_held,
        _ => slot.once = !slot.once,
    }
    with_slot(raw, v, volume, &slot)
}
fn edit_time_options(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    edit_options(raw, v, s, false)
}
fn edit_volume_options(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    edit_options(raw, v, s, true)
}

// ---------------------------------------------------------------------------------------------------------------
// The sound

/// The time or the volume envelope as it plays.
#[derive(Clone, Copy, Default)]
struct Lane {
    /// The setting's slot, the one asked for (by the setting, a key, a link or the end of a slot that plays once), and
    /// the one playing.
    set: usize,
    wanted: usize,
    playing: usize,
    /// The song's beat the slot started on and the envelope's place then.
    since: f64,
    from: f64,
    key: Option<u8>,
    walk: Walk,
}

impl Lane {
    fn start(&mut self, beat: f64, slots: &[Slot], first: usize) {
        self.playing = self.wanted;
        let on = slots.get(first + self.playing).map_or(0.0, |s| SYNC[usize::from(s.position)]);
        self.since = beat;
        self.from = if on > 0.0 { beat.rem_euclid(on) } else { 0.0 };
    }

    /// Starts the slot asked for when its time has come (`step`: beats in a frame), ends one that plays once. The
    /// envelope's place in beats.
    #[inline]
    fn follow(&mut self, beat: f64, step: f64, slots: &[Slot], first: usize) -> f64 {
        if self.wanted != self.playing {
            let on = slots.get(first + self.wanted).map_or(0.0, |s| SYNC[usize::from(s.trigger)]);
            if on == 0.0 || (beat + 1e-9).rem_euclid(on) < step + 2e-9 {
                self.start(beat, slots, first);
            }
        }
        let mut place = self.from + beat - self.since;
        if place >= f64::from(BEATS) && self.playing != 0 && slots.get(first + self.playing).is_some_and(|s| s.once) {
            self.wanted = 0;
            self.start(beat, slots, first);
            place = self.from;
        }
        place.rem_euclid(f64::from(BEATS))
    }
}

struct Bender {
    rate: f32,
    v: [i32; 14],
    slots: Vec<Slot>,
    clock: Clock,
    lanes: [Lane; 2],
    /// The last bars, and the frames of them heard since the song started.
    ring: [Vec<f32>; 2],
    at: usize,
    heard: usize,
    /// The delay in frames, the one the fading head reads at, and how much of it is left.
    delay: f64,
    old: f64,
    fade: f32,
    /// Hold is on since this many frames; the bar it repeats is read a bar back.
    held: Option<usize>,
    scratch: Glide,
    gain: f32,
    mixes: [Glide; 2],
    dc: [Block; 2],
}

/// The slowest song whose two bars fit, in seconds for all of them.
const ROOM: f32 = 17.0;

impl Bender {
    fn new(rate: u32, v: &[i32]) -> Bender {
        let rate = rate as f32;
        let ring = vec![0.0; ((ROOM * rate) as usize).next_power_of_two()];
        let mut b = Bender {
            rate,
            v: [0; 14],
            slots: Vec::new(),
            clock: Clock::default(),
            lanes: [Lane::default(); 2],
            ring: [ring.clone(), ring],
            at: 0,
            heard: 0,
            delay: 0.0,
            old: 0.0,
            fade: 0.0,
            held: None,
            scratch: Glide::new(0.0),
            gain: 1.0,
            mixes: [Glide::new(1.0); 2],
            dc: [Block::default(); 2],
        };
        b.set(v);
        b.settle();
        b
    }

    fn settle(&mut self) {
        self.scratch.jump();
        self.mixes.iter_mut().for_each(Glide::jump);
    }

    /// Asks for slot `n` of a lane, and for the other lane's if the slot is linked.
    fn ask(&mut self, lane: usize, n: usize) {
        self.lanes[lane].wanted = n;
        if self.slots.get(lane * TIMES + n).is_some_and(|s| s.link) {
            self.lanes[1 - lane].wanted = n;
        }
    }

    #[inline]
    fn read(&self, back: f64, speed: f64) -> [f32; 2] {
        // Nothing was heard yet.
        if back > self.heard as f64 {
            return [0.0; 2];
        }
        let mask = self.ring[0].len() - 1;
        let get = |n: usize| self.at.wrapping_sub(n) & mask;
        let whole = back.round();
        if (back - whole).abs() < 1e-6 && (speed - 1.0).abs() < 1e-6 {
            let i = get(whole as usize);
            return [self.ring[0][i], self.ring[1][i]];
        }
        const HALF: usize = 64;
        if self.v[FINE] != 0 && back > (HALF as f64 + 2.0) * speed.max(1.0) {
            // The frames around the place, oldest first.
            let reach = (HALF as f64 * speed.max(1.0)).ceil() as usize + 1;
            let first = back.floor() as usize + reach;
            let pos = first as f64 - back;
            let (l, r) = read_by(2 * reach, pos, speed.max(0.01), Quality::Sinc(64), |i| {
                let i = get(first - i);
                (self.ring[0][i], self.ring[1][i])
            });
            return [l, r];
        }
        let back = back.max(1.0);
        let i = back as usize;
        let t = (back - i as f64) as f32;
        [0, 1].map(|c| cubic([get(i - 1), get(i), get(i + 1), get(i + 2)].map(|k| self.ring[c][k]), t))
    }
}

impl Sound for Bender {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(&v[..14]);
        for lane in 0..2 {
            let n = self.v[lane].clamp(0, 35) as usize;
            if self.lanes[lane].set != n {
                self.lanes[lane].set = n;
                self.ask(lane, n);
            }
        }
        self.mixes[0].to(self.v[TIME_MIX] as f32 / 256.0);
        self.mixes[1].to(self.v[VOLUME_MIX] as f32 / 256.0);
        self.scratch.to(scratched(self.v[SCRATCH]) as f32);
    }

    fn set_state(&mut self, raw: &[u8]) {
        if let Some(s) = slots::read_all(state::slot(SPEC, raw)) {
            debug_assert_eq!(s.len(), SLOTS);
            self.slots = s;
            self.lanes.iter_mut().for_each(|l| l.walk = Walk::default());
            for lane in 0..2 {
                let n = self.lanes[lane].set;
                if self.lanes[lane].wanted == n {
                    self.ask(lane, n);
                }
            }
        }
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let (v, slots, lanes) = (self.v, std::mem::take(&mut self.slots), self.lanes);
            *self = Bender::new(rate, &v);
            (self.slots, self.lanes) = (slots, lanes);
        }
    }

    fn reset(&mut self) {
        self.ring.iter_mut().for_each(|r| r.fill(0.0));
        (self.heard, self.held, self.fade, self.gain) = (0, None, 0.0, 1.0);
        self.clock.playing = false;
        self.dc = Default::default();
        self.settle();
    }

    fn follow_transport(&mut self, t: &Transport) {
        let was = self.clock.playing;
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
        if self.clock.playing && !was {
            // Nothing from before the song started is in it.
            self.heard = 0;
            self.held = None;
        }
        if self.clock.jumped {
            for lane in 0..2 {
                self.lanes[lane].start(self.clock.beat, &self.slots, lane * TIMES);
            }
        }
    }

    fn key(&mut self, note: u8, velocity: Option<f32>) {
        // As the manual gives them: the volume slots from C2, the time slots from C5 (notes 24 and 60).
        let (lane, n) = match note {
            24..60 => (1, usize::from(note - 24)),
            60..96 => (0, usize::from(note - 60)),
            _ => return,
        };
        if self.v[KEYS] == 0 {
            return;
        }
        match velocity {
            Some(_) => {
                self.lanes[lane].key = Some(note);
                self.ask(lane, n);
            }
            None if self.lanes[lane].key == Some(note) => {
                self.lanes[lane].key = None;
                if self.slots.get(lane * TIMES + n).is_some_and(|s| s.key_held) {
                    self.ask(lane, self.lanes[lane].set);
                }
            }
            None => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.clock.playing || self.slots.len() != SLOTS {
            return;
        }
        let slots = std::mem::take(&mut self.slots);
        let step = self.clock.step(self.rate);
        let beat_frames = 1.0 / step;
        let most = (self.ring[0].len() - 512) as f64;
        let bar = ((f64::from(BEATS) * beat_frames).round() as usize).min(most as usize);
        let up = 1.0 / (rise(self.v[ATTACK]) * self.rate).max(1.0);
        let down = 1.0 / (2.0 * rise(self.v[RELEASE]) * self.rate).max(1.0);
        let early = if self.v[EARLY] != 0 { f64::from(rise(self.v[ATTACK]) * self.rate) * step } else { 0.0 };
        let bend = 4f32.powf(-self.v[TENSION] as f32 / 256.0);
        let glide = crate::kit::pole(0.005, self.rate);
        let fading = 1.0 / (0.004 * self.rate);
        let mask = self.ring[0].len() - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let beat = self.clock.beat;
            let place = [0, 1].map(|k| self.lanes[k].follow(beat, step, &slots, k * TIMES));
            // Hold: from a bar on (or at once, for the last bar) the buffer takes its own bar again.
            let hold = slots[self.lanes[0].playing].hold;
            self.held = match (self.v[HOLD] != 0 && hold != 0, self.held) {
                (false, _) => None,
                (true, n) => Some(n.map_or(0, |n| n + 1)),
            };
            let again = self.held.is_some_and(|n| hold == 1 || n >= bar);
            let now = if again { [0, 1].map(|c| self.ring[c][(self.at + 1).wrapping_sub(bar) & mask]) } else { [*l, *r] };
            self.at = (self.at + 1) & mask;
            for c in 0..2 {
                self.ring[c][self.at] = now[c];
            }
            self.heard = (self.heard + 1).min(most as usize);

            let curve = &slots[self.lanes[0].playing].curve;
            let level = self.lanes[0].walk.at(curve, (place[0] + early).rem_euclid(f64::from(BEATS)) as f32);
            let late = f64::from(DEEP * (1.0 - level.clamp(0.0, 1.0)) - self.scratch.next(glide)).max(0.0);
            // Frames are counted back from the one just heard; a jump is a change no playing speed makes.
            let delay = (late * beat_frames).min(most);
            let mut change = delay - self.delay;
            if change.abs() < 1e-3 {
                change = 0.0;
            }
            if change.abs() > 40.0 {
                (self.old, self.fade) = (self.delay, if self.v[SOFT] != 0 { 1.0 } else { 0.0 });
                change = 0.0;
            }
            self.delay = delay;
            let mut wet = self.read(if change == 0.0 { delay.round() } else { delay }, (1.0 - change).abs());
            if self.fade > 0.0 {
                let old = self.read(self.old.round(), 1.0);
                for c in 0..2 {
                    wet[c] += (old[c] - wet[c]) * self.fade;
                }
                self.fade -= fading;
            }
            if self.v[DC] != 0 {
                for c in 0..2 {
                    wet[c] = self.dc[c].next(wet[c], self.rate);
                }
            }

            let level = self.lanes[1].walk.at(&slots[TIMES + self.lanes[1].playing].curve, place[1] as f32);
            let to = level.clamp(0.0, 1.0).powf(bend);
            self.gain += (to - self.gain).clamp(-down, up);
            let mix = self.mixes[0].next(glide);
            let gain = 1.0 + (self.gain - 1.0) * self.mixes[1].next(glide);
            *l = (now[0] + (wet[0] - now[0]) * mix) * gain;
            *r = (now[1] + (wet[1] - now[1]) * mix) * gain;
            self.clock.beat += step;
        }
        self.slots = slots;
    }
}

kind!(LemonTimeBender, TimeBenderKind, "lemon-time-bender", b"LemonStudioTmBnd", Glitch, Modulation, const MIDI_INPUT: MidiConfig = MidiConfig::Basic;);

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    /// A song at 120 beats a minute from its start through slots `time` and `volume`: the input is each frame's number,
    /// so the output tells which frame is heard.
    fn play(change: impl Fn(&mut [i32], &mut Vec<Slot>), seconds: usize) -> Vec<f32> {
        let mut raw = blank();
        let mut v: Vec<i32> = SETTINGS.iter().map(|s| s.start).collect();
        v[SOFT] = 0;
        let mut all = slots::read_all(state::slot(SPEC, &raw)).unwrap();
        change(&mut v, &mut all);
        for (i, s) in all.iter().enumerate() {
            let at = 4 * SETTINGS.len();
            let edited = slots::with(&raw[at..], i, s).unwrap();
            raw.truncate(at);
            raw.extend(edited);
        }
        let mut b = Bender::new(RATE, &v);
        b.set_state(&raw);
        let mut out = Vec::new();
        for block in 0..seconds * RATE as usize / 480 {
            let mut l: Vec<f32> = (0..480).map(|i| (block * 480 + i) as f32).collect();
            let mut r = l.clone();
            b.clock.follow(true, Some(block as f64 * 0.02), Some(120.0));
            if block == 0 {
                b.lanes.iter_mut().zip([0, TIMES]).for_each(|(lane, first)| lane.start(0.0, &b.slots, first));
            }
            b.process(&mut l, &mut r);
            out.extend(l);
        }
        out
    }

    #[test]
    fn as_it_is_changes_nothing_and_repeats_read_back() {
        let out = play(|_, _| {}, 2);
        assert!(out.iter().enumerate().all(|(i, &x)| x == i as f32));
        // Repeats of one beat: the second half second plays the first again.
        let out = play(|v, _| v[TIME] = 2, 2);
        for (at, from) in [(100, 100), (24_100, 100), (60_000, 12_000), (90_000, 18_000)] {
            assert!((out[at] - from as f32).abs() < 1.0, "{at}: {}", out[at]);
        }
    }

    #[test]
    fn half_speed_and_backwards() {
        let out = play(|v, _| v[TIME] = 14, 2);
        assert!((out[48_000] - 24_000.0).abs() < 4.0, "{}", out[48_000]);
        let out = play(|v, _| v[TIME] = 22, 4);
        // The third second plays the second one backwards.
        assert!((out[96_000 + 12_000] - (96_000.0 - 12_000.0)).abs() < 4.0, "{}", out[108_000]);
    }

    #[test]
    fn a_gate_a_new_slot_on_the_bar_and_a_held_bar() {
        let out = play(|v, _| v[VOLUME] = 2, 1);
        assert!(out[6_000] == 6_000.0 && out[18_000] == 0.0 && out[30_000] == 30_000.0);
        // Hold (Last) after the first bar: nothing new is heard. At the very start there is no bar yet.
        let out = play(|v, s| { v[HOLD] = 1; s[0].hold = 2 }, 6);
        assert!(out[90_000] == 90_000.0 && out[96_000 + 5] == 5.0 && out[192_000 + 7] == 7.0, "{} {}", out[96_005], out[192_007]);
        // Once: after its bar the first slot follows.
        let out = play(|v, s| { v[VOLUME] = 35; s[TIMES + 35].once = true }, 3);
        assert!(out[90_000] == 0.0 && out[100_000] > 0.0);
    }

    #[test]
    fn keys_choose_slots_and_a_held_one_goes_back() {
        let mut b = Bender::new(RATE, &SETTINGS.iter().map(|s| s.start).collect::<Vec<_>>());
        b.set_state(&blank());
        b.key(65, Some(1.0));
        b.key(26, Some(1.0));
        assert_eq!((b.lanes[0].wanted, b.lanes[1].wanted), (5, 2));
        b.key(65, None);
        assert_eq!(b.lanes[0].wanted, 5);
        b.slots[5].key_held = true;
        b.key(65, Some(1.0));
        b.key(65, None);
        assert_eq!(b.lanes[0].wanted, 0);
        // It starts on the next bar.
        let mut lane = Lane { wanted: 3, ..Lane::default() };
        lane.follow(1.5, 0.001, &b.slots, 0);
        assert_eq!(lane.playing, 0);
        lane.follow(4.0, 0.001, &b.slots, 0);
        assert_eq!(lane.playing, 3);
    }

    #[test]
    fn the_envelope_is_edited_with_the_mouse() {
        let v: Vec<i32> = SETTINGS.iter().map(|s| s.start).collect();
        let stroke = |raw: &[u8], right: bool, path: &[(f32, f32)]| {
            let mut s = Stroke { from: path[0], to: path[0], first: true, right, held: usize::MAX, ..Default::default() };
            let mut raw = raw.to_vec();
            for &p in path {
                s.to = p;
                raw = edit(&raw, &v, &mut s, false).unwrap_or(raw);
                (s.first, s.from) = (false, p);
            }
            raw
        };
        let raw = stroke(&blank(), true, &[(0.5, 0.5)]);
        let s = chosen_slot(&raw, &v, false).unwrap();
        assert_eq!((places(&s), s.curve.points[1].level), (vec![0.0, 0.5, 1.0], 0.5));
        let raw = stroke(&raw, false, &[(0.5, 0.5), (0.25, 0.75)]);
        assert_eq!(places(&chosen_slot(&raw, &v, false).unwrap()), [0.0, 0.25, 1.0]);
        let raw = stroke(&raw, true, &[(0.25, 0.75)]);
        assert_eq!(places(&chosen_slot(&raw, &v, false).unwrap()), [0.0, 1.0]);
        // The line right-clicked: its next shape.
        let raw = stroke(&raw, true, &[(0.5, 1.0)]);
        assert_eq!(chosen_slot(&raw, &v, false).unwrap().curve.points[1].mode, 1);
    }
}
