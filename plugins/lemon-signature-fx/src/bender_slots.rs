// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Time Bender's 36 time and 36 volume slots: how a project slot stores them, and the ones a new instance has,
//! which are Lemon Studio's own.
//!
//! The bytes: a version (its number in the upper half when there is anything there), nine ints (eight before version
//! 2), the editor's page, the options' bytes, the slots, and from version 9 on a byte for the keys. A slot is a length
//! byte and its name, three ints (when it starts, where it starts, what Hold does), three bytes (linked, while the key
//! is held, once) and its envelope, which `os_dsp::curve` reads.

use std::ops::Range;

use os_dsp::curve::{Curve, Point, MAP};
use os_dsp::num::Reader;

pub const TIMES: usize = 36;
pub const SLOTS: usize = 2 * TIMES;
/// An envelope's length in beats, and the delay in beats its bottom stands for.
pub const BEATS: f32 = 4.0;
pub const DEEP: f32 = 8.0;

/// The choices for a slot's start and for the place in the envelope it starts on, in beats; 0 is off.
pub const SYNC: [f64; 6] = [0.0, 0.25, 0.5, 1.0, 2.0, 4.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    /// Places in [`SYNC`].
    pub trigger: u8,
    pub position: u8,
    /// What the Hold button does: 0 nothing, 1 repeats the last bar, 2 the next one.
    pub hold: u8,
    pub link: bool,
    pub key_held: bool,
    pub once: bool,
    pub curve: Curve,
}

pub struct Places {
    pub version: u32,
    /// Where the options' bytes start.
    pub options: usize,
    pub slots: Vec<Range<usize>>,
    /// The byte for the keys, if the version has it.
    pub keys: Option<usize>,
}

fn read_slot(r: &mut Reader) -> Option<Slot> {
    let n = r.u8()?;
    let name = r.bytes(usize::from(n))?.iter().map(|&b| char::from(b)).collect();
    let trigger = r.i32()?;
    let position = r.i32()?;
    let hold = r.i32()?;
    let flags = [r.u8()?, r.u8()?, r.u8()?];
    let near = |v: i32, n: i32| (0..n).contains(&v).then_some(v as u8);
    let (trigger, position, hold) = (near(trigger, 6)?, near(position, 6)?, near(hold, 3)?);
    if flags.iter().any(|&f| f > 1 && f != 0xff) {
        return None;
    }
    let curve = Curve::read(r, MAP).filter(|c| !c.coef.is_empty() || c.points.len() < 10_000)?;
    let mut curve = curve;
    curve.keep_love_philter();
    let [link, key_held, once] = flags.map(|f| f != 0);
    Some(Slot { name, trigger, position, hold, link, key_held, once, curve })
}

fn slots_at(b: &[u8], start: usize) -> Option<Vec<Range<usize>>> {
    let mut at = start;
    (0..SLOTS).map(|_| {
        let rest = b.get(at..)?;
        // The envelope's kind follows the fixed fields; without it these are other bytes.
        let kind = at + 16 + usize::from(*rest.first()?);
        if b.get(kind..kind + 4)? != MAP.to_le_bytes() {
            return None;
        }
        let mut r = Reader::new(rest);
        read_slot(&mut r)?;
        let from = at;
        at = b.len() - r.left();
        Some(from..at)
    }).collect()
}

pub fn places(b: &[u8]) -> Option<Places> {
    let v = u32::from_le_bytes(b.get(..4)?.try_into().ok()?);
    let version = if v >= 0x10000 { v >> 16 } else { v };
    let options = 4 + 4 * if version < 2 { 8 } else { 9 } + 4;
    let count = match version {
        0..=2 => 3,
        3 | 4 => 4,
        _ => 5,
    };
    let slots = slots_at(b, options + count).or_else(|| (36..96).find_map(|at| slots_at(b, at)))?;
    let end = slots.last()?.end;
    Some(Places { version, options, slots, keys: (version >= 9 && b.len() > end).then_some(end) })
}

/// Every slot of readable bytes.
pub fn read_all(b: &[u8]) -> Option<Vec<Slot>> {
    places(b)?.slots.into_iter().map(|r| read_slot(&mut Reader::new(&b[r]))).collect()
}

pub fn read_one(b: &[u8], i: usize) -> Option<Slot> {
    read_slot(&mut Reader::new(&b[places(b)?.slots.get(i)?.clone()]))
}

fn write_slot(s: &Slot, w: &mut Vec<u8>) {
    let name: Vec<u8> = s.name.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).take(255).collect();
    w.push(name.len() as u8);
    w.extend_from_slice(&name);
    for v in [s.trigger, s.position, s.hold] {
        w.extend_from_slice(&i32::from(v).to_le_bytes());
    }
    w.extend_from_slice(&[s.link, s.key_held, s.once].map(u8::from));
    s.curve.write(w);
}

/// The bytes with slot `i` replaced; the others stay as they are.
pub fn with(b: &[u8], i: usize, s: &Slot) -> Option<Vec<u8>> {
    let place = places(b)?.slots.get(i)?.clone();
    let mut w = b[..place.start].to_vec();
    write_slot(s, &mut w);
    w.extend_from_slice(&b[place.end..]);
    Some(w)
}

pub fn point(dist: f32, level: f32, mode: u8, tension: f32) -> Point {
    Point { dist, level, tension, mode, step: 0 }
}

const LINE: u8 = 0;
const JUMP: u8 = 2;

/// Draws an envelope of beats against levels.
#[derive(Default)]
struct Draw(Vec<Point>, f32);

impl Draw {
    fn to(&mut self, x: f32, y: f32, mode: u8) {
        self.0.push(point((x - self.1).max(0.0), y.clamp(0.0, 1.0), mode, 0.0));
        self.1 = x;
    }
    /// A jump to `y` at `x`.
    fn jump(&mut self, x: f32, y: f32) {
        self.to(x, y, if self.0.is_empty() { LINE } else { JUMP });
    }
    fn done(mut self) -> Curve {
        if self.1 < BEATS {
            let last = self.0.last().map_or(1.0, |p| p.level);
            self.to(BEATS, last, LINE);
        }
        let mut c = Curve::default_of(MAP);
        c.points = self.0;
        c.keep_love_philter();
        c
    }
}

/// The level a delay in beats has.
fn late(beats: f32) -> f32 {
    1.0 - beats / DEEP
}

/// `each(d, x, i)` for every `every` beats of the bar.
fn over(every: f32, mut each: impl FnMut(&mut Draw, f32, usize)) -> Curve {
    let mut d = Draw::default();
    for i in 0..(BEATS / every).round() as usize {
        each(&mut d, i as f32 * every, i);
    }
    d.done()
}

/// The first `step` beats of every `group`, again and again.
fn repeat(step: f32, group: f32) -> Curve {
    let n = (group / step).round() as usize;
    over(step, |d, x, i| d.jump(x, late((i % n) as f32 * step)))
}

/// Every `group` beats at a constant speed, from as late as it has to start to stay in the past.
fn speed(group: f32, by: f32) -> Curve {
    let (from, to) = if by > 1.0 { ((by - 1.0) * group, 0.0) } else { (0.0, (1.0 - by) * group) };
    over(group, |d, x, _| {
        d.jump(x, late(from));
        d.to(x + group, late(to), LINE);
    })
}

/// The speed falls to nothing over each `group`, or rises from it.
fn brake(group: f32, up: bool) -> Curve {
    over(group, |d, x, _| {
        for k in 0..=12 {
            let t = k as f32 / 12.0;
            let y = if up { group / 2.0 * (1.0 - (1.0 - t).powi(2)) } else { group / 2.0 * t * t };
            if k == 0 { d.jump(x, late(y)) } else { d.to(x + t * group, late(y), LINE) }
        }
    })
}

/// The record moved back and forth by `depth` beats, `times` in each `group`.
fn scratch(group: f32, times: usize, depth: f32) -> Curve {
    over(group, |d, x, _| {
        d.jump(x, 1.0);
        for k in 1..=2 * times {
            d.to(x + group * k as f32 / (2 * times) as f32, late(if k % 2 == 1 { depth } else { 0.0 }), 9);
        }
    })
}

/// The bar as it is up to `from`, then `rest` moved there.
fn ending(from: f32, rest: &[(f32, f32, u8)]) -> Curve {
    let mut d = Draw::default();
    d.jump(0.0, 1.0);
    for (i, &(x, y, mode)) in rest.iter().enumerate() {
        d.to(from + x, late(y), if i == 0 { JUMP } else { mode });
    }
    d.done()
}

fn flat(y: f32) -> Curve {
    let mut d = Draw::default();
    d.jump(0.0, y);
    d.done()
}

/// Sounds for `open` of every `every` beats.
fn gate(every: f32, open: f32) -> Curve {
    over(every, |d, x, _| {
        d.jump(x, 1.0);
        d.jump(x + every * open, 0.0);
    })
}

/// Sixteen steps, `x` sounding and `-` accented lower.
fn steps(pattern: &str) -> Curve {
    let p = pattern.as_bytes();
    over(0.25, |d, x, i| {
        d.jump(x, match p[i] {
            b'x' => 1.0,
            b'-' => 0.5,
            _ => 0.0,
        });
    })
}

/// Every `group` beats from one level to another with a bend.
fn sweep(group: f32, from: f32, to: f32, tension: f32) -> Curve {
    over(group, |d, x, _| {
        d.jump(x, from);
        d.0.push(point(group, to, LINE, tension));
        d.1 = x + group;
    })
}

fn wave(group: f32, low: f32) -> Curve {
    over(group, |d, x, _| {
        d.jump(x, 1.0);
        d.to(x + group / 2.0, low, 9);
        d.to(x + group, 1.0, 9);
    })
}

fn factory() -> Vec<Slot> {
    let time: [(&str, Curve); TIMES] = [
        ("As it is", flat(1.0)),
        ("Repeat 2", repeat(2.0, 4.0)),
        ("Repeat 1", repeat(1.0, 4.0)),
        ("Repeat 1/2", repeat(0.5, 4.0)),
        ("Repeat 1/4", repeat(0.25, 4.0)),
        ("Repeat 1/8", repeat(0.125, 4.0)),
        ("Pairs 1", repeat(1.0, 2.0)),
        ("Pairs 1/2", repeat(0.5, 1.0)),
        ("Pairs 1/4", repeat(0.25, 0.5)),
        ("Fours 1/2", repeat(0.5, 2.0)),
        ("Fours 1/4", repeat(0.25, 1.0)),
        ("Fours 1/8", repeat(0.125, 0.5)),
        ("Triplets", repeat(1.0 / 3.0, 1.0)),
        ("Sextuplets", repeat(1.0 / 6.0, 1.0)),
        ("Half speed 4", speed(4.0, 0.5)),
        ("Half speed 2", speed(2.0, 0.5)),
        ("Half speed 1", speed(1.0, 0.5)),
        ("Half speed 1/2", speed(0.5, 0.5)),
        ("Double 4", speed(4.0, 2.0)),
        ("Double 2", speed(2.0, 2.0)),
        ("Double 1", speed(1.0, 2.0)),
        ("Backwards 4", speed(4.0, -1.0)),
        ("Backwards 2", speed(2.0, -1.0)),
        ("Backwards 1", speed(1.0, -1.0)),
        ("Backwards 1/2", speed(0.5, -1.0)),
        ("Brake 4", brake(4.0, false)),
        ("Brake 2", brake(2.0, false)),
        ("Spin up 2", brake(2.0, true)),
        ("Scratch slow", scratch(2.0, 1, 0.5)),
        ("Scratch fast", scratch(1.0, 2, 0.25)),
        ("Wobble", scratch(4.0, 4, 0.03)),
        ("Last beat back", ending(3.0, &[(0.0, 0.0, JUMP), (1.0, 2.0, LINE)])),
        ("Last beat stop", ending(3.0, &[(0.0, 0.0, JUMP), (0.5, 0.125, LINE), (1.0, 0.5, LINE)])),
        ("Fill", ending(3.0, &[(0.0, 0.0, JUMP), (0.25, 0.25, JUMP), (0.5, 0.5, JUMP), (0.625, 0.625, JUMP), (0.75, 0.75, JUMP), (0.875, 0.875, JUMP)])),
        ("A beat late", flat(late(1.0))),
        ("A bar late", flat(late(4.0))),
    ];
    let volume: [(&str, Curve); TIMES] = [
        ("Full", flat(1.0)),
        ("Gate 2", gate(2.0, 0.5)),
        ("Gate 1", gate(1.0, 0.5)),
        ("Gate 1/2", gate(0.5, 0.5)),
        ("Gate 1/4", gate(0.25, 0.5)),
        ("Gate 1/8", gate(0.125, 0.5)),
        ("Short 1", gate(1.0, 0.25)),
        ("Short 1/2", gate(0.5, 0.25)),
        ("Long 1", gate(1.0, 0.75)),
        ("Long 1/2", gate(0.5, 0.75)),
        ("Triplets", gate(1.0 / 3.0, 0.5)),
        ("Sextuplets", gate(1.0 / 6.0, 0.5)),
        ("Trance 1", steps("x.xx.xx.x.xx.xx.")),
        ("Trance 2", steps("x.x.xx.xx.x.xx.x")),
        ("Trance 3", steps("xx.xx.x.xx.xx.x.")),
        ("Trance 4", steps("x-.x-.x-x-.x-.x-")),
        ("Trance 5", steps("x--.x--.x--.x.x.")),
        ("Trance 6", steps("x.-.x.-.x.-.x-x-")),
        ("Offbeat", steps("..xx..xx..xx..xx")),
        ("Three three two", steps("x..x..x.x..x..x.")),
        ("Pump 1", sweep(1.0, 0.0, 1.0, -0.4)),
        ("Pump 1/2", sweep(0.5, 0.0, 1.0, -0.4)),
        ("Pump 2", sweep(2.0, 0.0, 1.0, -0.4)),
        ("Pump soft", sweep(1.0, 0.4, 1.0, -0.2)),
        ("Fade in 4", sweep(4.0, 0.0, 1.0, 0.0)),
        ("Fade in 2", sweep(2.0, 0.0, 1.0, 0.0)),
        ("Fade out 4", sweep(4.0, 1.0, 0.0, 0.0)),
        ("Fade out 2", sweep(2.0, 1.0, 0.0, 0.0)),
        ("Pluck 1", sweep(1.0, 1.0, 0.0, -0.4)),
        ("Pluck 1/2", sweep(0.5, 1.0, 0.0, -0.4)),
        ("Pluck 1/4", sweep(0.25, 1.0, 0.0, -0.4)),
        ("Tremolo 1", wave(1.0, 0.2)),
        ("Tremolo 1/2", wave(0.5, 0.2)),
        ("Tremolo 1/4", wave(0.25, 0.2)),
        ("Last beat off", steps("xxxxxxxxxxxx....")),
        ("Silence", flat(0.0)),
    ];
    let slot = |(name, curve): (&str, Curve)| Slot { name: name.into(), trigger: 5, position: 5, hold: 1, link: false, key_held: false, once: false, curve };
    time.into_iter().chain(volume).map(slot).collect()
}

/// The bytes of a slot with `ints` and Lemon Studio's envelopes.
pub fn new_bytes(ints: &[i32; 9], options: [u8; 5], keys: u8) -> Vec<u8> {
    let mut w = (9u32 << 16).to_le_bytes().to_vec();
    for v in ints.iter().chain(&[0]) {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(&options);
    for s in factory() {
        write_slot(&s, &mut w);
    }
    w.push(keys);
    w
}

/// An envelope read along, remembering where it was.
#[derive(Clone, Copy, Default)]
pub struct Walk {
    i: usize,
    from: f32,
}

impl Walk {
    /// The level at `x` beats.
    #[inline]
    pub fn at(&mut self, c: &Curve, x: f32) -> f32 {
        if x < self.from || self.i >= c.points.len() {
            *self = Walk::default();
        }
        while let Some(p) = c.points.get(self.i) {
            if x < self.from + p.dist {
                let before = if self.i == 0 { p.level } else { c.points[self.i - 1].level };
                return before + (p.level - before) * c.progress(self.i, f64::from((x - self.from) / p.dist));
            }
            self.from += p.dist;
            self.i += 1;
        }
        let last = c.points.last().map_or(1.0, |p| p.level);
        *self = Walk::default();
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_read_back_and_an_edit_leaves_the_others() {
        let b = new_bytes(&[0; 9], [1, 0, 1, 1, 1], 1);
        let p = places(&b).unwrap();
        assert_eq!((p.version, p.slots.len(), p.keys), (9, SLOTS, Some(b.len() - 1)));
        let all = read_all(&b).unwrap();
        assert_eq!(all, factory());
        let mut s = all[3].clone();
        s.name = "Mine".into();
        s.curve.points.truncate(3);
        s.curve.prepare();
        let c = with(&b, 3, &s).unwrap();
        let after = read_all(&c).unwrap();
        assert_eq!(after[3], s);
        assert_eq!((&after[..3], &after[4..]), (&all[..3], &all[4..]));
        // An older one: no page of its own for the scratch, three options, no byte for the keys.
        let mut old = 1u32.to_le_bytes().to_vec();
        old.extend_from_slice(&[0; 4 * 9 + 3]);
        old.extend_from_slice(&b[p.slots[0].start..p.slots[71].end]);
        assert_eq!(read_all(&old).unwrap(), all);
        assert!(places(&b[..b.len() - 200]).is_none() && places(b"").is_none());
    }

    #[test]
    fn a_walk_steps_and_slopes() {
        let c = repeat(1.0, 4.0);
        let mut w = Walk::default();
        for (x, late) in [(0.0, 0.0), (0.9, 0.0), (1.0, 1.0), (2.5, 2.0), (3.9, 3.0), (0.5, 0.0), (4.0, 3.0)] {
            assert!((w.at(&c, x) - super::late(late)).abs() < 1e-6, "{x}");
        }
        let c = speed(2.0, 0.5);
        for (x, late) in [(1.0, 0.5), (1.999, 1.0), (2.0, 0.0), (3.0, 0.5)] {
            assert!((w.at(&c, x) - super::late(late)).abs() < 1e-3, "{x}");
        }
    }
}
