// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Duo: two saw or pulse oscillators with ring modulation and hard sync, noise, a ladder filter, wide unison, an
//! arpeggiator, a gate that chops in sixteen steps, delay and chorus.
//!
//! It plays the channels of FL's PoiZone, whose manual page its controls follow. The saved state's layout is not
//! public: a file's bytes are kept, and only the kind of patch is guessed from its name.

use super::{
    adsr, arpeggio, cents, count, division, patch_of, rate, sides, speed, spread, suit, table, Echoes, Echoing, Edged,
    Ladder, Pass, Patch, Run, Rung, Sway, DIVISIONS, SYNCS,
};
use crate::def::{hertz, line, mid, names, pct, sec, switch, tab, time, Page};
use crate::instrument;
use crate::parts::{key_hz, Env, Line, Noise, Phase};
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

const TIMES: [&str; 16] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];

table! {
    BALANCE = pct("osc_balance", "Balance of A and B", "A - B", 500),
    NOISE = pct("noise", "Noise", "NOISE", 0),
    A_PULSE = switch("a_pulse", "Oscillator A pulse", "PULSE", false),
    A_RING = switch("a_ring", "Oscillator A ring modulation", "RING", false),
    A_SYNC = switch("a_sync", "Oscillator A sync", "SYNC", false),
    A_PW = pct("a_pw", "Oscillator A pulse width", "PW", 1000),
    B_PULSE = switch("b_pulse", "Oscillator B pulse", "PULSE", false),
    B_PW = pct("b_pw", "Oscillator B pulse width", "PW", 1000),
    B_PITCH = count("b_pitch", "Oscillator B pitch", "PITCH", (-24, 24), 0),
    B_DETUNE = cents("b_detune", "Oscillator B detune", "DETUNE", (0, 50), 8),
    MODE = names("filter_mode", "Filter mode", &["LP", "BP", "HP"], 0),
    CUT = hertz("filter_cutoff", "Cutoff", "CUTOFF", 750),
    RES = pct("filter_resonance", "Resonance", "RESO", 150),
    KEY = pct("filter_key", "Key to cutoff", "KEYTRK", 300),
    VEL = pct("filter_velocity", "Velocity to cutoff", "VELTRK", 0),
    A_ATT = time("amp_attack", "Volume attack", "A", 0),
    A_DEC = time("amp_decay", "Volume decay", "D", 400),
    A_SUS = pct("amp_sustain", "Volume sustain", "S", 800),
    A_REL = time("amp_release", "Volume release", "R", 280),
    E_DEST = names("env_dest", "Envelope to", &["Cutoff", "Freq A", "Freq A B", "PW A", "PW A B"], 0),
    E_AMOUNT = mid("env_amount", "Envelope amount", "AMOUNT", 200),
    E_ATT = time("env_attack", "Envelope attack", "A", 0),
    E_DEC = time("env_decay", "Envelope decay", "D", 400),
    E_SUS = pct("env_sustain", "Envelope sustain", "S", 0),
    E_REL = time("env_release", "Envelope release", "R", 280),
    L_DEST = names("lfo_dest", "LFO to", &["Cutoff", "Freq A", "Freq A B", "PW A", "PW A B", "Pan"], 0),
    L_AMOUNT = mid("lfo_amount", "LFO amount", "AMOUNT", 0),
    L_RATE = rate("lfo_rate", "LFO rate", "RATE", 600),
    L_SHAPE = names("lfo_shape", "LFO shape", &["Saw", "Pulse", "Triangle", "Sine", "Random"], 2),
    L_SYNC = names("lfo_sync", "LFO tempo sync", &SYNCS, 0),
    L_RETRIG = switch("lfo_retrigger", "LFO retrigger", "RETRIG", false),
    W_DEST = names("wheel_dest", "Mod wheel to", &["Cutoff", "LFO", "Freq A", "PW A", "PW A B"], 0),
    W_AMOUNT = mid("wheel_amount", "Mod wheel amount", "AMOUNT", 0),
    BEND = count("bend_range", "Pitch bend range", "BEND", (0, 24), 2),
    UNISON = count("unison", "Unison voices", "UNISON", (1, 16), 1),
    U_DETUNE = pct("unison_detune", "Unison detune", "DETUNE", 250),
    U_PAN = pct("unison_pan", "Unison panning", "PAN", 700),
    U_OCT = switch("unison_octave", "Every other unison voice an octave up", "OCT", false),
    MONO = switch("mono", "Mono", "MONO", false),
    HELD = switch("glide_held", "Glide between held notes only", "HELD", false),
    STATIC = switch("glide_static", "Glide time does not depend on the distance", "STATIC", true),
    POLY = count("polyphony", "Polyphony", "POLY", (1, 32), 16),
    GLIDE = time("glide", "Glide time", "GLIDE", 0),
    TRANSPOSE = count("transpose", "Transpose", "TRANSP", (-24, 24), 0),
    TUNE = cents("tune", "Fine tune", "TUNE", (-100, 100), 0),
    GAIN = pct("gain", "Gain", "GAIN", 700),
    ARP = names("arp_mode", "Arpeggiator", &["Off", "Up", "Down", "Up/Down", "Random"], 0),
    ARP_RANGE = count("arp_range", "Arpeggiator octaves", "RANGE", (1, 4), 1),
    ARP_SYNC = names("arp_sync", "Arpeggiator step", &DIVISIONS, 2),
    D_ON = switch("delay_on", "Delay", "ON", false),
    D_LEFT = names("delay_left", "Delay left, sixteenths", &TIMES, 2),
    D_RIGHT = names("delay_right", "Delay right, sixteenths", &TIMES, 3),
    D_FEED = pct("delay_feedback", "Delay feedback", "FDBK", 400),
    D_DEPTH = pct("delay_depth", "Delay time modulation", "MDPTH", 0),
    D_LOW = hertz("delay_low_cut", "Delay low cut", "LO-CUT", 330),
    D_HIGH = hertz("delay_high_cut", "Delay high cut", "HI-CUT", 830),
    D_WET = pct("delay_wet", "Delay level", "WET", 300),
    C_ON = switch("chorus_on", "Chorus", "ON", false),
    C_DEPTH = pct("chorus_depth", "Chorus depth", "DEPTH", 400),
    C_RATE = rate("chorus_rate", "Chorus rate", "RATE", 420),
    C_WET = pct("chorus_wet", "Chorus level", "WET", 500),
    G_ON = switch("gate_on", "Gate", "ON", false),
    G_SYNC = names("gate_sync", "Gate step", &DIVISIONS, 2),
    G_WET = pct("gate_wet", "Gate depth", "WET", 1000),
    G_SMOOTH = pct("gate_smooth", "Gate smoothness", "SMOOTH", 200),
    G1 = switch("gate_1", "Gate step 1", "1", true),
    G2 = switch("gate_2", "Gate step 2", "2", false),
    G3 = switch("gate_3", "Gate step 3", "3", true),
    G4 = switch("gate_4", "Gate step 4", "4", true),
    G5 = switch("gate_5", "Gate step 5", "5", false),
    G6 = switch("gate_6", "Gate step 6", "6", true),
    G7 = switch("gate_7", "Gate step 7", "7", true),
    G8 = switch("gate_8", "Gate step 8", "8", false),
    G9 = switch("gate_9", "Gate step 9", "9", true),
    G10 = switch("gate_10", "Gate step 10", "10", false),
    G11 = switch("gate_11", "Gate step 11", "11", true),
    G12 = switch("gate_12", "Gate step 12", "12", true),
    G13 = switch("gate_13", "Gate step 13", "13", false),
    G14 = switch("gate_14", "Gate step 14", "14", true),
    G15 = switch("gate_15", "Gate step 15", "15", true),
    G16 = switch("gate_16", "Gate step 16", "16", true),
}

const PAGE: Page = Page {
    name: "Lemon Duo",
    word: "DUO",
    about: "Lemon Studio's two-oscillator synthesizer with unison, arpeggiator and gate",
    secs: &[
        tab("SOUND", "BALANCE", 1, 2),
        sec("OSC A", 1, 4),
        sec("OSC B", 1, 4),
        sec("FILTER", 1, 5),
        line("VOLUME", 1, 4),
        sec("ENVELOPE", 1, 6),
        line("LFO", 1, 6),
        sec("WHEELS", 1, 3),
        line("VOICES", 1, 12),
        tab("ARP & FX", "ARPEGGIATOR", 1, 3),
        sec("CHORUS", 1, 4),
        line("DELAY", 1, 8),
        line("GATE", 1, 20),
    ],
    picture: None,
    text: None,
};

const MOST: usize = 16;

pub struct Synth {
    noise: Noise,
    lfo: Sway,
    lfo_level: f32,
    lines: [Line; 2],
    wobble: Phase,
    echoes: Echoes,
    gate: f32,
}

pub struct Voice {
    a: [Edged; MOST],
    b: [Edged; MOST],
    filter: [Ladder; 2],
    amp: Env,
    env: Env,
    lfo: Sway,
}

const A_LFO: [i32; 5] = [1, 2, 0, 3, 4];

/// A pulse's high share: a sliver at 0, a square at the knob's end.
fn width(x: f32) -> f32 {
    0.02 + 0.48 * x.clamp(0.0, 1.0)
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth {
            noise: Noise::new(21),
            lfo: Sway::new(22, 0.0),
            lfo_level: 0.0,
            lines: std::array::from_fn(|_| Line::new((rate * 0.03) as usize)),
            wobble: Phase(0.0),
            echoes: Echoes::new(rate),
            gate: 1.0,
        }
    }

    fn mode(&self, c: &Ctx) -> Mode {
        match (c.on(MONO), c.on(HELD)) {
            (true, true) => Mode::Legato,
            (true, false) => Mode::Mono,
            _ => Mode::Poly(c.v[POLY] as usize),
        }
    }
    fn bend(&self, c: &Ctx) -> f32 {
        c.v[BEND] as f32
    }
    fn glide(&self, c: &Ctx) -> f32 {
        c.secs(GLIDE)
    }
    fn slides_tied_only(&self, c: &Ctx) -> bool {
        c.on(HELD)
    }
    fn slides_evenly(&self, c: &Ctx) -> bool {
        !c.on(STATIC)
    }

    fn clock(&self, c: &Ctx, _index: u32) -> f32 {
        if c.on(ARP) { division(c.v[ARP_SYNC], c.tempo) } else { 0.0 }
    }
    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let run = [Run::Up, Run::Down, Run::Both, Run::Random][c.v[ARP] as usize - 1];
        let (key, velocity) = arpeggio(held, run, c.v[ARP_RANGE] as usize, index, &mut self.noise);
        Beat::one(key, velocity, 0.75)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        // Unison voices start apart, a single one always the same.
        let many = c.v[UNISON] > 1;
        let mut any = || Edged::at(if many { self.noise.unit().min(0.999) } else { 0.0 });
        let (a, b) = (std::array::from_fn(|_| any()), std::array::from_fn(|_| any()));
        Voice {
            a,
            b,
            filter: Default::default(),
            amp: Env::default(),
            env: Env::default(),
            lfo: Sway::new(self.noise.bits(), 0.0),
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, c: &Ctx, legato: bool) {
        if !legato {
            v.amp.retrigger();
            v.env.retrigger();
            if c.on(L_RETRIG) {
                v.lfo.phase = Phase(0.0);
            }
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let dt = 1.0 / c.rate;
        let len = l.len();
        let (amp, env) = (adsr(c, A_ATT), adsr(c, E_ATT));
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        let own = v.lfo.step(A_LFO[c.v[L_SHAPE] as usize], speed(c.v[L_RATE], c.v[L_SYNC], c.tempo) * dt * len as f32);
        let wheel = c.wheel * c.n(W_AMOUNT);
        let mut lfo = if c.on(L_RETRIG) { own } else { self.lfo_level } * c.n(L_AMOUNT);
        if c.v[W_DEST] == 1 {
            lfo *= wheel.abs();
        }
        let e = v.env.level() * c.n(E_AMOUNT);
        // What the three sources add to one destination; the wheel's list has the LFO in the second place.
        let to = |k: i32| {
            (if c.v[E_DEST] == k { e } else { 0.0 })
                + (if c.v[L_DEST] == k { lfo } else { 0.0 })
                + (if c.v[W_DEST] == [0, 2, 9, 3, 4][k as usize] { wheel } else { 0.0 })
        };
        let base = n.pitch + c.v[TRANSPOSE] as f32 + c.v[TUNE] as f32 / 100.0;
        // An octave and a half and two octaves.
        let (fa, fab) = (to(1) * 24.0, to(2) * 24.0);
        let (wa, wab) = (to(3), to(4));
        let pa = c.on(A_PULSE).then(|| width(c.n(A_PW) + wa + wab));
        let pb = c.on(B_PULSE).then(|| width(c.n(B_PW) + wab));
        let count = (c.v[UNISON] as usize).clamp(1, MOST);
        let detune = c.n(U_DETUNE).powi(2);
        let (ring, sync) = (c.on(A_RING), c.on(A_SYNC));
        let balance = c.n(BALANCE);
        let level = 0.5 / (count as f32).sqrt();
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        for u in 0..count {
            let s = spread(u, count);
            let pitch = base + s * detune + if c.on(U_OCT) && u % 2 == 1 { 12.0 } else { 0.0 } + fab;
            let da = key_hz(pitch + fa) * dt;
            let db = key_hz(pitch + c.v[B_PITCH] as f32 + c.v[B_DETUNE] as f32 / 100.0) * dt;
            let (gl, gr) = sides(s * c.n(U_PAN));
            let (gl, gr) = (gl * level, gr * level);
            let (a, b) = (&mut v.a[u], &mut v.b[u]);
            for i in 0..len {
                let w = b.step(db, pb, None);
                let mut z = a.step(da, pa, sync.then_some(db));
                if ring {
                    z *= w;
                }
                let z = z * (1.0 - balance) + w * balance;
                x[i] += z * gl;
                y[i] += z * gr;
            }
        }
        let noise = c.n(NOISE);
        if noise > 0.0 {
            for i in 0..len {
                x[i] = x[i] * (1.0 - noise) + self.noise.next() * 0.5 * noise;
                y[i] = y[i] * (1.0 - noise) + self.noise.next() * 0.5 * noise;
            }
        }
        let away = to(0) * 6.0 + c.n(KEY) * (base - 60.0) / 12.0 + c.n(VEL) * 4.0 * (n.velocity - 1.0);
        let rung = Rung::new(c.hz(CUT) * 2f32.powf(away), c.n(RES), c.rate);
        let pass = [Pass::Low24, Pass::Band, Pass::High][c.v[MODE] as usize];
        let (pl, pr) = sides(if c.v[L_DEST] == 5 { lfo } else { 0.0 });
        let gain = 1.3 * c.n(GAIN) * (0.25 + 0.75 * n.velocity);
        for i in 0..len {
            let g = v.amp.step(&amp, dt) * gain;
            l[i] += v.filter[0].step(x[i], &rung, pass) * g * pl;
            r[i] += v.filter[1].step(y[i], &rung, pass) * g * pr;
        }
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let step = speed(c.v[L_RATE], c.v[L_SYNC], c.tempo) * l.len() as f32 / c.rate;
        self.lfo_level = self.lfo.step(A_LFO[c.v[L_SHAPE] as usize], step);
        if c.on(C_ON) {
            // The delay runs from nothing to the depth.
            let (deep, hz, wet) = (c.n(C_DEPTH) * 0.02 * c.rate, super::lfo_hz(c.v[C_RATE]) as f32, c.n(C_WET));
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let t = self.wobble.step(hz / c.rate);
                self.lines[0].write(*a);
                self.lines[1].write(*b);
                let at = |t: f32| 8.0 + deep * (0.5 + 0.5 * crate::parts::sine(t));
                *a += wet * 0.7 * (self.lines[0].read(at(t)) + 0.5 * self.lines[1].read(at(t + 0.33)));
                *b += wet * 0.7 * (self.lines[1].read(at(t + 0.5)) + 0.5 * self.lines[0].read(at(t + 0.83)));
            }
        }
        if c.on(D_ON) {
            let sixteenth = 15.0 / c.tempo;
            self.echoes.run(
                l,
                r,
                &Echoing {
                    time: [D_LEFT, D_RIGHT].map(|k| (c.v[k] + 1) as f32 * sixteenth),
                    feedback: c.n(D_FEED),
                    depth: c.n(D_DEPTH),
                    low_cut: c.hz(D_LOW),
                    high_cut: c.hz(D_HIGH),
                    mix: c.n(D_WET),
                    cross: false,
                },
            );
        }
        if c.on(G_ON) {
            let steps = c.now() / f64::from(division(c.v[G_SYNC], c.tempo));
            let open = c.on(G1 + (steps as u64 % 16) as usize);
            let near = 1.0 - (-1.0 / ((0.0005 + 0.06 * c.n(G_SMOOTH).powi(2)) * c.rate)).exp();
            let wet = c.n(G_WET);
            for (a, b) in l.iter_mut().zip(r) {
                self.gate += (if open { 1.0 } else { 0.0 } - self.gate) * near;
                let g = 1.0 - wet + wet * self.gate;
                *a *= g;
                *b *= g;
            }
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        if c.on(D_ON) { 1.0 + 16.0 * c.n(D_FEED) } else { 0.05 }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.echoes.clear();
    }
}

instrument!(
    Duo,
    Synth,
    PAGE,
    self::DEFS,
    "lemon-duo",
    b"LemonStudioDuoSy",
    [Synthesizer],
    &["PoiZone", "PoiZone_x64"],
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        let kind = patch_of(words);
        suit(kind, v, A_ATT);
        match kind {
            Patch::Bass => (v[MONO], v[CUT], v[E_AMOUNT]) = (1, 500, 450),
            Patch::Pad => (v[UNISON], v[CUT]) = (6, 650),
            Patch::Lead => (v[UNISON], v[U_DETUNE]) = (7, 350),
            Patch::Pluck => (v[CUT], v[E_AMOUNT]) = (520, 600),
            _ => {}
        }
    }
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    #[test]
    fn every_setting_counts() {
        let on = [
            ("a_pulse", 1),
            ("b_pulse", 1),
            ("lfo_amount", 300),
            ("lfo_retrigger", 1),
            ("wheel_amount", 200),
            ("unison", 3),
            ("glide", 300),
            ("delay_on", 1),
            ("chorus_on", 1),
            ("gate_on", 1),
            ("gate_sync", 0),
            ("delay_left", 0),
            ("delay_right", 1),
        ];
        check::every_setting_counts::<Duo>(&on, &["bend_range", "arp_range", "arp_sync"], 1.0);
        let arp = [("arp_mode", 3), ("arp_sync", 0)];
        let a = check::play::<Duo>(&arp, "", &[(48, 0.8, 0.0, 1.0)], 1.0, 0.0);
        let b = check::play::<Duo>(
            &[("arp_mode", 3), ("arp_sync", 0), ("arp_range", 3)],
            "",
            &[(48, 0.8, 0.0, 1.0)],
            1.0,
            0.0,
        );
        assert!(b.tone(523.25, 0.0, 1.0) > 2.0 * a.tone(523.25, 0.0, 1.0));
    }
}
