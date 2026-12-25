// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Performance FX: twelve effects, one at a time, played with a pad. It opens Effector's slots.

use std::f32::consts::FRAC_PI_4;

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_ui::Rect;

use crate::kit::{mix, pole, ratio, sine, wrap, Clock, Glide, Line, Pole, Room, Svf, Tune, Turn};
use crate::shapes::{vowel, Crush, Glides};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, middle, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Performance FX";

const EFFECT: usize = 0;
const BYPASS: usize = 1;
const MIX: usize = 2;
const X: usize = 3;
const Y: usize = 4;
const RATE: usize = 5;
const TEMPO: usize = 6;
const X_MOD: usize = 7;
const Y_MOD: usize = 8;
const SHAPE: usize = 9;
const INPUT: usize = 10;
const OUTPUT: usize = 11;

const EFFECTS: [&str; 12] = ["Distort", "Lo-fi", "Flanger", "Phaser", "Filter", "Delay", "Reverb", "Stereo", "Trans", "Grain", "Vox", "Ring"];
const RATES: [&str; 9] = ["1/8", "1/4", "3/8", "1/2", "3/4", "1", "2", "4", "8"];
/// Beats a cycle.
const BEATS: [f32; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];
const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];

const SETTINGS: [Setting; 12] = [
    setting("effect", "Effect", 0, 11, 4),
    setting("bypass", "Bypass", 0, 1, 0),
    setting("mix", "Dry/wet", 0, 256, 256),
    setting("x", "X", 0, 256, 128),
    setting("y", "Y", 0, 256, 64),
    setting("rate", "Beats per cycle", 0, 8, 5),
    setting("tempo", "Tempo multiplier", 0, 256, 0),
    centred("x-mod", "X modulation", 0, 256, 128),
    centred("y-mod", "Y modulation", 0, 256, 128),
    setting("shape", "LFO shape", 0, 2, 0),
    centred("input", "Input gain", 0, 256, 128),
    centred("output", "Output gain", 0, 256, 128),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "PERFORMANCE FX",
    about: "Lemon Studio's effects for a pad",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (520, 430),
    cards: &[
        Card { x0: 8.0, x1: 116.0, y0: 28.0, y1: 296.0, heading: "LEVELS" },
        Card { x0: 124.0, x1: 396.0, y0: 28.0, y1: 296.0, heading: "X / Y" },
        Card { x0: 404.0, x1: 512.0, y0: 28.0, y1: 296.0, heading: "LFO" },
        Card { x0: 8.0, x1: 512.0, y0: 320.0, y1: 384.0, heading: "EFFECT" },
    ],
    controls: &[
        knob("input", 36.0, 60.0, "IN"),
        knob("output", 88.0, 60.0, "OUT"),
        knob("x", 36.0, 130.0, "X"),
        knob("y", 88.0, 130.0, "Y"),
        knob("mix", 62.0, 200.0, "MIX"),
        switch("bypass", 32.0, 260.0, "Bypass"),
        Control::Pad { id: "pad", x: "x", y: "y", rect: Rect::new(132.0, 36.0, 256.0, 252.0), off: Some("bypass") },
        list("rate", 416.0, 40.0, 84.0, &RATES),
        list("shape", 416.0, 66.0, 84.0, &SHAPES),
        knob("tempo", 458.0, 118.0, "TEMPO"),
        middle("x-mod", 432.0, 190.0, "X MOD"),
        middle("y-mod", 484.0, 190.0, "Y MOD"),
        Control::Cells { id: "effect", rect: Rect::new(16.0, 326.0, 488.0, 52.0), cols: 6, name: |_, v| crate::name_of(&EFFECTS, v) },
    ],
    display: None,
    mark: Mark { x: 512.0, y: 406.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 394.0, 504.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Performer::new(rate, v)),
    rings: true,
};

fn part(v: i32) -> f32 {
    v as f32 / 256.0
}
/// Unity in the middle, 12 dB more at the end.
fn gain(v: i32) -> f32 {
    (v as f32 / 128.0).powi(2)
}
fn faster(v: i32) -> f32 {
    ratio(1.0, 8.0, part(v))
}

fn unit(k: usize) -> Unit {
    match k {
        EFFECT => Unit::Names(&EFFECTS),
        BYPASS => Unit::Names(&OFF_ON),
        RATE => Unit::Names(&RATES),
        SHAPE => Unit::Names(&SHAPES),
        TEMPO => Unit::Is(faster, 2, "x"),
        X_MOD | Y_MOD => Unit::Is(|v| (part(v) - 0.5) * 200.0, 1, "%"),
        INPUT | OUTPUT => Unit::Is(|v| crate::db(gain(v)), 1, " dB"),
        _ => Unit::Is(|v| part(v) * 100.0, 1, "%"),
    }
}
units!(unit);

/// The project's bytes end on the twelve settings, each a float from 0 to 1.
pub const LAYOUT: Layout = Layout {
    read: |b| {
        if b.get(..4)? != b"SSLF" || b.len() < 12 + 48 {
            return None;
        }
        (0..12).map(|k| Some(state::from_share(state::float(b, b.len() - 48 + 4 * k)?, SETTINGS[k].range.1))).collect()
    },
    write: |b, k, v| {
        let at = b.len() - 48 + 4 * k;
        state::put_float(b, at, state::to_share(v, SETTINGS[k].range.1));
    },
    blank: || {
        let mut b = b"SSLF".to_vec();
        b.extend_from_slice(&52i32.to_le_bytes());
        b.extend_from_slice(b"10XF");
        b.extend(SETTINGS.iter().flat_map(|s| state::to_share(s.start, s.range.1).to_le_bytes()));
        b
    },
};

struct Performer {
    rate: f32,
    v: [i32; 12],
    clock: Clock,
    phase: f32,
    slow: f32,
    lines: [Line; 2],
    fed: [f32; 2],
    poles: [[Pole; 2]; 2],
    svfs: [[Svf; 3]; 2],
    turns: [[Turn; 8]; 2],
    crush: Crush,
    room: Room,
    delay: Glide,
    level: f32,
    /// Frames into the grain.
    grain: usize,
    ring: f32,
    glides: Glides<5>,
    on: Glide,
    quiet: usize,
}

impl Performer {
    fn new(rate: u32, v: &[i32]) -> Performer {
        let rate = rate as f32;
        let line = Line::new((8.0 * rate) as usize);
        let mut p = Performer {
            rate,
            v: [0; 12],
            clock: Clock::default(),
            phase: 0.0,
            slow: 0.0,
            lines: [line.clone(), line],
            fed: [0.0; 2],
            poles: Default::default(),
            svfs: Default::default(),
            turns: Default::default(),
            crush: Crush::default(),
            room: Room::new(rate),
            delay: Glide::new(1.0),
            level: 1.0,
            grain: 0,
            ring: 0.0,
            glides: Glides::new([0.0; 5]),
            on: Glide::new(1.0),
            quiet: 0,
        };
        p.set(v);
        p.reset();
        p
    }

    /// Cycles of the LFO in a beat.
    fn cycles(&self) -> f32 {
        faster(self.v[TEMPO]) / BEATS[self.v[RATE].clamp(0, 8) as usize]
    }
}

impl Sound for Performer {
    fn set(&mut self, v: &[i32]) {
        let was = self.v[EFFECT];
        self.v.copy_from_slice(&v[..12]);
        if was != self.v[EFFECT] {
            // What the last effect left in the delays is not this one's.
            self.lines.iter_mut().for_each(Line::clear);
            self.fed = [0.0; 2];
            self.room.clear();
            (self.poles, self.svfs, self.turns) = Default::default();
            (self.grain, self.level) = (0, 1.0);
        }
        self.glides.to([part(v[X]), part(v[Y]), part(v[MIX]), gain(v[INPUT]), gain(v[OUTPUT])]);
        self.on.to(if v[BYPASS] != 0 { 0.0 } else { 1.0 });
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Performer::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.room.clear();
        (self.poles, self.svfs, self.turns) = Default::default();
        self.fed = [0.0; 2];
        self.glides.jump();
        self.on.jump();
        (self.grain, self.level, self.phase) = (0, 1.0, 0.0);
    }

    fn is_quiet(&self) -> bool {
        self.quiet as f32 > 4.0 * self.rate
    }

    fn follow_transport(&mut self, t: &Transport) {
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
        if self.clock.jumped {
            self.phase = (self.clock.beat * f64::from(self.cycles())).rem_euclid(1.0) as f32;
            self.grain = 0;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let rate = self.rate;
        let k = pole(0.01, rate);
        let cycles = self.cycles();
        let by = cycles * self.clock.step(rate) as f32;
        let beat = self.clock.frames(1.0, rate) as f32;
        let (xm, ym) = (2.0 * part(self.v[X_MOD]) - 1.0, 2.0 * part(self.v[Y_MOD]) - 1.0);
        let effect = self.v[EFFECT];
        self.delay.to((beat / cycles).clamp(64.0, 7.9 * rate));
        if self.delay.now <= 1.0 {
            self.delay.jump();
        }
        let size = (beat / cycles).clamp(64.0, 1.9 * rate) as usize;
        let mut tunes = [Tune::new(1000.0, 1.0, rate); 3];
        let (mut cut, mut turn, mut drive) = (1.0, 0.0, 1.0);
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let [x, y, blend, g_in, g_out] = self.glides.next(k);
            self.phase = wrap(self.phase + by);
            self.slow = wrap(self.slow + 0.25 / rate);
            let lfo = match self.v[SHAPE] {
                0 => sine(self.phase),
                1 => 1.0 - 2.0 * self.phase,
                _ => if self.phase < 0.5 { 1.0 } else { -1.0 },
            };
            let (x, y) = ((x + 0.5 * xm * lfo).clamp(0.0, 1.0), (y + 0.5 * ym * lfo).clamp(0.0, 1.0));
            let into = [*l * g_in, *r * g_in];
            // Coefficients follow the pad 3000 times a second.
            if i % 16 == 0 {
                match effect {
                    0 => (drive, cut) = (ratio(1.0, 100.0, x), Pole::share(ratio(500.0, 20000.0, y), rate)),
                    3 => turn = Turn::at(ratio(200.0, 6000.0, 0.5 + 0.5 * x * sine(self.slow)), rate),
                    4 => {
                        let hz = if x < 0.5 { ratio(60.0, 20000.0, 2.0 * x) } else { ratio(20.0, 10000.0, 2.0 * x - 1.0) };
                        tunes[0] = Tune::new(hz, ratio(1.4, 0.06, y), rate);
                    }
                    5 => cut = Pole::share(ratio(20000.0, 400.0, y), rate),
                    7 => cut = Pole::share(ratio(20000.0, 1500.0, y * (2.0 * x - 1.0).abs()), rate),
                    10 => tunes = vowel(x, ratio(1.6, 0.6, y)).map(|f| Tune::new(f, 0.1, rate)),
                    _ => {}
                }
            }
            let wet: [f32; 2] = match effect {
                0 => [0, 1].map(|c| self.poles[c][0].low((into[c] * drive).tanh(), cut)),
                1 => self.crush.next(into, ratio(1.0, 50.0, y) * rate / 48000.0, 16.0 - 14.0 * x),
                2 => [0, 1].map(|c| {
                    self.lines[c].push(into[c] + 0.95 * y * self.fed[c]);
                    let d = (0.3 + 6.0 * x * (0.5 + 0.5 * sine(self.slow + 0.1 * c as f32))) * 0.001 * rate;
                    self.fed[c] = self.lines[c].read(1.0 + d);
                    0.7 * (into[c] + self.fed[c])
                }),
                3 => [0, 1].map(|c| {
                    let mut v = into[c] + 0.9 * y * self.fed[c];
                    self.turns[c].iter_mut().for_each(|t| v = t.next(v, turn));
                    self.fed[c] = v;
                    0.7 * (into[c] + v)
                }),
                4 => [0, 1].map(|c| {
                    let (low, _, high) = self.svfs[c][0].next(into[c], tunes[0]);
                    if x < 0.5 { low } else { high }
                }),
                5 => {
                    let d = self.delay.next(k * 0.1);
                    [0, 1].map(|c| {
                        let y = self.lines[c].read(d);
                        self.lines[c].push(into[c] + 0.95 * x * self.poles[c][0].low(y, cut));
                        into[c] + y
                    })
                }
                6 => {
                    let w = self.room.next(into, x, 0.3);
                    [0, 1].map(|c| mix(into[c], 3.0 * w[c], y))
                }
                7 => {
                    // The far ear hears later and duller, as much as Y says; without it the pan is one of levels.
                    let pan = 2.0 * x - 1.0;
                    let angle = (pan + 1.0) * FRAC_PI_4;
                    let gains = [angle.cos() * std::f32::consts::SQRT_2, angle.sin() * std::f32::consts::SQRT_2];
                    [0, 1].map(|c| {
                        self.lines[c].push(into[c]);
                        let far = (if c == 0 { pan } else { -pan }).max(0.0);
                        let late = self.lines[c].linear(0.0007 * rate * far * y);
                        let ear = if far > 0.0 { self.poles[c][0].low(late, cut) } else { late };
                        ear * mix(gains[c].min(1.4), gains[c].max(0.35), y)
                    })
                }
                8 => {
                    // Open for the first half of the cycle, then falling to the drop level over the release.
                    let to = if self.phase < 0.5 { 1.0 } else { 1.0 - y };
                    self.level += (to - self.level) * if to > self.level { pole(0.002, rate) } else { pole(0.002 + 0.4 * x * x, rate) };
                    into.map(|v| v * self.level)
                }
                9 => {
                    // One grain as it comes, then three times again.
                    self.lines.iter_mut().zip(into).for_each(|(l, v)| l.push(v));
                    let turn = (self.grain / size) % 4;
                    let at = self.grain % size;
                    self.grain = (self.grain + 1) % (4 * size);
                    let edge = (at.min(size - at) as f32 / 64.0).min(1.0);
                    let edge = if turn == 0 && at < 64 { 1.0 } else { edge };
                    [0, 1].map(|c| self.lines[c].tap(turn * size) * edge)
                }
                10 => [0, 1].map(|c| {
                    let gains = [0.35, 0.22, 0.12];
                    (0..3).map(|i| self.svfs[c][i].next(into[c], tunes[i]).1 * gains[i]).sum()
                }),
                _ => {
                    self.ring = wrap(self.ring + ratio(20.0, 5000.0, x) / rate);
                    into.map(|v| v * sine(self.ring))
                }
            };
            let on = self.on.next(k) * blend;
            // Bypassed, the input passes as it came.
            *l = mix(*l, wet[0] * g_out, on);
            *r = mix(*r, wet[1] * g_out, on);
            self.quiet = if into[0].abs().max(into[1].abs()).max(wet[0].abs()).max(wet[1].abs()) < 1e-5 { self.quiet + 1 } else { 0 };
        }
    }
}

kind!(LemonPerformanceFx, PerformanceKind, "lemon-performance-fx", b"LemonStudioPrfFx", MultiEffects, Modulation);

#[cfg(test)]
mod tests {
    use super::*;

    fn run(effect: i32, x: i32, y: i32, input: impl Fn(usize) -> f32, frames: usize) -> Vec<f32> {
        let mut v = SPEC.start();
        (v[EFFECT], v[X], v[Y]) = (effect, x, y);
        let mut p = Performer::new(48000, &v);
        let mut l: Vec<f32> = (0..frames).map(input).collect();
        let mut r = l.clone();
        p.process(&mut l, &mut r);
        l
    }

    #[test]
    fn the_filter_the_gate_the_echo_and_the_ring() {
        let tone = |hz: f32| move |i: usize| 0.5 * sine(hz * i as f32 / 48000.0);
        let loud = |x: &[f32]| x[x.len() / 2..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loud(&run(4, 30, 0, tone(5000.0), 9600)) < 0.02 && loud(&run(4, 30, 0, tone(60.0), 9600)) > 0.3);
        assert!(loud(&run(4, 240, 0, tone(100.0), 9600)) < 0.02 && loud(&run(4, 240, 0, tone(15000.0), 9600)) > 0.3);
        // A beat at 120: open, then dropped.
        let out = run(8, 0, 256, |_| 1.0, 24000);
        assert!(out[6000] > 0.99 && out[20000] < 0.01);
        let out = run(5, 128, 0, |i| f32::from(i == 0), 60000);
        let first = out.iter().skip(100).position(|v| v.abs() > 0.3).unwrap() + 100;
        assert!((first as i32 - 24000).abs() < 50, "{first}");
        let out = run(11, 128, 0, |_| 1.0, 9600);
        assert!(out.iter().any(|v| *v < -0.9) && out.iter().any(|v| *v > 0.9));
    }

    #[test]
    fn none_grows_without_end() {
        for effect in 0..12 {
            for (x, y) in [(0, 0), (256, 256), (128, 256), (256, 0)] {
                let out = run(effect, x, y, |i| ((i * i) % 97) as f32 / 97.0 - 0.5, 96000);
                assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0), "{effect} {x} {y}");
            }
        }
    }
}
