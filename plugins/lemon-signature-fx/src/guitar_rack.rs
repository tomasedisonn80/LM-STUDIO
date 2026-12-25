// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Guitar Rack: five pedals of eleven kinds, an eight-band equalizer and a speaker cabinet. It opens Hardcore's
//! slots.

use std::f32::consts::FRAC_PI_4;

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_theme::design::lemon as brand;
use os_ui::Rect;

use crate::kit::{from_db, mix, pole, ratio, sine, wrap, Biquad, Clock, Follow, Glide, Line, Pole, Room, Section, Svf, Tune, Turn};
use crate::shapes::{CabinetSide, CabinetTune, Glides, Sweep, Voices, CABINETS};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Guitar Rack";

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const EQ: usize = 2;
const BANDS: usize = 3;
const CABINET: usize = 11;
/// Box `b`'s knobs start here, five to a box of which the last is not used.
const KNOBS: usize = 13;
const ON: usize = 39;
const TYPES: usize = 45;
const BOXES: usize = 5;

const PEDALS: [&str; 12] = [
    "None", "Distortion", "Chorus", "Flanger", "Phaser", "Reverb", "Delay", "Noise gate", "Equalizer", "Compressor", "Modulator", "Tubedrive",
];
const CABS: [&str; 21] = [
    "None", "Small combo", "Open twin", "British pair", "Closed four", "Heavy four", "Vintage four", "Bass fifteen", "Bass tens",
    "Tiny radio", "Horn", "Small combo 2", "Open twin 2", "British pair 2", "Closed four 2", "Heavy four 2", "Vintage four 2",
    "Bass fifteen 2", "Bass tens 2", "Tiny radio 2", "Horn 2",
];
const HZ: [f32; 8] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

macro_rules! pedal {
    ($b:literal) => { [
        setting(concat!("knob", $b, "1"), concat!("Pedal ", $b, " knob 1"), 0, 1000, 500),
        setting(concat!("knob", $b, "2"), concat!("Pedal ", $b, " knob 2"), 0, 1000, 500),
        setting(concat!("knob", $b, "3"), concat!("Pedal ", $b, " knob 3"), 0, 1000, 500),
        setting(concat!("knob", $b, "4"), concat!("Pedal ", $b, " knob 4"), 0, 1000, 500),
        setting(concat!("spare", $b), concat!("Unused ", $b), 0, 1000, 500),
    ] };
}
const fn band(id: &'static str, name: &'static str) -> Setting {
    centred(id, name, 0, 1000, 500)
}

/// In the project's order, which its automation counts by; four places are not used.
const SETTINGS: [Setting; 50] = {
    let pedals = [pedal!("1"), pedal!("2"), pedal!("3"), pedal!("4"), pedal!("5")];
    let mut all = [const { setting("", "", 0, 1, 0) }; 50];
    all[INPUT] = centred("input", "Input", 0, 1000, 500);
    all[OUTPUT] = centred("output", "Output", 0, 1000, 500);
    all[EQ] = setting("eq", "Equalizer", 0, 1, 0);
    all[3] = band("eq-125", "125 Hz");
    all[4] = band("eq-250", "250 Hz");
    all[5] = band("eq-500", "500 Hz");
    all[6] = band("eq-1k", "1 kHz");
    all[7] = band("eq-2k", "2 kHz");
    all[8] = band("eq-4k", "4 kHz");
    all[9] = band("eq-8k", "8 kHz");
    all[10] = band("eq-16k", "16 kHz");
    all[CABINET] = setting("cabinet", "Cabinet", 0, 20, 0);
    all[12] = setting("spare6", "Unused 6", 0, 1000, 500);
    let mut i = 0;
    while i < 25 {
        let s = &pedals[i / 5][i % 5];
        all[KNOBS + i] = Setting { id: s.id, name: s.name, range: s.range, start: s.start, magnet: None };
        i += 1;
    }
    all[38] = setting("spare7", "Unused 7", 0, 1000, 500);
    all[39] = setting("on1", "Pedal 1 on", 0, 1, 1);
    all[40] = setting("on2", "Pedal 2 on", 0, 1, 1);
    all[41] = setting("on3", "Pedal 3 on", 0, 1, 1);
    all[42] = setting("on4", "Pedal 4 on", 0, 1, 1);
    all[43] = setting("on5", "Pedal 5 on", 0, 1, 1);
    all[44] = setting("spare8", "Unused 8", 0, 1000, 500);
    all[45] = setting("type1", "Pedal 1", 0, 11, 0);
    all[46] = setting("type2", "Pedal 2", 0, 11, 0);
    all[47] = setting("type3", "Pedal 3", 0, 11, 0);
    all[48] = setting("type4", "Pedal 4", 0, 11, 0);
    all[49] = setting("type5", "Pedal 5", 0, 11, 0);
    all
};

/// A knob's place in its box by its digit.
const fn place(k: &str) -> u8 {
    k.as_bytes()[0] - b'1'
}

/// A knob of box `$n` (from 0) named `$name` for the kinds of the bits `$kinds`.
macro_rules! turn {
    ($n:literal, $b:literal, $k:literal, $kinds:expr, $name:literal) => {
        Control::When { setting: TYPES + $n as usize, values: $kinds, control: &knob(
            concat!("knob", $b, $k),
            42.0 + $n * 136.0 + if place($k) % 2 == 1 { 56.0 } else { 0.0 } + 12.0,
            198.0 + if place($k) > 1 { 66.0 } else { 0.0 },
            $name,
        ) }
    };
}
macro_rules! boxes {
    ($($n:literal $b:literal)*) => { &[
        knob("input", 40.0, 62.0, "INPUT"),
        knob("output", 96.0, 62.0, "OUTPUT"),
        switch("eq", 148.0, 40.0, "EQ"),
        fader("eq-125", 208.0, "125"),
        fader("eq-250", 244.0, "250"),
        fader("eq-500", 280.0, "500"),
        fader("eq-1k", 316.0, "1k"),
        fader("eq-2k", 352.0, "2k"),
        fader("eq-4k", 388.0, "4k"),
        fader("eq-8k", 424.0, "8k"),
        fader("eq-16k", 460.0, "16k"),
        list("cabinet", 520.0, 56.0, 156.0, &CABS),
        $(
            Control::List { id: concat!("type", $b), rect: Rect::new(20.0 + $n * 136.0, 152.0, 74.0, 18.0), names: &PEDALS },
            Control::Switch { id: concat!("on", $b), x: 100.0 + $n * 136.0, y: 154.0, name: "" },
            turn!($n, $b, "1", 1 << 1, "DIST"),
            turn!($n, $b, "2", 1 << 1, "COMB"),
            turn!($n, $b, "3", 1 << 1, "INFERNO"),
            turn!($n, $b, "4", 1 << 1, "GLASS"),
            turn!($n, $b, "1", 0b1100, "WIDTH"),
            turn!($n, $b, "2", 0b1100, "SPEED"),
            turn!($n, $b, "3", 0b1100, "INTENS"),
            turn!($n, $b, "1", 1 << 4, "SPEED"),
            turn!($n, $b, "2", 1 << 4, "TUNE"),
            turn!($n, $b, "3", 1 << 4, "WIDTH"),
            turn!($n, $b, "4", 1 << 4, "INTENS"),
            turn!($n, $b, "1", 1 << 5, "DECAY"),
            turn!($n, $b, "2", 1 << 5, "DAMP"),
            turn!($n, $b, "3", 0b110_0000, "MIX"),
            turn!($n, $b, "1", 1 << 6, "TIME"),
            turn!($n, $b, "2", 1 << 6, "DECAY"),
            turn!($n, $b, "1", 1 << 7, "ATTACK"),
            turn!($n, $b, "2", 1 << 7, "RELEASE"),
            turn!($n, $b, "3", 1 << 7, "THRES"),
            turn!($n, $b, "1", 1 << 8, "LOW"),
            turn!($n, $b, "2", 1 << 8, "MIDDLE"),
            turn!($n, $b, "3", 1 << 8, "TREBLE"),
            turn!($n, $b, "4", 1 << 8, "HIGH"),
            turn!($n, $b, "1", 1 << 9, "THRES"),
            turn!($n, $b, "2", 1 << 9, "RATIO"),
            turn!($n, $b, "3", 1 << 9, "ATTACK"),
            turn!($n, $b, "4", 1 << 9, "RELEASE"),
            turn!($n, $b, "1", 1 << 10, "PITCH"),
            turn!($n, $b, "2", 1 << 10, "AMP"),
            turn!($n, $b, "3", 1 << 10, "PAN"),
            turn!($n, $b, "4", 1 << 10, "RATE"),
            turn!($n, $b, "1", 1 << 11, "LOW"),
            turn!($n, $b, "2", 1 << 11, "HIGH"),
            turn!($n, $b, "3", 1 << 11, "GAIN"),
        )*
    ] };
}
const fn fader(id: &'static str, x: f32, label: &'static str) -> Control {
    Control::Fader { id, x, top: 58.0, bot: 104.0, label, col: brand::MAIN, bipolar: true, marks: &[0.5] }
}

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "GUITAR RACK",
    about: "Lemon Studio's guitar pedals and cabinets",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (704, 352),
    cards: &[
        Card { x0: 8.0, x1: 128.0, y0: 28.0, y1: 118.0, heading: "LEVELS" },
        Card { x0: 136.0, x1: 500.0, y0: 28.0, y1: 118.0, heading: "" },
        Card { x0: 508.0, x1: 696.0, y0: 28.0, y1: 118.0, heading: "CABINET" },
        Card { x0: 12.0, x1: 144.0, y0: 142.0, y1: 304.0, heading: "1" },
        Card { x0: 148.0, x1: 280.0, y0: 142.0, y1: 304.0, heading: "2" },
        Card { x0: 284.0, x1: 416.0, y0: 142.0, y1: 304.0, heading: "3" },
        Card { x0: 420.0, x1: 552.0, y0: 142.0, y1: 304.0, heading: "4" },
        Card { x0: 556.0, x1: 688.0, y0: 142.0, y1: 304.0, heading: "5" },
    ],
    controls: boxes!(0.0 "1" 1.0 "2" 2.0 "3" 3.0 "4" 4.0 "5"),
    display: None,
    mark: Mark { x: 696.0, y: 328.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 316.0, 688.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Board::new(rate, v)),
    rings: true,
};

fn part(v: i32) -> f32 {
    v as f32 / 1000.0
}
/// 18 dB either way, finer around the middle.
fn band_db(v: i32) -> f32 {
    let x = 2.0 * part(v) - 1.0;
    18.0 * x * x.abs()
}
fn gain(v: i32) -> f32 {
    (2.0 * part(v)).powi(2)
}

fn unit(k: usize) -> Unit {
    match k {
        INPUT | OUTPUT => Unit::Is(|v| crate::db(gain(v)), 1, " dB"),
        BANDS..CABINET => Unit::Is(band_db, 1, " dB"),
        CABINET => Unit::Names(&CABS),
        EQ | ON..=43 => Unit::Names(&OFF_ON),
        TYPES.. => Unit::Names(&PEDALS),
        _ => Unit::Is(|v| part(v) * 100.0, 1, "%"),
    }
}
units!(unit);

/// Where the settings start in the project's bytes: behind the name of what they are, which may have a wrapper before
/// it.
fn start(b: &[u8]) -> Option<usize> {
    let at = [0, 8].into_iter().find(|&at| b.get(at..at + 4) == Some(b"1RCH"))?;
    (b.len() >= at + 4 + 200).then_some(at + 4)
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        let at = start(b)?;
        (0..50).map(|k| Some(state::from_share(state::float(b, at + 4 * k)?, SETTINGS[k].range.1))).collect()
    },
    write: |b, k, v| {
        if let Some(at) = start(b) {
            state::put_float(b, at + 4 * k, state::to_share(v, SETTINGS[k].range.1));
        }
    },
    blank: || {
        let mut b = b"1RCH".to_vec();
        b.extend(SETTINGS.iter().flat_map(|s| state::to_share(s.start, s.range.1).to_le_bytes()));
        b
    },
};

struct Pedal {
    rate: f32,
    kind: i32,
    knobs: Glides<4>,
    on: Glide,
    voices: [Voices; 2],
    line: [Line; 2],
    time: Glide,
    room: Room,
    phase: f32,
    fed: [f32; 2],
    turns: [[Turn; 6]; 2],
    turn: f32,
    tunes: [Tune; 3],
    svfs: [[Svf; 3]; 2],
    sections: [Section; 4],
    bells: [[Biquad; 4]; 2],
    poles: [[Pole; 2]; 2],
    follow: Follow,
    /// The gate's, shut until something is heard.
    gain: f32,
}

impl Pedal {
    fn new(rate: f32) -> Pedal {
        let (voices, line) = (Voices::new(0.05 * rate), Line::new((1.3 * rate) as usize));
        Pedal {
            rate,
            kind: 0,
            knobs: Glides::new([0.5; 4]),
            on: Glide::new(1.0),
            voices: [voices.clone(), voices],
            line: [line.clone(), line],
            time: Glide::new(0.0),
            room: Room::new(rate),
            phase: 0.0,
            fed: [0.0; 2],
            turns: Default::default(),
            turn: 0.0,
            tunes: [Tune::new(1000.0, 1.0, rate); 3],
            svfs: Default::default(),
            sections: Default::default(),
            bells: Default::default(),
            poles: Default::default(),
            follow: Follow::default(),
            gain: 1.0,
        }
    }

    fn clear(&mut self) {
        self.voices.iter_mut().for_each(Voices::clear);
        self.line.iter_mut().for_each(Line::clear);
        self.room.clear();
        self.fed = [0.0; 2];
        (self.turns, self.svfs, self.bells, self.poles, self.follow) = Default::default();
        self.gain = 0.0;
        self.knobs.jump();
        self.on.jump();
        self.time.jump();
    }

    fn set(&mut self, kind: i32, knobs: [f32; 4], on: bool) {
        self.knobs.to(knobs);
        self.on.to(if on { 1.0 } else { 0.0 });
        self.time.to(ratio(0.03, 1.2, knobs[0]) * self.rate);
        if self.kind != kind {
            self.kind = kind;
            self.clear();
        }
        let [a, b, c, d] = knobs;
        match kind {
            1 => {
                self.tunes = [Tune::new(110.0, 0.35, self.rate), Tune::new(35.0, 1.4, self.rate), Tune::new(ratio(1500.0, 14000.0, d), 1.0, self.rate)];
            }
            8 => {
                let db = |v: f32| 36.0 * v - 18.0;
                self.sections = [
                    Section::shelf(false, 200.0, db(a), self.rate),
                    Section::bell(600.0, 0.8, db(b), self.rate),
                    Section::bell(1800.0, 0.8, db(c), self.rate),
                    Section::shelf(true, 5000.0, db(d), self.rate),
                ];
            }
            11 => self.tunes = [Tune::new(ratio(20.0, 1000.0, a), 1.4, self.rate), Tune::new(ratio(1000.0, 18000.0, b), 1.4, self.rate), self.tunes[2]],
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.kind == 0 {
            return;
        }
        let rate = self.rate;
        let k = pole(0.01, rate);
        let (quick, back) = (pole(0.001, rate), pole(0.05, rate));
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let x = [*l, *r];
            let [a, b, c, d] = self.knobs.next(k);
            let y = match self.kind {
                1 => {
                    let drive = ratio(2.0, 300.0, a);
                    [0, 1].map(|s| {
                        let [body, bottom, top] = &mut self.svfs[s];
                        let y = bottom.next(x[s], self.tunes[1]).2;
                        let y = y + 1.2 * c * body.next(y, self.tunes[0]).1;
                        // Its halves clip at different levels, as with two kinds of diode.
                        let v = y * drive;
                        let y = if v > 0.0 { v.tanh() } else { 0.8 * (1.25 * v).tanh() };
                        self.line[s].push(y);
                        let y = y - 0.8 * b * self.line[s].linear(0.0004 * rate);
                        top.next(y, self.tunes[2]).0 * 0.5
                    })
                }
                2 | 3 => {
                    let flanger = self.kind == 3;
                    self.phase = wrap(self.phase + ratio(0.08, 8.0, b) / rate);
                    let ms = 0.001 * rate;
                    let sweep = if flanger {
                        Sweep { delay: 0.3 * ms, depth: 6.0 * a * ms, feed: 0.6, voices: 1 }
                    } else {
                        Sweep { delay: 9.0 * ms, depth: 7.0 * a * ms, feed: 0.0, voices: 2 }
                    };
                    [0, 1].map(|s| {
                        let w = self.voices[s].next(x[s], sweep, self.phase + 0.25 * s as f32);
                        // Half of each is the strongest there is.
                        x[s] * (1.0 - 0.5 * c) + w * 0.5 * c
                    })
                }
                4 => {
                    self.phase = wrap(self.phase + ratio(0.05, 6.0, a) / rate);
                    if i % 16 == 0 {
                        self.turn = Turn::at(ratio(200.0, 4000.0, b) * 2f32.powf(3.0 * c * sine(self.phase)), rate);
                    }
                    [0, 1].map(|s| {
                        let mut v = x[s] + 0.5 * self.fed[s];
                        self.turns[s].iter_mut().for_each(|t| v = t.next(v, self.turn));
                        self.fed[s] = v;
                        x[s] * (1.0 - 0.5 * d) + v * 0.5 * d
                    })
                }
                5 => {
                    let w = self.room.next(x, a, b);
                    [0, 1].map(|s| mix(x[s], 3.0 * w[s], c))
                }
                6 => {
                    let t = self.time.next(k * 0.1);
                    [0, 1].map(|s| {
                        let w = self.line[s].read(t);
                        self.line[s].push(x[s] + 0.95 * b * self.poles[s][0].low(w, 0.5));
                        mix(x[s], w, c)
                    })
                }
                7 => {
                    let loud = self.follow.next(x[0].abs().max(x[1].abs()), 1.0, back);
                    let open = loud > from_db(-80.0 + 70.0 * c);
                    let speed = if open { pole(ratio(0.0002, 0.2, a), rate) } else { pole(ratio(0.005, 1.0, b), rate) };
                    self.gain += (if open { 1.0 } else { 0.0 } - self.gain) * speed;
                    x.map(|v| v * self.gain)
                }
                8 => [0, 1].map(|s| self.bells[s].iter_mut().zip(&self.sections).fold(x[s], |y, (f, t)| f.next(y, t))),
                9 => {
                    let loud = self.follow.next(x[0].abs().max(x[1].abs()), pole(ratio(0.0002, 0.1, c), rate), pole(ratio(0.01, 1.0, d), rate));
                    let over = (20.0 * loud.max(1e-6).log10() - (-50.0 + 50.0 * a)).max(0.0);
                    let g = from_db(-over * (1.0 - 1.0 / ratio(1.0, 20.0, b)));
                    x.map(|v| v * g)
                }
                10 => {
                    self.phase = wrap(self.phase + ratio(0.1, 15.0, d) / rate);
                    let lfo = sine(self.phase);
                    let depth = 0.003 * a * rate;
                    let y = [0, 1].map(|s| {
                        self.line[s].push(x[s]);
                        if depth < 0.01 { x[s] } else { self.line[s].read(1.0 + depth * (1.0 + lfo)) }
                    });
                    let g = 1.0 - b * (0.5 - 0.5 * lfo);
                    let angle = (1.0 + c * lfo) * FRAC_PI_4;
                    [y[0] * g * angle.cos() * std::f32::consts::SQRT_2, y[1] * g * angle.sin() * std::f32::consts::SQRT_2]
                }
                _ => {
                    let drive = ratio(1.0, 40.0, c);
                    [0, 1].map(|s| {
                        let [low, high, _] = &mut self.svfs[s];
                        let y = low.next(x[s], self.tunes[0]).2 * drive;
                        // A tube's lean: the grid's side is squashed sooner.
                        let bias = 0.2;
                        let shaped = (y + bias).tanh() - f32::tanh(bias);
                        high.next(shaped, self.tunes[1]).0
                    })
                }
            };
            let on = self.on.next(quick);
            *l = mix(x[0], y[0], on);
            *r = mix(x[1], y[1], on);
        }
    }
}

struct Board {
    rate: f32,
    v: [i32; 50],
    pedals: Vec<Pedal>,
    sections: [Section; 8],
    bells: [[Biquad; 8]; 2],
    cabinet: Option<CabinetTune>,
    sides: [CabinetSide; 2],
    levels: Glides<2>,
    heard: Follow,
    clock: Clock,
}

impl Board {
    fn new(rate: u32, v: &[i32]) -> Board {
        let rate = rate as f32;
        let side = CabinetSide::new(rate);
        let mut b = Board {
            rate,
            v: [-1; 50],
            pedals: (0..BOXES).map(|_| Pedal::new(rate)).collect(),
            sections: Default::default(),
            bells: Default::default(),
            cabinet: None,
            sides: [side.clone(), side],
            levels: Glides::new([1.0; 2]),
            heard: Follow::default(),
            clock: Clock::default(),
        };
        b.set(v);
        b.reset();
        b
    }
}

impl Sound for Board {
    fn set(&mut self, v: &[i32]) {
        if self.v[..] == v[..50] {
            return;
        }
        let was = self.v;
        self.v.copy_from_slice(&v[..50]);
        for (b, p) in self.pedals.iter_mut().enumerate() {
            p.set(v[TYPES + b], std::array::from_fn(|k| part(v[KNOBS + 5 * b + k])), v[ON + b] != 0);
        }
        for i in 0..8 {
            if was[BANDS + i] != v[BANDS + i] {
                self.sections[i] = Section::bell(HZ[i].min(0.45 * self.rate), 1.4, band_db(v[BANDS + i]), self.rate);
            }
        }
        if was[CABINET] != v[CABINET] {
            let n = v[CABINET];
            self.cabinet = (n > 0).then(|| {
                let c = &CABINETS[(n - 1) as usize % CABINETS.len()];
                // The second ten: the same with the microphone further to the side, which is duller.
                CabinetTune::new(&if n > 10 { c.aside() } else { *c }, self.rate)
            });
        }
        self.levels.to([gain(v[INPUT]), gain(v[OUTPUT])]);
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Board::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        self.pedals.iter_mut().for_each(Pedal::clear);
        self.bells = Default::default();
        self.sides.iter_mut().for_each(CabinetSide::clear);
        self.levels.jump();
        self.heard = Follow::default();
    }

    fn is_quiet(&self) -> bool {
        self.heard.0 < 1e-6
    }

    fn follow_transport(&mut self, t: &Transport) {
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = pole(0.01, self.rate);
        let down = pole(0.5, self.rate);
        let mut glides = self.levels;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.heard.next(l.abs().max(r.abs()), 1.0, down);
            let [g, _] = glides.next(k);
            (*l, *r) = (*l * g, *r * g);
        }
        for p in &mut self.pedals {
            p.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [_, g] = self.levels.next(k);
            for (c, x) in [l, r].into_iter().enumerate() {
                if self.v[EQ] != 0 {
                    for (b, s) in self.bells[c].iter_mut().zip(&self.sections) {
                        *x = b.next(*x, s);
                    }
                }
                if let Some(t) = &self.cabinet {
                    *x = self.sides[c].next(*x, t);
                }
                *x *= g;
                self.heard.next(*x, 1.0, down);
            }
        }
    }
}

kind!(LemonGuitarRack, GuitarRackKind, "lemon-guitar-rack", b"LemonStudioGtRck", MultiEffects, Distortion);

#[cfg(test)]
mod tests {
    use super::*;

    fn run(change: &[(usize, i32)], hz: f32, level: f32) -> Vec<f32> {
        let mut v = SPEC.start();
        change.iter().for_each(|&(k, x)| v[k] = x);
        let mut b = Board::new(48000, &v);
        let mut l: Vec<f32> = (0..48000).map(|i| level * sine(i as f32 * hz / 48000.0)).collect();
        let mut r = l.clone();
        b.process(&mut l, &mut r);
        l
    }
    fn loud(x: &[f32]) -> f32 {
        (x[24000..].iter().map(|v| v * v).sum::<f32>() / 24000.0).sqrt() * std::f32::consts::SQRT_2
    }

    #[test]
    fn empty_it_changes_nothing_and_each_pedal_does_something() {
        let dry = run(&[], 440.0, 0.4);
        assert!((loud(&dry) - 0.4).abs() < 1e-3);
        for kind in 1..12 {
            let mut set = vec![(TYPES + 2, kind)];
            set.extend((0..4).map(|k| (KNOBS + 10 + k, 800)));
            let y = run(&set, 440.0, 0.4);
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 6.0), "{}", PEDALS[kind as usize]);
            assert!(y.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.02), "{}", PEDALS[kind as usize]);
            // Switched off it is out of the way.
            set.push((ON + 2, 0));
            let y = run(&set, 440.0, 0.4);
            assert!(y.iter().zip(&dry).all(|(a, b)| (a - b).abs() < 1e-6), "{}", PEDALS[kind as usize]);
        }
    }

    #[test]
    fn the_equalizer_the_gate_and_the_compressor() {
        assert!((crate::db(loud(&run(&[(EQ, 1), (6, 1000)], 1000.0, 0.05)) / 0.05) - 18.0).abs() < 0.5);
        assert!(loud(&run(&[(EQ, 0), (6, 1000)], 1000.0, 0.05)) < 0.051);
        assert!(loud(&run(&[(TYPES, 7), (KNOBS + 2, 900)], 440.0, 0.01)) < 1e-3);
        // Half way: the threshold is at -25 dB.
        let y = crate::db(loud(&run(&[(TYPES, 9), (KNOBS + 1, 1000)], 440.0, 1.0)));
        assert!((-26.0..-18.0).contains(&y), "{y}");
        assert!(loud(&run(&[(CABINET, 4)], 12000.0, 0.3)) < 0.03);
    }
}
