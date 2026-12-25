// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Relooper: two loops of what was just heard, started again by each transient. It opens Transporter's slots.

use std::f32::consts::FRAC_PI_4;

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_dsp::level::curve;
use os_ui::Rect;

use crate::kit::{cubic, pole, ratio, sine, wrap, Clock, Follow, Glide, Noise};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, middle, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Relooper";

const DRY: usize = 0;
const REVERSE: usize = 3;
const OCTAVE: usize = 4;
const UP: usize = 5;
const SPREAD: usize = 6;
const LENGTH: usize = 7;
const RATIO: usize = 8;
const SENSE: usize = 9;
const BOUNCE: usize = 10;
const DEAF: usize = 11;
const FLUSH: usize = 12;
const MODE: usize = 13;
const BYPASS: usize = 14;
const NOW: usize = 15;
const SURE: usize = 18;
const NOTE: usize = 19;
const EVERY: usize = 20;
const IGNORE: usize = 21;
const CLEAR: usize = 22;
const SMOOTH: usize = 23;
const SOURCE: usize = 24;
const STEREO: usize = 25;
const KEY: usize = 26;

const MODES: [&str; 4] = ["Auto", "Bouncing", "Adaptive", "Tempo"];
const SOURCES: [&str; 3] = ["Left", "Right", "Left + right"];
const STEREOS: [&str; 2] = ["Mono to stereo", "Stereo to stereo"];
const NOTES: [&str; 22] = [
    "1 bar", "1/2", "1/4", "1/8", "1/16", "1/32", "1/2 dotted", "1/4 dotted", "1/8 dotted", "1/16 dotted", "1/32 dotted",
    "1/2 triplet", "1/4 triplet", "1/8 triplet", "1/16 triplet", "1/32 triplet", "1/5", "1/10", "1/20", "1/40", "1/80", "Off",
];
/// [`NOTES`] in beats.
const BEATS: [f64; 21] = [
    4.0, 2.0, 1.0, 0.5, 0.25, 0.125, 3.0, 1.5, 0.75, 0.375, 0.1875, 4.0 / 3.0, 2.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0, 1.0 / 12.0, 0.8, 0.4,
    0.2, 0.1, 0.05,
];
/// Loop A's length over loop B's. The project holds a place from 0 to 36 and starts on 8, which has to be alike; the
/// other fractions are Lemon Studio's own.
const RATIOS: [(u8, u8); 37] = [
    (1, 4), (1, 3), (3, 8), (1, 2), (5, 8), (2, 3), (3, 4), (7, 8), (1, 1), (9, 8), (6, 5), (5, 4), (4, 3), (7, 5), (3, 2), (8, 5),
    (5, 3), (7, 4), (15, 8), (2, 1), (9, 4), (7, 3), (5, 2), (8, 3), (11, 4), (3, 1), (10, 3), (7, 2), (15, 4), (4, 1), (9, 2), (5, 1),
    (11, 2), (6, 1), (13, 2), (7, 1), (8, 1),
];

const SETTINGS: [Setting; 27] = [
    setting("dry", "Dry", 0, 12800, 12800),
    setting("level-a", "Loop A", 0, 12800, 12800),
    setting("level-b", "Loop B", 0, 12800, 12800),
    setting("reverse", "Reverse", 0, 10000, 0),
    setting("shift", "Shift", 0, 10000, 0),
    setting("up", "Down/up", 0, 10000, 5000),
    centred("spread", "Spread", 0, 1024, 512),
    setting("length", "Min length A", 20, 2000, 500),
    centred("ratio", "A/B ratio", 0, 36, 8),
    setting("sensitivity", "Sensitivity", 0, 1024, 512),
    centred("bounce", "Bouncing rate", 0, 1024, 512),
    setting("deaf", "Ignore transients", 0, 1, 0),
    setting("flush", "Flush", 0, 1, 0),
    setting("mode", "Mode", 0, 3, 0),
    setting("bypass", "Bypass", 0, 1, 0),
    setting("now-a", "Update A", 0, 1, 0),
    setting("now-b", "Update B", 0, 1, 0),
    setting("now-ab", "Update A and B", 0, 1, 0),
    setting("sure", "Deterministic", 0, 1, 0),
    setting("note", "Tempo length", 0, 20, 2),
    setting("every", "Tempo trigger", 0, 21, 21),
    setting("ignore", "Ignore", 0, 10000, 0),
    setting("clear", "Flush on stop", 0, 1, 1),
    setting("smooth", "Lookahead", 0, 1, 1),
    setting("source", "Transient source", 0, 2, 2),
    setting("stereo", "Architecture", 0, 1, 1),
    setting("key", "Sidechain input", 0, 127, 0),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "RELOOPER",
    about: "Lemon Studio's transient-driven loops",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (640, 330),
    cards: &[
        Card { x0: 8.0, x1: 168.0, y0: 28.0, y1: 146.0, heading: "LEVELS" },
        Card { x0: 176.0, x1: 440.0, y0: 28.0, y1: 146.0, heading: "LOOP" },
        Card { x0: 448.0, x1: 632.0, y0: 28.0, y1: 146.0, heading: "MODE" },
        Card { x0: 8.0, x1: 256.0, y0: 170.0, y1: 282.0, heading: "BIAS" },
        Card { x0: 264.0, x1: 440.0, y0: 170.0, y1: 282.0, heading: "UPDATE" },
        Card { x0: 448.0, x1: 632.0, y0: 170.0, y1: 282.0, heading: "INPUT" },
    ],
    controls: &[
        knob("dry", 36.0, 60.0, "DRY"),
        knob("level-a", 88.0, 60.0, "LOOP A"),
        knob("level-b", 140.0, 60.0, "LOOP B"),
        switch("bypass", 24.0, 118.0, "Bypass"),
        knob("length", 204.0, 60.0, "MIN LEN"),
        knob("ratio", 256.0, 60.0, "A/B"),
        knob("sensitivity", 308.0, 60.0, "SENS"),
        middle("spread", 360.0, 60.0, "SPREAD"),
        middle("bounce", 412.0, 60.0, "BOUNCE"),
        list("note", 184.0, 116.0, 116.0, &NOTES),
        switch("smooth", 320.0, 118.0, "Lookahead"),
        Control::Choice { id: "mode", x: 460.0, top: 44.0, names: &MODES },
        switch("deaf", 536.0, 44.0, "Deaf"),
        switch("clear", 536.0, 68.0, "Clear at stop"),
        knob("reverse", 36.0, 202.0, "REVERSE"),
        knob("shift", 92.0, 202.0, "SHIFT"),
        middle("up", 148.0, 202.0, "DOWN/UP"),
        knob("ignore", 208.0, 202.0, "IGNORE"),
        switch("sure", 24.0, 256.0, "Deterministic"),
        switch("now-a", 276.0, 180.0, "A"),
        switch("now-b", 326.0, 180.0, "B"),
        switch("now-ab", 376.0, 180.0, "A + B"),
        list("every", 276.0, 206.0, 152.0, &NOTES),
        switch("flush", 276.0, 240.0, "Flush"),
        list("source", 460.0, 180.0, 160.0, &SOURCES),
        list("stereo", 460.0, 206.0, 160.0, &STEREOS),
        knob("key", 480.0, 246.0, "KEY"),
    ],
    display: None,
    mark: Mark { x: 632.0, y: 306.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 294.0, 624.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Relooper::new(rate, v)),
    rings: true,
};

fn volume(v: i32) -> f32 {
    curve(v as f32 / 12800.0)
}
fn part(v: i32) -> f32 {
    v as f32 / 10000.0
}
fn b_ratio(v: i32) -> f32 {
    let (a, b) = RATIOS[v.clamp(0, 36) as usize];
    f32::from(a) / f32::from(b)
}
/// From -1 to 1.
fn side(v: i32) -> f32 {
    (v - 512) as f32 / 512.0
}

fn unit(k: usize) -> Unit {
    match k {
        0..=2 => Unit::Is(|v| crate::db(volume(v)), 1, " dB"),
        REVERSE | OCTAVE | UP | IGNORE => Unit::Is(|v| v as f32 / 100.0, 1, "%"),
        SPREAD | BOUNCE => Unit::Is(|v| side(v) * 100.0, 1, "%"),
        LENGTH => Unit::Is(|v| v as f32, 0, " ms"),
        RATIO => Unit::Is(b_ratio, 3, ""),
        SENSE => Unit::Is(|v| v as f32 / 10.24, 1, "%"),
        MODE => Unit::Names(&MODES),
        NOTE | EVERY => Unit::Names(&NOTES),
        SOURCE => Unit::Names(&SOURCES),
        STEREO => Unit::Names(&STEREOS),
        KEY => Unit::Is(|v| v as f32, 0, ""),
        _ => Unit::Names(&OFF_ON),
    }
}
units!(unit);

/// Where setting `k` is in the project's bytes, and whether it is a byte; `None` when the version has no such one.
fn place(b: &[u8], k: usize) -> Option<(usize, bool)> {
    let version = state::int(b, 0);
    let ints = if version <= 4 { 20 } else { 22 };
    let after = 4 + 4 * ints;
    let (at, byte, from) = match k {
        0..=21 if k < ints => (4 + 4 * k, false, 0),
        0..=21 => return None,
        CLEAR => (after, true, 0),
        SMOOTH => (after + 1, true, 4),
        SOURCE => (after + 2, false, 4),
        STEREO => (after + 6, false, 4),
        // The send's track is before it.
        _ => (after + 14, false, 8),
    };
    (version >= from && at + if byte { 1 } else { 4 } <= b.len()).then_some((at, byte))
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        if !(3..=16).contains(&state::int(b, 0)) || b.len() < 4 + 4 * 20 {
            return None;
        }
        Some((0..SETTINGS.len()).map(|k| match place(b, k) {
            Some((at, true)) => i32::from(b[at] != 0),
            Some((at, false)) => state::int(b, at),
            None => SETTINGS[k].start,
        }).collect())
    },
    write: |b, k, v| match place(b, k) {
        Some((at, true)) => b[at] = v as u8,
        Some((at, false)) => state::put(b, at, v),
        None => {}
    },
    blank: || {
        let mut b: Vec<u8> = std::iter::once(8).chain(SETTINGS[..22].iter().map(|s| s.start)).flat_map(i32::to_le_bytes).collect();
        b.extend_from_slice(&[1, 1]);
        for v in [2, 1, 0, 0] {
            b.extend_from_slice(&i32::to_le_bytes(v));
        }
        b
    },
};

/// The number of the track's input a slot's loops listen to, from 1; 0 for none.
pub fn sidechain_input(slot: &[u8]) -> usize {
    (LAYOUT.read)(slot).map_or(0, |v| v[KEY].max(0) as usize)
}

/// The frames kept: 20 seconds at 48 kHz.
const FRAMES: usize = 1 << 20;

/// A loop: the segment it plays and where in it it is, in frames.
#[derive(Clone, Copy, Default)]
struct Loop {
    /// The segment's first frame, counted as they come in.
    from: u64,
    /// Its length, and how far it was at the trigger.
    len: f32,
    first: f32,
    at: f32,
    speed: f32,
    back: bool,
    on: bool,
    /// Frames since its last update.
    age: f32,
}

struct Relooper {
    rate: f32,
    v: [i32; 27],
    clock: Clock,
    ring: [Vec<f32>; 2],
    now: u64,
    loops: [Loop; 2],
    /// What each loop played before its update, and how loud it still is.
    old: [(Loop, f32); 2],
    fast: Follow,
    slow: Follow,
    armed: bool,
    since: f32,
    /// Frames between transients, on average.
    apart: f32,
    dice: Noise,
    turn: f32,
    on: Glide,
    spread: Glide,
    levels: [Glide; 3],
    level: Follow,
}

impl Relooper {
    fn new(rate: u32, v: &[i32]) -> Relooper {
        let rate = rate as f32;
        let mut r = Relooper {
            rate,
            v: [0; 27],
            clock: Clock::default(),
            ring: [vec![0.0; FRAMES], vec![0.0; FRAMES]],
            now: 0,
            loops: Default::default(),
            old: Default::default(),
            fast: Follow::default(),
            slow: Follow::default(),
            armed: true,
            since: 0.5 * rate,
            apart: 0.5 * rate,
            dice: Noise::new(0x1c9_7a3b),
            turn: 0.0,
            on: Glide::new(1.0),
            spread: Glide::new(0.0),
            levels: [Glide::new(1.0); 3],
            level: Follow::default(),
        };
        // Buttons that are on in a project are not pressed when it opens.
        r.v[NOW..NOW + 3].copy_from_slice(&v[NOW..NOW + 3]);
        r.v[FLUSH] = v[FLUSH];
        r.set(v);
        r.on.jump();
        r.spread.jump();
        r.levels.iter_mut().for_each(Glide::jump);
        r
    }

    fn flush(&mut self) {
        self.ring.iter_mut().for_each(|r| r.fill(0.0));
        self.now = 0;
        self.loops = Default::default();
        self.old = Default::default();
        (self.fast, self.slow) = Default::default();
        self.since = 0.5 * self.rate;
        self.armed = true;
    }

    /// The least length of loop `which`, in frames.
    fn length(&self, which: usize) -> f32 {
        let a = match self.v[MODE] {
            3 => self.clock.frames(BEATS[self.v[NOTE].clamp(0, 20) as usize], self.rate) as f32,
            mode => {
                let least = self.v[LENGTH] as f32 * 0.001 * self.rate;
                match mode {
                    // Short ones follow the transients' distance; long ones grow as it shrinks.
                    2 if least < self.apart => self.apart.min(4.0 * self.rate),
                    2 => (least * (least / self.apart).min(4.0)).min(8.0 * self.rate),
                    _ => least,
                }
            }
        };
        let len = if which == 0 { a } else { a / b_ratio(self.v[RATIO]) };
        len.clamp(0.002 * self.rate, FRAMES as f32 / 4.0)
    }

    /// A number from 0 to 1: any, or always the same at the same place of the buffer.
    fn chance(&mut self, salt: u32) -> f32 {
        if self.v[SURE] != 0 {
            let place = (self.now % 960_000 / 256) as u32;
            let mut n = Noise::new(place.wrapping_mul(0x9e37_79b1) ^ salt.wrapping_mul(0x85eb_ca77));
            n.share();
            n.share()
        } else {
            self.dice.share()
        }
    }

    fn update(&mut self, which: usize, asked: bool) {
        let len = self.length(which);
        let ready = !self.loops[which].on || self.loops[which].age >= len;
        if !(asked || ready) || self.chance(1 + which as u32) < part(self.v[IGNORE]) {
            return;
        }
        let back = self.chance(3 + which as u32) < part(self.v[REVERSE]);
        let speed = if self.chance(5 + which as u32) < part(self.v[OCTAVE]) {
            if self.chance(7 + which as u32) < part(self.v[UP]) { 2.0 } else { 0.5 }
        } else {
            1.0
        };
        // Forwards at normal speed the loop starts on what is heard now. Any other one needs frames that are here
        // already: the last ones.
        let live = !back && speed == 1.0;
        let from = if live { self.now } else { self.now.saturating_sub(len as u64) };
        self.old[which] = (self.loops[which], 1.0);
        self.loops[which] = Loop { from, len, first: len, at: 0.0, speed, back, on: true, age: 0.0 };
    }

    #[inline]
    fn read(&self, l: &Loop, ramp: f32) -> [f32; 2] {
        if !l.on {
            return [0.0; 2];
        }
        let p = if l.back { l.len - 1.0 - l.at } else { l.at };
        let i = p.floor();
        let t = p - i;
        let get = |k: i64| {
            let n = l.from as i64 + i as i64 + k;
            // Not heard yet, or no longer there.
            (n >= 0 && n as u64 <= self.now && self.now - (n as u64) < FRAMES as u64 - 8).then_some(n as usize % FRAMES)
        };
        let at = [get(-1), get(0), get(1), get(2)];
        let edge = if ramp > 0.0 { (l.at.min(l.len - l.at) / (ramp * l.speed)).clamp(0.0, 1.0) } else { 1.0 };
        [0, 1].map(|c| {
            let p = at.map(|n| n.map_or(0.0, |n| self.ring[c][n]));
            edge * if t == 0.0 { p[1] } else { cubic(p, t) }
        })
    }

    fn advance(&mut self, which: usize) {
        let bounce = side(self.v[BOUNCE]);
        let bouncing = self.v[MODE] == 1;
        let least = 0.005 * self.rate;
        let l = &mut self.loops[which];
        l.at += l.speed;
        l.age += 1.0;
        if l.at >= l.len {
            l.at = (l.at - l.len).min(l.len * 0.5);
            if bouncing {
                l.len = (l.len * 2f32.powf(-bounce)).clamp(least, 4.0 * l.first.max(least));
            }
        }
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let k = pole(0.01, self.rate);
        let (quick, hold) = (pole(0.0005, self.rate), pole(0.03, self.rate));
        let (rise, fall) = (pole(0.06, self.rate), pole(0.12, self.rate));
        let over = ratio(10.0, 1.2, self.v[SENSE] as f32 / 1024.0);
        let ramp = if self.v[SMOOTH] != 0 { 0.002 * self.rate } else { 0.0 };
        let fade = 1.0 / (0.003 * self.rate);
        let step = self.clock.step(self.rate);
        let every = BEATS.get(self.v[EVERY].max(0) as usize).copied()
            .filter(|_| self.clock.playing && matches!(self.v[MODE], 1 | 3));
        for i in 0..left.len() {
            let x = [left[i], right[i]];
            let into = if self.v[STEREO] == 0 { [0.5 * (x[0] + x[1]); 2] } else { x };
            self.now += 1;
            for c in 0..2 {
                self.ring[c][self.now as usize % FRAMES] = into[c];
            }
            let heard = match key {
                Some((l, r)) => [l[i], r[i]],
                None => x,
            };
            let heard = match self.v[SOURCE] {
                0 => heard[0],
                1 => heard[1],
                _ => 0.5 * (heard[0] + heard[1]),
            };
            let (a, b) = (self.fast.next(heard, quick, hold), self.slow.next(heard, rise, fall));
            self.since += 1.0;
            if a < b * 1.1 {
                self.armed = true;
            }
            let mut struck = false;
            if self.armed && a > b * over + 0.003 && self.since > 0.03 * self.rate {
                self.armed = false;
                self.apart += (self.since.min(4.0 * self.rate) - self.apart) * 0.3;
                self.since = 0.0;
                struck = self.v[DEAF] == 0;
            }
            if let Some(every) = every {
                struck |= self.clock.beat.rem_euclid(every) < step;
            }
            if struck {
                self.update(0, false);
                self.update(1, false);
            }
            self.clock.beat += step;

            let spread = self.spread.next(k);
            self.turn = wrap(self.turn + (-spread).max(0.0) * 10.0 / self.rate);
            let pan = if spread >= 0.0 { -spread } else { sine(self.turn) };
            let levels: [f32; 3] = std::array::from_fn(|n| self.levels[n].next(k));
            let mut out = x.map(|v| v * levels[0]);
            for which in 0..2 {
                let mut y = self.read(&self.loops[which], ramp);
                if self.old[which].1 > 0.0 {
                    let (l, gain) = &mut self.old[which];
                    let (was, g) = (*l, *gain);
                    l.at = (l.at + l.speed).min(l.len);
                    *gain -= fade;
                    let z = self.read(&was, ramp);
                    y = [y[0] + z[0] * g, y[1] + z[1] * g];
                }
                self.advance(which);
                let angle = (if which == 0 { pan } else { -pan } + 1.0) * FRAC_PI_4;
                let gains = [angle.cos(), angle.sin()].map(|g| g * std::f32::consts::SQRT_2 * levels[1 + which]);
                out = [out[0] + y[0] * gains[0], out[1] + y[1] * gains[1]];
            }
            let on = self.on.next(k);
            left[i] = x[0] + (out[0] - x[0]) * on;
            right[i] = x[1] + (out[1] - x[1]) * on;
            self.level.next(left[i].abs().max(right[i].abs()).max(x[0].abs()), 1.0, k * 0.05);
        }
    }
}

impl Sound for Relooper {
    fn set(&mut self, v: &[i32]) {
        let was = self.v;
        self.v.copy_from_slice(&v[..27]);
        let pressed = |k: usize| was[k] == 0 && v[k] != 0;
        if pressed(FLUSH) {
            self.flush();
        }
        for which in 0..2 {
            if pressed(NOW + which) || pressed(NOW + 2) {
                self.update(which, true);
            }
        }
        self.on.to(if v[BYPASS] != 0 { 0.0 } else { 1.0 });
        self.spread.to(side(v[SPREAD]));
        for i in 0..3 {
            self.levels[i].to(volume(v[DRY + i]));
        }
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Relooper::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.flush();
    }

    fn is_quiet(&self) -> bool {
        self.level.0 < 1e-5
    }

    fn follow_transport(&mut self, t: &Transport) {
        let was = self.clock.playing;
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
        if was != self.clock.playing && self.v[CLEAR] != 0 {
            self.flush();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }

    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        self.run(left, right, (self.v[KEY] > 0).then_some((key_l, key_r)));
    }
}

kind!(LemonRelooper, RelooperKind, "lemon-relooper", b"LemonStudioReLop", Glitch, Delay, const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = crate::KEYED;);

#[cfg(test)]
mod tests {
    use super::*;

    /// A burst of 1 ms every `apart` frames, each another level.
    fn bursts(apart: usize) -> impl Fn(usize) -> f32 {
        move |i| if i % apart < 48 { 0.3 + 0.1 * (i / apart % 5) as f32 } else { 0.0 }
    }

    fn play(change: &[(usize, i32)], input: impl Fn(usize) -> f32, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut v = SPEC.start();
        (v[DRY], v[SMOOTH]) = (0, 0);
        change.iter().for_each(|&(k, x)| v[k] = x);
        let mut r = Relooper::new(48000, &v);
        let mut left: Vec<f32> = (0..frames).map(input).collect();
        let mut right = left.clone();
        for (l, r2) in left.chunks_mut(480).zip(right.chunks_mut(480)) {
            r.process(l, r2);
        }
        (left, right)
    }

    fn starts(x: &[f32]) -> Vec<usize> {
        (1..x.len()).filter(|&i| x[i].abs() > 0.1 && x[i.saturating_sub(200)..i].iter().all(|v| v.abs() < 0.1)).collect()
    }

    #[test]
    fn a_transient_starts_a_loop_of_the_length_and_the_ratio_shortens_b() {
        // One hit, loops of 100 ms.
        let hit = |i: usize| if (1000..1048).contains(&i) { 0.5 } else { 0.0 };
        let (a, _) = play(&[(LENGTH, 100), (2, 0)], hit, 24000);
        let s = starts(&a);
        assert!(s.len() >= 4, "{s:?}");
        assert!(s.windows(2).all(|w| (w[1] - w[0]) as i32 - 4800 < 60), "{s:?}");
        let (b, _) = play(&[(LENGTH, 100), (1, 0), (RATIO, 19)], hit, 24000);
        let s = starts(&b);
        assert!(s.windows(2).skip(1).all(|w| ((w[1] - w[0]) as i32 - 2400).abs() < 60), "{s:?}");
        // Deaf to transients there are no loops.
        assert!(play(&[(DEAF, 1)], hit, 24000).0.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_bouncing_loop_gets_shorter_and_spread_parts_the_loops() {
        let hit = |i: usize| if (1000..1048).contains(&i) { 0.5 } else { 0.0 };
        let (a, _) = play(&[(LENGTH, 200), (2, 0), (MODE, 1), (BOUNCE, 768)], hit, 48000);
        let s = starts(&a);
        let gaps: Vec<usize> = s.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.windows(2).skip(1).take(4).all(|w| w[1] < w[0]), "{gaps:?}");
        let (l, r) = play(&[(2, 0), (SPREAD, 1024)], hit, 9600);
        assert!(l.iter().any(|v| *v > 0.3) && r.iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn everything_at_once_stays_bounded() {
        for mode in 0..4 {
            let (l, _) = play(&[(MODE, mode), (REVERSE, 5000), (OCTAVE, 5000), (IGNORE, 2000), (SMOOTH, 1), (SENSE, 1024), (LENGTH, 60), (DRY, 12800)], bursts(5000), 96000);
            assert!(l.iter().all(|v| v.is_finite() && v.abs() < 8.0) && l.iter().any(|v| *v > 0.1));
        }
    }
}
