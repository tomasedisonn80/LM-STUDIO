// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon FM: one sine bent by two others, eight notes at a time.
//!
//! It plays the channels of FL's Fruity DX10. Its manual page says that plugin is an enhanced version of Paul Kellett's
//! mda DX10, whose source is public: the knobs' scales here are that synthesizer's, and the second modulator is a copy of
//! its first. The settings' order in the saved state is DawVert's. How the enhanced version differs is not known.

use crate::def::{def, line, sec, Def, Page, Unit};
use crate::instrument;
use crate::parts::{key_hz, sine, Phase};
use crate::state::{int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound};

const FULL: i32 = 65536;

const fn share(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    def(id, name, cap, Unit::Percent(FULL), (0, FULL), start)
}

// In the editor's order; [`PLACES`] has the file's.
const ATT: usize = 0;
const DEC: usize = 1;
const REL: usize = 2;
const WAVE: usize = 3;
const OCTAVE: usize = 4;
const LFO: usize = 5;
const VIB: usize = 6;
const MOD1: usize = 7;
const MOD2: usize = 15;
// A modulator's settings, from its first.
const COARSE: usize = 0;
const FINE: usize = 1;
const INIT: usize = 2;
const TIME: usize = 3;
const SUS: usize = 4;
const M_REL: usize = 5;
const VEL: usize = 6;
const THRU: usize = 7;

const DEFS: [Def; 22] = [
    share("attack", "Attack", "ATT", 0),
    share("decay", "Decay", "DEC", 42600),
    share("release", "Release", "REL", 28800),
    share("wave", "Wave brightness", "WAVE", 0),
    def("octave", "Octave", "COARSE", Unit::Count, (-3, 3), 0),
    share("lfo_rate", "Vibrato speed", "LFO RATE", 27000),
    share("vibrato", "Vibrato amount", "VIB", 0),
    share("mod1_coarse", "Modulator 1 coarse", "COARSE", 21000),
    share("mod1_fine", "Modulator 1 fine", "FINE", 0),
    share("mod1_init", "Modulator 1 start level", "INIT", 32000),
    share("mod1_time", "Modulator 1 time", "TIME", 36000),
    share("mod1_sustain", "Modulator 1 sustain", "SUS", 9000),
    share("mod1_release", "Modulator 1 release", "REL", 30000),
    share("mod1_velocity", "Modulator 1 velocity", "VEL.SENS", 40000),
    share("mod1_thru", "Modulator 1 heard", "THRU", 0),
    share("mod2_coarse", "Modulator 2 coarse", "COARSE", 40000),
    share("mod2_fine", "Modulator 2 fine", "FINE", 0),
    share("mod2_init", "Modulator 2 start level", "INIT", 12000),
    share("mod2_time", "Modulator 2 time", "TIME", 20000),
    share("mod2_sustain", "Modulator 2 sustain", "SUS", 0),
    share("mod2_release", "Modulator 2 release", "REL", 30000),
    share("mod2_velocity", "Modulator 2 velocity", "VEL.SENS", 40000),
];

/// The int each setting is in the file, after its version.
const PLACES: [usize; 22] = [1, 2, 3, 12, 22, 14, 11, 4, 5, 6, 7, 8, 9, 10, 13, 15, 16, 17, 18, 19, 20, 21];

const PAGE: Page = Page {
    name: "Lemon FM",
    word: "FM",
    about: "Lemon Studio's two-modulator FM synthesizer",
    secs: &[line("AMPLITUDE", 1, 3), sec("MISC", 1, 4), line("MODULATION 1", 1, 8), line("MODULATION 2", 1, 7)],
    picture: None,
    text: None,
};

#[derive(Clone, Copy, Default)]
struct Bend {
    phase: Phase,
    level: f32,
}

pub struct Voice {
    carrier: f32,
    mods: [Bend; 2],
    /// The falling level, and the one heard, which rises to it.
    fall: f32,
    level: f32,
    let_go: bool,
}

pub struct Fm {
    lfo: Phase,
    vibrato: f32,
}

/// How much of the way is left after a sample, for a speed given as mda's exponent.
fn keep(power: f32, rate: f32) -> f32 {
    (-power.exp() / rate).exp()
}

/// A modulator's frequency in cycles of the carrier.
fn ratio(coarse: f32, fine: f32) -> f32 {
    let whole = (40.1 * coarse * coarse).floor();
    let part = if fine < 0.5 {
        0.2 * fine * fine
    } else {
        match (8.9 * fine) as i32 {
            4 => 0.25,
            5 => 1.0 / 3.0,
            6 => 0.5,
            7 => 2.0 / 3.0,
            _ => 0.75,
        }
    };
    whole + part
}

/// The modulator's level for a velocity and a key: higher keys are bent less, as the wave bent is shorter.
fn depth(knob: f32, velocity: f32, sense: f32) -> f32 {
    knob * knob * (0.5 + sense * (velocity - 0.5)) * 2.0
}

impl Sound for Fm {
    type Voice = Voice;
    type Bank = ();

    fn new(_rate: f32) -> Fm {
        Fm { lfo: Phase(0.0), vibrato: 0.0 }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(8)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let x = |k: usize| c.v[k] as f32 / FULL as f32;
        let bend = |at: usize| Bend { phase: Phase(0.0), level: depth(x(at + INIT), n.velocity, x(at + VEL)) };
        let gain = (1.5 - x(WAVE)) / 1.5 * (n.velocity + 0.08);
        Voice { carrier: 0.0, mods: [bend(MOD1), bend(MOD2)], fall: gain, level: 0.0, let_go: false }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        (v.let_go, v.fall) = (true, v.level);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let x = |k: usize| c.v[k] as f32 / FULL as f32;
        let hz = key_hz(n.pitch + 12.0 * c.v[OCTAVE] as f32);
        let step = (hz / c.rate).min(0.45);
        let rise = 1.0 - keep(8.0 - 8.0 * x(ATT), c.rate);
        let fall = if v.let_go {
            keep(5.0 - 5.0 * x(REL), c.rate)
        } else if x(DEC) > 0.98 {
            1.0
        } else {
            keep(5.0 - 8.0 * x(DEC), c.rate)
        };
        // Past half the rate a modulator only folds back: it fades out before that.
        let key = (hz.recip() * 600.0).min(1.6);
        let set = |at: usize| {
            let step = step * ratio(x(at + COARSE), x(at + FINE));
            let goal = if v.let_go { 0.0 } else { depth(x(at + SUS), n.velocity, x(at + VEL)) };
            let pace = 1.0 - if v.let_go { keep(5.0 - 8.0 * x(at + M_REL), c.rate) } else { keep(6.0 - 7.0 * x(at + TIME), c.rate) };
            (step.min(0.5), goal, pace, key * ((0.5 - step) * 10.0).clamp(0.0, 1.0))
        };
        let sets = [set(MOD1), set(MOD2)];
        let thru = 0.6 * x(MOD1 + THRU).powi(2);
        // From nearly a sine to one with its shoulders pushed in.
        let rich = 0.5 - 3.0 * x(WAVE).powi(2);
        let vibrato = 1.0 + self.vibrato;
        for (a, b) in l.iter_mut().zip(r) {
            let mut away = 0.0;
            let mut heard = 0.0;
            for (k, (m, s)) in v.mods.iter_mut().zip(&sets).enumerate() {
                let y = sine(m.phase.step(s.0));
                m.level += (s.1 - m.level) * s.2;
                away += y * m.level * s.3;
                if k == 0 {
                    heard = y * thru;
                }
            }
            v.carrier = (v.carrier + step * vibrato).fract();
            let p = 2.0 * (v.carrier + away * 0.8).rem_euclid(1.0) - 1.0;
            let y = p + p * p * p * (rich * p * p - 1.0 - rich);
            v.fall *= fall;
            v.level += (v.fall - v.level) * if v.let_go { 1.0 } else { rise };
            let y = (y * 1.1 + heard) * v.level * 0.55;
            *a += y;
            *b += y;
        }
        v.fall > 1e-4
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], _r: &mut [f32]) {
        let x = |k: usize| c.v[k] as f32 / FULL as f32;
        let t = self.lfo.step(25.0 * x(LFO).powi(2) * l.len() as f32 / c.rate);
        self.vibrato = 0.12 * x(VIB).powi(2) * sine(t);
    }
}

instrument!(Fm10, Fm, PAGE, self::DEFS, "lemon-fm", b"LemonStudioFmTen", [Synthesizer], &["Fruity DX10"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        for (v, k) in v.iter_mut().zip(PLACES) {
            *v = int(own, 4 * k).unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; 4 * 23]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        put_int(own, 4 * PLACES[k], v);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        let on = [("vibrato", 40000), ("mod1_thru", 30000), ("mod2_sustain", 30000)];
        check::every_setting_counts::<Fm10>(&on, &[], 0.5);
    }

    #[test]
    fn every_place_in_the_file_is_one_setting() {
        let mut all = PLACES;
        all.sort_unstable();
        assert!(all.iter().enumerate().all(|(k, p)| *p == k + 1));
    }
}
