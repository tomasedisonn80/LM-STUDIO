// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Analog: three oscillators with octave and warm doubling, a state variable filter whose outputs mix, two
//! envelopes, an LFO and a chorus.
//!
//! It plays the channels of FL's SimSynth. The controls are its manual page's; the saved state's layout and the scales
//! of the pitch and the LFO are DawVert's. The state has fields nobody has named in public, the ring modulation switch
//! among them, so ring modulation is left as the file has it and does not sound. The filter's range is Lemon Studio's.

use std::sync::LazyLock;

use crate::def::{line, made, sec, Def, Page, Unit};
use crate::instrument;
use crate::parts::{key_hz, pulse, saw, semitones, sine, sway, triangle, Adsr, Chorus, Env, Noise, Phase, Svf, Tuned};
use crate::state::{double, int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const SHAPES: [&str; 5] = ["Triangle", "Saw", "Pulse", "Sine", "Noise"];
const LFO_SHAPES: [&str; 5] = ["Triangle", "Saw", "Square", "Sine", "Noise"];

// An oscillator's settings, from its first.
const PW: usize = 0;
const COARSE: usize = 1;
const FINE: usize = 2;
const LEVEL: usize = 3;
const TO_LFO: usize = 4;
const TO_ENV: usize = 5;
const SHAPE: usize = 6;
const ON: usize = 7;
const O1: usize = 8;
const O2: usize = 9;
const WARM: usize = 10;
const OSC: usize = 11;

const LFO: usize = 3 * OSC;
const LFO_DELAY: usize = LFO;
const LFO_RATE: usize = LFO + 1;
const LFO_SHAPE: usize = LFO + 2;
const LFO_ON: usize = LFO + 3;
const LFO_RETRIG: usize = LFO + 4;
const SVF: usize = LFO + 5;
const CUT: usize = SVF;
const EMPH: usize = SVF + 1;
const F_ENV: usize = SVF + 2;
const F_LFO: usize = SVF + 3;
const F_KEY: usize = SVF + 4;
const HIGH: usize = SVF + 5;
const BAND: usize = SVF + 6;
const F_ATT: usize = SVF + 7;
const SVF_ON: usize = SVF + 11;
const TRACK: usize = SVF + 12;
const AMP: usize = SVF + 13;
const VOLUME: usize = AMP + 4;
const CHORUS: usize = AMP + 5;
const COUNT: usize = AMP + 6;

/// Where a setting is in the file's state.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Double(usize),
    /// A double holding a tenth per step.
    Shape(usize),
    Int(usize),
}

/// The doubles, 76 bytes of something else, then the ints.
const DOUBLES: usize = 44;
const INTS: usize = DOUBLES * 8 + 76;

static TABLE: LazyLock<Vec<(Def, Field)>> = LazyLock::new(|| {
    use Field::{Double, Int, Shape};
    let mut t = Vec::new();
    let pct = |start| (Unit::Percent(1000), (0, 1000), start);
    let mut add = |id: String, name: String, cap: &'static str, (unit, range, start), field| {
        t.push((Def { id: made(id), name: made(name), cap, unit, range, start }, field));
    };
    // The file's knobs run 0 to 1; these have nothing in the middle.
    let half = (Unit::Signed(500), (-500, 500), 0);
    for o in 0..3 {
        let (n, d, i) = (o + 1, 7 * o, 4 * o);
        let id = |s: &str| format!("osc{n}_{s}");
        let name = |s: &str| format!("Oscillator {n} {s}");
        add(id("pw"), name("pulse width"), "PW", pct(500), Double(d));
        add(id("coarse"), name("coarse pitch"), "CRS", half, Double(d + 1));
        add(id("fine"), name("fine pitch"), "FINE", (Unit::Signed(500), (-500, 500), [0, 30, -30][o]), Double(d + 2));
        add(id("level"), name("level"), "LVL", pct(700), Double(d + 3));
        add(id("lfo"), name("LFO to pitch"), "LFO", half, Double(d + 4));
        add(id("env"), name("envelope to pitch"), "ENV", half, Double(d + 5));
        add(id("shape"), name("shape"), "", (Unit::Named(&SHAPES), (0, 4), 1), Shape(d + 6));
        add(id("on"), name("on"), "ON", (Unit::Switch, (0, 1), i32::from(o < 2)), Int(i));
        add(id("octave1"), name("octave up"), "1", (Unit::Switch, (0, 1), 0), Int(i + 1));
        add(id("octave2"), name("two octaves up"), "2", (Unit::Switch, (0, 1), 0), Int(i + 2));
        add(id("warm"), name("warm"), "WARM", (Unit::Switch, (0, 1), 0), Int(i + 3));
    }
    let s = |s: &str| s.to_string();
    let on = |v| (Unit::Switch, (0, 1), v);
    add(s("lfo_delay"), s("LFO delay"), "DEL", pct(0), Double(21));
    add(s("lfo_rate"), s("LFO rate"), "RATE", (Unit::Hertz(lfo_hz), (0, 1000), 700), Double(22));
    add(s("lfo_shape"), s("LFO shape"), "", (Unit::Named(&LFO_SHAPES), (0, 4), 0), Shape(24));
    add(s("lfo_on"), s("LFO on"), "ON", on(0), Int(12));
    add(s("lfo_retrigger"), s("LFO retrigger"), "RETRIG", on(1), Int(13));
    add(s("filter_cutoff"), s("Filter cutoff"), "CUT", (Unit::Hertz(crate::def::cutoff), (0, 1000), 700), Double(26));
    add(s("filter_emphasis"), s("Filter emphasis"), "EMPH", pct(150), Double(27));
    add(s("filter_env"), s("Envelope to cutoff"), "ENV", (Unit::Signed(500), (-500, 500), 150), Double(28));
    add(s("filter_lfo"), s("LFO to cutoff"), "LFO", half, Double(29));
    add(s("filter_key"), s("Key to cutoff"), "KB", half, Double(30));
    add(s("filter_high"), s("Filter high pass"), "HIGH", pct(0), Double(32));
    add(s("filter_band"), s("Filter band pass"), "BAND", pct(0), Double(33));
    let time = |start| (Unit::Time(env_seconds), (0, 1000), start);
    add(s("filter_attack"), s("Filter attack"), "ATT", time(0), Double(40));
    add(s("filter_decay"), s("Filter decay"), "DEC", time(450), Double(41));
    add(s("filter_sustain"), s("Filter sustain"), "SUS", pct(400), Double(42));
    add(s("filter_release"), s("Filter release"), "REL", time(300), Double(43));
    add(s("filter_on"), s("Filter on"), "ON", on(1), Int(14));
    add(s("filter_track_amp"), s("Filter follows the volume envelope"), "TRACK AMP", on(0), Int(16));
    add(s("amp_attack"), s("Volume attack"), "ATT", time(0), Double(35));
    add(s("amp_decay"), s("Volume decay"), "DEC", time(500), Double(36));
    add(s("amp_sustain"), s("Volume sustain"), "SUS", pct(700), Double(37));
    add(s("amp_release"), s("Volume release"), "REL", time(250), Double(38));
    add(s("volume"), s("Volume"), "LVL", pct(700), Double(39));
    add(s("chorus"), s("Chorus"), "CHORUS", on(0), Int(18));
    assert_eq!(t.len(), COUNT);
    t
});

/// 1/32 to 32 Hz.
fn lfo_hz(v: i32) -> f64 {
    2f64.powf((f64::from(v) * 0.998 + 1.0 - 500.0) / 100.0)
}

/// 0 to 4 s.
fn env_seconds(v: i32) -> f64 {
    (2.0 * f64::from(v) / 1000.0).powi(3) / 2.0
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|(d, _)| Def { ..*d }).collect()
}

const PAGE: Page = Page {
    name: "Lemon Analog",
    word: "ANALOG",
    about: "Lemon Studio's analog style synthesizer",
    secs: &[line("OSC 1", 2, OSC), sec("OSC 2", 2, OSC), sec("OSC 3", 2, OSC), line("LFO", 2, 5), sec("FILTER", 2, 13), sec("VOLUME", 2, 6)],
    picture: None,
    text: None,
};

pub struct Synth {
    noise: Noise,
    chorus: Chorus,
    seed: u32,
}

pub struct Voice {
    /// Each oscillator's own wave, the two octaves and the warm one.
    phases: [[Phase; 4]; 3],
    amp: Env,
    filter: Env,
    svf: [Svf; 1],
    lfo: Phase,
    held: f32,
    t: f32,
    noise: Noise,
}

fn wave(shape: i32, t: f32, dt: f32, pw: f32, noise: &mut Noise) -> f32 {
    match shape {
        0 => triangle(t) * 1.1,
        1 => saw(t, dt) * 0.7,
        // A width of a half is a square; the ends keep a sliver.
        2 => pulse(t, dt, 0.03 + 0.94 * pw) * 0.6,
        // From a plain sine to its fourth power.
        3 => {
            let s = sine(t);
            s + (s * s * s.abs() * s - s) * (2.0 * (pw - 0.5)).max(0.0)
        }
        _ => noise.next() * 0.6,
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth { noise: Noise::new(3), chorus: Chorus::new(rate), seed: 1 }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(24)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        self.seed = self.seed.wrapping_add(1);
        let hz = lfo_hz(c.v[LFO_RATE]);
        Voice {
            phases: std::array::from_fn(|_| std::array::from_fn(|k| Phase(if k == 3 { self.noise.unit() } else { 0.0 }))),
            amp: Env::default(),
            filter: Env::default(),
            svf: Default::default(),
            // One that is not started again by the note is where it would be had it run on.
            lfo: Phase(if c.on(LFO_RETRIG) { 0.0 } else { (c.now() * hz).fract() as f32 }),
            held: self.noise.next(),
            t: 0.0,
            noise: Noise::new(self.seed),
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.filter.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        let adsr = |at: usize| Adsr {
            attack: env_seconds(c.v[at]) as f32,
            hold: 0.0,
            decay: env_seconds(c.v[at + 1]) as f32,
            sustain: c.n(at + 2),
            release: env_seconds(c.v[at + 3]) as f32,
        };
        let (amp, fil) = (adsr(AMP), adsr(F_ATT));
        let lfo = if c.on(LFO_ON) {
            let step = lfo_hz(c.v[LFO_RATE]) as f32 * len as f32 * dt;
            if v.lfo.0 + step >= 1.0 {
                v.held = v.noise.next();
            }
            let t = v.lfo.step(step);
            let delay = env_seconds(c.v[LFO_DELAY]) as f32;
            sway(c.v[LFO_SHAPE], t, v.held) * if delay > 0.0 { (v.t / delay).min(1.0) } else { 1.0 }
        } else {
            0.0
        };
        let mut out = [0.0f32; STEP];
        let env = v.amp.level();
        for o in 0..3 {
            let at = o * OSC;
            if !c.on(at + ON) {
                continue;
            }
            let half = |k: usize| c.v[at + k] as f32 / 500.0;
            // As SimSynth's manual has them: coarse, the LFO and the envelope reach two octaves, one to either side; fine
            // a semitone to either side.
            let pitch = n.pitch + (half(COARSE) * 12.0).round() + half(FINE) + half(TO_LFO) * 12.0 * lfo + half(TO_ENV) * 12.0 * env;
            let step = (key_hz(pitch) * dt).min(0.45);
            let (shape, pw, level) = (c.v[at + SHAPE], c.n(at + PW), c.n(at + LEVEL) * 0.33);
            let extra = [(true, 1.0, 1.0), (c.on(at + O1), 2.0, 0.5), (c.on(at + O2), 4.0, 0.5), (c.on(at + WARM), semitones(0.09), 0.8)];
            for (k, (on, times, gain)) in extra.into_iter().enumerate() {
                if !on || step * times > 0.45 || (shape == 4 && k > 0) {
                    continue;
                }
                let step = step * times;
                for x in &mut out[..len] {
                    let t = v.phases[o][k].step(step);
                    *x += wave(shape, t, step, pw, &mut v.noise) * level * gain;
                }
            }
        }
        for _ in 0..len {
            v.filter.step(&fil, dt);
        }
        if c.on(SVF_ON) {
            let e = if c.on(TRACK) { env } else { v.filter.level() };
            let half = |k: usize| c.v[k] as f32 / 500.0;
            let cut = c.v[CUT] as f32 / 1000.0 + half(F_ENV) * e + half(F_LFO) * 0.5 * lfo + half(F_KEY) * (n.pitch - 60.0) / 120.0;
            let hz = 20.0 * 1000f32.powf(cut.clamp(0.0, 1.0));
            let tuned = Tuned::new(hz, c.n(EMPH), c.rate);
            let (high, band) = (c.n(HIGH), c.n(BAND));
            for x in &mut out[..len] {
                let (lp, bp, hp) = v.svf[0].step(*x, &tuned);
                *x = (lp * (1.0 - high) + hp * high) * (1.0 - band) + bp * band;
            }
        }
        let gain = c.n(VOLUME) * (0.25 + 0.75 * n.velocity) * 2.0;
        for i in 0..len {
            let x = out[i] * v.amp.step(&amp, dt) * gain;
            l[i] += x;
            r[i] += x;
        }
        v.t += len as f32 * dt;
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        if c.on(CHORUS) {
            self.chorus.run(l, r, 0.6, 0.35, 0.8);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        if c.on(CHORUS) { 0.05 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.chorus.clear();
    }
}

/// The value a table's setting has for the file's 0..1.
fn from_double(d: &Def, x: f64) -> i32 {
    let middle = if d.range.0 < 0 { 0.5 } else { 0.0 };
    ((x - middle) * 1000.0).round().clamp(-2e9, 2e9) as i32
}

instrument!(Analog, Synth, PAGE, defs(), "lemon-analog", b"LemonStudioAnalg", [Synthesizer], &["SimSynth", "SimSynth Live"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        for ((d, field), v) in TABLE.iter().zip(v) {
            *v = match *field {
                Field::Double(k) => double(own, 8 * k).map(|x| from_double(d, x)),
                Field::Shape(k) => double(own, 8 * k).map(|x| (x * 10.0).round() as i32),
                Field::Int(k) => int(own, INTS + 4 * k).map(|x| i32::from(x != 0)),
            }
            .unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; INTS + 80]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        let (d, field) = &TABLE[k];
        let (at, x) = match *field {
            Field::Double(k) => (8 * k, f64::from(v) / 1000.0 + if d.range.0 < 0 { 0.5 } else { 0.0 }),
            Field::Shape(k) => (8 * k, f64::from(v) / 10.0),
            Field::Int(k) => return put_int(own, INTS + 4 * k, v),
        };
        if let Some(s) = own.get_mut(at..at + 8) {
            s.copy_from_slice(&x.to_le_bytes());
        }
    }
);
