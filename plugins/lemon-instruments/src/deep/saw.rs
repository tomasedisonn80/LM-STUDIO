// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Saw: a thick synced saw with a sub oscillator, unison, a rough filter, an envelope and an LFO to send, a
//! modulation matrix, an arpeggiator and four effects.
//!
//! It plays the channels of FL's Sawer, whose manual page its controls follow: the main saw carries more bass, some
//! noise at its start and a little frequency modulation, and its filter resonates and distorts. How much of each is
//! Lemon Studio's. The saved state's layout is not public: a file's bytes are kept, and only the kind of patch is
//! guessed from its name.

use super::{
    adsr, arpeggio, cents, count, division, patch_of, rate, room_time, sides, spread, suit, table, times, Echoes,
    Echoing, Edged, Hall, Ladder, Pass, Patch, Run, Rung, Sway, DIVISIONS,
};
use crate::def::{hertz, line, mid, names, pct, sec, switch, tab, time, Def, Page};
use crate::instrument;
use crate::parts::{drive, key_hz, Chorus, Env, Noise, Phase, Phaser, Pole};
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

const SOURCES: [&str; 6] = ["None", "Mod wheel", "Velocity", "Key", "LFO", "Envelope"];
const TARGETS: [&str; 15] = [
    "None",
    "Cutoff",
    "Resonance",
    "Sync freq",
    "Noise",
    "Sub level",
    "Sub phase",
    "Sub detune",
    "Pitch",
    "Level",
    "Pan",
    "LFO amount",
    "LFO speed",
    "Env amount",
    "Unison detune",
];

const fn source(id: &'static str, name: &'static str, start: i32) -> Def {
    names(id, name, &SOURCES, start)
}

table! {
    NOISE = pct("noise", "Noise level", "NOISE", 0),
    SYNC = pct("sync_freq", "Sync frequency", "SYNC FREQ", 300),
    SYNC_ON = switch("sync_on", "Sync", "SYNC", false),
    S_LEVEL = pct("sub_level", "Sub level", "LEVEL", 400),
    S_PHASE = pct("sub_phase", "Sub phase", "PHASE", 0),
    S_OCT = count("sub_octave", "Sub octave", "OCTAVE", (-2, 2), -1),
    S_DETUNE = cents("sub_detune", "Sub detune", "DETUNE", (-100, 100), 0),
    S_RETRIG = switch("sub_retrigger", "Sub retrigger", "RETRIG", true),
    S_INVERT = switch("sub_invert", "Sub inverted", "INVERT", false),
    S_SQUARE = switch("sub_square", "Sub square", "SQUARE", false),
    MODE = names("filter_mode", "Filter mode", &["LP 24", "LP 12", "BP", "HP"], 0),
    CUT = hertz("filter_cutoff", "Cutoff", "CUTOFF", 750),
    RES = pct("filter_resonance", "Resonance", "RESO", 200),
    KEY = pct("filter_key", "Key to cutoff", "KBD", 300),
    VEL = pct("filter_velocity", "Velocity to cutoff", "VEL", 0),
    A_ATT = time("amp_attack", "Volume attack", "ATK", 0),
    A_DEC = time("amp_decay", "Volume decay", "DEC", 400),
    A_SUS = pct("amp_sustain", "Volume sustain", "SUS", 800),
    A_REL = time("amp_release", "Volume release", "REL", 280),
    LEVEL = pct("level", "Level", "LEVEL", 700),
    PAN = mid("pan", "Panning", "PAN", 0),
    E_DEST = names("env_dest", "Envelope to", &["Cutoff", "Sync freq", "Sub phase", "Pitch"], 0),
    E_ATT = time("env_attack", "Envelope attack", "ATK", 0),
    E_DEC = time("env_decay", "Envelope decay", "DEC", 420),
    E_SUS = pct("env_sustain", "Envelope sustain", "SUS", 0),
    E_REL = time("env_release", "Envelope release", "REL", 280),
    E_AMP = mid("env_amount", "Envelope amount", "AMP", 200),
    L_DEST = names("lfo_dest", "LFO to", &["Cutoff", "Sync freq", "Sub phase", "Pitch", "Noise", "Level", "Pan"], 0),
    L_SPEED = pct("lfo_speed", "LFO speed", "SPEED", 400),
    L_ATT = time("lfo_attack", "LFO attack", "ATK", 0),
    L_REL = time("lfo_release", "LFO release", "REL", 1000),
    L_AMP = pct("lfo_amount", "LFO amount", "AMP", 0),
    L_SHAPE = names("lfo_shape", "LFO shape", &["Triangle", "Saw", "Square", "Random"], 0),
    L_RETRIG = switch("lfo_retrigger", "LFO retrigger", "RETRIG", true),
    L_SYNC = switch("lfo_sync", "LFO tempo sync", "TMP SYNC", false),
    L_INV = switch("lfo_invert", "LFO inverted", "INV", false),
    UNISON = count("unison", "Unison voices", "UNISON", (1, 8), 1),
    U_DETUNE = pct("unison_detune", "Unison detune", "DETUNE", 250),
    U_PAN = pct("unison_pan", "Unison panning", "PAN", 700),
    U_OCT = switch("unison_octave", "Every other unison voice an octave up", "OCT", false),
    U_RETRIG = switch("unison_retrigger", "Unison retrigger", "RETRIG", false),
    MONO = switch("mono", "Mono", "MONO", false),
    HELD = switch("glide_held", "Glide between held notes only", "HELD", false),
    STATIC = switch("glide_static", "Glide time does not depend on the distance", "STATIC", true),
    GLIDE = time("glide", "Glide time", "GLIDE", 0),
    POLY = count("polyphony", "Polyphony", "POLY", (4, 24), 16),
    BEND = count("bend_range", "Pitch bend range", "BEND", (1, 12), 2),
    TRANSPOSE = count("transpose", "Transpose", "TRANSP", (-24, 24), 0),
    TUNE = cents("tune", "Fine tune", "FINE", (-100, 100), 0),
    ARP_ON = switch("arp_on", "Arpeggiator", "PLAY", false),
    ARP = names("arp_mode", "Arpeggiator mode", &["Up", "Down", "Up/Dn", "Rnd"], 0),
    ARP_SYNC = names("arp_sync", "Arpeggiator step", &DIVISIONS, 2),
    ARP_RANGE = count("arp_range", "Arpeggiator octaves", "RANGE", (1, 4), 1),
    C_ON = switch("chorus_on", "Chorus", "ON", false),
    C_DEPTH = pct("chorus_depth", "Chorus depth", "DEPTH", 500),
    C_RATE = rate("chorus_rate", "Chorus rate", "RATE", 420),
    C_MIX = pct("chorus_mix", "Chorus mix", "MIX", 500),
    P_ON = switch("phaser_on", "Phaser", "ON", false),
    P_CENTER = hertz("phaser_center", "Phaser center", "CENTER", 500),
    P_RATE = rate("phaser_rate", "Phaser rate", "RATE", 300),
    P_DEPTH = pct("phaser_depth", "Phaser depth", "DEPTH", 500),
    P_FEED = pct("phaser_feedback", "Phaser feedback", "FDBK", 300),
    P_MIX = pct("phaser_mix", "Phaser mix", "MIX", 700),
    D_ON = switch("delay_on", "Delay", "ON", false),
    D_LEFT = count("delay_left", "Delay left, sixteenths", "LEFT", (1, 16), 3),
    D_RIGHT = count("delay_right", "Delay right, sixteenths", "RIGHT", (1, 16), 4),
    D_FEED = pct("delay_feedback", "Delay feedback", "FDBACK", 400),
    D_DEPTH = pct("delay_depth", "Delay time modulation", "M DEPTH", 0),
    D_LOW = hertz("delay_low_cut", "Delay low cut", "LO-CUT", 330),
    D_HIGH = hertz("delay_high_cut", "Delay high cut", "HI-CUT", 830),
    D_MIX = pct("delay_mix", "Delay mix", "MIX", 300),
    R_ON = switch("reverb_on", "Reverb", "ON", false),
    R_DECAY = times("reverb_decay", "Reverb decay", "DECAY", room_time, 550),
    R_HIGH = hertz("reverb_high_cut", "Reverb high cut", "HI-CUT", 850),
    R_DAMP = pct("reverb_damping", "Reverb damping", "DAMP", 400),
    R_MIX = pct("reverb_mix", "Reverb mix", "MIX", 250),
    M1_FROM = source("matrix1_source", "Matrix 1 source", 1),
    M1 = mid("matrix1_amount", "Matrix 1 amount", "AMOUNT", 0),
    M1_TO = names("matrix1_dest", "Matrix 1 destination", &TARGETS, 1),
    M2_FROM = source("matrix2_source", "Matrix 2 source", 0),
    M2 = mid("matrix2_amount", "Matrix 2 amount", "AMOUNT", 0),
    M2_TO = names("matrix2_dest", "Matrix 2 destination", &TARGETS, 0),
    M3_FROM = source("matrix3_source", "Matrix 3 source", 0),
    M3 = mid("matrix3_amount", "Matrix 3 amount", "AMOUNT", 0),
    M3_TO = names("matrix3_dest", "Matrix 3 destination", &TARGETS, 0),
    M4_FROM = source("matrix4_source", "Matrix 4 source", 0),
    M4 = mid("matrix4_amount", "Matrix 4 amount", "AMOUNT", 0),
    M4_TO = names("matrix4_dest", "Matrix 4 destination", &TARGETS, 0),
    M5_FROM = source("matrix5_source", "Matrix 5 source", 0),
    M5 = mid("matrix5_amount", "Matrix 5 amount", "AMOUNT", 0),
    M5_TO = names("matrix5_dest", "Matrix 5 destination", &TARGETS, 0),
    M6_FROM = source("matrix6_source", "Matrix 6 source", 0),
    M6 = mid("matrix6_amount", "Matrix 6 amount", "AMOUNT", 0),
    M6_TO = names("matrix6_dest", "Matrix 6 destination", &TARGETS, 0),
}

const PAGE: Page = Page {
    name: "Lemon Saw",
    word: "SAW",
    about: "Lemon Studio's synced saw synthesizer",
    secs: &[
        tab("SOUND", "SAW", 1, 3),
        sec("SUB", 1, 7),
        line("FILTER", 1, 5),
        sec("VOLUME", 1, 6),
        line("ENVELOPE", 1, 6),
        sec("LFO", 1, 9),
        line("VOICES", 1, 13),
        tab("ARP & FX", "ARPEGGIATOR", 1, 4),
        sec("CHORUS", 1, 4),
        line("PHASER", 1, 6),
        sec("REVERB", 1, 5),
        line("DELAY", 1, 8),
        tab("MATRIX", "1", 1, 3),
        sec("2", 1, 3),
        sec("3", 1, 3),
        line("4", 1, 3),
        sec("5", 1, 3),
        sec("6", 1, 3),
    ],
    picture: None,
    text: None,
};

const MOST: usize = 8;

pub struct Synth {
    noise: Noise,
    lfo: Sway,
    lfo_level: f32,
    chorus: Chorus,
    phaser: Phaser,
    echoes: Echoes,
    room: Hall,
}

pub struct Voice {
    main: [Edged; MOST],
    sub: [Phase; MOST],
    /// The main saw's extra bass.
    body: [Pole; 2],
    filter: [Ladder; 2],
    amp: Env,
    env: Env,
    lfo: Sway,
    lfo_fade: f32,
    drift: Phase,
    t: f32,
}

impl Synth {
    fn lfo_step(c: &Ctx, more: f32) -> f32 {
        let x = (c.n(L_SPEED) + more).clamp(0.0, 1.0);
        if c.on(L_SYNC) {
            // A sixteenth to 32 beats, the fastest at the top.
            const BEATS: [f32; 8] = [32.0, 16.0, 8.0, 4.0, 2.0, 1.0, 0.5, 0.25];
            c.tempo / 60.0 / BEATS[(x * 7.0).round() as usize]
        } else {
            10.0 * x * x
        }
    }
    fn shape(c: &Ctx) -> i32 {
        [0, 1, 2, 4][c.v[L_SHAPE] as usize]
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth {
            noise: Noise::new(31),
            lfo: Sway::new(32, 0.0),
            lfo_level: 0.0,
            chorus: Chorus::new(rate),
            phaser: Phaser::default(),
            echoes: Echoes::new(rate),
            room: Hall::new(rate),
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
        if c.on(ARP_ON) { division(c.v[ARP_SYNC], c.tempo) } else { 0.0 }
    }
    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let run = [Run::Up, Run::Down, Run::Both, Run::Random][c.v[ARP] as usize];
        let (key, velocity) = arpeggio(held, run, c.v[ARP_RANGE] as usize, index, &mut self.noise);
        Beat::one(key, velocity, 0.75)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        let same = c.on(U_RETRIG) || c.v[UNISON] == 1;
        let main: [Edged; MOST] =
            std::array::from_fn(|_| Edged::at(if same { 0.0 } else { self.noise.unit().min(0.999) }));
        let sub =
            std::array::from_fn(|k| Phase(if c.on(S_RETRIG) { main[k].phase } else { self.noise.unit().min(0.999) }));
        Voice {
            main,
            sub,
            body: Default::default(),
            filter: Default::default(),
            amp: Env::default(),
            env: Env::default(),
            lfo: Sway::new(self.noise.bits(), 0.0),
            lfo_fade: 0.0,
            drift: Phase(self.noise.unit().min(0.999)),
            t: 0.0,
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, c: &Ctx, legato: bool) {
        if !legato {
            v.amp.retrigger();
            v.env.retrigger();
            v.t = 0.0;
            if c.on(L_RETRIG) {
                (v.lfo.phase, v.lfo_fade) = (Phase(0.0), 0.0);
            }
            if c.on(U_RETRIG) {
                v.main = Default::default();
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
        let past = len as f32 * dt;
        let (amp, env) = (adsr(c, A_ATT), adsr(c, E_ATT));
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        // The matrix, with the LFO as it was a moment ago.
        let from = [0.0, c.wheel, n.velocity, (n.pitch - 60.0) / 60.0, self.lfo_level, v.env.level()];
        let mut add = [0.0f32; TARGETS.len()];
        for k in (M1_FROM..DEFS.len()).step_by(3) {
            add[c.v[k + 2] as usize] += from[c.v[k] as usize] * c.n(k + 1);
        }
        let step = Self::lfo_step(c, add[12]) * past;
        let own = v.lfo.step(Self::shape(c), step);
        let (up, down) = (c.secs(L_ATT), c.secs(L_REL));
        v.lfo_fade = if n.on {
            (v.lfo_fade + past / up.max(1e-3)).min(1.0)
        } else {
            (v.lfo_fade - past / down.max(1e-3)).max(0.0)
        };
        let lfo = if c.on(L_RETRIG) { own } else { self.lfo_level }
            * v.lfo_fade
            * (c.n(L_AMP) + add[11]).clamp(0.0, 1.0)
            * if c.on(L_INV) { -1.0 } else { 1.0 };
        let e = v.env.level() * (c.n(E_AMP) + add[13]).clamp(-1.0, 1.0);
        let to = |k: i32| (if c.v[E_DEST] == k { e } else { 0.0 }) + (if c.v[L_DEST] == k { lfo } else { 0.0 });

        // A slow frequency modulation keeps the saw alive.
        let drift = 0.03 * crate::parts::sine(v.drift.step(0.9 * past));
        let base = n.pitch + c.v[TRANSPOSE] as f32 + c.v[TUNE] as f32 / 100.0 + 24.0 * (to(3) + add[8]) + drift;
        let ratio = 48.0 * (c.n(SYNC) + to(1) + add[3]).clamp(0.0, 1.0);
        let sync = c.on(SYNC_ON);
        // Half a cycle at the knob's end.
        let shift = (0.5 * (c.n(S_PHASE) + to(2) + add[6])).rem_euclid(1.0);
        let sub = (c.n(S_LEVEL) + add[5]).clamp(0.0, 1.0) * if c.on(S_INVERT) { -1.0 } else { 1.0 };
        let square = c.on(S_SQUARE).then_some(0.5);
        let sub_pitch = 12.0 * c.v[S_OCT] as f32 + c.v[S_DETUNE] as f32 / 100.0 + add[7];
        let count = (c.v[UNISON] as usize).clamp(1, MOST);
        let detune = (c.n(U_DETUNE) + add[14]).clamp(0.0, 1.0).powi(2);
        let level = 0.42 / (count as f32).sqrt();
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        for u in 0..count {
            let s = spread(u, count);
            let pitch = base + s * detune + if c.on(U_OCT) && u % 2 == 1 { 12.0 } else { 0.0 };
            let note = key_hz(pitch) * dt;
            // Synced, the saw runs up to four octaves faster than the wave that starts it again.
            let (dm, master) = if sync { (key_hz(pitch + ratio) * dt, Some(note)) } else { (note, None) };
            let ds = key_hz(pitch + sub_pitch) * dt;
            let (gl, gr) = sides(s * c.n(U_PAN));
            let (gl, gr) = (gl * level, gr * level);
            for i in 0..len {
                let mut z = v.main[u].step(dm, None, master);
                if sub != 0.0 {
                    // The phase knob moves the sub against the saw while it runs.
                    let t = v.sub[u].step(ds) + shift;
                    z += sub * shifted(t, ds, square);
                }
                x[i] += z * gl;
                y[i] += z * gr;
            }
        }
        let noise = (c.n(NOISE) + to(4) + add[4]).clamp(0.0, 1.0);
        let low = crate::parts::smooth(140.0, c.rate);
        for i in 0..len {
            let breath = noise * 0.4 + 0.05 * (-(v.t + i as f32 * dt) * 60.0).exp();
            let (bl, br) = (v.body[0].step(x[i], low), v.body[1].step(y[i], low));
            x[i] += 0.5 * bl + self.noise.next() * breath;
            y[i] += 0.5 * br + self.noise.next() * breath;
        }
        let res = (c.n(RES) + add[2]).clamp(0.0, 1.0);
        let away = (to(0) + add[1]) * 6.0 + c.n(KEY) * (base - 60.0) / 12.0 + c.n(VEL) * 4.0 * (n.velocity - 1.0);
        let rung = Rung::new(c.hz(CUT) * 2f32.powf(away), res, c.rate);
        let pass = [Pass::Low24, Pass::Low12, Pass::Band, Pass::High][c.v[MODE] as usize];
        let (pl, pr) = sides(c.n(PAN) + to(6) + add[10]);
        let gain =
            1.2 * (c.n(LEVEL) + add[9]).clamp(0.0, 1.5) * (0.25 + 0.75 * n.velocity) * (1.0 + to(5)).clamp(0.0, 2.0);
        for i in 0..len {
            let g = v.amp.step(&amp, dt) * gain;
            // Resonance brings the grit.
            l[i] += drive(v.filter[0].step(x[i] * (1.0 + res), &rung, pass), 0.12 * res) * g * pl;
            r[i] += drive(v.filter[1].step(y[i] * (1.0 + res), &rung, pass), 0.12 * res) * g * pr;
        }
        v.t += past;
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        self.lfo_level = self.lfo.step(Self::shape(c), Self::lfo_step(c, 0.0) * l.len() as f32 / c.rate);
        if c.on(C_ON) {
            self.chorus.run(l, r, super::lfo_hz(c.v[C_RATE]) as f32, c.n(C_DEPTH), c.n(C_MIX));
        }
        if c.on(P_ON) {
            self.phaser.run(
                l,
                r,
                super::lfo_hz(c.v[P_RATE]) as f32,
                c.hz(P_CENTER),
                2.0 * c.n(P_DEPTH),
                0.9 * c.n(P_FEED),
                c.n(P_MIX),
                c.rate,
            );
        }
        if c.on(D_ON) {
            self.echoes.run(
                l,
                r,
                &Echoing {
                    time: [D_LEFT, D_RIGHT].map(|k| c.v[k] as f32 * 15.0 / c.tempo),
                    feedback: c.n(D_FEED),
                    depth: c.n(D_DEPTH),
                    low_cut: c.hz(D_LOW),
                    high_cut: c.hz(D_HIGH),
                    mix: c.n(D_MIX),
                    cross: false,
                },
            );
        }
        if c.on(R_ON) {
            let (high, mix) = (c.hz(R_HIGH), c.n(R_MIX));
            self.room.run(
                l,
                r,
                room_time(c.v[R_DECAY]) as f32,
                1.2,
                high,
                high * (1.0 - 0.9 * c.n(R_DAMP)),
                1.0 - 0.5 * mix,
                mix,
            );
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let delay = if c.on(D_ON) { 1.0 + 16.0 * c.n(D_FEED) } else { 0.05 };
        delay + if c.on(R_ON) { room_time(c.v[R_DECAY]) as f32 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echoes.clear();
        self.room.clear();
    }
}

/// The sub's wave at another phase.
fn shifted(t: f32, dt: f32, square: Option<f32>) -> f32 {
    let t = t.rem_euclid(1.0);
    match square {
        Some(w) => crate::parts::pulse(t, dt, w),
        None => crate::parts::saw(t, dt),
    }
}

instrument!(
    Saw,
    Synth,
    PAGE,
    self::DEFS,
    "lemon-saw",
    b"LemonStudioSawSy",
    [Synthesizer],
    &["Sawer", "Sawer_x64"],
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        let kind = patch_of(words);
        suit(kind, v, A_ATT);
        match kind {
            Patch::Bass => (v[MONO], v[CUT], v[E_AMP]) = (1, 500, 450),
            Patch::Pad => (v[UNISON], v[CUT], v[C_ON]) = (6, 650, 1),
            Patch::Lead => (v[UNISON], v[U_DETUNE]) = (7, 350),
            Patch::Pluck => (v[CUT], v[E_AMP]) = (520, 600),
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
            ("sync_on", 1),
            ("lfo_amount", 300),
            ("lfo_attack", 200),
            ("lfo_speed", 800),
            ("unison", 3),
            ("glide", 300),
            ("delay_on", 1),
            ("chorus_on", 1),
            ("phaser_on", 1),
            ("reverb_on", 1),
            ("delay_left", 1),
            ("delay_right", 2),
            ("matrix1_amount", 300),
            ("matrix2_source", 2),
            ("matrix2_amount", 300),
            ("matrix2_dest", 3),
            ("matrix3_source", 3),
            ("matrix3_amount", 500),
            ("matrix3_dest", 5),
            ("matrix4_source", 4),
            ("matrix4_amount", 300),
            ("matrix4_dest", 8),
            ("matrix5_source", 5),
            ("matrix5_amount", 300),
            ("matrix5_dest", 10),
            ("matrix6_source", 1),
            ("matrix6_amount", 300),
            ("matrix6_dest", 4),
        ];
        check::every_setting_counts::<Saw>(&on, &["bend_range", "arp_mode", "arp_range", "arp_sync", "polyphony"], 0.5);
    }
}
