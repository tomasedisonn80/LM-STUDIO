// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Super Chorus: four or eight swept delay lines panned about, with feedback. It opens Hyper Chorus's slots.

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_ui::Rect;

use crate::kit::{pole, ratio, sine, wrap, Follow, Glide, Line, Pole};
use crate::state::{self, Layout};
use crate::{kind, knob, setting, units, Unit};

pub const NAME: &str = "Lemon Super Chorus";

const DELAY: usize = 0;
const FEED: usize = 1;
const RATE: usize = 2;
const DEPTH: usize = 3;
const MOVE: usize = 4;
const MOVE_RATE: usize = 5;
const LINES: usize = 6;
const LOW: usize = 7;
const HIGH: usize = 8;
const MIX: usize = 9;
const SPREAD: usize = 10;

const COUNTS: [&str; 2] = ["4", "8"];

const SETTINGS: [Setting; 11] = [
    setting("delay", "Delay", 0, 1000, 300),
    setting("feedback", "Feedback", 0, 1000, 0),
    setting("rate", "Mod rate", 0, 1000, 350),
    setting("depth", "Modulation", 0, 1000, 400),
    setting("move", "Movement", 0, 1000, 300),
    setting("move-rate", "Movement rate", 0, 1000, 300),
    setting("lines", "Delay lines", 0, 1, 0),
    setting("low-pass", "Low pass", 7140, 22000, 22000),
    setting("high-pass", "High pass", 120, 10900, 120),
    setting("mix", "Mix", 0, 1000, 500),
    setting("spread", "LFO phase difference", 0, 1000, 1000),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "SUPER CHORUS",
    about: "Lemon Studio's dense chorus",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (600, 334),
    cards: &[
        Card { x0: 8.0, x1: 200.0, y0: 28.0, y1: 210.0, heading: "DELAY / FEEDBACK" },
        Card { x0: 208.0, x1: 392.0, y0: 28.0, y1: 210.0, heading: "MODULATION / RATE" },
        Card { x0: 400.0, x1: 592.0, y0: 28.0, y1: 210.0, heading: "MOVEMENT / RATE" },
        Card { x0: 8.0, x1: 592.0, y0: 218.0, y1: 288.0, heading: "" },
    ],
    controls: &[
        Control::Pad { id: "pad1", x: "delay", y: "feedback", rect: Rect::new(16.0, 36.0, 176.0, 166.0), off: None },
        Control::Pad { id: "pad2", x: "depth", y: "rate", rect: Rect::new(216.0, 36.0, 168.0, 166.0), off: None },
        Control::Pad { id: "pad3", x: "move", y: "move-rate", rect: Rect::new(408.0, 36.0, 176.0, 166.0), off: None },
        knob("delay", 34.0, 244.0, "DELAY"),
        knob("feedback", 84.0, 244.0, "FEED"),
        knob("depth", 134.0, 244.0, "MOD"),
        knob("rate", 184.0, 244.0, "RATE"),
        knob("move", 234.0, 244.0, "MOVE"),
        knob("move-rate", 284.0, 244.0, "M RATE"),
        knob("spread", 334.0, 244.0, "PHASE"),
        knob("high-pass", 384.0, 244.0, "H PASS"),
        knob("low-pass", 434.0, 244.0, "L PASS"),
        knob("mix", 484.0, 244.0, "MIX"),
        Control::Choice { id: "lines", x: 530.0, top: 236.0, names: &["4 lines", "8 lines"] },
    ],
    display: None,
    mark: Mark { x: 592.0, y: 310.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 298.0, 584.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Dense::new(rate, v)),
    rings: true,
};

fn part(v: i32) -> f32 {
    v as f32 / 1000.0
}
fn ms(v: i32) -> f32 {
    ratio(0.5, 40.0, part(v))
}
fn hz(v: i32) -> f32 {
    ratio(0.05, 12.0, part(v))
}
fn moves(v: i32) -> f32 {
    ratio(0.02, 8.0, part(v))
}

fn unit(k: usize) -> Unit {
    match k {
        DELAY => Unit::Is(ms, 2, " ms"),
        RATE => Unit::Is(hz, 3, " Hz"),
        MOVE_RATE => Unit::Is(moves, 3, " Hz"),
        LINES => Unit::Names(&COUNTS),
        LOW | HIGH => Unit::Hz(|v| v as f32),
        SPREAD => Unit::Is(|v| part(v) * 360.0, 0, "°"),
        _ => Unit::Is(|v| part(v) * 100.0, 1, "%"),
    }
}
units!(unit);

pub const LAYOUT: Layout = Layout {
    // The four bytes before the settings are a version whose numbers are not known.
    read: |b| state::ints(b, 4, 11).filter(|v| v.iter().zip(&SETTINGS).all(|(v, s)| (s.range.0..=s.range.1).contains(v))),
    write: |b, k, v| state::put(b, 4 + 4 * k, v),
    blank: || std::iter::once(1).chain(SETTINGS.iter().map(|s| s.start)).flat_map(i32::to_le_bytes).collect(),
};

struct Dense {
    rate: f32,
    v: [i32; 11],
    lines: [Line; 2],
    phase: f32,
    turn: f32,
    fed: [f32; 2],
    tone: [[Pole; 4]; 2],
    glides: [Glide; 6],
    level: Follow,
}

impl Dense {
    fn new(rate: u32, v: &[i32]) -> Dense {
        let rate = rate as f32;
        let line = Line::new((0.12 * rate) as usize);
        let mut d = Dense {
            rate,
            v: [0; 11],
            lines: [line.clone(), line],
            phase: 0.0,
            turn: 0.0,
            fed: [0.0; 2],
            tone: Default::default(),
            glides: [Glide::new(0.0); 6],
            level: Follow::default(),
        };
        d.set(v);
        d.reset();
        d
    }
}

impl Sound for Dense {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(&v[..11]);
        let to = [ms(v[DELAY]), 0.95 * part(v[FEED]), part(v[DEPTH]), part(v[MOVE]), part(v[MIX]), part(v[SPREAD])];
        self.glides.iter_mut().zip(to).for_each(|(g, v)| g.to(v));
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Dense::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.tone = Default::default();
        self.fed = [0.0; 2];
        (self.phase, self.turn) = (0.0, 0.0);
        self.glides.iter_mut().for_each(Glide::jump);
    }

    fn is_quiet(&self) -> bool {
        self.level.0 < 1e-5
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = if self.v[LINES] != 0 { 8 } else { 4 };
        let rate_hz = hz(self.v[RATE]);
        let (by, turn) = (rate_hz / self.rate, moves(self.v[MOVE_RATE]) / self.rate);
        let k = pole(0.02, self.rate);
        let (low, high) = (Pole::share(self.v[LOW] as f32, self.rate), Pole::share(self.v[HIGH] as f32, self.rate));
        let (open, cut) = (self.v[LOW] >= SETTINGS[LOW].range.1, self.v[HIGH] > SETTINGS[HIGH].range.0);
        let down = pole(0.2, self.rate);
        // The sweep that detunes by a semitone and a half at full depth, whatever the rate, up to 12 ms.
        let deepest = (0.09 / (std::f32::consts::TAU * rate_hz) * 1000.0).min(12.0);
        let gain = 1.0 / (n as f32 / 2.0).sqrt();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let dry = [*l, *r];
            let [delay, feed, depth, motion, mix, spread] = std::array::from_fn(|i| self.glides[i].next(k));
            self.phase = wrap(self.phase + by);
            self.turn = wrap(self.turn + turn);
            for c in 0..2 {
                self.lines[c].push(dry[c] + feed * self.fed[c]);
            }
            let mut wet = [0.0; 2];
            for i in 0..n {
                let at = i as f32 / n as f32;
                let sweep = depth * deepest * (0.5 + 0.5 * sine(self.phase + at * spread));
                let d = (delay * (1.0 + 0.35 * at) + sweep) * 0.001 * self.rate;
                let y = self.lines[i % 2].read(1.0 + d);
                // Each line keeps to its input's side and wanders from there.
                let place = if i % 2 == 0 { -0.8 } else { 0.8 };
                let pan = place * (1.0 - motion) + motion * sine(self.turn + at);
                let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                wet[0] += y * angle.cos();
                wet[1] += y * angle.sin();
            }
            for c in 0..2 {
                let y = wet[c] * gain;
                // Every line at once stays under what went in, so the feedback dies away.
                self.fed[c] = (wet[c] * 1.4 / n as f32).clamp(-4.0, 4.0);
                let [a, b, e, f] = &mut self.tone[c];
                let y = if open { y } else { b.low(a.low(y, low), low) };
                wet[c] = if cut { f.high(e.high(y, high), high) } else { y };
            }
            self.level.next(self.fed[0].abs().max(self.fed[1].abs()).max(dry[0].abs()).max(dry[1].abs()), 1.0, down);
            *l = dry[0] + (wet[0] - dry[0]) * mix;
            *r = dry[1] + (wet[1] - dry[1]) * mix;
        }
    }
}

kind!(LemonSuperChorus, SuperChorusKind, "lemon-super-chorus", b"LemonStudioSupCh", Chorus, Modulation);
