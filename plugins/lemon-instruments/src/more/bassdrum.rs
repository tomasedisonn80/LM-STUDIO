// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Bass Drum: a kick from two sines that fall in pitch, a click, a sub-bass and a sample beside them.
//!
//! It plays the channels of FL's BassDrum, whose manual page its controls follow. The order of its saved numbers is
//! public (DawVert) but what they mean in hertz and seconds is not, so a file's bytes are kept, its sample is found by
//! its name, and the rest starts as Lemon Studio's own.

use std::sync::Arc;

use super::tape::{self, Tape};
use crate::def::{cutoff, def, line, mid, pct, sec, Def, Page, Unit};
use crate::instrument;
use crate::parts::{semitones, sine, smooth, Phase, Pole, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound};

const LEVEL: usize = 0;
const DURATION: usize = 1;
const RATIO: usize = 2;
const BASE: usize = 3;
const PEAK: usize = 4;
const SLIDE: usize = 5;
const S_BASE: usize = 6;
const S_PEAK: usize = 7;
const S_SLIDE: usize = 8;
const PHASE: usize = 9;
const CLICK: usize = 10;
const C_CUT: usize = 11;
const C_FREQ: usize = 12;
const DRIVE: usize = 13;
const SUB: usize = 14;
const ATTACK: usize = 15;
const N_ATTACK: usize = 16;
const N_DECAY: usize = 17;
const N_SUSTAIN: usize = 18;
const DELAY: usize = 19;
const PITCH: usize = 20;
const FILTER: usize = 21;
const MIX: usize = 22;

/// 50 ms to 2 s.
fn length(v: i32) -> f64 {
    0.05 * 40f64.powf(f64::from(v) / 1000.0)
}
/// 20 to 200 Hz.
fn base(v: i32) -> f64 {
    20.0 * 10f64.powf(f64::from(v) / 1000.0)
}
/// 40 Hz to 4 kHz.
fn peak(v: i32) -> f64 {
    40.0 * 100f64.powf(f64::from(v) / 1000.0)
}
/// 2 to 500 ms.
fn slide(v: i32) -> f64 {
    0.002 * 250f64.powf(f64::from(v) / 1000.0)
}
/// 200 Hz to 8 kHz.
fn click(v: i32) -> f64 {
    200.0 * 40f64.powf(f64::from(v) / 1000.0)
}
/// 0 to 100 ms.
fn fade(v: i32) -> f64 {
    0.1 * (f64::from(v) / 1000.0).powi(2)
}

const DEFS: [Def; 23] = [
    mid("level", "Output level (20 dB)", "LEVEL", 0),
    def("duration", "Duration", "DURATION", Unit::Time(length), (0, 1000), 600),
    def("sampling_ratio", "Sampling ratio", "RATIO", Unit::Percent(1000), (50, 2000), 1000),
    def("base", "Base", "BASE", Unit::Hertz(base), (0, 1000), 370),
    def("peak", "Peak", "PEAK", Unit::Hertz(peak), (0, 1000), 480),
    def("slide", "Slide", "SLIDE", Unit::Time(slide), (0, 1000), 560),
    mid("slave_base", "Slave base", "BASE", 100),
    mid("slave_peak", "Slave peak", "PEAK", 300),
    mid("slave_slide", "Slave slide", "SLIDE", -300),
    mid("slave_phase", "Slave phase", "PHASE", 0),
    pct("click", "Click level", "LEVEL", 250),
    pct("click_cut", "Click low cut", "CUT", 300),
    def("click_freq", "Click frequency", "FREQ", Unit::Hertz(click), (0, 1000), 500),
    pct("drive", "Drive", "DRIVE", 150),
    pct("sub_bass", "Sub-bass", "SUB", 150),
    def("attack", "Attack", "ATTACK", Unit::Time(fade), (0, 1000), 0),
    def("sample_attack", "Sample attack", "A", Unit::Time(length), (0, 1000), 0),
    def("sample_decay", "Sample decay", "D", Unit::Time(length), (0, 1000), 300),
    pct("sample_sustain", "Sample sustain", "S", 0),
    mid("sample_delay", "Sample delay (100 ms)", "DELAY", 0),
    def("sample_pitch", "Sample pitch", "PITCH", Unit::Cents(1), (-2400, 2400), 0),
    def("sample_filter", "Sample low pass", "FLT", Unit::Hertz(cutoff), (0, 1000), 1000),
    pct("sample_mix", "Sample mix", "MIX", 150),
];

const PAGE: Page = Page {
    name: "Lemon Bass Drum",
    word: "BASS DRUM",
    about: "Lemon Studio's layered kick drum",
    secs: &[
        line("OVERALL", 1, 3),
        sec("MAIN", 1, 3),
        sec("SLAVE", 1, 4),
        line("CLICK", 1, 3),
        sec("MASTER", 1, 3),
        line("SAMPLE LAYER", 1, 7),
    ],
    picture: None,
    text: Some(tape::file_line::<23>()),
};

pub struct Drum {
    tape: Option<Arc<Tape>>,
    own: Arc<Tape>,
}

pub struct Hit {
    /// Internal seconds, and how much of an internal sample is due.
    t: f32,
    due: f32,
    main: Phase,
    slave: Phase,
    sub: Phase,
    click: Phase,
    high: Pole,
    low: [Svf; 2],
    at: f64,
    held: [f32; 2],
}

/// The internal rate at a ratio of 100 %.
const INNER: f32 = 44100.0;

impl Sound for Drum {
    type Voice = Hit;
    type Bank = Tape;

    fn new(_rate: f32) -> Drum {
        Drum { tape: None, own: Arc::new(tape::clap()) }
    }
    fn load(text: &str) -> Option<Tape> {
        Tape::read(text)
    }
    fn take(&mut self, bank: Option<Arc<Tape>>) -> Option<Arc<Tape>> {
        std::mem::replace(&mut self.tape, bank)
    }
    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(12)
    }

    fn start(&mut self, _n: &Note, _c: &Ctx) -> Hit {
        Hit {
            t: 0.0,
            due: 1.0,
            main: Phase(0.0),
            slave: Phase(0.0),
            sub: Phase(0.0),
            click: Phase(0.0),
            high: Pole::default(),
            low: Default::default(),
            at: 0.0,
            held: [0.0; 2],
        }
    }

    /// The whole drum plays, however short the note.
    fn render(&mut self, h: &mut Hit, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let tape = self.tape.as_ref().unwrap_or(&self.own);
        let bend = semitones(n.pitch - 60.0);
        let ticks = c.v[RATIO] as f32 / 1000.0 * INNER / c.rate;
        let dt = 1.0 / INNER;
        let end = length(c.v[DURATION]) as f32;
        let (b, p, s) = (base(c.v[BASE]) as f32, peak(c.v[PEAK]) as f32, slide(c.v[SLIDE]) as f32);
        // The slave's settings go from a quarter of the main's to four times them.
        let by = |k: usize| 4f32.powf(c.n(k));
        let (b2, p2, s2) = (b * by(S_BASE), p * by(S_PEAK), s * by(S_SLIDE));
        // Its phase is a delay of up to 10 ms, before the main one or after it.
        let late = 0.01 * c.n(PHASE);
        let wait = 0.1 * c.n(DELAY);
        let gain = 1.0 + 11.0 * c.n(DRIVE).powi(2);
        let evens = 1.0 / gain.powf(0.6);
        let out = 10f32.powf(c.n(LEVEL)) * n.velocity * 0.75;
        let attack = fade(c.v[ATTACK]) as f32;
        let (na, nd, ns) = (length(c.v[N_ATTACK]) as f32 - 0.05, length(c.v[N_DECAY]) as f32, c.n(N_SUSTAIN));
        let step = f64::from(semitones(c.v[PITCH] as f32 / 100.0) * bend * tape.rate / INNER);
        let filter = Tuned::new(cutoff(c.v[FILTER]) as f32, 0.29, INNER);
        let click_hz = click(c.v[C_FREQ]) as f32 * bend * dt;
        let thin = smooth(20.0 * 250f32.powf(c.n(C_CUT)), INNER);
        let fall = |t: f32, b: f32, p: f32, s: f32| (b + (p - b) * (-4.0 * t / s).exp()) * bend * dt;
        for (a, z) in l.iter_mut().zip(r) {
            h.due += ticks;
            while h.due >= 1.0 {
                h.due -= 1.0;
                // The sample leads when its delay is below 0: then the drum is what waits.
                let t = h.t - (-wait).max(0.0);
                let mut x = 0.0;
                let (t1, t2) = (t - (-late).max(0.0), t - late.max(0.0));
                if t1 >= 0.0 {
                    let hz = fall(t1, b, p, s);
                    x += 0.55 * sine(h.main.step(hz));
                    x += 0.9 * c.n(SUB) * sine(h.sub.step(hz * 0.5));
                    let y = sine(h.click.step(click_hz)) * (-t1 * 350.0).exp();
                    x += (y - h.high.step(y, thin)) * c.n(CLICK) * 0.9;
                }
                if t2 >= 0.0 {
                    x += 0.35 * sine(h.slave.step(fall(t2, b2, p2, s2)));
                }
                if attack > 0.0 {
                    x *= (t.max(0.0) / attack).min(1.0);
                }
                let x = (x * gain).tanh() * evens;
                let mut y = [x; 2];
                let t = h.t - wait.max(0.0);
                if t >= 0.0 {
                    let (p, q) = tape.at(h.at);
                    h.at += step;
                    let e = if t < na { t / na } else { ns + (1.0 - ns) * (-4.0 * (t - na) / nd).exp() };
                    for ((y, p), f) in y.iter_mut().zip([p, q]).zip(&mut h.low) {
                        let p = if c.v[FILTER] < 1000 { f.step(p, &filter).0 } else { p };
                        *y += p * e * c.n(MIX);
                    }
                }
                // The last tenth fades to nothing, the rest falls slowly.
                let e = (-2.2 * h.t / end).exp() * ((end - h.t) / (0.1 * end)).clamp(0.0, 1.0);
                h.held = y.map(|y| y * e * out);
                h.t += dt;
            }
            *a += h.held[0];
            *z += h.held[1];
        }
        h.t < end
    }
}

instrument!(BassDrum, Drum, PAGE, self::DEFS, "lemon-bass-drum", b"LemonStudioBsDrm", [Drum], &["BassDrum"],
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = super::tape::sound_file(words);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        check::every_setting_counts::<BassDrum>(&[], &[], 0.6);
    }

    #[test]
    fn it_falls_to_its_base_and_lasts_its_duration() {
        let set = [("slave_base", 0), ("sub_bass", 0), ("sample_mix", 0), ("duration", 1000), ("drive", 0)];
        let h = check::play::<BassDrum>(&set, "", &[(60, 0.8, 0.0, 0.05)], 2.2, 0.0);
        let hz = base(370) as f32;
        assert!(h.tone(hz, 0.7, 1.5) > 5.0 * h.tone(hz * 1.2, 0.7, 1.5));
        assert!(!h.rings && h.rms(1.0, 1.5) > 0.01 && h.rms(2.05, 2.2) == 0.0);
        assert!((0.3..1.0).contains(&check::play::<BassDrum>(&[], "", &[(60, 1.0, 0.0, 0.1)], 1.0, 0.0).peak()));
    }
}
