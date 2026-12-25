// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Vintage Chorus: a delay line for each side, swept in opposite directions, as the chorus of an early eighties
//! synthesizer has it. It opens Vintage Chorus's slots.
//!
//! The rates and delays of the fixed modes are the Juno-60's as measured by its owners and published: I 0.513 Hz and II
//! 0.863 Hz from 1.66 to 5.35 ms, both 9.75 Hz from 3.22 to 3.56 ms in mono.

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_ui::Rect;

use crate::kit::{from_db, pole, sine, triangle, wrap, Clock, Follow, Glide, Line, Noise, Pole};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Vintage Chorus";

const MODE: usize = 0;
const BOTH: usize = 1;
const SPEED: usize = 2;
const WAVE: usize = 3;
const PHASE: usize = 4;
const TIME: [usize; 2] = [5, 6];
const MIX: usize = 7;
const MONO: usize = 8;
const INVERT: usize = 9;
const FEED: usize = 10;
const HIGH: usize = 11;
const GAIN: usize = 12;
const NOISE: usize = 13;
const GATE: usize = 14;
const SYNC: usize = 15;
const START: usize = 16;

const FULL: i32 = 6000;
/// The speed knob's end.
const FASTEST: i32 = 245_760;
const MODES: [&str; 3] = ["I", "II", "Edit"];
const WAVES: [&str; 2] = ["Triangle", "Sine"];

const SETTINGS: [Setting; 17] = [
    setting("mode", "Mode", 0, 2, 0),
    setting("both", "I + II", 0, 1, 0),
    setting("speed", "Speed", 1, FASTEST, 55_670),
    setting("wave", "LFO type", 0, 1, 0),
    setting("phase", "Left/right phase", 0, FULL, 3000),
    setting("time1", "Time 1", 0, FULL, 894),
    setting("time2", "Time 2", 0, FULL, 3153),
    setting("mix", "Mix", 0, FULL, 3000),
    setting("mono", "Mono input", 0, 1, 0),
    setting("invert", "Invert wet", 0, 1, 0),
    setting("feedback", "Feedback", 0, FULL, 0),
    setting("high-pass", "High pass", 0, FULL, 0),
    centred("gain", "Gain", 0, FULL, 0),
    setting("noise", "Noise", 0, FULL, 0),
    setting("gate", "Noise gate", 0, 1, 0),
    setting("sync", "Tempo sync", 0, 1, 0),
    setting("start", "Start phase", 0, FULL, 0),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "VINTAGE CHORUS",
    about: "Lemon Studio's early eighties chorus",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (560, 280),
    cards: &[
        Card { x0: 8.0, x1: 100.0, y0: 28.0, y1: 234.0, heading: "MODE" },
        Card { x0: 108.0, x1: 256.0, y0: 28.0, y1: 234.0, heading: "DELAYS" },
        Card { x0: 264.0, x1: 404.0, y0: 28.0, y1: 234.0, heading: "MODULATION" },
        Card { x0: 412.0, x1: 552.0, y0: 28.0, y1: 234.0, heading: "LEVELS" },
    ],
    controls: &[
        Control::Choice { id: "mode", x: 24.0, top: 44.0, names: &MODES },
        switch("both", 24.0, 108.0, "I + II"),
        knob("time1", 146.0, 64.0, "TIME 1"),
        knob("time2", 218.0, 64.0, "TIME 2"),
        knob("feedback", 146.0, 144.0, "FEEDBACK"),
        knob("high-pass", 218.0, 144.0, "H PASS"),
        knob("speed", 298.0, 64.0, "SPEED"),
        knob("phase", 370.0, 64.0, "L/R PHASE"),
        knob("start", 298.0, 144.0, "START"),
        list("wave", 330.0, 134.0, 68.0, &WAVES),
        switch("sync", 276.0, 204.0, "Tempo sync"),
        knob("mix", 440.0, 64.0, "MIX"),
        knob("gain", 484.0, 64.0, "GAIN"),
        knob("noise", 528.0, 64.0, "NOISE"),
        switch("mono", 428.0, 124.0, "Mono input"),
        switch("invert", 428.0, 148.0, "Invert wet"),
        switch("gate", 428.0, 172.0, "Noise gate"),
    ],
    display: None,
    mark: Mark { x: 552.0, y: 256.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 244.0, 544.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Chorus::new(rate, v)),
    rings: true,
};

fn share(v: i32) -> f32 {
    v as f32 / FULL as f32
}
/// The LFO's cycles in a second. Synced to the tempo it takes them as at 120 beats a minute.
fn hz(v: i32) -> f32 {
    10.0 * (v as f32 / FASTEST as f32).powi(2)
}
fn ms(v: i32) -> f32 {
    0.2 + 9.8 * share(v)
}
fn cut(v: i32) -> f32 {
    10.0 + 160.0 * share(v).powi(2)
}

fn unit(k: usize) -> Unit {
    match k {
        MODE => Unit::Names(&MODES),
        WAVE => Unit::Names(&WAVES),
        SPEED => Unit::Is(hz, 3, " Hz"),
        PHASE | START => Unit::Is(|v| share(v) * 360.0, 0, "°"),
        5 | 6 => Unit::Is(ms, 2, " ms"),
        MIX | NOISE => Unit::Is(|v| share(v) * 100.0, 1, "%"),
        FEED => Unit::Is(|v| share(v) * 63.0, 1, "%"),
        HIGH => Unit::Hz(cut),
        GAIN => Unit::Is(|v| share(v) * 12.0, 1, " dB"),
        _ => Unit::Names(&OFF_ON),
    }
}
units!(unit);

pub const LAYOUT: Layout = Layout {
    read: |b| (state::int(b, 0) == 1).then(|| state::ints(b, 4, 17)).flatten(),
    write: |b, k, v| state::put(b, 4 + 4 * k, v),
    blank: || std::iter::once(1).chain(SETTINGS.iter().map(|s| s.start)).flat_map(i32::to_le_bytes).collect(),
};

/// How the lines are swept.
#[derive(Clone, Copy, PartialEq)]
struct Sweep {
    hz: f32,
    ms: [f32; 2],
    phase: f32,
    sine: bool,
}

struct Chorus {
    rate: f32,
    v: [i32; 17],
    clock: Clock,
    phase: f32,
    lines: [Line; 2],
    /// The low passes before and after a line, and the high pass of the wet sound.
    tone: [[Pole; 3]; 2],
    fed: [f32; 2],
    mix: Glide,
    gain: Glide,
    feed: Glide,
    times: [Glide; 2],
    noise: Noise,
    level: Follow,
    open: f32,
    quiet: usize,
}

impl Chorus {
    fn new(rate: u32, v: &[i32]) -> Chorus {
        let rate = rate as f32;
        let line = Line::new((0.012 * rate) as usize);
        let mut c = Chorus {
            rate,
            v: [0; 17],
            clock: Clock::default(),
            phase: 0.0,
            lines: [line.clone(), line],
            tone: Default::default(),
            fed: [0.0; 2],
            mix: Glide::new(0.5),
            gain: Glide::new(1.0),
            feed: Glide::new(0.0),
            times: [Glide::new(2.0); 2],
            noise: Noise::new(0x2f6e_2b1),
            level: Follow::default(),
            open: 0.0,
            quiet: 0,
        };
        c.set(v);
        c.reset();
        c
    }

    fn sweep(&self) -> Sweep {
        let fixed = |hz, a, b, phase| Sweep { hz, ms: [a, b], phase, sine: false };
        match (self.v[MODE], self.v[BOTH]) {
            (0 | 1, 1) => Sweep { sine: true, ..fixed(9.75, 3.22, 3.56, 0.0) },
            (0, _) => fixed(0.513, 1.66, 5.35, 0.5),
            (1, _) => fixed(0.863, 1.66, 5.35, 0.5),
            _ => Sweep { hz: hz(self.v[SPEED]), ms: TIME.map(|k| ms(self.v[k])), phase: share(self.v[PHASE]), sine: self.v[WAVE] != 0 },
        }
    }
}

impl Sound for Chorus {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(&v[..17]);
        self.mix.to(share(self.v[MIX]));
        self.gain.to(from_db(12.0 * share(self.v[GAIN])));
        self.feed.to(0.63 * share(self.v[FEED]));
        let s = self.sweep();
        self.times[0].to(s.ms[0]);
        self.times[1].to(s.ms[1]);
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Chorus::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.tone = Default::default();
        self.fed = [0.0; 2];
        self.phase = share(self.v[START]);
        for g in [&mut self.mix, &mut self.gain, &mut self.feed].into_iter().chain(&mut self.times) {
            g.jump();
        }
    }

    fn is_quiet(&self) -> bool {
        self.quiet > (0.5 * self.rate) as usize && (self.v[NOISE] == 0 || self.v[GATE] != 0 && self.open < 1e-4)
    }

    fn follow_transport(&mut self, t: &Transport) {
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
        if self.v[MODE] == 2 && self.v[SYNC] != 0 && self.clock.jumped {
            let cycles = self.clock.beat * f64::from(self.sweep().hz) / 2.0;
            self.phase = share(self.v[START]) + cycles.rem_euclid(1.0) as f32;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let s = self.sweep();
        let synced = self.v[MODE] == 2 && self.v[SYNC] != 0;
        let by = s.hz * if synced { self.clock.bpm as f32 / 120.0 } else { 1.0 } / self.rate;
        let k = pole(0.01, self.rate);
        // The bucket brigade's filters, and what the wet sound loses at the bottom.
        let (dull, cut) = (Pole::share(9000.0, self.rate), Pole::share(cut(self.v[HIGH]), self.rate));
        let (up, down) = (pole(0.002, self.rate), pole(0.1, self.rate));
        let opening = pole(0.05, self.rate);
        let hiss = 0.02 * share(self.v[NOISE]).powi(2);
        let sign = if self.v[INVERT] != 0 { -1.0 } else { 1.0 };
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let dry = [*l, *r];
            let into = if self.v[MONO] != 0 { [0.5 * (dry[0] + dry[1]); 2] } else { dry };
            let heard = self.level.next(dry[0].abs().max(dry[1].abs()), up, down) > 0.0003;
            self.quiet = if heard { 0 } else { self.quiet + 1 };
            let gate = if self.v[GATE] == 0 || heard { 1.0 } else { 0.0 };
            self.open += (gate - self.open) * opening;
            self.phase = wrap(self.phase + by);
            let (mix, gain, feed) = (self.mix.next(k), self.gain.next(k), self.feed.next(k));
            let times = [self.times[0].next(k), self.times[1].next(k)];
            let mut out = [0.0; 2];
            for c in 0..2 {
                let p = self.phase + c as f32 * s.phase;
                let wave = 0.5 + 0.5 * if s.sine { sine(p) } else { triangle(p) };
                let d = (times[0] + (times[1] - times[0]) * wave) * 0.001 * self.rate;
                let [before, after, bottom] = &mut self.tone[c];
                let x = before.low(into[c] + feed * self.fed[c], dull);
                // The line's transistors round loud sounds off a little.
                self.lines[c].push(x - x * x * x / 12.0 * f32::from(x.abs() < 2.0));
                let y = after.low(self.lines[c].read(d), dull) + self.noise.next() * hiss * (0.6 + 0.4 * wave);
                self.fed[c] = y.clamp(-4.0, 4.0);
                let y = bottom.high(y, cut);
                out[c] = (dry[c] + (sign * y - dry[c]) * mix) * gain * self.open;
            }
            [*l, *r] = out;
        }
    }
}

kind!(LemonVintageChorus, VintageChorusKind, "lemon-vintage-chorus", b"LemonStudioVtgCh", Chorus, Modulation);
