// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Grand Reverb: a feedback delay network of sixteen lines with a pitch path, freeze and an envelope that moves
//! the level or the decay. It opens LuxeVerb's slots.

use nih_plug::prelude::*;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_ui::Rect;

use crate::kit::{from_db, mix, pole, ratio, sine, wrap, Biquad, Clock, Follow, Glide, Limit, Line, Pole, Section, Shifter, Svf, Tune};
use crate::state::{self, Layout};
use crate::{centred, kind, knob, list, middle, setting, switch, units, Unit, OFF_ON};

pub const NAME: &str = "Lemon Grand Reverb";

const INPUT: usize = 0;
const HIGH_CUT: usize = 1;
const LOW_CUT: usize = 2;
const ON: usize = 3;
const DECAY: usize = 4;
const PRE: usize = 5;
const PRE_TICKS: usize = 6;
const BRIGHT: usize = 7;
const CHARACTER: usize = 8;
const SIZE: usize = 9;
const MOD_RATE: usize = 10;
const MOD_DEPTH: usize = 11;
const DIFFUSION: usize = 12;
const FREEZE: usize = 13;
const FINE: usize = 14;
const PITCH: usize = 15;
const FB_PITCH: usize = 16;
const FB_DELAY: usize = 17;
const FB_TICKS: usize = 18;
const FB_GAIN: usize = 19;
const FB_HIGH: usize = 20;
const FB_LOW: usize = 21;
const FB_MIX: usize = 22;
const SCALE: usize = 23;
const THRESHOLD: usize = 24;
const ATTACK: usize = 25;
const RELEASE: usize = 26;
const OFFSET: usize = 27;
const TARGET: usize = 28;
const SIDE: usize = 29;
const ENV_LOW: usize = 30;
const ENV_SMOOTH: usize = 31;
const DRY: usize = 32;
const WET: usize = 33;
const PEAK_HZ: usize = 34;
const PEAK_GAIN: usize = 35;
const PEAK_Q: usize = 36;
const WIDTH: usize = 37;
const LIMITER: usize = 38;
const FORWARD: usize = 39;
const DIRECT: usize = 40;
const P1: usize = 41;
const P2: usize = 42;
const A1: usize = 43;
const A2: usize = 44;
const D1: usize = 45;
const D1_TICKS: usize = 46;
const D2: usize = 47;
const D2_TICKS: usize = 48;
const PRE_SYNC: usize = 49;
const FB_SYNC: usize = 50;
const D1_SYNC: usize = 51;
const D2_SYNC: usize = 52;
const KEY: usize = 53;

const FREEZES: [&str; 3] = ["Normal", "Freeze", "Sustain"];
const TARGETS: [&str; 3] = ["Off", "Wet", "Decay"];
const PATHS: [&str; 2] = ["Feedback", "Feedforward"];

const SETTINGS: [Setting; 54] = [
    centred("input", "Wet gain", -600, 1500, 744),
    setting("high-cut", "Input high cut", 40, 20000, 20000),
    setting("low-cut", "Input low cut", 20, 5000, 20),
    setting("on", "Reverb", 0, 1, 1),
    setting("decay", "Decay", 250, 20000, 3000),
    setting("pre", "Pre-delay", 0, 5000, 100),
    setting("pre-ticks", "Pre-delay steps", 1, 768, 24),
    setting("bright", "Brightness", 0, 1000, 700),
    setting("character", "Character", 0, 100, 50),
    setting("size", "Size", 1, 100, 40),
    setting("mod-rate", "Mod frequency", 0, 1000, 300),
    setting("mod-depth", "Mod amplitude", 0, 100, 20),
    setting("diffusion", "Diffusion", 0, 1000, 700),
    setting("freeze", "Freeze mode", 0, 2, 0),
    setting("fine", "High quality", 0, 1, 1),
    setting("pitch", "Pitch", 0, 1, 0),
    centred("fb-pitch", "Feedback pitch", -120, 120, 120),
    setting("fb-delay", "Feedback delay", 10, 5000, 1000),
    setting("fb-ticks", "Feedback delay steps", 1, 768, 192),
    setting("fb-gain", "Feedback gain", 0, 1000, 400),
    setting("fb-high", "Feedback high cut", 40, 20000, 10000),
    setting("fb-low", "Feedback low cut", 20, 5000, 100),
    setting("fb-mix", "Reverb mix", 0, 1000, 1000),
    centred("scale", "Envelope scale", -1000, 1000, 0),
    setting("threshold", "Envelope threshold", -6000, 0, -2400),
    setting("attack", "Envelope attack", 0, 1000, 10),
    setting("release", "Envelope decay", 50, 1000, 200),
    setting("offset", "Envelope offset", 0, 100, 0),
    setting("target", "Envelope mode", 0, 2, 0),
    setting("sidechain", "Sidechain", 0, 1, 0),
    setting("env-low", "Envelope low cut", 20, 2000, 20),
    setting("env-smooth", "Envelope smooth", 10, 1000, 100),
    centred("dry", "Dry", -600, 1500, 744),
    centred("wet", "Wet", -600, 1500, 520),
    setting("peak-hz", "Peak frequency", 40, 10000, 1000),
    centred("peak-gain", "Peak gain", -1800, 1800, 0),
    setting("peak-q", "Peak Q", 25, 5000, 100),
    centred("width", "Width", 0, 200, 125),
    setting("limiter", "Limiter", 0, 1, 1),
    setting("path", "Pitch path", 0, 1, 0),
    setting("direct", "Direct amp", 0, 1000, 0),
    centred("pitch1", "Pitch 1", -24, 24, 0),
    centred("pitch2", "Pitch 2", -24, 24, 24),
    setting("amp1", "Amp 1", 0, 1000, 20),
    setting("amp2", "Amp 2", 0, 1000, 1000),
    setting("delay1", "Delay 1", 0, 5000, 20),
    setting("delay1-ticks", "Delay 1 steps", 0, 1000, 192),
    setting("delay2", "Delay 2", 0, 5000, 1000),
    setting("delay2-ticks", "Delay 2 steps", 0, 768, 192),
    setting("pre-sync", "Pre-delay sync", 0, 1, 0),
    setting("fb-sync", "Feedback delay sync", 0, 1, 0),
    setting("delay1-sync", "Delay 1 sync", 0, 1, 0),
    setting("delay2-sync", "Delay 2 sync", 0, 1, 0),
    setting("key", "Sidechain input", 0, 127, 0),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "GRAND REVERB",
    about: "Lemon Studio's large reverb",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (860, 420),
    cards: &[
        Card { x0: 8.0, x1: 116.0, y0: 28.0, y1: 196.0, heading: "INPUT" },
        Card { x0: 124.0, x1: 532.0, y0: 28.0, y1: 196.0, heading: "REVERB" },
        Card { x0: 540.0, x1: 852.0, y0: 28.0, y1: 196.0, heading: "OUTPUT" },
        Card { x0: 8.0, x1: 432.0, y0: 220.0, y1: 372.0, heading: "PITCH" },
        Card { x0: 440.0, x1: 852.0, y0: 220.0, y1: 372.0, heading: "ENVELOPE" },
    ],
    controls: &[
        knob("input", 62.0, 60.0, "WET GAIN"),
        knob("high-cut", 36.0, 136.0, "H CUT"),
        knob("low-cut", 88.0, 136.0, "L CUT"),
        knob("decay", 152.0, 60.0, "DECAY"),
        knob("size", 204.0, 60.0, "SIZE"),
        knob("bright", 256.0, 60.0, "BRIGHT"),
        knob("diffusion", 308.0, 60.0, "DIFF"),
        middle("character", 360.0, 60.0, "CHAR"),
        knob("pre", 412.0, 60.0, "P.DELAY"),
        knob("pre-ticks", 464.0, 60.0, "STEPS"),
        switch("pre-sync", 492.0, 52.0, "T"),
        knob("mod-rate", 152.0, 136.0, "M FREQ"),
        knob("mod-depth", 204.0, 136.0, "M AMP"),
        Control::Choice { id: "freeze", x: 244.0, top: 120.0, names: &FREEZES },
        switch("fine", 340.0, 120.0, "High quality"),
        switch("on", 340.0, 144.0, "Reverb on"),
        knob("dry", 568.0, 60.0, "DRY"),
        knob("wet", 620.0, 60.0, "WET"),
        middle("width", 672.0, 60.0, "WIDTH"),
        switch("limiter", 708.0, 52.0, "Limiter"),
        knob("peak-hz", 568.0, 136.0, "PEAK"),
        middle("peak-gain", 620.0, 136.0, "GAIN"),
        knob("peak-q", 672.0, 136.0, "Q"),
        switch("pitch", 20.0, 230.0, "Pitch on"),
        list("path", 110.0, 228.0, 110.0, &PATHS),
        Control::When { setting: FORWARD, values: 1, control: &middle("fb-pitch", 36.0, 284.0, "PITCH") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-gain", 88.0, 284.0, "GAIN") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-delay", 140.0, 284.0, "DELAY") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-ticks", 192.0, 284.0, "STEPS") },
        Control::When { setting: FORWARD, values: 1, control: &switch("fb-sync", 220.0, 276.0, "T") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-high", 284.0, 284.0, "H CUT") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-low", 336.0, 284.0, "L CUT") },
        Control::When { setting: FORWARD, values: 1, control: &knob("fb-mix", 394.0, 284.0, "REV MIX") },
        Control::When { setting: FORWARD, values: 2, control: &knob("direct", 36.0, 284.0, "DIRECT") },
        Control::When { setting: FORWARD, values: 2, control: &middle("pitch1", 96.0, 268.0, "PITCH 1") },
        Control::When { setting: FORWARD, values: 2, control: &knob("amp1", 152.0, 268.0, "AMP 1") },
        Control::When { setting: FORWARD, values: 2, control: &knob("delay1", 208.0, 268.0, "DELAY 1") },
        Control::When { setting: FORWARD, values: 2, control: &knob("delay1-ticks", 264.0, 268.0, "STEPS 1") },
        Control::When { setting: FORWARD, values: 2, control: &switch("delay1-sync", 300.0, 260.0, "T") },
        Control::When { setting: FORWARD, values: 2, control: &middle("pitch2", 96.0, 328.0, "PITCH 2") },
        Control::When { setting: FORWARD, values: 2, control: &knob("amp2", 152.0, 328.0, "AMP 2") },
        Control::When { setting: FORWARD, values: 2, control: &knob("delay2", 208.0, 328.0, "DELAY 2") },
        Control::When { setting: FORWARD, values: 2, control: &knob("delay2-ticks", 264.0, 328.0, "STEPS 2") },
        Control::When { setting: FORWARD, values: 2, control: &switch("delay2-sync", 300.0, 320.0, "T") },
        Control::Choice { id: "target", x: 452.0, top: 232.0, names: &TARGETS },
        switch("sidechain", 452.0, 296.0, "Side chain"),
        knob("key", 480.0, 334.0, "KEY"),
        middle("scale", 568.0, 252.0, "SCALE"),
        knob("threshold", 626.0, 252.0, "THRES"),
        knob("offset", 684.0, 252.0, "OFFSET"),
        knob("env-low", 742.0, 252.0, "L CUT"),
        knob("attack", 568.0, 328.0, "ATTACK"),
        knob("release", 626.0, 328.0, "DECAY"),
        knob("env-smooth", 684.0, 328.0, "SMOOTH"),
    ],
    display: None,
    mark: Mark { x: 852.0, y: 396.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 384.0, 844.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |rate, v| Box::new(Hall::new(rate, v)),
    rings: true,
};

fn level_db(v: i32) -> f32 {
    -60.0 + 75.0 * ((v + 600) as f32 / 2100.0).max(0.0).sqrt()
}
/// The knob's end is silence.
fn level(v: i32) -> f32 {
    if v <= -600 { 0.0 } else { from_db(level_db(v)) }
}
fn level_text(v: i32) -> f32 {
    crate::db(level(v))
}
fn seconds(v: i32) -> f32 {
    v as f32 / 1000.0
}
fn tenth_ms(v: i32) -> f32 {
    v as f32 / 10.0
}
fn mod_hz(v: i32) -> f32 {
    ratio(0.05, 10.0, seconds(v))
}

fn unit(k: usize) -> Unit {
    match k {
        INPUT | DRY | WET => Unit::Is(level_text, 1, " dB"),
        HIGH_CUT | LOW_CUT | FB_HIGH | FB_LOW | ENV_LOW | PEAK_HZ => Unit::Hz(|v| v as f32),
        DECAY => Unit::Is(seconds, 2, " s"),
        PRE | FB_DELAY | D1 | D2 | ENV_SMOOTH => Unit::Is(tenth_ms, 1, " ms"),
        PRE_TICKS | FB_TICKS | D1_TICKS | D2_TICKS => Unit::Is(|v| v as f32 / 48.0, 2, " steps"),
        BRIGHT | DIFFUSION | FB_GAIN | FB_MIX | SCALE | DIRECT | A1 | A2 => Unit::Is(tenth_ms, 1, "%"),
        CHARACTER | SIZE | MOD_DEPTH | OFFSET => Unit::Is(|v| v as f32, 0, "%"),
        MOD_RATE => Unit::Is(mod_hz, 2, " Hz"),
        FREEZE => Unit::Names(&FREEZES),
        FB_PITCH => Unit::Is(tenth_ms, 1, " st"),
        P1 | P2 => Unit::Is(|v| v as f32 / 2.0, 1, " st"),
        THRESHOLD | PEAK_GAIN => Unit::Is(|v| v as f32 / 100.0, 1, " dB"),
        ATTACK | RELEASE => Unit::Is(|v| v as f32, 0, " ms"),
        TARGET => Unit::Names(&TARGETS),
        PEAK_Q | WIDTH => Unit::Is(|v| v as f32 / 100.0, 2, ""),
        FORWARD => Unit::Names(&PATHS),
        KEY => Unit::Is(|v| v as f32, 0, ""),
        _ => Unit::Names(&OFF_ON),
    }
}
units!(unit);

/// The ints a version has.
fn count(version: i32) -> Option<usize> {
    match version {
        7 => Some(38),
        8 => Some(39),
        9..=16 => Some(49),
        _ => None,
    }
}

fn place(b: &[u8], k: usize) -> Option<(usize, bool)> {
    let n = count(state::int(b, 0))?;
    let after = 13 + 4 * n;
    let (at, byte) = match k {
        KEY => (4, false),
        PRE_SYNC | FB_SYNC => (8 + k - PRE_SYNC, true),
        D1_SYNC | D2_SYNC if n >= 49 => (after + k - D1_SYNC, true),
        D1_SYNC | D2_SYNC => return None,
        k => (k < n).then_some((13 + 4 * k, false))?,
    };
    (at + if byte { 1 } else { 4 } <= b.len()).then_some((at, byte))
}

pub const LAYOUT: Layout = Layout {
    read: |b| {
        let n = count(state::int(b, 0))?;
        if b.len() < 13 + 4 * n {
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
        let mut b: Vec<u8> = [9, 0].into_iter().flat_map(i32::to_le_bytes).chain([0; 5]).collect();
        b.extend(SETTINGS[..49].iter().flat_map(|s| s.start.to_le_bytes()));
        b.extend_from_slice(&[0, 0]);
        b
    },
};

/// The number of the track's input the envelope listens to, from 1; 0 for none.
pub fn sidechain_input(slot: &[u8]) -> usize {
    (LAYOUT.read)(slot).map_or(0, |v| v[KEY].max(0) as usize)
}

const LINES: usize = 16;

/// The lines' lengths as shares of the longest. In the middle they lie evenly on a scale of ratios; to either side
/// they gather in fewer and fewer groups, which is heard as separate echoes.
fn lengths(character: f32) -> [f32; LINES] {
    // A little off, so that no two lines' echoes fall together for long.
    const OFF: [f32; LINES] = [0.0, 0.31, 0.12, 0.83, 0.47, 0.71, 0.05, 0.59, 0.93, 0.22, 0.67, 0.38, 0.78, 0.15, 0.54, 0.0];
    let groups = if character < 0.5 { 5.0 } else { 3.0 };
    let gather = (2.0 * (character - 0.5)).abs();
    std::array::from_fn(|i| {
        let p = i as f32 / (LINES - 1) as f32;
        let near = (p * (groups - 1.0)).round() / (groups - 1.0);
        let p = mix(p, near, gather * 0.95);
        0.31f32.powf(1.0 - p) * (1.0 - 0.02 * OFF[i])
    })
}

/// Mixes the lines so that each reaches all, without changing their energy (a fast Hadamard transform).
#[inline]
fn blend(x: &mut [f32; LINES]) {
    let mut step = 1;
    while step < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + step {
                (x[j], x[j + step]) = (x[j] + x[j + step], x[j] - x[j + step]);
            }
            i += 2 * step;
        }
        step *= 2;
    }
    x.iter_mut().for_each(|v| *v *= 0.25);
}

struct Hall {
    rate: f32,
    v: [i32; 54],
    clock: Clock,
    cuts: [[Svf; 2]; 2],
    pre: [Line; 2],
    diffusers: [[Line; 4]; 2],
    lines: Vec<Line>,
    long: [Glide; LINES],
    damp: [Pole; LINES],
    /// Each line's loss in a round and its damping, worked out now and then.
    loss: [f32; LINES],
    phase: f32,
    freeze: Glide,
    open: Glide,
    // The pitch path.
    shifters: [[Shifter; 2]; 2],
    back: [Line; 2],
    forward: [Line; 2],
    back_cuts: [[Svf; 2]; 2],
    fed: [f32; 2],
    pre_time: Glide,
    levels: [Glide; 3],
    // The envelope.
    env_cut: Pole,
    env_smooth: Pole,
    env: Follow,
    moved: f32,
    peak: [Biquad; 2],
    limit: Limit,
    heard: Follow,
    count: usize,
}

const DIFFUSE_MS: [f32; 4] = [4.77, 3.59, 12.73, 9.31];

impl Hall {
    fn new(rate: u32, v: &[i32]) -> Hall {
        let rate = rate as f32;
        let two = |s: f32| [Line::new((s * rate) as usize), Line::new((s * rate) as usize)];
        let diffusers = DIFFUSE_MS.map(|ms| Line::new((ms * 0.0012 * rate) as usize + 8));
        let shifter = Shifter::new(rate);
        let shifters = [shifter.clone(), shifter];
        let mut h = Hall {
            rate,
            v: [0; 54],
            clock: Clock::default(),
            cuts: Default::default(),
            pre: two(4.0),
            diffusers: [diffusers.clone(), diffusers],
            lines: vec![Line::new((0.32 * rate) as usize); LINES],
            long: [Glide::new(1000.0); LINES],
            damp: Default::default(),
            loss: [0.0; LINES],
            phase: 0.0,
            freeze: Glide::new(0.0),
            open: Glide::new(1.0),
            shifters: [shifters.clone(), shifters],
            back: two(4.0),
            forward: two(4.0),
            back_cuts: Default::default(),
            fed: [0.0; 2],
            pre_time: Glide::new(0.0),
            levels: [Glide::new(1.0); 3],
            env_cut: Pole::default(),
            env_smooth: Pole::default(),
            env: Follow::default(),
            moved: 0.0,
            peak: Default::default(),
            limit: Limit::default(),
            heard: Follow::default(),
            count: 0,
        };
        h.set(v);
        h.settle();
        h
    }

    fn settle(&mut self) {
        self.long.iter_mut().chain(&mut self.levels).for_each(Glide::jump);
        for g in [&mut self.freeze, &mut self.open, &mut self.pre_time] {
            g.jump();
        }
        self.count = 0;
    }

    /// A delay of a tenth of a millisecond each, or synced, 192 to the beat; in frames.
    fn time(&self, plain: usize, ticks: usize, sync: usize) -> f32 {
        let frames = if self.v[sync] != 0 {
            self.clock.frames(f64::from(self.v[ticks]) / 192.0, self.rate) as f32
        } else {
            self.v[plain] as f32 * 0.0001 * self.rate
        };
        frames.min(3.99 * self.rate)
    }

    /// The lines' losses for the decay, as the envelope moves it.
    fn losses(&mut self) {
        let mut t = seconds(self.v[DECAY]);
        if self.v[TARGET] == 2 {
            t = (t * 32f32.powf(self.moved)).clamp(0.02, 100.0);
        }
        for i in 0..LINES {
            self.loss[i] = 10f32.powf(-3.0 * self.long[i].now / (t * self.rate));
        }
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let rate = self.rate;
        let v = self.v;
        let k = pole(0.02, rate);
        let slide = pole(0.15, rate);
        let hz = |i: usize| v[i] as f32;
        let cuts = [Tune::new(hz(LOW_CUT), 1.4, rate), Tune::new(hz(HIGH_CUT), 1.4, rate)];
        let back_cuts = [Tune::new(hz(FB_LOW), 1.4, rate), Tune::new(hz(FB_HIGH), 1.4, rate)];
        let bright = seconds(v[BRIGHT]);
        let damp = Pole::share(ratio(900.0, 20000.0, bright), rate);
        let diffusion = 0.72 * seconds(v[DIFFUSION]);
        let depth = v[MOD_DEPTH] as f32 / 100.0 * 0.0012 * rate;
        let turn = mod_hz(v[MOD_RATE]) / rate;
        let (on, fine) = (v[ON] != 0, v[FINE] != 0);
        let (pitched, forward) = (v[PITCH] != 0, v[FORWARD] != 0);
        let up = |st: f32| if st == 0.0 { 1.0 } else { 2f32.powf(st / 12.0) };
        let shifts = if forward { [up(hz(P1) / 2.0), up(hz(P2) / 2.0)] } else { [up(hz(FB_PITCH) / 10.0); 2] };
        self.pre_time.to(self.time(PRE, PRE_TICKS, PRE_SYNC));
        let back_time = self.time(FB_DELAY, FB_TICKS, FB_SYNC).max(1.0);
        let times = [self.time(D1, D1_TICKS, D1_SYNC), self.time(D2, D2_TICKS, D2_SYNC)];
        let (gain, blend_back) = (seconds(v[FB_GAIN]), seconds(v[FB_MIX]));
        let (direct, amps) = (seconds(v[DIRECT]), [seconds(v[A1]), seconds(v[A2])]);
        let peak = Section::bell(hz(PEAK_HZ), hz(PEAK_Q) / 100.0, hz(PEAK_GAIN) / 100.0, rate);
        let side = v[WIDTH] as f32 / 125.0;
        let env_cut = Pole::share(hz(ENV_LOW), rate);
        let smooth = pole(v[ENV_SMOOTH] as f32 * 0.0001, rate);
        let (rise, fall) = (pole(hz(ATTACK) * 0.001, rate), pole(hz(RELEASE) * 0.001, rate));
        let threshold = hz(THRESHOLD) / 100.0;
        let (scale, offset) = (seconds(v[SCALE]), hz(OFFSET) / 100.0);
        let down = pole(0.1, rate);
        for i in 0..left.len() {
            let x = [left[i], right[i]];
            // The envelope: how far over the threshold the input is, 0 to 1 over 30 dB.
            let heard = match key {
                Some((l, r)) => l[i].abs().max(r[i].abs()) * (l[i] + r[i]).signum(),
                None => 0.5 * (x[0] + x[1]),
            };
            if v[TARGET] != 0 {
                let e = self.env_smooth.low(self.env_cut.high(heard, env_cut).abs(), smooth);
                let e = self.env.next(e, rise, fall);
                if self.count % 16 == 0 {
                    let over = ((20.0 * e.max(1e-6).log10() - threshold) / 30.0).clamp(0.0, 1.0);
                    self.moved = scale * (over - offset * 0.5);
                }
            } else {
                self.moved = 0.0;
            }
            if self.count % 64 == 0 {
                self.losses();
            }
            self.count = self.count.wrapping_add(1);

            let [g_in, g_dry, g_wet] = std::array::from_fn(|n| self.levels[n].next(k));
            let pre = self.pre_time.next(slide);
            let mut into = [0.0; 2];
            for c in 0..2 {
                let [low, high] = &mut self.cuts[c];
                let y = high.next(low.next(x[c] * g_in, cuts[0]).2, cuts[1]).0;
                self.pre[c].push(y);
                let mut y = self.pre[c].linear(pre);
                for (d, ms) in self.diffusers[c].iter_mut().zip(DIFFUSE_MS) {
                    let n = (ms * (1.0 + 0.07 * c as f32) * 0.001 * rate) as usize;
                    let z = d.tap(n - 1);
                    let w = y - diffusion * z;
                    d.push(w);
                    y = z + diffusion * w;
                }
                into[c] = y;
            }
            if pitched {
                if forward {
                    let dry = into;
                    for c in 0..2 {
                        self.forward[c].push(dry[c]);
                        into[c] = direct * dry[c]
                            + (0..2).map(|n| amps[n] * self.shifters[n][c].next(self.forward[c].linear(times[n]), shifts[n])).sum::<f32>();
                    }
                } else {
                    for c in 0..2 {
                        let [low, high] = &mut self.back_cuts[c];
                        let y = high.next(low.next(self.fed[c], back_cuts[0]).2, back_cuts[1]).0;
                        self.back[c].push(self.shifters[0][c].next(y, shifts[0]));
                        // However high the gain, the loop's level ends here.
                        into[c] += (gain * self.back[c].linear(back_time - 1.0)).tanh();
                    }
                }
            }

            let mut wet = into;
            if on {
                let (freeze, open) = (self.freeze.next(k), self.open.next(k));
                self.phase = wrap(self.phase + turn);
                let mut heads = [0.0; LINES];
                for n in 0..LINES {
                    let d = self.long[n].next(slide) + depth * sine(self.phase + n as f32 / LINES as f32);
                    let y = if fine { self.lines[n].read(d) } else { self.lines[n].linear(d) };
                    // Frozen, nothing is lost.
                    let kept = mix(self.damp[n].low(y, damp) * self.loss[n], y, freeze);
                    heads[n] = kept;
                }
                wet = [0.0; 2];
                for n in 0..LINES {
                    wet[n % 2] += heads[n] * if n % 4 < 2 { 0.5 } else { -0.5 };
                }
                blend(&mut heads);
                for n in 0..LINES {
                    let sign = if n % 8 < 4 { 0.35 } else { -0.35 };
                    self.lines[n].push(heads[n] + open * into[n % 2] * sign);
                }
            }
            if pitched && !forward {
                self.fed = [0, 1].map(|c| mix(into[c], wet[c], blend_back));
            }

            let g = g_wet * if v[TARGET] == 1 { from_db(36.0 * self.moved) } else { 1.0 };
            let (m, s) = (0.5 * (wet[0] + wet[1]), 0.5 * (wet[0] - wet[1]) * side);
            let mut out = [(m + s) * g, (m - s) * g];
            for c in 0..2 {
                out[c] = self.peak[c].next(out[c], &peak);
            }
            if v[LIMITER] != 0 {
                let [l, r] = &mut out;
                self.limit.next(l, r, rate);
            }
            self.heard.next(wet[0].abs().max(wet[1].abs()).max(x[0].abs()).max(x[1].abs()), 1.0, down);
            left[i] = x[0] * g_dry + out[0];
            right[i] = x[1] * g_dry + out[1];
        }
    }
}

impl Sound for Hall {
    fn set(&mut self, v: &[i32]) {
        let was = self.v;
        self.v.copy_from_slice(&v[..54]);
        if was[SIZE] != v[SIZE] || was[CHARACTER] != v[CHARACTER] {
            let longest = ratio(0.012, 0.3, (v[SIZE] - 1) as f32 / 99.0) * self.rate;
            for (g, share) in self.long.iter_mut().zip(lengths(v[CHARACTER] as f32 / 100.0)) {
                g.to((longest * share).round());
            }
        }
        self.freeze.to(if v[FREEZE] != 0 { 1.0 } else { 0.0 });
        self.open.to(if v[FREEZE] == 1 { 0.0 } else { 1.0 });
        self.levels[0].to(level(v[INPUT]));
        self.levels[1].to(level(v[DRY]));
        self.levels[2].to(level(v[WET]));
    }

    fn set_sample_rate(&mut self, rate: u32) {
        if self.rate != rate as f32 {
            let v = self.v;
            *self = Hall::new(rate, &v);
        }
    }

    fn reset(&mut self) {
        for l in self.pre.iter_mut().chain(&mut self.back).chain(&mut self.forward).chain(self.diffusers.iter_mut().flatten()).chain(&mut self.lines) {
            l.clear();
        }
        self.shifters.iter_mut().flatten().for_each(Shifter::clear);
        (self.cuts, self.back_cuts, self.damp, self.peak) = Default::default();
        self.fed = [0.0; 2];
        (self.env, self.env_cut, self.env_smooth, self.limit, self.heard) = Default::default();
        self.settle();
    }

    fn is_quiet(&self) -> bool {
        self.heard.0 < 1e-6
    }

    fn follow_transport(&mut self, t: &Transport) {
        self.clock.follow(t.playing, t.pos_beats(), t.tempo);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }

    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        self.run(left, right, (self.v[SIDE] != 0).then_some((key_l, key_r)));
    }
}

kind!(LemonGrandReverb, GrandReverbKind, "lemon-grand-reverb", b"LemonStudioGrRvb", Reverb, Reverb, const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = crate::KEYED;);

#[cfg(test)]
mod tests {
    use super::*;

    /// The loudness of each tenth of a second after a click.
    fn tail(change: &[(usize, i32)], tenths: usize) -> Vec<f32> {
        let mut v = SPEC.start();
        (v[DRY], v[WET], v[LIMITER], v[PRE], v[BRIGHT]) = (-600, 744, 0, 0, 1000);
        change.iter().for_each(|&(k, x)| v[k] = x);
        let mut h = Hall::new(48000, &v);
        (0..tenths).map(|n| {
            let mut l: Vec<f32> = (0..4800).map(|i| f32::from(n == 0 && i < 24)).collect();
            let mut r = l.clone();
            h.process(&mut l, &mut r);
            10.0 * (l.iter().chain(&r).map(|x| x * x).sum::<f32>() / 9600.0).max(1e-20).log10()
        }).collect()
    }

    #[test]
    fn the_tail_falls_60_db_in_the_decay_time() {
        for (decay, size) in [(1000, 20), (2000, 60)] {
            let t = tail(&[(DECAY, decay), (SIZE, size), (HIGH_CUT, 8000)], 12);
            let fall = (t[3] - t[11]) / 0.8;
            assert!((fall * decay as f32 / 1000.0 - 60.0).abs() < 9.0, "{decay} {size}: {fall} dB/s {t:?}");
        }
    }

    #[test]
    fn frozen_it_neither_falls_nor_grows() {
        let mut v = SPEC.start();
        (v[DRY], v[MOD_DEPTH]) = (-600, 0);
        let mut h = Hall::new(48000, &v);
        let loud = |h: &mut Hall, x: f32| {
            let mut l: Vec<f32> = (0..24000).map(|i| x * sine(i as f32 * 330.0 / 48000.0)).collect();
            let mut r = l.clone();
            h.process(&mut l, &mut r);
            l.iter().map(|v| v * v).sum::<f32>()
        };
        loud(&mut h, 0.3);
        v[FREEZE] = 1;
        h.set(&v);
        loud(&mut h, 0.3);
        let a = loud(&mut h, 0.3);
        for _ in 0..10 {
            loud(&mut h, 0.3);
        }
        let b = loud(&mut h, 0.3);
        assert!(a > 0.0 && (b / a - 1.0).abs() < 0.35, "{a} {b}");
    }

    #[test]
    fn the_envelope_ducks_and_nothing_runs_away() {
        let loud = |scale: i32| {
            let mut v = SPEC.start();
            (v[DRY], v[TARGET], v[SCALE], v[LIMITER]) = (-600, 1, scale, 0);
            let mut h = Hall::new(48000, &v);
            let mut l: Vec<f32> = (0..48000).map(|i| 0.5 * sine(i as f32 * 440.0 / 48000.0)).collect();
            let mut r = l.clone();
            h.process(&mut l, &mut r);
            l[24000..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(loud(-1000) < 0.05 * loud(0) && loud(500) > loud(0));
        for forward in 0..2 {
            let t = tail(&[(PITCH, 1), (FORWARD, forward), (FB_GAIN, 1000), (DIRECT, 1000), (DECAY, 20000), (SIZE, 100), (CHARACTER, 0), (DIFFUSION, 1000)], 60);
            assert!(t.iter().all(|v| v.is_finite() && *v < 12.0), "{t:?}");
        }
    }
}
