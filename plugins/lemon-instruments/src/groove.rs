// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Groove: three oscillators with sync, FM and ring modulation, sixteen voice unison, a filter, two envelopes and
//! two LFOs with destinations, and ten effects with two controls each.
//!
//! It stands in for FL's GMS (Groove Machine Synth) and follows its manual page. The saved state of the original has no
//! public layout: a project's GMS channel plays this instrument's starting sound, and the file's bytes are kept.
//! The manual's own waveforms can't be used; the oscillators have eight computed ones. The effects' own LFOs are left
//! out: the two synth LFOs reach the pan and the volume instead.

use crate::def::{def, hertz, length, line, made, mid, names, pct, sec, semis, switch, tab, time, Def, Page, Unit, LENGTHS};
use crate::instrument;
use crate::parts::{drive, key_hz, pulse, saw, semitones, sine, smooth, sway, triangle, Adsr, Crusher, Echo, Env, Line, Noise, Phase, Phaser, Pole, Room, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const SHAPES: [&str; 8] = ["Sine", "Triangle", "Saw", "Square", "Pulse 25", "Organ", "Hollow", "Vowel"];
const DESTS: [&str; 8] = ["Off", "Pitch", "Cutoff", "Resonance", "Mod amount", "Osc mix", "Pan", "Volume"];
const FX: [&str; 10] = ["DIST", "CRSH", "FLNG", "PHSR", "LPF", "HPF", "ECHO", "RVRB", "PAN", "TRNC"];

const OSC: usize = 0; // shape, pitch, fine; three times
const MOD: usize = 9;
const MOD_AMOUNT: usize = 10;
const MIX2: usize = 11;
const MIX3: usize = 12;
const NOISE: usize = 13;
const INVERT: usize = 14;
const PHASE: usize = 15;
const UNI_PHASE: usize = 16;
const RETRIG: usize = 17;
const VOICES: usize = 18;
const STEREO: usize = 19;
const DETUNE: usize = 20;
const OCTAVE: usize = 21;
const SLIDE: usize = 22;
const MONO: usize = 23;
const TYPE: usize = 24;
const CUT: usize = 25;
const RES: usize = 26;
const KBD: usize = 27;
const EG: usize = 28; // attack, decay, amount, destination; twice
const LFO: usize = 36; // rate, length, amount, destination, shape, synced, retrigger; twice
const AMP: usize = 50;
const GAIN: usize = 54;
const OUT: usize = 55;
const PAN: usize = 56;
const PITCH: usize = 57;
const EFFECTS: usize = 58; // on, x, y; ten times

fn lfo_hz(v: i32) -> f64 {
    0.05 * 600f64.powf(f64::from(v) / 1000.0)
}

fn defs() -> Vec<Def> {
    let mut d = Vec::new();
    for n in 1..=3 {
        d.push(def(made(format!("osc{n}_shape")), made(format!("Oscillator {n} shape")), "", Unit::Named(&SHAPES), (0, 7), 2));
        d.push(semis(made(format!("osc{n}_pitch")), made(format!("Oscillator {n} pitch")), "PITCH", 24, if n == 3 { -12 } else { 0 }));
        d.push(def(made(format!("osc{n}_fine")), made(format!("Oscillator {n} fine pitch")), "FINE", Unit::Cents(1), (-100, 100), 0));
    }
    d.extend([
        names("modulation", "Modulation", &["Off", "Sync", "2 to 1 FM", "2 to 1 RM"], 0),
        pct("mod_amount", "Modulation amount", "AMOUNT", 300),
        pct("mix2", "Oscillator 2 mix", "OSC 2", 300),
        pct("mix3", "Oscillator 3 mix", "OSC 3", 0),
        pct("noise", "Noise mix", "NOISE", 0),
        switch("invert2", "Oscillator 2 inverted", "INV 2", false),
        pct("phase2", "Oscillator 2 phase", "OSC 2", 0),
        pct("unison_phase", "Unison phase", "UNISON", 500),
        switch("retrigger", "Oscillator 2 starts with the note", "RETRIG", true),
        def("voices", "Unison voices", "VOICES", Unit::Count, (1, 16), 3),
        pct("stereo", "Unison stereo", "STEREO", 600),
        pct("detune", "Unison detune", "DETUNE", 200),
        def("octave", "Octave", "OCTAVE", Unit::Count, (-3, 3), 0),
        time("slide", "Slide time", "SLIDE", 200),
        switch("mono", "One voice with slides", "MONO", false),
        names("filter_type", "Filter type", &["Low pass", "Band pass", "High pass"], 0),
        hertz("cutoff", "Filter cutoff", "CUTOFF", 720),
        pct("resonance", "Filter resonance", "RES", 200),
        pct("keyboard", "Keyboard to cutoff", "KBD", 200),
    ]);
    for n in 1..=2 {
        d.extend([
            time(made(format!("eg{n}_attack")), made(format!("Envelope {n} attack")), "ATK", 0),
            time(made(format!("eg{n}_decay")), made(format!("Envelope {n} decay")), "DEC", 350),
            mid(made(format!("eg{n}_amount")), made(format!("Envelope {n} amount")), "AMNT", if n == 1 { 250 } else { 0 }),
            names(made(format!("eg{n}_to")), made(format!("Envelope {n} destination")), &DESTS, if n == 1 { 2 } else { 0 }),
        ]);
    }
    for n in 1..=2 {
        d.extend([
            def(made(format!("lfo{n}_rate")), made(format!("LFO {n} rate")), "RATE", Unit::Hertz(lfo_hz), (0, 1000), 600),
            names(made(format!("lfo{n}_length")), made(format!("LFO {n} length when synced")), &LENGTHS, 8),
            mid(made(format!("lfo{n}_amount")), made(format!("LFO {n} amount")), "AMNT", 0),
            names(made(format!("lfo{n}_to")), made(format!("LFO {n} destination")), &DESTS, 2),
            names(made(format!("lfo{n}_shape")), made(format!("LFO {n} shape")), &["Sine", "Triangle", "Saw", "Square"], 0),
            switch(made(format!("lfo{n}_sync")), made(format!("LFO {n} in time with the song")), "SYNC", false),
            switch(made(format!("lfo{n}_retrigger")), made(format!("LFO {n} starts with the note")), "RETRIG", false),
        ]);
    }
    d.extend([
        time("attack", "Volume attack", "ATK", 60),
        time("decay", "Volume decay", "DEC", 450),
        pct("sustain", "Volume sustain", "SUS", 700),
        time("release", "Volume release", "REL", 280),
        pct("amplitude", "Amplitude", "AMP", 700),
        pct("output", "Output", "OUTPUT", 700),
        mid("pan", "Pan", "PAN", 0),
        semis("pitch", "Pitch", "PITCH", 24, 0),
    ]);
    // What each effect's two controls are called.
    let xy = [
        ("Distortion", ["amount", "low pass"], [400, 800]),
        ("Crusher", ["amount", "low pass"], [300, 900]),
        ("Flanger", ["depth", "feedback"], [500, 500]),
        ("Phaser", ["depth", "feedback"], [500, 500]),
        ("Low pass", ["cutoff", "resonance"], [600, 300]),
        ("High pass", ["cutoff", "resonance"], [300, 300]),
        ("Echo", ["feedback", "filter"], [400, 700]),
        ("Reverb", ["feedback", "level"], [500, 300]),
        ("Panning", ["position", "width"], [500, 500]),
        ("Trance", ["release", "drop"], [400, 700]),
    ];
    for (k, (name, controls, start)) in xy.into_iter().enumerate() {
        let id = FX[k].to_ascii_lowercase();
        d.push(pct(made(format!("{id}_x")), made(format!("{name} {}", controls[0])), "X", start[0]));
        d.push(pct(made(format!("{id}_y")), made(format!("{name} {}", controls[1])), "Y", start[1]));
        d.push(switch(made(format!("{id}_on")), name, "ON", false));
    }
    d
}

const PAGE: Page = Page {
    name: "Lemon Groove",
    word: "GROOVE",
    about: "Lemon Studio's groove synthesizer",
    secs: &[
        tab("SYNTH", "OSC 1", 1, 3),
        sec("OSC 2", 1, 3),
        sec("OSC 3", 1, 3),
        line("MODULATION", 1, 2),
        sec("MIX", 1, 4),
        sec("PHASE", 1, 3),
        line("UNISON", 1, 3),
        sec("KEYBOARD", 1, 3),
        sec("FILTER", 1, 4),
        line("EG 1", 1, 4),
        sec("EG 2", 1, 4),
        line("LFO 1", 1, 7),
        sec("LFO 2", 1, 7),
        line("LEVEL", 1, 5),
        sec("CHANNEL", 1, 3),
        tab("EFFECTS", "DIST", 1, 3),
        sec("CRSH", 1, 3),
        sec("FLNG", 1, 3),
        sec("PHSR", 1, 3),
        line("LPF", 1, 3),
        sec("HPF", 1, 3),
        sec("ECHO", 1, 3),
        sec("RVRB", 1, 3),
        line("PAN", 1, 3),
        sec("TRNC", 1, 3),
    ],
    picture: None,
    text: None,
};

pub struct Synth {
    noise: Noise,
    dist: [Pole; 2],
    crusher: Crusher,
    crush: [Pole; 2],
    flanger: [Line; 2],
    flange: Phase,
    phaser: Phaser,
    filters: [[Svf; 2]; 2],
    echo: Echo,
    room: Room,
    ear: [Line; 2],
    trance: f32,
}

const MOST: usize = 16;

pub struct Voice {
    phases: [[Phase; 3]; MOST],
    amp: Env,
    egs: [Env; 2],
    lfos: [Phase; 2],
    svf: [Svf; 2],
    noise: Noise,
}

/// One of the computed waves.
pub fn wave(shape: i32, t: f32, dt: f32) -> f32 {
    match shape {
        0 => sine(t),
        1 => triangle(t),
        2 => 0.75 * saw(t, dt),
        3 => 0.6 * pulse(t, dt, 0.5),
        4 => 0.6 * pulse(t, dt, 0.25),
        5 => 0.45 * (sine(t) + 0.7 * sine(2.0 * t) + 0.5 * sine(3.0 * t) + if dt < 0.05 { 0.4 * sine(8.0 * t) } else { 0.0 }),
        6 => 0.65 * (sine(t) + if dt < 0.08 { 0.35 * sine(3.0 * t) + 0.3 * sine(5.0 * t) } else { 0.0 }),
        // A burst that dies out within the cycle.
        _ => if dt < 0.06 { sine(5.0 * t) * (1.0 - t) * (1.0 - t) + 0.4 * sine(t) } else { sine(t) },
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        let short = (rate * 0.02) as usize;
        Synth {
            noise: Noise::new(17),
            dist: Default::default(),
            crusher: Crusher::default(),
            crush: Default::default(),
            flanger: [Line::new(short), Line::new(short)],
            flange: Phase(0.0),
            phaser: Phaser::default(),
            filters: Default::default(),
            echo: Echo::new(rate),
            room: Room::new(rate),
            ear: [Line::new(short), Line::new(short)],
            trance: 1.0,
        }
    }

    fn mode(&self, c: &Ctx) -> Mode {
        if c.on(MONO) { Mode::Legato } else { Mode::Poly(16) }
    }

    fn glide(&self, c: &Ctx) -> f32 {
        if c.on(MONO) { c.secs(SLIDE) } else { 0.0 }
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        let lfo = |k: usize| {
            let at = LFO + 7 * k;
            if c.on(at + 6) { 0.0 } else { (c.now() * f64::from(rate_of(c, at))).fract() as f32 }
        };
        let spread = c.n(UNI_PHASE);
        let second = c.n(PHASE) + if c.on(RETRIG) { 0.0 } else { self.noise.unit() };
        self.trance = 0.0;
        Voice {
            phases: std::array::from_fn(|k| {
                let at = if k == 0 { 0.0 } else { self.noise.unit() * spread };
                [Phase(at), Phase((at + second).fract()), Phase(at)]
            }),
            amp: Env::default(),
            egs: Default::default(),
            lfos: [Phase(lfo(0)), Phase(lfo(1))],
            svf: Default::default(),
            noise: Noise::new(self.noise.bits()),
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        // What the envelopes and LFOs add to each destination.
        let mut to = [0.0f32; DESTS.len()];
        for k in 0..2 {
            let at = EG + 4 * k;
            let shape = Adsr { attack: c.secs(at), hold: 0.0, decay: c.secs(at + 1), sustain: 0.0, release: 1.0 };
            for _ in 0..len {
                v.egs[k].step(&shape, dt);
            }
            to[c.v[at + 3].clamp(0, 7) as usize] += v.egs[k].level() * c.n(at + 2);
            let at = LFO + 7 * k;
            let t = v.lfos[k].step(rate_of(c, at) * len as f32 * dt);
            // Only the sine goes below zero.
            let x = match c.v[at + 4] {
                0 => sine(t),
                1 => 0.5 + 0.5 * triangle(t),
                2 => 1.0 - t,
                _ => 0.5 + 0.5 * sway(2, t, 0.0),
            };
            to[c.v[at + 3].clamp(0, 7) as usize] += x * c.n(at + 2);
        }
        let base = n.pitch + 12.0 * c.v[OCTAVE] as f32 + c.v[PITCH] as f32 + 12.0 * to[1];
        let pitch = |o: usize| base + c.v[OSC + 3 * o + 1] as f32 + c.v[OSC + 3 * o + 2] as f32 / 100.0;
        let voices = (c.v[VOICES].max(1) as usize).min(MOST);
        let (mix2, mix3) = ((c.n(MIX2) + to[5]).clamp(0.0, 1.0), c.n(MIX3));
        let amount = (c.n(MOD_AMOUNT) + to[4]).clamp(0.0, 1.0);
        let second = if c.on(INVERT) { -mix2 } else { mix2 };
        let level = (1.0 - c.n(NOISE)) / (voices as f32).sqrt();
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        for k in 0..voices {
            let x = if voices == 1 { 0.0 } else { 2.0 * k as f32 / (voices - 1) as f32 - 1.0 };
            let bend = semitones(x * c.n(DETUNE) * 0.6);
            let step: [f32; 3] = std::array::from_fn(|o| (key_hz(pitch(o)) * bend * dt).min(0.45));
            let side = if k % 2 == 0 { x } else { -x } * c.n(STEREO);
            let (gl, gr) = ((1.0 - side).min(1.0) * level, (1.0 + side).min(1.0) * level);
            let shape: [i32; 3] = std::array::from_fn(|o| c.v[OSC + 3 * o]);
            for i in 0..len {
                let p = &mut v.phases[k];
                let t2 = p[1].step(step[1]);
                let two = wave(shape[1], t2, step[1]);
                let t1 = p[0].step(step[0]);
                let one = match c.v[MOD] {
                    1 => {
                        // The first runs faster and starts again with its own pitch; its jump back is smoothed by a window.
                        let fast = t1 * (1.0 + 3.0 * amount);
                        let edge = ((1.0 - t1) * 12.0).min(1.0);
                        wave(shape[0], fast.fract(), step[0] * (1.0 + 3.0 * amount)) * edge
                    }
                    2 => wave(shape[0], (t1 + two * amount * 0.8).rem_euclid(1.0), step[0]),
                    3 => wave(shape[0], t1, step[0]) * (1.0 - amount + amount * two),
                    _ => wave(shape[0], t1, step[0]),
                };
                let three = if mix3 > 0.0 { let t = p[2].step(step[2]); wave(shape[2], t, step[2]) } else { 0.0 };
                let s = (one * (1.0 - mix2) + two * second) * (1.0 - mix3) + three * mix3;
                a[i] += s * gl;
                b[i] += s * gr;
            }
        }
        let cut = c.n(CUT) + c.n(KBD) * (n.pitch - 60.0) / 120.0 + 0.6 * to[2];
        let tuned = Tuned::new(20.0 * 1000f32.powf(cut.clamp(0.0, 1.0)), (c.n(RES) + to[3]).clamp(0.0, 1.0) * 0.96, c.rate);
        let shape = Adsr { attack: c.secs(AMP), hold: 0.0, decay: c.secs(AMP + 1), sustain: c.n(AMP + 2), release: c.secs(AMP + 3) };
        let gain = (0.3 + 0.7 * n.velocity) * c.n(GAIN) * (1.0 + to[7]).clamp(0.0, 2.0);
        let pan = to[6].clamp(-1.0, 1.0);
        let (gl, gr) = (gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0));
        let pick = |(low, band, high): (f32, f32, f32)| [low, band, high][c.v[TYPE].clamp(0, 2) as usize];
        for i in 0..len {
            let hiss = v.noise.next() * c.n(NOISE) * 0.5;
            let e = v.amp.step(&shape, dt);
            l[i] += pick(v.svf[0].step(a[i] + hiss, &tuned)) * e * gl;
            r[i] += pick(v.svf[1].step(b[i] + hiss, &tuned)) * e * gr;
        }
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        // Each effect's X, Y and switch.
        let fx = |k: usize| (c.on(EFFECTS + 3 * k + 2)).then(|| (c.n(EFFECTS + 3 * k), c.n(EFFECTS + 3 * k + 1)));
        let hz = |x: f32| 20.0 * 1000f32.powf(x);
        if let Some((x, y)) = fx(0) {
            let k = smooth(hz(y), c.rate);
            for (s, pole) in [(&mut *l, 0), (&mut *r, 1)] {
                s.iter_mut().for_each(|s| *s = self.dist[pole].step(drive(*s, x), k));
            }
        }
        if let Some((x, y)) = fx(1) {
            self.crusher.run(l, r, x);
            let k = smooth(hz(y), c.rate);
            for (s, pole) in [(&mut *l, 0), (&mut *r, 1)] {
                s.iter_mut().for_each(|s| *s = self.crush[pole].step(*s, k));
            }
        }
        if let Some((x, y)) = fx(2) {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let t = self.flange.step(0.25 / c.rate);
                let back = (1.0 + 7.0 * x * (0.5 + 0.5 * sine(t))) * 0.001 * c.rate;
                for (line, s) in self.flanger.iter_mut().zip([a, b]) {
                    let wet = line.read(back);
                    line.write(*s + wet * y * 0.92);
                    *s = 0.6 * (*s + wet);
                }
            }
        }
        if let Some((x, y)) = fx(3) {
            self.phaser.run(l, r, 0.3, 800.0, 3.0 * x, 0.92 * y, 1.0, c.rate);
        }
        for (k, high) in [(4, false), (5, true)] {
            if let Some((x, y)) = fx(k) {
                let t = Tuned::new(hz(x), 0.95 * y, c.rate);
                for (s, side) in [(&mut *l, 0), (&mut *r, 1)] {
                    for s in s {
                        let (low, _, hp) = self.filters[k - 4][side].step(*s, &t);
                        *s = if high { hp } else { low };
                    }
                }
            }
        }
        if let Some((x, y)) = fx(6) {
            self.echo.run(l, r, length(6, c.tempo), 0.95 * x, hz(y), 0.5, true);
        }
        if let Some((x, y)) = fx(7) {
            self.room.run(l, r, 0.4 + 8.0 * x * x, 1.0, 6000.0, y);
        }
        if let Some((x, y)) = fx(8) {
            // To one side: quieter and later in the other ear.
            let side = 2.0 * x - 1.0;
            let late = side.abs() * y * 0.0007 * c.rate;
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                self.ear[0].write(*a);
                self.ear[1].write(*b);
                *a = self.ear[0].read(if side > 0.0 { late } else { 0.0 }) * (1.0 - side).min(1.0);
                *b = self.ear[1].read(if side < 0.0 { late } else { 0.0 }) * (1.0 + side).min(1.0);
            }
        }
        if let Some((x, y)) = fx(9) {
            // Down on every beat, and back up over the release.
            let beat = length(8, c.tempo) * c.rate;
            for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                let t = ((c.time + i as u64) as f32 % beat) / beat;
                let up = (t / (0.05 + 0.95 * x)).min(1.0);
                self.trance += ((1.0 - y * (1.0 - up)) - self.trance) * 0.01;
                *a *= self.trance;
                *b *= self.trance;
            }
        }
        let pan = c.n(PAN);
        let gain = c.n(OUT) * 1.3;
        l.iter_mut().for_each(|s| *s *= gain * (1.0 - pan).min(1.0));
        r.iter_mut().for_each(|s| *s *= gain * (1.0 + pan).min(1.0));
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let on = |k: usize| c.on(EFFECTS + 3 * k + 2);
        let x = |k: usize| c.n(EFFECTS + 3 * k);
        let echo = if on(6) { crate::mini::echo_tail(length(6, c.tempo), 0.95 * x(6)) } else { 0.1 };
        if on(7) { echo + 0.4 + 8.0 * x(7) * x(7) } else { echo }
    }

    fn reset(&mut self) {
        self.echo.clear();
        self.room.clear();
        self.flanger.iter_mut().for_each(Line::clear);
        self.ear.iter_mut().for_each(Line::clear);
        self.phaser = Phaser::default();
        self.filters = Default::default();
    }
}

/// How often an LFO whose settings start at `at` goes round.
fn rate_of(c: &Ctx, at: usize) -> f32 {
    if c.on(at + 5) { 1.0 / length(c.v[at + 1], c.tempo) } else { lfo_hz(c.v[at]) as f32 }
}

instrument!(Groove, Synth, PAGE, defs(), "lemon-groove", b"LemonStudioGroov", [Synthesizer], &["GMS", "Groove Machine Synth"]);
