// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Mini: one oscillator with ten characters and a modifier, a filter, two envelopes, an LFO in time with the
//! song, and delay, chorus, phaser and distortion.
//!
//! It stands in for FL's MiniSynth and follows its manual page. The saved state of the original has no public layout:
//! a project's MiniSynth channel plays this instrument's starting sound, and the file's bytes are kept.

use crate::def::{hertz, length, line, mid, names, pct, sec, semis, synced, time, Def, Page};
use crate::instrument;
use crate::parts::{drive, key_hz, pulse, saw, Adsr, Chorus, Crusher, Echo, Env, Noise, Phase, Phaser, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const WAVES: [&str; 10] = ["Saw", "Saw + Saw", "Pulse", "Square + Saw", "Square + Square", "Super saw", "Bell", "Deaf saw", "Spread 1", "Spread 2"];

const WAVE: usize = 0;
const MODE: usize = 1;
const TRANSPOSE: usize = 2;
const MODIFIER: usize = 3;
const NOISE: usize = 4;
const AMP: usize = 5;
const CUT: usize = 9;
const RES: usize = 10;
const KEY: usize = 11;
const VEL: usize = 12;
const FENV: usize = 13;
const F_AMOUNT: usize = 17;
const LFO_SHAPE: usize = 18;
const LFO_DEST: usize = 19;
const LFO_RATE: usize = 20;
const LFO_AMOUNT: usize = 21;
const DELAY: usize = 22;
const CHORUS: usize = 26;
const PHASER: usize = 29;
const OVERDRIVE: usize = 34;
const DECIMATOR: usize = 35;
const VOLUME: usize = 36;

const DEFS: [Def; 37] = [
    crate::def::def("wave", "Waveform", "", crate::def::Unit::Listed(&WAVES), (0, 9), 0),
    names("mode", "Voice mode", &["Poly", "Mono", "Lead"], 0),
    semis("transpose", "Transpose", "TRANSP", 12, 0),
    pct("modifier", "Modifier", "MODIFIER", 500),
    pct("noise", "Noise", "NOISE", 0),
    time("attack", "Volume attack", "ATT", 40),
    time("decay", "Volume decay", "DEC", 400),
    pct("sustain", "Volume sustain", "SUS", 700),
    time("release", "Volume release", "REL", 270),
    hertz("cutoff", "Filter cutoff", "CUT", 620),
    pct("resonance", "Filter resonance", "RES", 200),
    mid("key", "Key to cutoff", "KEY", 200),
    mid("velocity", "Velocity to cutoff", "VEL", 150),
    time("filter_attack", "Filter attack", "ATT", 0),
    time("filter_decay", "Filter decay", "DEC", 400),
    pct("filter_sustain", "Filter sustain", "SUS", 300),
    time("filter_release", "Filter release", "REL", 270),
    mid("filter_amount", "Filter envelope amount", "AMOUNT", 300),
    names("lfo_shape", "LFO shape", &["Sine", "Saw", "Square"], 0),
    names("lfo_to", "LFO destination", &["Filter", "Frequency", "Oscillator"], 0),
    synced("lfo_rate", "LFO rate", 8),
    mid("lfo_amount", "LFO amount", "AMOUNT", 0),
    synced("delay_time", "Delay time", 6),
    pct("delay_feedback", "Delay feedback", "FEEDBK", 350),
    hertz("delay_filter", "Delay filter", "FILTER", 750),
    pct("delay_mix", "Delay mix", "MIX", 0),
    pct("chorus_rate", "Chorus rate", "RATE", 300),
    pct("chorus_depth", "Chorus modulation", "MOD", 400),
    pct("chorus_mix", "Chorus mix", "MIX", 0),
    synced("phaser_rate", "Phaser rate", 11),
    pct("phaser_width", "Phaser width", "WIDTH", 500),
    pct("phaser_feedback", "Phaser feedback", "FEEDBK", 400),
    hertz("phaser_frequency", "Phaser frequency", "FREQ", 550),
    pct("phaser_mix", "Phaser mix", "MIX", 0),
    pct("overdrive", "Overdrive", "OVERDR", 0),
    pct("decimator", "Decimator", "DECIM", 0),
    pct("volume", "Volume", "VOLUME", 700),
];

const PAGE: Page = Page {
    name: "Lemon Mini",
    word: "MINI",
    about: "Lemon Studio's small synthesizer",
    secs: &[
        line("OSCILLATOR", 2, 5),
        sec("VOLUME", 2, 4),
        sec("FILTER", 2, 4),
        sec("FILTER ENVELOPE", 2, 5),
        line("LFO", 1, 4),
        sec("DELAY", 1, 4),
        sec("CHORUS", 1, 3),
        line("PHASER", 1, 5),
        sec("DISTORTION", 1, 2),
        sec("OUT", 1, 1),
    ],
    picture: None,
    text: None,
};

pub struct Synth {
    noise: Noise,
    echo: Echo,
    chorus: Chorus,
    phaser: Phaser,
    crusher: Crusher,
}

pub struct Voice {
    phases: [Phase; 8],
    amp: Env,
    filter: Env,
    svf: [Svf; 2],
    lfo: Phase,
    noise: Noise,
}

impl Voice {
    /// The oscillator over `l` and `r`: `m` is the modifier, 0..1.
    fn oscillate(&mut self, wave: i32, key: f32, m: f32, rate: f32, l: &mut [f32], r: &mut [f32]) {
        let step = |semis: f32| (key_hz(key + semis) / rate).min(0.45);
        let wide = (m - 0.5) * 48.0;
        let p = &mut self.phases;
        for (a, b) in l.iter_mut().zip(r) {
            let mut mono = 0.0;
            match wave {
                0 => {
                    let d = step(0.0);
                    let t = p[0].step(d);
                    // At either end the square is gone and the saw is left.
                    let w = (4.0 * m * (1.0 - m)).sqrt();
                    mono = 0.6 * saw(t, d) + 0.5 * w * pulse(t, d, m.clamp(0.02, 0.98));
                }
                1 | 3 | 4 => {
                    let (d, e) = (step(0.0), step(wide));
                    let (t, u) = (p[0].step(d), p[1].step(e));
                    let one = if wave == 1 { saw(t, d) } else { 0.8 * pulse(t, d, 0.5) };
                    let two = if wave == 4 { 0.8 * pulse(u, e, 0.5) } else { saw(u, e) };
                    mono = 0.5 * (one + two);
                }
                2 => {
                    // Two pulses half a cycle apart: they cancel at the ends of the width.
                    let d = step(0.0);
                    let t = p[0].step(d);
                    let w = 0.5 * m;
                    mono = 0.45 * (pulse(t, d, 0.5) - pulse((t + 0.5 + w).fract(), d, 0.5));
                }
                5 => {
                    for (k, p) in p.iter_mut().enumerate() {
                        let x = k as f32 / 3.5 - 1.0;
                        let d = step(x * m * 0.6);
                        let s = saw(p.step(d), d) * 0.26;
                        // Every other one to the other side.
                        let side = if k % 2 == 0 { x } else { -x };
                        *a += s * (1.0 - side).min(1.0);
                        *b += s * (1.0 + side).min(1.0);
                    }
                    continue;
                }
                6 => {
                    let d = step(0.0);
                    let t = p[0].step(d);
                    // Partials that no string has, more of them as the modifier opens.
                    mono = 0.45 * saw(t, d);
                    for (k, (ratio, level)) in [(2.76, 0.5), (5.4, 0.35), (8.93, 0.22)].into_iter().enumerate() {
                        let d = d * ratio;
                        let t = p[k + 1].step(d);
                        if d < 0.45 {
                            mono += level * m * crate::parts::sine(t);
                        }
                    }
                }
                7 => {
                    let d = step(0.0);
                    let t = p[0].step(d);
                    mono = 0.5 * (saw(t, d) - saw((t + 0.02 + 0.96 * m).fract(), d));
                }
                _ => {
                    let chord = if wave == 8 { [-12.0, 0.0, 12.0] } else { [0.0, 7.0, 12.0] };
                    for (k, semis) in chord.into_iter().enumerate() {
                        let d = step(semis + (k as f32 - 1.0) * (m - 0.5) * 0.8);
                        mono += 0.36 * saw(p[k].step(d), d);
                    }
                }
            }
            *a += mono;
            *b += mono;
        }
    }
}

impl Synth {
    fn adsr(c: &Ctx, at: usize) -> Adsr {
        Adsr { attack: c.secs(at), hold: 0.0, decay: c.secs(at + 1), sustain: c.n(at + 2), release: c.secs(at + 3) }
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth { noise: Noise::new(11), echo: Echo::new(rate), chorus: Chorus::new(rate), phaser: Phaser::default(), crusher: Crusher::default() }
    }

    fn mode(&self, c: &Ctx) -> Mode {
        match c.v[MODE] {
            0 => Mode::Poly(8),
            1 => Mode::Mono,
            _ => Mode::Legato,
        }
    }

    fn glide(&self, c: &Ctx) -> f32 {
        if c.v[MODE] == 0 { 0.0 } else { 0.09 }
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        let hz = 1.0 / length(c.v[LFO_RATE], c.tempo);
        Voice {
            phases: std::array::from_fn(|k| Phase(if k == 0 { 0.0 } else { self.noise.unit() })),
            amp: Env::default(),
            filter: Env::default(),
            svf: Default::default(),
            lfo: Phase((c.now() * f64::from(hz)).fract() as f32),
            noise: Noise::new(self.noise.bits()),
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            v.amp.retrigger();
            v.filter.retrigger();
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.filter.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        let t = v.lfo.step(len as f32 * dt / length(c.v[LFO_RATE], c.tempo));
        let lfo = [crate::parts::sine(t), 1.0 - 2.0 * t, if t < 0.5 { 1.0 } else { -1.0 }][c.v[LFO_SHAPE].clamp(0, 2) as usize] * c.n(LFO_AMOUNT);
        let to = |d: i32| if c.v[LFO_DEST] == d { lfo } else { 0.0 };
        let pitch = n.pitch + c.v[TRANSPOSE] as f32 + to(1) * 12.0;
        let modifier = (c.n(MODIFIER) + to(2) * 0.5).clamp(0.0, 1.0);
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        v.oscillate(c.v[WAVE], pitch, modifier, c.rate, &mut a[..len], &mut b[..len]);
        let (amp, fil) = (Self::adsr(c, AMP), Self::adsr(c, FENV));
        for _ in 0..len {
            v.filter.step(&fil, dt);
        }
        let cut = c.n(CUT) + c.n(KEY) * (n.pitch - 60.0) / 120.0 + c.n(VEL) * (n.velocity - 0.5) * 0.6 + c.n(F_AMOUNT) * v.filter.level() * 0.7 + to(0) * 0.4;
        let tuned = Tuned::new(20.0 * 1000f32.powf(cut.clamp(0.0, 1.0)), c.n(RES) * 0.95, c.rate);
        let gain = 0.35 + 0.65 * n.velocity;
        for i in 0..len {
            let hiss = v.noise.next() * c.n(NOISE) * 0.5;
            let e = v.amp.step(&amp, dt) * gain * 0.55;
            l[i] += v.svf[0].step(a[i] + hiss, &tuned).0 * e;
            r[i] += v.svf[1].step(b[i] + hiss, &tuned).0 * e;
        }
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x = drive(*x, c.n(OVERDRIVE));
        }
        self.crusher.run(l, r, c.n(DECIMATOR));
        if c.v[PHASER + 4] > 0 {
            let hz = 1.0 / length(c.v[PHASER], c.tempo);
            self.phaser.run(l, r, hz, c.hz(PHASER + 3), 3.0 * c.n(PHASER + 1), 0.9 * c.n(PHASER + 2), c.n(PHASER + 4), c.rate);
        }
        if c.v[CHORUS + 2] > 0 {
            self.chorus.run(l, r, 0.1 + 4.0 * c.n(CHORUS), c.n(CHORUS + 1), c.n(CHORUS + 2));
        }
        if c.v[DELAY + 3] > 0 {
            self.echo.run(l, r, length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1), c.hz(DELAY + 2), c.n(DELAY + 3), false);
        }
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= c.n(VOLUME) * 1.4;
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        if c.v[DELAY + 3] > 0 { echo_tail(length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1)) } else { 0.1 }
    }

    fn reset(&mut self) {
        self.echo.clear();
        self.chorus.clear();
        self.phaser = Phaser::default();
    }
}

/// Seconds until echoes `time` apart are 60 dB down.
pub fn echo_tail(time: f32, feedback: f32) -> f32 {
    let time = time.min(Echo::LONGEST);
    if feedback < 0.01 { 2.0 * time } else { (time * (1.0 - 6.9 / feedback.ln())).min(60.0) }
}

instrument!(Mini, Synth, PAGE, DEFS, "lemon-mini", b"LemonStudioMiniS", [Synthesizer], &["MiniSynth"]);
